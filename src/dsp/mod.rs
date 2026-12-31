pub mod agc;
pub mod deinvert;
pub mod demod;
pub mod digital_voice;
pub mod fft;
pub mod filters;
pub mod hf_digital;
pub mod rds;
pub mod rtl433;
pub mod sstv;

use std::collections::VecDeque;

use num_complex::Complex32;

use crate::recorder::WavRecorder;
use demod::{DemodConfig, Demodulator};
use fft::{FftWindow, SpectrumEngine};
use filters::{ComplexFirDecimator, Nco};

const MAX_FFT_HISTORY: usize = 65_536;

pub struct DspPipeline {
    pub spectrum: SpectrumEngine,
    pub demod: Demodulator,
    pub hf_digi: hf_digital::HfDigitalEngine,
    pub sstv: sstv::SstvDecoderEngine,
    pub ism: rtl433::IsmDecoderEngine,
    nco: Nco,
    decimator: ComplexFirDecimator,
    fft_history: VecDeque<Complex32>,
    fft_contiguous: Vec<Complex32>,
    decim_buf: Vec<Complex32>,
    audio_left: Vec<f32>,
    audio_right: Vec<f32>,
    pub snr_db: f32,
    pub iq_samples_received: u64,
    pub iq_invert: bool,
}

impl Default for DspPipeline {
    fn default() -> Self {
        Self {
            spectrum: SpectrumEngine::new(8192, FftWindow::BlackmanHarris),
            demod: Demodulator::default(),
            hf_digi: hf_digital::HfDigitalEngine::default(),
            sstv: sstv::SstvDecoderEngine::default(),
            ism: rtl433::IsmDecoderEngine::default(),
            nco: Nco::new(0.0, 2_400_000.0),
            decimator: ComplexFirDecimator::new(2_400_000.0, 240_000.0),
            fft_history: VecDeque::with_capacity(MAX_FFT_HISTORY),
            fft_contiguous: Vec::with_capacity(MAX_FFT_HISTORY),
            decim_buf: Vec::with_capacity(8192),
            audio_left: Vec::with_capacity(4096),
            audio_right: Vec::with_capacity(4096),
            snr_db: 0.0,
            iq_samples_received: 0,
            iq_invert: false,
        }
    }
}

impl DspPipeline {
    pub fn clear_buffers(&mut self) {
        self.fft_history.clear();
        self.snr_db = 0.0;
    }

    /// Processes an incoming chunk of baseband I/Q samples:
    /// 1. Appends to FFT ring buffer & optional Baseband WAV recorder
    /// 2. Mixes VFO offset to DC and decimates to IF rate
    /// 3. Demodulates to stereo audio (`audio_sample_rate`) & feeds Audio WAV recorder
    pub fn ingest_iq_chunk(
        &mut self,
        mut chunk: Vec<Complex32>,
        sdr_sample_rate: f64,
        vfo_offset_hz: f64,
        vfo_freq_hz: u64,
        demod_cfg: &DemodConfig,
        audio_sample_rate: f32,
        recorder: &mut WavRecorder,
        audio_out_interleaved: &mut VecDeque<f32>,
        master_volume: f32,
        muted: bool,
    ) {
        if chunk.is_empty() {
            return;
        }
        if self.iq_invert {
            for s in &mut chunk {
                std::mem::swap(&mut s.re, &mut s.im);
            }
        }
        self.iq_samples_received = self.iq_samples_received.wrapping_add(chunk.len() as u64);

        // 1. Baseband IQ recording tap
        recorder.push_baseband_iq(&chunk);

        // 1b. Independent 250 kS/s rtl_433 ISM Sub-GHz OOK/FSK decoder tap (zero cost when stopped)
        if self.ism.running {
            self.ism.ingest_iq(
                &chunk,
                sdr_sample_rate,
                vfo_offset_hz,
                vfo_freq_hz,
                &crate::hardware::js_bridge::js_iso_local_time,
            );
        }

        // 2. Maintain bounded FFT history window
        if chunk.len() >= MAX_FFT_HISTORY {
            self.fft_history.clear();
            self.fft_history
                .extend(chunk[chunk.len() - MAX_FFT_HISTORY..].iter().copied());
        } else {
            let overflow = (self.fft_history.len() + chunk.len()).saturating_sub(MAX_FFT_HISTORY);
            if overflow > 0 {
                self.fft_history.drain(..overflow);
            }
            self.fft_history.extend(chunk.iter().copied());
        }

        // 3. Configure NCO + Stage-1 Polyphase Decimator
        let sr_f32 = sdr_sample_rate.max(8_000.0) as f32;
        let target_if = demod_cfg.mode.target_if_rate_hz();
        let actual_if_sr = self.decimator.configure(sr_f32, target_if);
        self.nco.set_frequency(vfo_offset_hz, sdr_sample_rate);
        self.decimator
            .process_block(&mut self.nco, &chunk, &mut self.decim_buf);

        // 4. Demodulate decimated IF channel -> stereo audio
        self.demod.process(
            demod_cfg,
            &self.decim_buf,
            actual_if_sr,
            audio_sample_rate,
            &mut self.audio_left,
            &mut self.audio_right,
        );

        // 4b. HF Digital Modes (WSJT-X 13 modes, PSK31–250/QPSK, FreeDV RADE v1/v2 voice synthesis, VARA HF/FM)
        if self.hf_digi.running {
            self.hf_digi.process_demod_audio(
                &mut self.audio_left,
                &mut self.audio_right,
                audio_sample_rate,
                vfo_freq_hz,
                &crate::hardware::js_bridge::js_iso_local_time,
            );
        }

        // 4c. Pure-Rust SSTV Auto-Detect Image Decoder (VIS + Free-Run Sync across 16 modes)
        if self.sstv.running {
            self.sstv.process_demod_audio(
                &self.audio_left,
                &self.audio_right,
                audio_sample_rate,
                vfo_freq_hz,
                &crate::hardware::js_bridge::js_iso_local_time,
                &crate::hardware::js_bridge::js_timestamp_tag,
            );
        }

        // 5. Audio WAV recorder tap (records pre-master-volume demodulated stereo)
        recorder.push_audio_stereo(
            &self.audio_left,
            &self.audio_right,
            self.demod.squelch.is_muted(),
        );

        // 6. Enqueue stereo frames into WebAudio output ring buffer (bounded to ~250 ms latency)
        let max_queued_samples = (audio_sample_rate as usize / 4) * 2;
        if audio_out_interleaved.len() > max_queued_samples {
            let drop_count = audio_out_interleaved.len() - (max_queued_samples / 2);
            let drop_even = drop_count & !1;
            audio_out_interleaved.drain(..drop_even);
        }

        let gain = if muted { 0.0 } else { master_volume.clamp(0.0, 1.5) };
        let n = self.audio_left.len().min(self.audio_right.len());
        for i in 0..n {
            audio_out_interleaved.push_back(self.audio_left[i] * gain);
            audio_out_interleaved.push_back(self.audio_right[i] * gain);
        }
    }

