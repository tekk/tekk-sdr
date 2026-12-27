use num_complex::Complex32;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RecordMode {
    #[default]
    Audio,
    Baseband,
}

impl RecordMode {
    pub fn label(self) -> &'static str {
        match self {
            RecordMode::Audio => "Audio",
            RecordMode::Baseband => "Baseband (IQ)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WavSampleFormat {
    #[default]
    Int16,
    Float32,
}

impl WavSampleFormat {
    pub fn label(self) -> &'static str {
        match self {
            WavSampleFormat::Int16 => "Int16 (PCM)",
            WavSampleFormat::Float32 => "Float32 (IEEE)",
        }
    }

    pub fn bytes_per_sample(self) -> usize {
        match self {
            WavSampleFormat::Int16 => 2,
            WavSampleFormat::Float32 => 4,
        }
    }
}

/// Cap single in-browser WAV recording to ~512 MB so WASM linear memory never panics.
const MAX_RECORDING_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub struct WavRecorder {
    pub mode: RecordMode,
    pub sample_format: WavSampleFormat,
    pub name_prefix: String,
    pub ignore_silence: bool,

    #[serde(skip)]
    pub is_recording: bool,
    #[serde(skip)]
    pub sample_rate: u32,
    #[serde(skip)]
    pub tuned_freq_hz: u64,
    #[serde(skip)]
    pub frames_recorded: u64,
    #[serde(skip)]
    pub peak_left: f32,
    #[serde(skip)]
    pub peak_right: f32,
    #[serde(skip)]
    pcm_bytes: Vec<u8>,
    #[serde(skip)]
    pub last_saved_file: Option<(String, usize)>,
    #[serde(skip)]
    pub auto_stopped_limit: bool,
}

impl Default for WavRecorder {
    fn default() -> Self {
        Self {
            mode: RecordMode::Audio,
            sample_format: WavSampleFormat::Int16,
            name_prefix: String::new(),
            ignore_silence: false,
            is_recording: false,
            sample_rate: 48_000,
            tuned_freq_hz: 100_100_000,
            frames_recorded: 0,
            peak_left: 0.0,
            peak_right: 0.0,
            pcm_bytes: Vec::new(),
            last_saved_file: None,
            auto_stopped_limit: false,
        }
    }
}

impl WavRecorder {
    pub fn start(&mut self, sample_rate: u32, tuned_freq_hz: u64) {
        self.sample_rate = sample_rate.max(1);
        self.tuned_freq_hz = tuned_freq_hz;
        self.frames_recorded = 0;
        self.peak_left = 0.0;
        self.peak_right = 0.0;
        self.pcm_bytes.clear();
        self.auto_stopped_limit = false;
        self.is_recording = true;
    }

    pub fn recorded_bytes(&self) -> usize {
        self.pcm_bytes.len()
    }

