//! Pure-Rust `rtl_433` ISM Sub-GHz OOK / FSK Decoder Engine (`315 / 433.92 / 868.3 / 915 MHz`).

pub mod bitbuffer;
pub mod devices;
pub mod pulse;
pub mod terminal;

use std::collections::VecDeque;

use num_complex::Complex32;
use serde::{Deserialize, Serialize};
use web_time::Instant;

use super::filters::{ComplexFirDecimator, Nco};
use devices::{run_all_decoders, REGISTERED_DEVICES};
use pulse::{IsmModFilter, PulseData, PulseDetector};
use terminal::{IsmDecodedEvent, IsmField, IsmOutputFormat, TerminalEntry};

const MAX_TERMINAL_ENTRIES: usize = 350;
const TARGET_ISM_IF_RATE_HZ: f32 = 250_000.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct IsmDecodeSettings {
    pub mod_filter: IsmModFilter,
    pub snr_threshold_db: f32,
    pub pulse_analyzer: bool,
    pub output_format: IsmOutputFormat,
    pub auto_scroll: bool,
    pub terminal_detached: bool,
    pub filter_query: String,
}

impl Default for IsmDecodeSettings {
    fn default() -> Self {
        Self {
            mod_filter: IsmModFilter::OokAndFsk,
            snr_threshold_db: 9.0,
            pulse_analyzer: false,
            output_format: IsmOutputFormat::KvColored,
            auto_scroll: true,
            terminal_detached: false,
            filter_query: String::new(),
        }
    }
}

pub struct IsmDecoderEngine {
    pub running: bool,
    pub settings: IsmDecodeSettings,
    nco: Nco,
    decimator: ComplexFirDecimator,
    if_buf: Vec<Complex32>,
    detector: PulseDetector,
    packages_buf: Vec<PulseData>,
    pub entries: VecDeque<TerminalEntry>,
    pub packets_decoded: u64,
    pub pulses_inspected: u64,
    pub active_if_rate_hz: u32,
    pub last_decoded_model: String,
    self_test_seq: u32,
    last_dedup: Option<(String, Instant)>,
}

impl Default for IsmDecoderEngine {
    fn default() -> Self {
        let mut eng = Self {
            running: false,
            settings: IsmDecodeSettings::default(),
            nco: Nco::new(0.0, 2_400_000.0),
            decimator: ComplexFirDecimator::new(2_400_000.0, TARGET_ISM_IF_RATE_HZ),
            if_buf: Vec::with_capacity(4096),
            detector: PulseDetector::default(),
            packages_buf: Vec::with_capacity(8),
            entries: VecDeque::with_capacity(64),
            packets_decoded: 0,
            pulses_inspected: 0,
            active_if_rate_hz: 250_000,
            last_decoded_model: String::new(),
            self_test_seq: 0,
            last_dedup: None,
        };
        eng.push_entry(TerminalEntry::info_log(
            "rtl_433",
            "rtl_433-rs 25.02 (TekkSDR Pure-Rust WASM)",
        ));
        eng.push_entry(TerminalEntry::info_log(
            "rtl_433",
            format!(
                "Registered {} out of {} device decoding protocols [ 1-{} ]",
                REGISTERED_DEVICES.len(),
                REGISTERED_DEVICES.len(),
                REGISTERED_DEVICES.len()
            ),
        ));
        eng
    }
}

impl IsmDecoderEngine {
    pub fn start(&mut self, vfo_freq_hz: u64) {
        if self.running {
            return;
        }
        self.running = true;
        self.detector.reset();
        self.last_dedup = None;
        self.push_entry(TerminalEntry::notice_log(
            "rtl_433",
            format!(
                "Started ISM decoder at {:.3} MHz (250 kS/s IF, {}, SNR >= {:.1} dB)",
                vfo_freq_hz as f64 / 1e6,
                self.settings.mod_filter.label(),
                self.settings.snr_threshold_db
            ),
        ));
    }

    pub fn stop(&mut self) {
        if !self.running {
            return;
        }
        self.running = false;
        self.detector.reset();
        self.push_entry(TerminalEntry::info_log(
            "rtl_433",
            format!(
                "Stopped ISM decoder ({} packets decoded).",
                self.packets_decoded
            ),
        ));
    }

    pub fn clear_terminal(&mut self) {
        self.entries.clear();
        self.packets_decoded = 0;
        self.pulses_inspected = 0;
        self.push_entry(TerminalEntry::info_log(
            "rtl_433",
            "Cleared terminal buffer.",
        ));
    }

