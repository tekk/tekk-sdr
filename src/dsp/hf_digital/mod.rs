//! Unified **HF Digital Modes (`HF Digital`)** engine running natively in `wasm32-unknown-unknown`:
//! - **All 13 WSJT-X Modes**: `FT8`, `FT4`, `JT65`, `JT9`, `JT4`, `Q65`, `MSK144`, `WSPR`, `FST4`, `FST4W`, `SuperFox`, `Echo`, `FreqCal`
//! - **PSK Conversational Modes**: `BPSK31`, `BPSK63`, `BPSK125`, `BPSK250`, `QPSK31`, `QPSK63`, `QPSK125` (ITU-R M.2034 G3PLX Varicode + multi-carrier passband skimmer)
//! - **FreeDV RADE Digital Voice**: `RADE v2` (`820 Hz` 14-carrier pilotless ML/autoencoder OFDM) & `RADE v1` (`1 500 Hz` 30-carrier pilot OFDM) with live `48 kHz` WebAudio speech synthesis
//! - **VARA Modem Monitor**: `VARA HF` (`500 / 2 300 / 2 750 Hz`, `37.5 Bd` + `5 ms` CP OFDM) & `VARA FM` (`Narrow / Wide`, `42 Bd` OFDM) Connect-Request 24-bit callsign hash matcher, `ACK/NAK` & Speed-Level (`SL1–SL15`) analyzer

pub mod rade;
pub mod vara;
pub mod varicode_psk;
pub mod wsjtx_fec;
pub mod wsjtx_modes;
pub mod wsjtx_msg;

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::dsp::demod::DemodMode;
use rade::{synthesize_rade_test_12k, RadeDecoder, RadeVariant};
use vara::{synthesize_vara_test_12k, VaraDecoder, VaraModeProfile};
use varicode_psk::{modulate_psk_test_12k, PskChannelDemod, PskSubMode};
use wsjtx_modes::{decode_wsjtx_mode_12k, synthesize_wsjtx_test_12k, WsjtxMode};
use wsjtx_msg::CallsignHashCache;

fn default_true() -> bool {
    true
}

fn default_af_1500() -> f32 {
    1500.0
}

/// Top-level user-selectable HF Digital mode across WSJT-X, PSK, FreeDV RADE, and VARA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HfDigiMode {
    // --- WSJT-X Suite (all 13 modes) ---
    #[default]
    Ft8,
    Ft4,
    Wspr,
    Jt65,
    Jt9,
    Jt4,
    Q65,
    Msk144,
    Fst4,
    Fst4w,
    SuperFox,
    Echo,
    FreqCal,
    // --- PSK Conversational Modes ---
    Bpsk31,
    Bpsk63,
    Bpsk125,
    Bpsk250,
    Qpsk31,
    Qpsk63,
    Qpsk125,
    // --- FreeDV RADE Digital Voice (v1 & v2) ---
    RadeV2,
    RadeV1,
    // --- VARA HF & VARA FM ---
    VaraHf,
    VaraFm,
}