    pub fn duration_secs(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames_recorded as f64 / self.sample_rate as f64
        }
    }

    pub fn push_audio_stereo(&mut self, left: &[f32], right: &[f32], squelch_muted: bool) {
        let mut pl = 0.0f32;
        let mut pr = 0.0f32;
        let n = left.len().min(right.len());
        for i in 0..n {
            pl = pl.max(left[i].abs());
            pr = pr.max(right[i].abs());
        }
        self.peak_left = self.peak_left * 0.85 + pl * 0.15;
        self.peak_right = self.peak_right * 0.85 + pr * 0.15;

        if !self.is_recording || self.mode != RecordMode::Audio {
            return;
        }
        if self.ignore_silence && squelch_muted {
            return;
        }

        let frame_bytes = 2 * self.sample_format.bytes_per_sample();
        let remaining_frames =
            MAX_RECORDING_BYTES.saturating_sub(self.pcm_bytes.len()) / frame_bytes;
        let count = n.min(remaining_frames);

        match self.sample_format {
            WavSampleFormat::Int16 => {
                self.pcm_bytes.reserve(count * 4);
                for i in 0..count {
                    let l = (left[i].clamp(-1.0, 1.0) * 32767.0) as i16;
                    let r = (right[i].clamp(-1.0, 1.0) * 32767.0) as i16;
                    self.pcm_bytes.extend_from_slice(&l.to_le_bytes());
                    self.pcm_bytes.extend_from_slice(&r.to_le_bytes());
                }
            }
            WavSampleFormat::Float32 => {
                self.pcm_bytes.reserve(count * 8);
                for i in 0..count {
                    self.pcm_bytes.extend_from_slice(&left[i].to_le_bytes());
                    self.pcm_bytes.extend_from_slice(&right[i].to_le_bytes());
                }
            }
        }
        self.frames_recorded += count as u64;
        if count < n {
            self.auto_stopped_limit = true;
        }
    }

    pub fn push_baseband_iq(&mut self, iq: &[Complex32]) {
        if !self.is_recording || self.mode != RecordMode::Baseband {
            return;
        }
        let mut pi = 0.0f32;
        let mut pq = 0.0f32;
        for s in iq.iter().step_by(8.max(1)) {
            pi = pi.max(s.re.abs());
            pq = pq.max(s.im.abs());
        }
        self.peak_left = self.peak_left * 0.85 + pi * 0.15;
        self.peak_right = self.peak_right * 0.85 + pq * 0.15;

        let frame_bytes = 2 * self.sample_format.bytes_per_sample();
        let remaining_frames =
            MAX_RECORDING_BYTES.saturating_sub(self.pcm_bytes.len()) / frame_bytes;
        let count = iq.len().min(remaining_frames);

        match self.sample_format {
            WavSampleFormat::Int16 => {
                self.pcm_bytes.reserve(count * 4);
                for s in &iq[..count] {
                    let i = (s.re.clamp(-1.0, 1.0) * 32767.0) as i16;
                    let q = (s.im.clamp(-1.0, 1.0) * 32767.0) as i16;
                    self.pcm_bytes.extend_from_slice(&i.to_le_bytes());
                    self.pcm_bytes.extend_from_slice(&q.to_le_bytes());
                }
            }
            WavSampleFormat::Float32 => {
                self.pcm_bytes.reserve(count * 8);
                for s in &iq[..count] {
                    self.pcm_bytes.extend_from_slice(&s.re.to_le_bytes());
                    self.pcm_bytes.extend_from_slice(&s.im.to_le_bytes());
                }
            }
        }
        self.frames_recorded += count as u64;
        if count < iq.len() {
            self.auto_stopped_limit = true;
        }
    }

    /// Stops recording and builds a complete RIFF/WAVE file byte vector + SDR++-style filename.
    pub fn stop_and_finalize(&mut self, timestamp_tag: &str) -> Option<(String, Vec<u8>)> {
        if !self.is_recording {
            return None;
        }
        self.is_recording = false;
        if self.pcm_bytes.is_empty() {
            return None;
        }

        let kind = match self.mode {
            RecordMode::Audio => "audio",
            RecordMode::Baseband => "baseband",
        };
        let prefix = if self.name_prefix.trim().is_empty() {
            String::new()
        } else {
            format!("{}_", self.name_prefix.trim().replace(' ', "_"))
        };
        let filename = format!(
            "{}{}_{}Hz_{}.wav",
            prefix, kind, self.tuned_freq_hz, timestamp_tag
        );

        let wav = build_wav_container(
            &self.pcm_bytes,
            self.sample_rate,
            2,
            self.sample_format,
        );
        self.pcm_bytes.clear();
        self.pcm_bytes.shrink_to_fit();
        self.last_saved_file = Some((filename.clone(), wav.len()));
        Some((filename, wav))
    }
}

pub fn build_wav_container(
    pcm_data: &[u8],
    sample_rate: u32,
    channels: u16,
    sample_format: WavSampleFormat,
) -> Vec<u8> {
    let bits_per_sample: u16 = match sample_format {
        WavSampleFormat::Int16 => 16,
        WavSampleFormat::Float32 => 32,
    };
    let audio_format: u16 = match sample_format {
        WavSampleFormat::Int16 => 1,   // WAVE_FORMAT_PCM
        WavSampleFormat::Float32 => 3, // WAVE_FORMAT_IEEE_FLOAT
    };
    let block_align: u16 = channels * (bits_per_sample / 8);
    let byte_rate: u32 = sample_rate * block_align as u32;
    let data_len = pcm_data.len().min(u32::MAX as usize - 44) as u32;
    let riff_size = 36u32.saturating_add(data_len);

    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&audio_format.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&pcm_data[..data_len as usize]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_valid_riff() {
        let mut rec = WavRecorder::default();
        rec.start(48_000, 100_100_000);
        rec.push_audio_stereo(&[0.5, -0.5, 0.25], &[-0.25, 0.5, -0.5], false);
        let (name, wav) = rec.stop_and_finalize("12-00-00").expect("wav output");
        assert!(name.contains("audio_100100000Hz"));
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 3 * 4);
    }
}