    pub fn export_jsonl(&self) -> String {
        let mut out = String::new();
        for entry in &self.entries {
            if let TerminalEntry::Event(ev) = entry {
                out.push_str(&ev.to_json_line());
                out.push('\n');
            }
        }
        out
    }

    fn push_entry(&mut self, entry: TerminalEntry) {
        if self.entries.len() >= MAX_TERMINAL_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    /// Taps incoming wideband complex baseband IQ when `running == true`, shifts `vfo_offset_hz`
    /// to DC, decimates to ~250 kS/s, and runs the `rtl_433` OOK/FSK pulse detectors & protocol decoders.
    pub fn ingest_iq(
        &mut self,
        chunk: &[Complex32],
        sdr_sample_rate: f64,
        vfo_offset_hz: f64,
        vfo_freq_hz: u64,
        timestamp_str: &dyn Fn() -> String,
    ) {
        if !self.running || chunk.is_empty() {
            return;
        }

        let sr_f32 = sdr_sample_rate.max(50_000.0) as f32;
        let actual_if = self.decimator.configure(sr_f32, TARGET_ISM_IF_RATE_HZ);
        let if_u32 = actual_if.round().max(50_000.0) as u32;
        self.active_if_rate_hz = if_u32;

        self.nco.set_frequency(vfo_offset_hz, sdr_sample_rate);
        self.decimator
            .process_block(&mut self.nco, chunk, &mut self.if_buf);

        if self.if_buf.is_empty() {
            return;
        }

        self.detector.snr_threshold_db = self.settings.snr_threshold_db;
        self.packages_buf.clear();
        self.detector.process_iq(
            &self.if_buf,
            if_u32,
            self.settings.mod_filter,
            &mut self.packages_buf,
        );

        if self.packages_buf.is_empty() {
            return;
        }

        let drained: Vec<PulseData> = self.packages_buf.drain(..).collect();
        for pkg in drained {
            self.pulses_inspected = self.pulses_inspected.saturating_add(1);
            if let Some((mod_tag, payload_fields)) =
                run_all_decoders(&pkg, self.settings.pulse_analyzer)
            {
                let mut fields = Vec::with_capacity(payload_fields.len() + 7);
                fields.push(IsmField::str("time", "", timestamp_str()));

                let mut model_name = String::new();
                let mut dedup_sig = String::new();
                for pf in payload_fields {
                    if pf.key == "model" {
                        model_name = pf.kv_display();
                    }
                    dedup_sig.push_str(pf.key);
                    dedup_sig.push('=');
                    dedup_sig.push_str(&pf.kv_display());
                    dedup_sig.push(';');
                    fields.push(pf);
                }

                // Suppress duplicate decodes within 350 ms from multi-burst OOK transmissions
                let now = Instant::now();
                if let Some((ref prev_sig, prev_t)) = self.last_dedup {
                    if prev_sig == &dedup_sig && prev_t.elapsed().as_millis() < 350 {
                        continue;
                    }
                }
                self.last_dedup = Some((dedup_sig.clone(), now));

                // Append standard `rtl_433 -M level` RF metadata fields (`mod`, `freq`, `rssi`, `snr`, `noise`)
                let freq_mhz = vfo_freq_hz as f64 / 1.0e6;
                fields.push(IsmField::str("mod", "Modulation", mod_tag));
                if pkg.is_fsk {
                    let f1 = (vfo_freq_hz as f64 + pkg.fsk_f1_hz as f64) / 1.0e6;
                    let f2 = (vfo_freq_hz as f64 + pkg.fsk_f2_hz as f64) / 1.0e6;
                    fields.push(IsmField::float_fmt(
                        "freq1",
                        "Freq1",
                        f1,
                        format!("{f1:.3} MHz"),
                    ));
                    fields.push(IsmField::float_fmt(
                        "freq2",
                        "Freq2",
                        f2,
                        format!("{f2:.3} MHz"),
                    ));
                } else {
                    fields.push(IsmField::float_fmt(
                        "freq",
                        "Freq",
                        freq_mhz,
                        format!("{freq_mhz:.3} MHz"),
                    ));
                }

                let (rssi, snr, noise) = pkg.metrics_db();
                fields.push(IsmField::float_fmt(
                    "rssi",
                    "RSSI",
                    rssi as f64,
                    format!("{rssi:.1} dB"),
                ));
                fields.push(IsmField::float_fmt(
                    "snr",
                    "SNR",
                    snr as f64,
                    format!("{snr:.1} dB"),
                ));
                fields.push(IsmField::float_fmt(
                    "noise",
                    "Noise",
                    noise as f64,
                    format!("{noise:.1} dB"),
                ));

                self.packets_decoded = self.packets_decoded.saturating_add(1);
                self.last_decoded_model = model_name.clone();
                self.push_entry(TerminalEntry::Event(IsmDecodedEvent {
                    fields,
                    model: model_name,
                    dedup_key: dedup_sig,
                }));
            }
        }
    }

    /// Synthesizes a real complex baseband I/Q packet (alternating 433.92 MHz OOK PPM sensor and
    /// 868.30 MHz 2-FSK PCM weather station) and runs it end-to-end through the NCO, FIR decimator,
    /// pulse detector, bitbuffer slicer, and CRC-8 decoder.
    pub fn run_self_test_iq_burst(
        &mut self,
        vfo_freq_hz: u64,
        timestamp_str: &dyn Fn() -> String,
    ) {
        let was_running = self.running;
        self.running = true;
        self.last_dedup = None;
        let seq = self.self_test_seq;
        self.self_test_seq = self.self_test_seq.wrapping_add(1);

        if seq % 2 == 0 {
            let id_byte = 0xA4u8.wrapping_add((seq as u8) & 0x1F);
            let temp_raw: u16 = 215 + ((seq as u16 % 7) * 3); // 21.5 C .. 23.3 C
            let b1 = 0x80 | 0x10 | (((temp_raw >> 8) & 0x0F) as u8);
            let b2 = (temp_raw & 0xFF) as u8;
            let msg_crc = [id_byte, b1, b2, 0xF0];
            let crc = bitbuffer::crc8(&msg_crc, 0x31, 0x6c);
            let payload = [id_byte, b1, b2, 0xF0 | (crc >> 4), (crc & 0x0F) << 4];

            let sr = 1_000_000.0f64;
            let offset_hz = 25_000.0f64;
            let mut iq = Vec::with_capacity(145_000);
            let mut phase = 0.0f64;
            let dphi = std::f64::consts::TAU * offset_hz / sr;
            let mut push_span = |us: usize, amp: f32| {
                for k in 0..us {
                    phase += dphi;
                    let n = 0.0022 * ((k as f32 * 1.7).sin());
                    iq.push(Complex32::new(
                        amp * (phase.cos() as f32) + n,
                        amp * (phase.sin() as f32) - n,
                    ));
                }
            };
            push_span(7_500, 0.0);
            for rep in 0..4 {
                for bit_idx in 0..36 {
                    let bit = (payload[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1;
                    push_span(500, 0.68);
                    push_span(if bit == 1 { 2_000 } else { 1_000 }, 0.0);
                }
                push_span(500, 0.68);
                push_span(if rep == 3 { 18_000 } else { 3_800 }, 0.0);
            }
            let freq = if (300_000_000..=950_000_000).contains(&vfo_freq_hz) {
                vfo_freq_hz
            } else {
                433_920_000
            };
            self.ingest_iq(&iq, sr, offset_hz, freq, timestamp_str);
        } else {
            let mut payload = [0u8; 17];
            payload[0] = 0x24;
            payload[1] = 0x7Bu8.wrapping_add((seq as u8) & 0x0F);
            payload[2] = 215;
            payload[3] = 0x02;
            payload[4] = 0x4C; // 18.8 C
            payload[5] = 58;
            payload[6] = 18;
            payload[7] = 4;
            payload[9] = 12; // 3.6 mm rain
            payload[15] = bitbuffer::crc8(&payload[0..15], 0x31, 0);
            payload[16] = payload[0..16].iter().fold(0u8, |a, &x| a.wrapping_add(x));

            let mut frame = Vec::with_capacity(26);
            frame.extend_from_slice(&[0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0x2D, 0xD4]);
            frame.extend_from_slice(&payload);
            frame.push(0x00);

            let sr = 250_000.0f64;
            let f_dev = 22_000.0f64;
            let spb = (58.0e-6 * sr).round() as usize;
            let mut iq = Vec::with_capacity(10_000);
            for k in 0..1_500 {
                let n = 0.002 * ((k as f32) * 1.3).sin();
                iq.push(Complex32::new(n, -n));
            }
            let mut phase = 0.0f64;
            for &byte in &frame {
                for bit_pos in (0..8).rev() {
                    let bit = (byte >> bit_pos) & 1;
                    let freq_off = if bit == 1 { f_dev } else { -f_dev };
                    let dphi = std::f64::consts::TAU * freq_off / sr;
                    for _ in 0..spb {
                        phase += dphi;
                        iq.push(Complex32::new(
                            0.72 * (phase.cos() as f32),
                            0.72 * (phase.sin() as f32),
                        ));
                    }
                }
            }
            for k in 0..4_500 {
                let n = 0.002 * ((k as f32) * 1.1).cos();
                iq.push(Complex32::new(n, n));
            }
            let freq = if (860_000_000..=930_000_000).contains(&vfo_freq_hz) {
                vfo_freq_hz
            } else {
                868_300_000
            };
            self.ingest_iq(&iq, sr, 0.0, freq, timestamp_str);
        }

        self.running = was_running;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// Synthesizes an authentic 433.92 MHz OOK PPM IQ waveform at 1.0 MS/s for a
    /// `Rubicson / Solight TE44 / EMOS E0107T` temperature sensor (`id=0xA4`, `ch=2`, `battery=1`, `temp=21.5 C`)
    /// with valid CRC-8 (`poly 0x31, init 0x6c`) and verifies end-to-end `IsmDecoderEngine` decoding!
    #[test]
    fn decodes_synthesized_433mhz_rubicson_ook_ppm_iq_end_to_end() {
        // Construct 36-bit Rubicson payload:
        // b[0] = id = 0xA4
        // temp = +21.5 C -> 215 = 0x0D7 -> b[1] = 0x80 (batt) | 0x10 (ch2) | 0x00 (temp hi) = 0x90, b[2] = 0xD7
        // b[3] high nibble = 0xF (const 1111)
        let msg_for_crc = [0xA4u8, 0x90, 0xD7, 0xF0];
        let crc = bitbuffer::crc8(&msg_for_crc, 0x31, 0x6c);
        // Verify `crc8([0xA4, 0x90, 0xD7, 0xF0, crc], 0x31, 0x6c) == 0`
        assert_eq!(
            bitbuffer::crc8(&[0xA4, 0x90, 0xD7, 0xF0, crc], 0x31, 0x6c),
            0
        );

        let payload_bytes = [0xA4u8, 0x90, 0xD7, 0xF0 | (crc >> 4), (crc & 0x0F) << 4];

        // Modulate at 1,000,000 S/s with a +35 kHz VFO offset and low background noise
        let sr = 1_000_000.0f64;
        let offset_hz = 35_000.0f64;
        let mut iq: Vec<Complex32> = Vec::new();
        let mut phase = 0.0f64;
        let dphi = std::f64::consts::TAU * offset_hz / sr;

        let mut push_span = |us: usize, amp: f32| {
            let n_samples = us; // 1 sample = 1 us at 1.0 MS/s
            for k in 0..n_samples {
                phase += dphi;
                // Tiny deterministic background noise (~ -52 dBFS)
                let noise = 0.0022 * ((k as f32 * 1.7).sin());
                iq.push(Complex32::new(
                    amp * (phase.cos() as f32) + noise,
                    amp * (phase.sin() as f32) - noise,
                ));
            }
        };

        // 8 ms noise lead-in so adaptive floor settles
        push_span(8_000, 0.0);

        // Transmit 4 identical 36-bit OOK PPM repeats separated by 3900 us inter-row sync gaps
        for rep in 0..4 {
            for bit_idx in 0..36 {
                let bit = (payload_bytes[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1;
                push_span(500, 0.65); // 500 us OOK carrier pulse
                let gap_us = if bit == 1 { 2_000 } else { 1_000 };
                push_span(gap_us, 0.0);
            }
            // Trailing pulse + sync/EOP gap
            push_span(500, 0.65);
            push_span(if rep == 3 { 20_000 } else { 3_800 }, 0.0);
        }

        let mut engine = IsmDecoderEngine::default();
        engine.start(433_920_000);
        engine.ingest_iq(&iq, sr, offset_hz, 433_920_000, &|| {
            "2026-12-28 17:45:00".to_string()
        });

        assert_eq!(engine.packets_decoded, 1, "expected 1 deduplicated Rubicson event");
        let jsonl = engine.export_jsonl();
        assert!(jsonl.contains("\"model\" : \"Rubicson-Temperature\""), "got {jsonl}");
        assert!(jsonl.contains("\"id\" : 164"), "got {jsonl}");
        assert!(jsonl.contains("\"channel\" : 2"), "got {jsonl}");
        assert!(jsonl.contains("\"temperature_C\" : 21.500"), "got {jsonl}");
        assert!(jsonl.contains("\"mic\" : \"CRC\""), "got {jsonl}");

        // Verify colored KV terminal formatting produces `_ _ _ _` separator and colored spans
        let ev = engine
            .entries
            .iter()
            .find_map(|e| match e {
                TerminalEntry::Event(ev) => Some(ev),
                _ => None,
            })
            .expect("decoded event");
        let kv_lines = ev.format_kv_lines(80);
        assert!(kv_lines.len() >= 3);
        assert!(kv_lines[0][0].text.starts_with("_ _ _ _ "));
        let _ = TAU;
    }

    /// Synthesizes a 2-FSK PCM `Fineoffset-WH65B` weather station burst (`58 us` NRZ, `±20 kHz` FSK)
    /// and verifies FSK demodulation + preamble bit-rate tracking + CRC-8 & checksum validation!
    #[test]
    fn decodes_synthesized_2fsk_fineoffset_wh65b_iq_end_to_end() {
        // Payload: family 0x24, id 0x7B (123), wind_dir 180 deg, temp +18.4 C (584 = 0x248), hum 62%
        let mut payload = [0u8; 17];
        payload[0] = 0x24;
        payload[1] = 0x7B;
        payload[2] = 180;
        payload[3] = 0x02; // temp high bits = 2 (0x248 = 584 -> 18.4 C), battery_low = 0
        payload[4] = 0x48;
        payload[5] = 62;
        payload[6] = 20; // wind
        payload[7] = 3; // gust
        payload[8] = 0;
        payload[9] = 10; // rain = 3.0 mm
        payload[15] = bitbuffer::crc8(&payload[0..15], 0x31, 0);
        payload[16] = payload[0..16].iter().fold(0u8, |a, &x| a.wrapping_add(x));

        let mut frame = Vec::new();
        frame.extend_from_slice(&[0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0x2D, 0xD4]);
        frame.extend_from_slice(&payload);
        frame.push(0x00);

        let sr = 250_000.0f64;
        let f_dev = 22_000.0f64;
        let samples_per_bit = (58.0e-6 * sr).round() as usize; // 15 samples/bit at 250 kS/s
        let mut iq = Vec::new();

        // 6 ms noise lead-in
        for k in 0..1_500 {
            let n = 0.002 * ((k as f32) * 1.3).sin();
            iq.push(Complex32::new(n, -n));
        }

        // Continuous 2-FSK carrier burst
        let mut phase = 0.0f64;
        for &byte in &frame {
            for bit_pos in (0..8).rev() {
                let bit = (byte >> bit_pos) & 1;
                let freq = if bit == 1 { f_dev } else { -f_dev };
                let dphi = std::f64::consts::TAU * freq / sr;
                for _ in 0..samples_per_bit {
                    phase += dphi;
                    iq.push(Complex32::new(
                        0.70 * (phase.cos() as f32),
                        0.70 * (phase.sin() as f32),
                    ));
                }
            }
        }

        // 18 ms silence post-burst
        for k in 0..4_500 {
            let n = 0.002 * ((k as f32) * 1.1).cos();
            iq.push(Complex32::new(n, n));
        }

        let mut engine = IsmDecoderEngine::default();
        engine.start(868_300_000);
        engine.ingest_iq(&iq, sr, 0.0, 868_300_000, &|| {
            "2026-12-28 17:46:00".to_string()
        });

        assert_eq!(engine.packets_decoded, 1, "expected 1 FSK WH65B packet");
        let jsonl = engine.export_jsonl();
        assert!(jsonl.contains("\"model\" : \"Fineoffset-WH65B\""), "got {jsonl}");
        assert!(jsonl.contains("\"id\" : 123"), "got {jsonl}");
        assert!(jsonl.contains("\"temperature_C\" : 18.400"), "got {jsonl}");
        assert!(jsonl.contains("\"humidity\" : 62"), "got {jsonl}");
        assert!(jsonl.contains("\"mod\" : \"FSK\""), "got {jsonl}");
    }
}