    /// Runs a new FFT frame when due according to the configured FFT Rate.
    pub fn step_fft(
        &mut self,
        fft_size: usize,
        window: FftWindow,
        smoothing: f32,
        dc_spike_removal: bool,
        peak_hold: bool,
        vfo_offset_hz: f64,
        bandwidth_hz: f32,
        sdr_sample_rate: f64,
    ) -> bool {
        self.spectrum.configure(fft_size, window);
        let needed = self.spectrum.fft_size();
        if self.fft_history.len() < needed {
            return false;
        }
        self.fft_contiguous.clear();
        let skip = self.fft_history.len() - needed;
        self.fft_contiguous
            .extend(self.fft_history.iter().skip(skip).copied());

        let computed = self.spectrum.compute(
            &self.fft_contiguous,
            smoothing,
            dc_spike_removal,
            peak_hold,
        );
        if computed {
            let raw_snr =
                self.spectrum
                    .estimate_vfo_snr_db(vfo_offset_hz, bandwidth_hz, sdr_sample_rate);
            self.snr_db = self.snr_db * 0.72 + raw_snr * 0.28;
        }
        computed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn dsp_pipeline_demodulates_fm_and_computes_fft() {
        let mut dsp = DspPipeline::default();
        let mut recorder = WavRecorder::default();
        let mut audio_q = VecDeque::new();
        let cfg = DemodConfig::default();

        let sr = 960_000.0f64;
        let carrier_offset = 100_000.0f64;
        let mut iq = Vec::with_capacity(16_384);
        let mut fm_phase = 0.0f64;
        for n in 0..16_384 {
            let t = n as f64 / sr;
            let audio_mod = (std::f64::consts::TAU * 1000.0 * t).sin();
            fm_phase += std::f64::consts::TAU * (carrier_offset + 50_000.0 * audio_mod) / sr;
            iq.push(Complex32::new(
                (fm_phase.cos() * 0.7) as f32,
                (fm_phase.sin() * 0.7) as f32,
            ));
        }

        dsp.ingest_iq_chunk(
            iq,
            sr,
            carrier_offset,
            100_100_000,
            &cfg,
            48_000.0,
            &mut recorder,
            &mut audio_q,
            1.0,
            false,
        );
        assert!(!audio_q.is_empty());

        let ok = dsp.step_fft(
            4096,
            FftWindow::BlackmanHarris,
            0.5,
            true,
            true,
            carrier_offset,
            cfg.bandwidth_hz,
            sr,
        );
        assert!(ok);
        assert!(dsp.snr_db > 5.0, "Expected positive SNR, got {}", dsp.snr_db);
        let _ = TAU;
    }
}