impl HfDigiMode {
    pub const ALL: [HfDigiMode; 24] = [
        // WSJT-X
        Self::Ft8,
        Self::Ft4,
        Self::Wspr,
        Self::Jt65,
        Self::Jt9,
        Self::Jt4,
        Self::Q65,
        Self::Msk144,
        Self::Fst4,
        Self::Fst4w,
        Self::SuperFox,
        Self::Echo,
        Self::FreqCal,
        // PSK
        Self::Bpsk31,
        Self::Bpsk63,
        Self::Bpsk125,
        Self::Bpsk250,
        Self::Qpsk31,
        Self::Qpsk63,
        Self::Qpsk125,
        // FreeDV RADE
        Self::RadeV2,
        Self::RadeV1,
        // VARA
        Self::VaraHf,
        Self::VaraFm,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ft8 => "FT8 (WSJT-X · 15s 8-GFSK)",
            Self::Ft4 => "FT4 (WSJT-X · 7.5s 4-GFSK)",
            Self::Wspr => "WSPR (WSJT-X · 120s Beacon)",
            Self::Jt65 => "JT65 (WSJT-X · 60s 65-FSK RS)",
            Self::Jt9 => "JT9 (WSJT-X · 60s 9-FSK)",
            Self::Jt4 => "JT4 (WSJT-X · 60s 4-FSK EME)",
            Self::Q65 => "Q65 (WSJT-X · 65-FSK EME/Tropo)",
            Self::Msk144 => "MSK144 (WSJT-X · 2000 Bd Meteor)",
            Self::Fst4 => "FST4 (WSJT-X · 4-GFSK LF/MF)",
            Self::Fst4w => "FST4W (WSJT-X · LF/MF Beacon)",
            Self::SuperFox => "SuperFox (WSJT-X · 128-FSK DX)",
            Self::Echo => "Echo (WSJT-X · EME Lunar Doppler)",
            Self::FreqCal => "FreqCal (WSJT-X · 1500 Hz Cal)",
            Self::Bpsk31 => "BPSK31 (31.25 Bd Varicode)",
            Self::Bpsk63 => "BPSK63 (62.5 Bd Varicode)",
            Self::Bpsk125 => "BPSK125 (125 Bd Varicode)",
            Self::Bpsk250 => "BPSK250 (250 Bd Varicode)",
            Self::Qpsk31 => "QPSK31 (31.25 Bd Viterbi FEC)",
            Self::Qpsk63 => "QPSK63 (62.5 Bd Viterbi FEC)",
            Self::Qpsk125 => "QPSK125 (125 Bd Viterbi FEC)",
            Self::RadeV2 => "RADE v2 (FreeDV · 820 Hz 14-carr Voice)",
            Self::RadeV1 => "RADE v1 (FreeDV · 1500 Hz 30-carr Voice)",
            Self::VaraHf => "VARA HF (500 / 2300 / 2750 Hz OFDM)",
            Self::VaraFm => "VARA FM (Narrow / Wide 42 Bd OFDM)",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Ft8 => "FT8",
            Self::Ft4 => "FT4",
            Self::Wspr => "WSPR",
            Self::Jt65 => "JT65",
            Self::Jt9 => "JT9",
            Self::Jt4 => "JT4",
            Self::Q65 => "Q65",
            Self::Msk144 => "MSK144",
            Self::Fst4 => "FST4",
            Self::Fst4w => "FST4W",
            Self::SuperFox => "SFOX",
            Self::Echo => "ECHO",
            Self::FreqCal => "FCAL",
            Self::Bpsk31 => "PSK31",
            Self::Bpsk63 => "PSK63",
            Self::Bpsk125 => "PSK125",
            Self::Bpsk250 => "PSK250",
            Self::Qpsk31 => "QPSK31",
            Self::Qpsk63 => "QPSK63",
            Self::Qpsk125 => "QPSK125",
            Self::RadeV2 => "RADEv2",
            Self::RadeV1 => "RADEv1",
            Self::VaraHf => "VARA-HF",
            Self::VaraFm => "VARA-FM",
        }
    }

    pub fn as_wsjtx(self) -> Option<WsjtxMode> {
        match self {
            Self::Ft8 => Some(WsjtxMode::Ft8),
            Self::Ft4 => Some(WsjtxMode::Ft4),
            Self::Wspr => Some(WsjtxMode::Wspr),
            Self::Jt65 => Some(WsjtxMode::Jt65),
            Self::Jt9 => Some(WsjtxMode::Jt9),
            Self::Jt4 => Some(WsjtxMode::Jt4),
            Self::Q65 => Some(WsjtxMode::Q65),
            Self::Msk144 => Some(WsjtxMode::Msk144),
            Self::Fst4 => Some(WsjtxMode::Fst4),
            Self::Fst4w => Some(WsjtxMode::Fst4w),
            Self::SuperFox => Some(WsjtxMode::SuperFox),
            Self::Echo => Some(WsjtxMode::Echo),
            Self::FreqCal => Some(WsjtxMode::FreqCal),
            _ => None,
        }
    }

    pub fn as_psk(self) -> Option<PskSubMode> {
        match self {
            Self::Bpsk31 => Some(PskSubMode::Bpsk31),
            Self::Bpsk63 => Some(PskSubMode::Bpsk63),
            Self::Bpsk125 => Some(PskSubMode::Bpsk125),
            Self::Bpsk250 => Some(PskSubMode::Bpsk250),
            Self::Qpsk31 => Some(PskSubMode::Qpsk31),
            Self::Qpsk63 => Some(PskSubMode::Qpsk63),
            Self::Qpsk125 => Some(PskSubMode::Qpsk125),
            _ => None,
        }
    }

    pub fn is_rade(self) -> bool {
        matches!(self, Self::RadeV1 | Self::RadeV2)
    }

    pub fn is_vara(self) -> bool {
        matches!(self, Self::VaraHf | Self::VaraFm)
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        let k = raw
            .trim()
            .to_ascii_lowercase()
            .replace(['-', '_', ' '], "");
        match k.as_str() {
            "ft8" => Some(Self::Ft8),
            "ft4" => Some(Self::Ft4),
            "wspr" => Some(Self::Wspr),
            "jt65" => Some(Self::Jt65),
            "jt9" => Some(Self::Jt9),
            "jt4" => Some(Self::Jt4),
            "q65" => Some(Self::Q65),
            "msk144" => Some(Self::Msk144),
            "fst4" => Some(Self::Fst4),
            "fst4w" => Some(Self::Fst4w),
            "superfox" | "sfox" => Some(Self::SuperFox),
            "echo" => Some(Self::Echo),
            "freqcal" | "fcal" => Some(Self::FreqCal),
            "bpsk31" | "psk31" | "psk" => Some(Self::Bpsk31),
            "bpsk63" | "psk63" => Some(Self::Bpsk63),
            "bpsk125" | "psk125" => Some(Self::Bpsk125),
            "bpsk250" | "psk250" => Some(Self::Bpsk250),
            "qpsk31" => Some(Self::Qpsk31),
            "qpsk63" => Some(Self::Qpsk63),
            "qpsk125" => Some(Self::Qpsk125),
            "radev2" | "rade2" | "rade" => Some(Self::RadeV2),
            "radev1" | "rade1" => Some(Self::RadeV1),
            "varahf" | "vara" => Some(Self::VaraHf),
            "varafm" => Some(Self::VaraFm),
            _ => None,
        }
    }

    /// Official verified IARU / WSPRnet / FreeDV / Winlink HF & 6m dial presets `(band_label, freq_hz, demod_mode, bw_hz)`!
    pub fn verified_band_presets(self) -> &'static [(&'static str, u64, DemodMode, f32)] {
        match self {
            Self::Ft8 | Self::SuperFox => &[
                ("80m", 3_573_000, DemodMode::Usb, 3_000.0),
                ("40m", 7_074_000, DemodMode::Usb, 3_000.0),
                ("30m", 10_136_000, DemodMode::Usb, 3_000.0),
                ("20m", 14_074_000, DemodMode::Usb, 3_000.0),
                ("15m", 21_074_000, DemodMode::Usb, 3_000.0),
                ("10m", 28_074_000, DemodMode::Usb, 3_000.0),
                ("6m", 50_313_000, DemodMode::Usb, 3_000.0),
            ],
            Self::Ft4 => &[
                ("80m", 3_575_000, DemodMode::Usb, 3_000.0),
                ("40m", 7_047_500, DemodMode::Usb, 3_000.0),
                ("30m", 10_140_000, DemodMode::Usb, 3_000.0),
                ("20m", 14_080_000, DemodMode::Usb, 3_000.0),
                ("15m", 21_140_000, DemodMode::Usb, 3_000.0),
                ("10m", 28_180_000, DemodMode::Usb, 3_000.0),
            ],
            Self::Wspr | Self::Fst4w => &[
                ("160m", 1_836_600, DemodMode::Usb, 2_600.0),
                ("80m", 3_568_600, DemodMode::Usb, 2_600.0),
                ("40m", 7_038_600, DemodMode::Usb, 2_600.0),
                ("30m", 10_138_700, DemodMode::Usb, 2_600.0),
                ("20m", 14_095_600, DemodMode::Usb, 2_600.0),
                ("15m", 21_094_600, DemodMode::Usb, 2_600.0),
                ("10m", 28_124_600, DemodMode::Usb, 2_600.0),
            ],
            Self::Fst4 => &[
                ("2200m", 136_000, DemodMode::Usb, 2_600.0),
                ("630m", 474_200, DemodMode::Usb, 2_600.0),
                ("160m", 1_839_000, DemodMode::Usb, 2_600.0),
                ("80m", 3_568_000, DemodMode::Usb, 2_600.0),
                ("40m", 7_039_000, DemodMode::Usb, 2_600.0),
            ],
            Self::Jt65 | Self::Jt9 => &[
                ("80m", 3_576_000, DemodMode::Usb, 3_000.0),
                ("40m", 7_076_000, DemodMode::Usb, 3_000.0),
                ("30m", 10_138_000, DemodMode::Usb, 3_000.0),
                ("20m", 14_076_000, DemodMode::Usb, 3_000.0),
                ("15m", 21_076_000, DemodMode::Usb, 3_000.0),
                ("10m", 28_076_000, DemodMode::Usb, 3_000.0),
            ],
            Self::Q65 | Self::Jt4 | Self::Echo => &[
                ("6m", 50_275_000, DemodMode::Usb, 3_000.0),
                ("2m", 144_120_000, DemodMode::Usb, 3_000.0),
                ("70cm", 432_065_000, DemodMode::Usb, 3_000.0),
                ("23cm", 1_296_065_000, DemodMode::Usb, 3_000.0),
            ],
            Self::Msk144 => &[
                ("6m", 50_260_000, DemodMode::Usb, 3_000.0),
                ("4m", 70_174_000, DemodMode::Usb, 3_000.0),
                ("2m EU", 144_360_000, DemodMode::Usb, 3_000.0),
                ("2m NA", 144_150_000, DemodMode::Usb, 3_000.0),
            ],
            Self::FreqCal => &[
                ("WWV 5M", 4_998_500, DemodMode::Usb, 3_000.0),
                ("WWV 10M", 9_998_500, DemodMode::Usb, 3_000.0),
                ("WWV 15M", 14_998_500, DemodMode::Usb, 3_000.0),
                ("RWM 10M", 9_994_500, DemodMode::Usb, 3_000.0),
            ],
            Self::Bpsk31
            | Self::Bpsk63
            | Self::Bpsk125
            | Self::Bpsk250
            | Self::Qpsk31
            | Self::Qpsk63
            | Self::Qpsk125 => &[
                ("80m", 3_580_000, DemodMode::Usb, 3_000.0),
                ("40m", 7_040_000, DemodMode::Usb, 3_000.0),
                ("30m", 10_142_000, DemodMode::Usb, 3_000.0),
                ("20m", 14_070_000, DemodMode::Usb, 3_000.0),
                ("15m", 21_070_000, DemodMode::Usb, 3_000.0),
                ("10m", 28_120_000, DemodMode::Usb, 3_000.0),
            ],
            Self::RadeV1 | Self::RadeV2 => &[
                ("80m", 3_625_000, DemodMode::Lsb, 2_800.0),
                ("40m", 7_177_000, DemodMode::Lsb, 2_800.0),
                ("20m", 14_236_000, DemodMode::Usb, 2_800.0),
                ("17m", 18_118_000, DemodMode::Usb, 2_800.0),
                ("15m", 21_313_000, DemodMode::Usb, 2_800.0),
                ("10m", 28_330_000, DemodMode::Usb, 2_800.0),
            ],
            Self::VaraHf => &[
                ("80m", 3_596_000, DemodMode::Usb, 2_800.0),
                ("40m", 7_102_000, DemodMode::Usb, 2_800.0),
                ("30m", 10_145_000, DemodMode::Usb, 2_800.0),
                ("20m", 14_105_000, DemodMode::Usb, 2_800.0),
                ("15m", 21_098_000, DemodMode::Usb, 2_800.0),
            ],
            Self::VaraFm => &[
                ("2m EU", 144_850_000, DemodMode::Nfm, 12_500.0),
                ("2m NA", 145_030_000, DemodMode::Nfm, 15_000.0),
                ("70cm", 432_850_000, DemodMode::Nfm, 12_500.0),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HfDigiOutputFormat {
    #[default]
    WsjtxColored,
    JsonLines,
}

impl HfDigiOutputFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::WsjtxColored => "ALL.TXT (WSJT-X)",
            Self::JsonLines => "JSON (-F json)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HfDigiSettings {
    pub mode: HfDigiMode,
    #[serde(default = "default_af_1500")]
    pub psk_af_hz: f32,
    #[serde(default = "default_true")]
    pub listen_rade_voice: bool,
    #[serde(default)]
    pub rade_ssb_fallback: bool,
    pub vara_profile: VaraModeProfile,
    pub vara_watch_call: String,
    pub output_format: HfDigiOutputFormat,
    #[serde(default = "default_true")]
    pub auto_scroll: bool,
    pub terminal_detached: bool,
    pub filter_query: String,
}

impl Default for HfDigiSettings {
    fn default() -> Self {
        Self {
            mode: HfDigiMode::Ft8,
            psk_af_hz: 1500.0,
            listen_rade_voice: true,
            rade_ssb_fallback: false,
            vara_profile: VaraModeProfile::Auto,
            vara_watch_call: "OM7TEK".to_string(),
            output_format: HfDigiOutputFormat::WsjtxColored,
            auto_scroll: true,
            terminal_detached: false,
            filter_query: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HfDigiSpotEntry {
    pub utc_hms: String,
    pub dial_freq_hz: u64,
    pub af_hz: f32,
    pub snr_db: i32,
    pub dt_sec: f32,
    pub mode_badge: String,
    pub message: String,
}

impl HfDigiSpotEntry {
    pub fn is_cq(&self) -> bool {
        self.message.starts_with("CQ ")
    }

    pub fn is_73(&self) -> bool {
        self.message.ends_with(" 73")
            || self.message.ends_with(" RR73")
            || self.message.ends_with(" RRR")
    }

    pub fn matches_filter(&self, filter_lc: &str) -> bool {
        if filter_lc.is_empty() {
            return true;
        }
        self.mode_badge.to_ascii_lowercase().contains(filter_lc)
            || self.message.to_ascii_lowercase().contains(filter_lc)
            || self.utc_hms.to_ascii_lowercase().contains(filter_lc)
    }

    /// Formats a standard WSJT-X `ALL.TXT` line (`HHMMSS  SNR  DT  AF  MODE  MESSAGE`).
    pub fn format_all_txt_line(&self) -> String {
        let compact_t = self.utc_hms.replace(':', "");
        let t6 = if compact_t.len() >= 6 {
            &compact_t[compact_t.len() - 6..]
        } else {
            compact_t.as_str()
        };
        format!(
            "{:<6} {:>+3} {:>+4.1} {:>4.0} {:<7} {}",
            t6, self.snr_db, self.dt_sec, self.af_hz, self.mode_badge, self.message
        )
    }

    pub fn to_json_line(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Complete real-time HF Digital decoder & FreeDV RADE audio synthesizer.
pub struct HfDigitalEngine {
    pub running: bool,
    pub settings: HfDigiSettings,
    pub spots: VecDeque<HfDigiSpotEntry>,
    pub total_decoded: u64,
    pub last_spot_summary: String,

    // Sub-decoders
    pub psk_primary: PskChannelDemod,
    pub rade: RadeDecoder,
    pub vara: VaraDecoder,
    pub wsjtx_hashes: CallsignHashCache,

    // Fractional audio resampler (`audio_sr` e.g. 48 000 Hz -> exact `12 000 Hz`)
    decim_phase: f64,
    decim_acc: f32,
    decim_cnt: u32,
    buf_12k: Vec<f32>,

    // WSJT-X slot accumulator (`12 000 Hz`)
    slot_buf_12k: Vec<f32>,
    last_mode: HfDigiMode,
}

impl Default for HfDigitalEngine {
    fn default() -> Self {
        Self {
            running: false,
            settings: HfDigiSettings::default(),
            spots: VecDeque::with_capacity(512),
            total_decoded: 0,
            last_spot_summary: String::new(),
            psk_primary: PskChannelDemod::new(PskSubMode::Bpsk31, 1500.0),
            rade: RadeDecoder::default(),
            vara: VaraDecoder::default(),
            wsjtx_hashes: CallsignHashCache::default(),
            decim_phase: 0.0,
            decim_acc: 0.0,
            decim_cnt: 0,
            buf_12k: Vec::with_capacity(1024),
            slot_buf_12k: Vec::with_capacity(12_000 * 16),
            last_mode: HfDigiMode::Ft8,
        }
    }
}

impl HfDigitalEngine {
    pub fn set_running(&mut self, run: bool) {
        if self.running != run {
            self.running = run;
            self.slot_buf_12k.clear();
            self.rade.reset();
            self.vara.reset();
        }
    }

    pub fn clear_all(&mut self) {
        self.spots.clear();
        self.total_decoded = 0;
        self.last_spot_summary.clear();
        self.slot_buf_12k.clear();
        self.psk_primary.reset();
        self.rade.reset();
        self.vara.reset();
    }

    /// Current WSJT-X slot capture progress `(elapsed_secs, period_secs)` for UI progress bar.
    pub fn slot_progress_secs(&self) -> Option<(f32, f32)> {
        let w = self.settings.mode.as_wsjtx()?;
        let period = w.tr_period_secs();
        let elapsed = (self.slot_buf_12k.len() as f32 / 12_000.0).min(period);
        Some((elapsed, period))
    }

    /// Compact top-toolbar pill text when `HF Digital` is active and has decoded activity or RADE lock.
    pub fn compact_top_pill(&self) -> Option<String> {
        if !self.running {
            return None;
        }
        if self.settings.mode.is_rade() && self.rade.telemetry.synced {
            let ver = self
                .rade
                .telemetry
                .active_version
                .unwrap_or(RadeVariant::RadeV2)
                .badge();
            if !self.rade.telemetry.eoo_callsign.is_empty() {
                return Some(format!(
                    "{ver} {} ({:+.0}dB)",
                    self.rade.telemetry.eoo_callsign, self.rade.telemetry.snr_db
                ));
            }
            return Some(format!("{ver} VOICE {:+.0}dB", self.rade.telemetry.snr_db));
        }
        if !self.last_spot_summary.is_empty() {
            Some(self.last_spot_summary.clone())
        } else {
            None
        }
    }

    /// Ingests demodulated mono/stereo SSB or NFM audio (`audio_left` / `audio_right` at `audio_sr`, typically `48 000 Hz`).
    /// When FreeDV `RADE v1` or `RADE v2` is active with `listen_rade_voice`, replaces the raw OFDM
    /// audio in `audio_left`/`audio_right` in-place with synthesized `48 000 Hz` RADE speech!
    pub fn process_demod_audio(
        &mut self,
        audio_left: &mut [f32],
        audio_right: &mut [f32],
        audio_sr: f32,
        vfo_freq_hz: u64,
        now_hms_fn: &dyn Fn() -> String,
    ) {
        if !self.running || audio_left.is_empty() {
            return;
        }

        if self.settings.mode != self.last_mode {
            self.last_mode = self.settings.mode;
            self.slot_buf_12k.clear();
            self.rade.reset();
            self.vara.reset();
            if let Some(psk_m) = self.settings.mode.as_psk() {
                self.psk_primary.set_mode_and_freq(psk_m, self.settings.psk_af_hz);
            }
        }

        // 1. Boxcar anti-aliased downsample `audio_sr` -> `12 000 Hz`
        let step = 12_000.0 / (audio_sr.max(12_000.0) as f64);
        self.buf_12k.clear();
        let n = audio_left.len().min(audio_right.len());
        for i in 0..n {
            let mono = 0.5 * (audio_left[i] + audio_right[i]);
            self.decim_acc += mono;
            self.decim_cnt += 1;
            self.decim_phase += step;
            if self.decim_phase >= 1.0 {
                self.decim_phase -= 1.0;
                let avg = self.decim_acc / (self.decim_cnt.max(1) as f32);
                self.buf_12k.push(avg);
                self.decim_acc = 0.0;
                self.decim_cnt = 0;
            }
        }

        if !self.buf_12k.is_empty() {
            let chunk12 = self.buf_12k.clone();
            self.step_12k_chunk(&chunk12, vfo_freq_hz, now_hms_fn);
        }

        // 2. If FreeDV RADE v1/v2 voice listening is enabled, route synthesized 48 kHz speech to WebAudio!
        if self.settings.mode.is_rade() && self.settings.listen_rade_voice {
            for i in 0..n {
                let s = if let Some(v) = self.rade.pcm48_out.pop_front() {
                    v
                } else if self.rade.telemetry.synced || !self.settings.rade_ssb_fallback {
                    0.0 // RADE sync squelch silences harsh OFDM buzz while idle
                } else {
                    0.5 * (audio_left[i] + audio_right[i])
                };
                audio_left[i] = s;
                audio_right[i] = s;
            }
        }
    }

    fn step_12k_chunk(
        &mut self,
        samples_12k: &[f32],
        vfo_freq_hz: u64,
        now_hms_fn: &dyn Fn() -> String,
    ) {
        let mode = self.settings.mode;

        if let Some(psk_sub) = mode.as_psk() {
            self.psk_primary
                .set_mode_and_freq(psk_sub, self.settings.psk_af_hz);
            let lines = self.psk_primary.process_12k(samples_12k);
            let snr = self.psk_primary.snr_db.round() as i32;
            let af = self.psk_primary.tracked_af_hz;
            let badge = psk_sub.badge().to_string();
            for line in lines {
                self.push_spot(
                    &now_hms_fn(),
                    vfo_freq_hz,
                    af,
                    snr,
                    0.0,
                    &badge,
                    line,
                );
            }
            return;
        }

        if mode.is_rade() {
            let var = if mode == HfDigiMode::RadeV1 {
                RadeVariant::RadeV1
            } else {
                RadeVariant::RadeV2
            };
            if let Some(ev) = self.rade.process_12k(samples_12k, var) {
                let snr = self.rade.telemetry.snr_db.round() as i32;
                let badge = self
                    .rade
                    .telemetry
                    .active_version
                    .unwrap_or(var)
                    .badge()
                    .to_string();
                self.push_spot(&now_hms_fn(), vfo_freq_hz, 1500.0, snr, 0.0, &badge, ev);
            }
            return;
        }

        if mode.is_vara() {
            let prof = if mode == HfDigiMode::VaraFm {
                if matches!(
                    self.settings.vara_profile,
                    VaraModeProfile::FmNarrow | VaraModeProfile::FmWide
                ) {
                    self.settings.vara_profile
                } else {
                    VaraModeProfile::FmNarrow
                }
            } else if matches!(
                self.settings.vara_profile,
                VaraModeProfile::FmNarrow | VaraModeProfile::FmWide
            ) {
                VaraModeProfile::Auto
            } else {
                self.settings.vara_profile
            };
            let watch = self.settings.vara_watch_call.clone();
            let watch_list = [watch.as_str(), "OM7TEK"];
            let events = self.vara.process_12k(samples_12k, prof, &watch_list);
            let snr = self.vara.telemetry.snr_db.round() as i32;
            let badge = self
                .vara
                .telemetry
                .detected_profile
                .unwrap_or(prof)
                .badge()
                .to_string();
            for ev in events {
                self.push_spot(&now_hms_fn(), vfo_freq_hz, 1500.0, snr, 0.0, &badge, ev);
            }
            return;
        }

        if let Some(w_mode) = mode.as_wsjtx() {
            self.slot_buf_12k.extend_from_slice(samples_12k);
            let target_samples = (w_mode.tr_period_secs() * 12_000.0) as usize;
            if self.slot_buf_12k.len() >= target_samples {
                let buf = std::mem::take(&mut self.slot_buf_12k);
                let spots =
                    decode_wsjtx_mode_12k(w_mode, &buf, vfo_freq_hz, &mut self.wsjtx_hashes);
                let ts = now_hms_fn();
                for sp in spots {
                    self.push_spot(
                        &ts,
                        vfo_freq_hz,
                        sp.af_hz,
                        sp.snr_db,
                        sp.dt_sec,
                        sp.mode.badge(),
                        sp.message,
                    );
                }
            }
        }
    }

    fn push_spot(
        &mut self,
        hms: &str,
        dial_freq_hz: u64,
        af_hz: f32,
        snr_db: i32,
        dt_sec: f32,
        mode_badge: &str,
        message: String,
    ) {
        self.last_spot_summary = format!("{mode_badge} {message}");
        self.total_decoded = self.total_decoded.saturating_add(1);
        if self.spots.len() >= 400 {
            self.spots.pop_front();
        }
        self.spots.push_back(HfDigiSpotEntry {
            utc_hms: hms.to_string(),
            dial_freq_hz,
            af_hz,
            snr_db,
            dt_sec,
            mode_badge: mode_badge.to_string(),
            message,
        });
    }

    /// Exports all decoded spots in WSJT-X `ALL.TXT` or `.jsonl` format.
    pub fn export_text(&self) -> (String, String) {
        let mut out = String::with_capacity(self.spots.len() * 72);
        match self.settings.output_format {
            HfDigiOutputFormat::WsjtxColored => {
                for sp in &self.spots {
                    out.push_str(&sp.format_all_txt_line());
                    out.push('\n');
                }
                ("tekksdr_wsjtx_ALL.txt".to_string(), out)
            }
            HfDigiOutputFormat::JsonLines => {
                for sp in &self.spots {
                    out.push_str(&sp.to_json_line());
                    out.push('\n');
                }
                ("tekksdr_hf_digital.jsonl".to_string(), out)
            }
        }
    }

    /// Synthesizes and decodes a real `12 000 Hz` RF/audio burst of the selected `HfDigiMode`
    /// end-to-end, returning any synthesized `48 000 Hz` speech audio (for FreeDV `RADE v1` / `RADE v2`)
    /// so the user immediately sees decoded spots/text and hears live RADE speech!
    pub fn run_self_test(
        &mut self,
        vfo_freq_hz: u64,
        hms: &str,
    ) -> Vec<f32> {
        self.running = true;
        let mode = self.settings.mode;

        if let Some(w_mode) = mode.as_wsjtx() {
            let wav12 = synthesize_wsjtx_test_12k(w_mode);
            let spots =
                decode_wsjtx_mode_12k(w_mode, &wav12, vfo_freq_hz, &mut self.wsjtx_hashes);
            for sp in spots {
                self.push_spot(
                    hms,
                    vfo_freq_hz,
                    sp.af_hz,
                    sp.snr_db,
                    sp.dt_sec,
                    sp.mode.badge(),
                    sp.message,
                );
            }
            return Vec::new();
        }

        if let Some(psk_m) = mode.as_psk() {
            let af = self.settings.psk_af_hz;
            let text = format!("CQ CQ DE OM7TEK JN98 {} PSE K\n", psk_m.badge());
            let wav12 = modulate_psk_test_12k(psk_m, af, &text);
            self.psk_primary = PskChannelDemod::new(psk_m, af);
            let lines = self.psk_primary.process_12k(&wav12);
            let snr = self.psk_primary.snr_db.round() as i32;
            let tracked = self.psk_primary.tracked_af_hz;
            for line in lines {
                self.push_spot(hms, vfo_freq_hz, tracked, snr, 0.0, psk_m.badge(), line);
            }
            return Vec::new();
        }

        if mode.is_rade() {
            let var = if mode == HfDigiMode::RadeV1 {
                RadeVariant::RadeV1
            } else {
                RadeVariant::RadeV2
            };
            self.rade.reset();
            let wav12 = synthesize_rade_test_12k(var, "OM7TEK");
            if let Some(ev) = self.rade.process_12k(&wav12, var) {
                let snr = self.rade.telemetry.snr_db.round() as i32;
                self.push_spot(hms, vfo_freq_hz, 1500.0, snr, 0.0, var.badge(), ev);
            }
            return self.rade.pcm48_out.drain(..).collect();
        }

        if mode.is_vara() {
            let prof = if mode == HfDigiMode::VaraFm {
                VaraModeProfile::FmNarrow
            } else if matches!(
                self.settings.vara_profile,
                VaraModeProfile::Hf500 | VaraModeProfile::Hf2300 | VaraModeProfile::Hf2750
            ) {
                self.settings.vara_profile
            } else {
                VaraModeProfile::Hf2300
            };
            let target = if self.settings.vara_watch_call.trim().is_empty() {
                "OM7TEK".to_string()
            } else {
                self.settings.vara_watch_call.trim().to_ascii_uppercase()
            };
            self.vara.reset();
            let wav12 = synthesize_vara_test_12k(prof, &target);
            let events = self.vara.process_12k(&wav12, VaraModeProfile::Auto, &[target.as_str()]);
            let snr = self.vara.telemetry.snr_db.round() as i32;
            for ev in events {
                self.push_spot(hms, vfo_freq_hz, 1500.0, snr, 0.0, prof.badge(), ev);
            }
        }

        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hf_digital_engine_decodes_every_single_mode_and_synthesizes_rade_voice() {
        let mut eng = HfDigitalEngine::default();
        for mode in HfDigiMode::ALL {
            eng.clear_all();
            eng.settings.mode = mode;
            let pcm48 = eng.run_self_test(14_074_000, "16:58:30");
            assert!(
                !eng.spots.is_empty(),
                "HfDigitalEngine produced 0 spots for {mode:?}"
            );
            if mode.is_rade() {
                assert!(
                    pcm48.len() >= 8_000 && pcm48.iter().any(|&s| s.abs() > 0.04),
                    "expected live 48 kHz speech audio for {mode:?}"
                );
            }
        }
    }
}
