//! Multi-protocol VHF/UHF Digital Voice (`DV`) demodulator, frame decoder, and live vocoder engine.
//!
//! Supported air interfaces (all running 100% browser-natively in `wasm32-unknown-unknown`):
//! - **DMR** (ETSI TS 102 361 Tier I/II 2-slot TDMA, `AMBE+2`, Color Code, TS1/TS2, Source ID & Talkgroup)
//! - **C4FM / YSF** (Yaesu System Fusion `DN` & `VW`, `AMBE+2` / `IMBE`, DG-ID & Callsigns)
//! - **D-STAR** (JARL `4 800 bps` GMSK, `AMBE`, `MY`/`UR`/`RPT1`/`RPT2` Callsigns & 20-char Slow-Data Text)
//! - **P25 Phase 1** (APCO Project 25 `C4FM`, `IMBE 7200x4400`, `NAC`, `DUID`, Encrypted Call Mute)
//! - **NXDN / dPMR** (`NXDN48` 2400 sym/s, `NXDN96` 4800 sym/s & ETSI `dPMR446`, `AMBE+2`)
//! - **M17** (Open Amateur Radio `4 800 sym/s` 4-FSK, Base-40 Callsigns, `CAN` & `Codec2 3200`)

pub mod protocols;
pub mod vocoder;

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use protocols::*;
use vocoder::{encode_test_ambe_plus2_72, SpeechVocoder};

/// User-selectable Digital Voice protocol filter (`Auto` runs parallel sync correlators for all modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DvProtocolFilter {
    #[default]
    Auto,
    Dmr,
    C4fmYsf,
    DStar,
    P25,
    NxdnDpmr,
    M17,
}

impl DvProtocolFilter {
    pub const ALL: [DvProtocolFilter; 7] = [
        DvProtocolFilter::Auto,
        DvProtocolFilter::Dmr,
        DvProtocolFilter::C4fmYsf,
        DvProtocolFilter::DStar,
        DvProtocolFilter::P25,
        DvProtocolFilter::NxdnDpmr,
        DvProtocolFilter::M17,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (DMR / C4FM / D-STAR / P25 / NXDN / M17)",
            Self::Dmr => "DMR (Tier I / II TDMA)",
            Self::C4fmYsf => "C4FM / YSF (Yaesu System Fusion)",
            Self::DStar => "D-STAR (4800 bps GMSK)",
            Self::P25 => "P25 Phase 1 (C4FM)",
            Self::NxdnDpmr => "NXDN / dPMR (6.25 / 12.5 kHz)",
            Self::M17 => "M17 (Open Codec2 4-FSK)",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Dmr => "DMR",
            Self::C4fmYsf => "C4FM",
            Self::DStar => "D-STAR",
            Self::P25 => "P25",
            Self::NxdnDpmr => "NXDN/dPMR",
            Self::M17 => "M17",
        }
    }

    #[inline]
    pub fn allows(self, proto: DetectedDvProtocol) -> bool {
        match self {
            Self::Auto => true,
            Self::Dmr => proto == DetectedDvProtocol::Dmr,
            Self::C4fmYsf => proto == DetectedDvProtocol::C4fmYsf,
            Self::DStar => proto == DetectedDvProtocol::DStar,
            Self::P25 => proto == DetectedDvProtocol::P25,
            Self::NxdnDpmr => matches!(
                proto,
                DetectedDvProtocol::Nxdn | DetectedDvProtocol::Dpmr
            ),
            Self::M17 => proto == DetectedDvProtocol::M17,
        }
    }
}

/// DMR 2-slot TDMA monitoring filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DmrSlotFilter {
    #[default]
    Auto,
    Slot1,
    Slot2,
}

impl DmrSlotFilter {
    pub const ALL: [DmrSlotFilter; 3] = [Self::Auto, Self::Slot1, Self::Slot2];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Slot1 => "TS1",
            Self::Slot2 => "TS2",
        }
    }

    #[inline]
    pub fn matches_slot(self, slot: u8) -> bool {
        match self {
            Self::Auto => true,
            Self::Slot1 => slot != 2,
            Self::Slot2 => slot != 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DetectedDvProtocol {
    Dmr,
    C4fmYsf,
    DStar,
    P25,
    Nxdn,
    Dpmr,
    M17,
}

impl DetectedDvProtocol {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Dmr => "DMR",
            Self::C4fmYsf => "C4FM",
            Self::DStar => "D-STAR",
            Self::P25 => "P25 P1",
            Self::Nxdn => "NXDN",
            Self::Dpmr => "dPMR",
            Self::M17 => "M17",
        }
    }

    pub fn default_vocoder_name(self) -> &'static str {
        match self {
            Self::Dmr | Self::Nxdn | Self::Dpmr => "AMBE+2",
            Self::C4fmYsf => "AMBE+2 / IMBE",
            Self::DStar => "AMBE",
            Self::P25 => "IMBE",
            Self::M17 => "Codec2 3200",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DvCallLogEntry {
    pub protocol: DetectedDvProtocol,
    pub mode_detail: String,
    pub source: String,
    pub target: String,
    pub extra: String,
    pub encrypted: bool,
    pub voice_frames: u32,
}

/// Read-only UI telemetry snapshot for the `Radio -> DV` panel, Top Bar badge, and diagnostics.
#[derive(Debug, Clone, Default)]
pub struct DvStatusSnapshot {
    pub synced: bool,
    pub active_protocol: Option<DetectedDvProtocol>,
    pub mode_badge: String,
    pub vocoder_badge: String,
    pub source_label: String,
    pub target_label: String,
    pub channel_meta: String,
    pub text_message: String,
    pub encrypted: bool,
    pub voice_frames_decoded: u64,
    pub sync_frames_decoded: u64,
    pub last_ber_percent: f32,
    pub afc_offset_hz: f32,
    pub recent_calls: VecDeque<DvCallLogEntry>,
}

impl DvStatusSnapshot {
    /// Short top-toolbar / spectrum pill text when locked onto a Digital Voice transmission.
    pub fn compact_pill(&self) -> Option<String> {
        if !self.synced {
            return None;
        }
        let proto = self
            .active_protocol
            .map(|p| p.badge())
            .unwrap_or("DV");
        if self.encrypted {
            return Some(format!("{proto} ENCRYPTED"));
        }
        if !self.source_label.is_empty() && !self.target_label.is_empty() {
            Some(format!("{proto} {} -> {}", self.source_label, self.target_label))
        } else if !self.target_label.is_empty() {
            Some(format!("{proto} {}", self.target_label))
        } else if !self.source_label.is_empty() {
            Some(format!("{proto} {}", self.source_label))
        } else if !self.mode_badge.is_empty() {
            Some(self.mode_badge.clone())
        } else {
            Some(proto.to_string())
        }
    }
}

#[derive(Debug, Clone)]
enum ActiveFrameCapture {
    None,
    /// DMR burst already has 108 left bits + 48 sync bits in `ring_4800`; collect remaining 108 right bits,
    /// plus track 6-burst Voice Superframe continuation (`superframe_idx 1..=5`, `gap_to_next` bits).
    DmrRightHalf {
        kind: DmrSyncKind,
        inverted: bool,
        slot: u8,
        prefix156: Vec<u8>,
        right_bits: Vec<u8>,
    },
    /// YSF 960-bit frame: 40 sync bits matched -> collect remaining 920 bits.
    YsfBody {
        inverted: bool,
        bits: Vec<u8>,
    },
    /// P25 Phase 1 frame after 48-bit sync: collect `70` raw bits for NID, then `1 798` raw bits if LDU1/LDU2.
    P25Body {
        inverted: bool,
        bits: Vec<u8>,
        target_len: usize,
        nac: u16,
        duid: u8,
        nid_parsed: bool,
    },
    /// M17 384-bit frame: 16-bit sync matched -> collect 368 payload bits.
    M17Body {
        is_lsf: bool,
        inverted: bool,
        bits: Vec<u8>,
    },
    /// NXDN 384-bit superframe slice after 20-bit FSW -> collect 364 bits.
    NxdnBody {
        is_9600: bool,
        inverted: bool,
        bits: Vec<u8>,
    },
    /// dPMR 384-bit superframe after 24-bit FS1 -> collect 360 bits.
    DpmrBody {
        inverted: bool,
        bits: Vec<u8>,
    },
}

/// Ongoing DMR 6-burst Voice Superframe tracker (allows decoding bursts B..F which carry Embedded LC instead of sync!).
#[derive(Debug, Clone, Default)]
struct DmrSuperframeTracker {
    active: bool,
    inverted: bool,
    slot: u8,
    stride_bits: usize, // 576 bits for 2-slot BS downlink, 288 bits for 1-slot simplex
    bits_until_center: usize,
    burst_index: u8, // 1..=5 (Frames B..F)
    emb_lc_bits: Vec<u8>,
}

/// Ongoing JARL D-STAR `4 800 bps` GMSK bit-stream state machine.
#[derive(Debug, Clone, Default)]
struct DStarStreamState {
    shifter24: u32,
    mode: DStarStateMode,
    buf: Vec<u8>,
    frame_in_super: u8, // 0..21
    inverted: bool,
    sd_text_slots: [[u8; 5]; 4],
    sd_text_mask: u8,
    missed_syncs: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DStarStateMode {
    #[default]
    Searching,
    ReadingHeader660,
    StreamingVoice96,
}

/// Complete real-time Digital Voice demodulator & vocoder engine (`48 000 Hz` internal symbol pipeline).
pub struct DigitalVoiceDecoder {
    pub snapshot: DvStatusSnapshot,
    vocoder: SpeechVocoder,

    // Fractional IF -> exact 48 000 Hz discriminator resampler
    resamp_phase: f64,
    resamp_prev: f32,

    // 21-tap Root-Raised-Cosine-like matched low-pass filter on 48 kHz FM discriminator (Hz)
    rrc_hist: [f32; 21],
    rrc_pos: usize,

    // Automatic Frequency Control (slow carrier-offset tracker) & symmetric outer ±3 envelope
    afc_offset_state_hz: f32,
    outer_env_hz: f32,

    // Sample counter & 10-phase (4 800 sym/s) / 20-phase (2 400 sym/s) parallel sub-symbol banks
    // Updating `phase = sample_idx % 10` performs 1 shifter update per 48 kHz sample while
    // inspecting all 10 sub-symbol phases in parallel for zero-lag eye-center sync acquisition!
    sample_idx_48k: usize,
    prev_centered_hz: f32,
    zc_cos48: f32,
    zc_sin48: f32,
    best_ph48: usize,
    zc_cos24: f32,
    zc_sin24: f32,
    best_ph24: usize,
    locked_phase48: usize,
    shifters48: [u64; 10],
    rings48: [VecDeque<u8>; 10],
    dstar_shifters48: [u32; 10],
    locked_dstar_phase48: usize,

    locked_phase24: usize,
    shifters24: [u64; 20],
    capture24: ActiveFrameCapture,

    // Active 4 800 sym/s capture & DMR / D-STAR stream trackers
    capture48: ActiveFrameCapture,
    dmr_super: DmrSuperframeTracker,
    dstar: DStarStreamState,

    // Synthesized 48 kHz mono speech output FIFO + holdover timer
    pcm48_queue: VecDeque<f32>,
    pcm48_scratch: Vec<f32>,
    prebuffering: bool,
    sync_hold_samples: usize,
    active_call_logged: bool,
    current_dmr_slot: u8,
    current_dmr_cc: u8,
}

/// Symmetric 21-tap matched filter (`fc ≈ 2 850 Hz` at `48 000 Hz`, normalized to exact 1.0000 DC gain).
const MATCHED_TAPS_21: [f32; 21] = [
    -0.00484, -0.00859, -0.00968, -0.00507, 0.00812, 0.03037, 0.05973, 0.09197, 0.12141, 0.14194,
    0.14928, 0.14194, 0.12141, 0.09197, 0.05973, 0.03037, 0.00812, -0.00507, -0.00968, -0.00859,
    -0.00484,
];

impl Default for DigitalVoiceDecoder {
    fn default() -> Self {
        Self {
            snapshot: DvStatusSnapshot::default(),
            vocoder: SpeechVocoder::default(),
            resamp_phase: 0.0,
            resamp_prev: 0.0,
            rrc_hist: [0.0; 21],
            rrc_pos: 0,
            afc_offset_state_hz: 0.0,
            outer_env_hz: 600.0,
            sample_idx_48k: 0,
            prev_centered_hz: 0.0,
            zc_cos48: 0.0,
            zc_sin48: 0.0,
            best_ph48: 5,
            zc_cos24: 0.0,
            zc_sin24: 0.0,
            best_ph24: 10,
            locked_phase48: 5,
            shifters48: [0; 10],
            rings48: std::array::from_fn(|_| VecDeque::with_capacity(256)),
            dstar_shifters48: [0; 10],
            locked_dstar_phase48: 0,
            locked_phase24: 0,
            shifters24: [0; 20],
            capture24: ActiveFrameCapture::None,
            capture48: ActiveFrameCapture::None,
            dmr_super: DmrSuperframeTracker::default(),
            dstar: DStarStreamState::default(),
            pcm48_queue: VecDeque::with_capacity(16_384),
            pcm48_scratch: Vec::with_capacity(2048),
            prebuffering: true,
            sync_hold_samples: 0,
            active_call_logged: false,
            current_dmr_slot: 1,
            current_dmr_cc: 1,
        }
    }
}

impl DigitalVoiceDecoder {
    /// Clears current call metadata, call history, and vocoder state (e.g. on `CLR` button or VFO retune).
    pub fn reset_all(&mut self) {
        let history = std::mem::take(&mut self.snapshot.recent_calls);
        self.snapshot = DvStatusSnapshot {
            recent_calls: history,
            ..Default::default()
        };
        self.reset_tracking();
    }

    pub fn clear_history_and_state(&mut self) {
        self.snapshot = DvStatusSnapshot::default();
        self.reset_tracking();
    }

    fn reset_tracking(&mut self) {
        self.vocoder.reset();
        self.capture48 = ActiveFrameCapture::None;
        self.capture24 = ActiveFrameCapture::None;
        self.outer_env_hz = 600.0;
        self.zc_cos48 = 0.0;
        self.zc_sin48 = 0.0;
        self.best_ph48 = 5;
        self.zc_cos24 = 0.0;
        self.zc_sin24 = 0.0;
        self.best_ph24 = 10;
        self.shifters48 = [0; 10];
        for r in &mut self.rings48 {
            r.clear();
        }
        self.dstar_shifters48 = [0; 10];
        self.shifters24 = [0; 20];
        self.dmr_super = DmrSuperframeTracker::default();
        self.dstar = DStarStreamState::default();
        self.pcm48_queue.clear();
        self.prebuffering = true;
        self.sync_hold_samples = 0;
        self.active_call_logged = false;
    }

    /// Processes one FM discriminator sample (`disc_hz` in Hz at `if_sample_rate`) plus optional
    /// de-emphasized `analog_nfm` fallback sample, returning the `if_sample_rate` audio output sample!
    pub fn process_if_sample(
        &mut self,
        disc_hz: f32,
        analog_nfm: f32,
        if_sample_rate: f32,
        proto_filter: DvProtocolFilter,
        dmr_slot_filter: DmrSlotFilter,
        ams_analog_fallback: bool,
        mute_encrypted: bool,
        squelch_open: bool,
    ) -> f32 {
        let sr = if_sample_rate.max(24_000.0) as f64;
        let step = 48_000.0 / sr;
        self.resamp_phase += step;
        while self.resamp_phase >= 1.0 {
            self.resamp_phase -= 1.0;
            let frac = (1.0 - self.resamp_phase) as f32;
            let interp_hz = self.resamp_prev + (disc_hz - self.resamp_prev) * frac;
            self.step_48k(interp_hz, proto_filter, dmr_slot_filter, mute_encrypted);
        }
        self.resamp_prev = disc_hz;

        // Pull synthesized 48 kHz speech audio (with 25 ms prebuffer so 2-slot TDMA DMR plays seamlessly)
        if self.prebuffering {
            if self.pcm48_queue.len() >= 1200 {
                self.prebuffering = false;
            }
        } else if self.pcm48_queue.is_empty() {
            self.prebuffering = true;
        }

        if !self.prebuffering {
            if let Some(v) = self.pcm48_queue.pop_front() {
                if self.pcm48_queue.len() > 9600 {
                    // Prevent unbounded latency drift (>200 ms)
                    let drop_n = self.pcm48_queue.len() - 4800;
                    self.pcm48_queue.drain(..drop_n);
                }
                return v;
            }
        }

        if self.snapshot.synced {
            0.0
        } else if ams_analog_fallback && squelch_open {
            analog_nfm
        } else {
            0.0
        }
    }

    fn step_48k(
        &mut self,
        raw_hz: f32,
        proto_filter: DvProtocolFilter,
        dmr_slot_filter: DmrSlotFilter,
        mute_encrypted: bool,
    ) {
        // Sync holdover countdown (650 ms = 31 200 samples at 48 kHz across TDMA inter-slot gaps)
        if self.sync_hold_samples > 0 {
            self.sync_hold_samples -= 1;
            if self.sync_hold_samples == 0 {
                self.snapshot.synced = false;
                self.active_call_logged = false;
            }
        }

        // 1. 21-tap matched filter
        let clamped_hz = raw_hz.clamp(-6500.0, 6500.0);
        self.rrc_hist[self.rrc_pos] = clamped_hz;
        let mut filt = 0.0f32;
        let mut idx = self.rrc_pos;
        for &tap in &MATCHED_TAPS_21 {
            filt += self.rrc_hist[idx] * tap;
            idx = if idx == 0 { 20 } else { idx - 1 };
        }
        self.rrc_pos = (self.rrc_pos + 1) % 21;

        // 2. Slow-time-constant AFC center-offset tracker + symmetric outer ±3 deviation tracker
        //    (immune to short unipolar bit runs inside payload data!)
        self.afc_offset_state_hz =
            (0.9996 * self.afc_offset_state_hz + 0.0004 * filt).clamp(-2200.0, 2200.0);
        self.snapshot.afc_offset_hz = self.afc_offset_state_hz;
        let centered = filt - self.afc_offset_state_hz;

        let abs_c = centered.abs();
        if abs_c > self.outer_env_hz {
            self.outer_env_hz += 0.22 * (abs_c - self.outer_env_hz);
        } else {
            self.outer_env_hz = (self.outer_env_hz * 0.9996).max(450.0);
        }
        let outer_span = self.outer_env_hz;
        let mid_thresh = 0.64 * outer_span;

        let b0 = u8::from(centered < 0.0);
        let b1 = u8::from(centered.abs() >= mid_thresh);
        let gmsk_bit = u8::from(centered >= 0.0);

        let cur_idx = self.sample_idx_48k;
        let ph48 = cur_idx % 10;
        let ph24 = cur_idx % 20;
        self.sample_idx_48k = cur_idx.wrapping_add(1);

        // Circular zero-crossing midpoint timing recovery:
        // Whenever the matched-filtered discriminator crosses 0 Hz with meaningful slope,
        // interpolate the sub-sample crossing position and advance by +5.0 samples (half of
        // a 10-sample 4800-baud symbol) or +10.0 samples (half of a 20-sample 2400-baud symbol)
        // to pinpoint the exact dead-center of the symbol eye!
        let prev = self.prev_centered_hz;
        self.prev_centered_hz = centered;
        let jump = (centered - prev).abs();
        if cur_idx > 0 && (centered >= 0.0) != (prev >= 0.0) && jump >= 0.08 * outer_span {
            let denom = prev.abs() + centered.abs();
            let frac = if denom > 1e-6 { prev.abs() / denom } else { 0.5 };
            let weight = (jump / outer_span.max(200.0)).clamp(0.25, 2.5);

            let mid10 = (((cur_idx - 1) % 10) as f32 + frac + 5.0).rem_euclid(10.0);
            let ang10 = mid10 * (std::f32::consts::TAU / 10.0);
            self.zc_cos48 = 0.88 * self.zc_cos48 + weight * ang10.cos();
            self.zc_sin48 = 0.88 * self.zc_sin48 + weight * ang10.sin();
            let mean_ang10 = self.zc_sin48.atan2(self.zc_cos48).rem_euclid(std::f32::consts::TAU);
            self.best_ph48 = ((mean_ang10 / std::f32::consts::TAU) * 10.0).round() as usize % 10;

            let mid20 = (((cur_idx - 1) % 20) as f32 + frac + 10.0).rem_euclid(20.0);
            let ang20 = mid20 * (std::f32::consts::TAU / 20.0);
            self.zc_cos24 = 0.88 * self.zc_cos24 + weight * ang20.cos();
            self.zc_sin24 = 0.88 * self.zc_sin24 + weight * ang20.sin();
            let mean_ang20 = self.zc_sin24.atan2(self.zc_cos24).rem_euclid(std::f32::consts::TAU);
            self.best_ph24 = ((mean_ang20 / std::f32::consts::TAU) * 20.0).round() as usize % 20;
        }

        let is_center48 = ph48 == self.best_ph48 && abs_c >= 0.14 * outer_span;
        let is_center24 = ph24 == self.best_ph24 && abs_c >= 0.14 * outer_span;

        self.on_symbol_4800_phase(
            ph48,
            b0,
            b1,
            gmsk_bit,
            is_center48,
            proto_filter,
            dmr_slot_filter,
            mute_encrypted,
        );

        if proto_filter.allows(DetectedDvProtocol::Nxdn) {
            self.on_symbol_2400_phase(ph24, b0, b1, is_center24, mute_encrypted);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_symbol_4800_phase(
        &mut self,
        ph: usize,
        b0: u8,
        b1: u8,
        gmsk_bit: u8,
        eye_open: bool,
        proto_filter: DvProtocolFilter,
        dmr_slot_filter: DmrSlotFilter,
        mute_encrypted: bool,
    ) {
        self.shifters48[ph] =
            ((self.shifters48[ph] << 2) | ((b0 as u64) << 1) | (b1 as u64)) & u64::MAX;
        if self.rings48[ph].len() >= 240 {
            self.rings48[ph].pop_front();
            self.rings48[ph].pop_front();
        }
        self.rings48[ph].push_back(b0);
        self.rings48[ph].push_back(b1);

        // A. JARL D-STAR 4800 bps 1-bit/symbol GMSK branch (searches all 10 phases, then streams on locked phase)
        if proto_filter.allows(DetectedDvProtocol::DStar) {
            self.dstar_shifters48[ph] =
                ((self.dstar_shifters48[ph] << 1) | ((gmsk_bit & 1) as u32)) & 0x00FF_FFFF;
            if self.dstar.mode == DStarStateMode::Searching {
                if eye_open {
                    self.dstar.shifter24 = self.dstar_shifters48[ph];
                    self.step_dstar_bit(gmsk_bit, mute_encrypted);
                    if self.dstar.mode != DStarStateMode::Searching {
                        self.locked_dstar_phase48 = ph;
                    }
                }
            } else if ph == self.locked_dstar_phase48 {
                self.step_dstar_bit(gmsk_bit, mute_encrypted);
            }
        }

        // B. DMR 6-burst Voice Superframe continuation tracker (steps strictly on locked_phase48)
        if self.dmr_super.active
            && ph == self.locked_phase48
            && proto_filter.allows(DetectedDvProtocol::Dmr)
        {
            if self.dmr_super.bits_until_center >= 2 {
                self.dmr_super.bits_until_center -= 2;
                if self.dmr_super.bits_until_center == 0
                    && matches!(self.capture48, ActiveFrameCapture::None)
                {
                    let ring = &self.rings48[ph];
                    let n = ring.len();
                    if n >= 156 {
                        let prefix: Vec<u8> = ring.iter().skip(n - 156).copied().collect();
                        self.capture48 = ActiveFrameCapture::DmrRightHalf {
                            kind: DmrSyncKind::BsVoice,
                            inverted: self.dmr_super.inverted,
                            slot: self.dmr_super.slot,
                            prefix156: prefix,
                            right_bits: Vec::with_capacity(108),
                        };
                    }
                }
            }
        }

        // C. Feed active 4800-baud frame capture ONLY on `locked_phase48`
        if !matches!(self.capture48, ActiveFrameCapture::None) {
            if ph != self.locked_phase48 {
                return;
            }
            let mut is_done = false;
            match &mut self.capture48 {
                ActiveFrameCapture::None => {}
                ActiveFrameCapture::DmrRightHalf { right_bits, .. } => {
                    right_bits.push(b0);
                    right_bits.push(b1);
                    if right_bits.len() >= 108 {
                        is_done = true;
                    }
                }
                ActiveFrameCapture::YsfBody { bits, .. } => {
                    bits.push(b0);
                    bits.push(b1);
                    if bits.len() >= 920 {
                        is_done = true;
                    }
                }
                ActiveFrameCapture::P25Body {
                    bits,
                    target_len,
                    inverted,
                    nac,
                    duid,
                    nid_parsed,
                } => {
                    bits.push(b0);
                    bits.push(b1);
                    if !*nid_parsed && bits.len() >= 70 {
                        let mut tmp = bits.clone();
                        fix_4fsk_bits_polarity(&mut tmp, *inverted);
                        let clean = strip_p25_status_symbols(&tmp, 64);
                        if let Some((parsed_nac, parsed_duid)) = decode_p25_nid(&clean) {
                            *nac = parsed_nac;
                            *duid = parsed_duid;
                            *nid_parsed = true;
                            *target_len = if matches!(parsed_duid, 0x05 | 0x0A) {
                                1730
                            } else {
                                70
                            };
                        } else {
                            *target_len = 70;
                            *nid_parsed = true;
                        }
                    }
                    if bits.len() >= *target_len {
                        is_done = true;
                    }
                }
                ActiveFrameCapture::M17Body { bits, .. } => {
                    bits.push(b0);
                    bits.push(b1);
                    if bits.len() >= 368 {
                        is_done = true;
                    }
                }
                ActiveFrameCapture::NxdnBody { bits, is_9600, .. } => {
                    bits.push(b0);
                    bits.push(b1);
                    let goal = if *is_9600 { 748 } else { 364 };
                    if bits.len() >= goal {
                        is_done = true;
                    }
                }
                ActiveFrameCapture::DpmrBody { bits, .. } => {
                    bits.push(b0);
                    bits.push(b1);
                    if bits.len() >= 360 {
                        is_done = true;
                    }
                }
            }
            if is_done {
                let finished = std::mem::replace(&mut self.capture48, ActiveFrameCapture::None);
                self.finish_captured_frame(finished, dmr_slot_filter, mute_encrypted);
            }
            return;
        }

        if !eye_open {
            return;
        }
        let shifter = self.shifters48[ph];

        // D. Parallel Sync-Word Correlation across enabled 4 800 sym/s protocols on phase `ph`
        if proto_filter.allows(DetectedDvProtocol::Dmr) && self.rings48[ph].len() >= 156 {
            if let Some((kind, errs, inv)) = detect_dmr_sync48(shifter, 2) {
                let ring = &self.rings48[ph];
                let n = ring.len();
                let mut slot = kind.fixed_slot().unwrap_or(self.current_dmr_slot);
                if kind.fixed_slot().is_none() && n >= 180 {
                    let mut cach_tc_votes = 0i32;
                    for &idx_off in &[179usize, 178, 177] {
                        let mut cb = ring[n - idx_off];
                        if inv && ((n - idx_off) & 1 == 0) {
                            cb ^= 1;
                        }
                        cach_tc_votes += if cb != 0 { 1 } else { -1 };
                    }
                    slot = if cach_tc_votes > 0 { 2 } else { 1 };
                }
                let prefix156: Vec<u8> = ring.iter().skip(n - 156).copied().collect();
                self.locked_phase48 = ph;
                self.snapshot.last_ber_percent = (errs as f32 / 48.0) * 100.0;
                self.capture48 = ActiveFrameCapture::DmrRightHalf {
                    kind,
                    inverted: inv,
                    slot,
                    prefix156,
                    right_bits: Vec::with_capacity(108),
                };
                return;
            }
        }

        if proto_filter.allows(DetectedDvProtocol::P25) {
            if let Some((errs, inv)) = match_4fsk_sync(shifter, P25_SYNC_48, 48, 2) {
                self.locked_phase48 = ph;
                self.snapshot.last_ber_percent = (errs as f32 / 48.0) * 100.0;
                self.capture48 = ActiveFrameCapture::P25Body {
                    inverted: inv,
                    bits: Vec::with_capacity(1740),
                    target_len: 70,
                    nac: 0,
                    duid: 0,
                    nid_parsed: false,
                };
                return;
            }
        }

        if proto_filter.allows(DetectedDvProtocol::C4fmYsf) {
            if let Some((errs, inv)) = match_4fsk_sync(shifter, YSF_SYNC_40, 40, 2) {
                self.locked_phase48 = ph;
                self.snapshot.last_ber_percent = (errs as f32 / 40.0) * 100.0;
                self.capture48 = ActiveFrameCapture::YsfBody {
                    inverted: inv,
                    bits: Vec::with_capacity(920),
                };
                return;
            }
        }

        if proto_filter.allows(DetectedDvProtocol::Nxdn)
            && (proto_filter == DvProtocolFilter::NxdnDpmr
                || self.snapshot.active_protocol == Some(DetectedDvProtocol::Nxdn))
        {
            if let Some((_, inv)) = match_4fsk_sync(shifter, NXDN_FSW_20 as u64, 20, 0) {
                self.locked_phase48 = ph;
                self.capture48 = ActiveFrameCapture::NxdnBody {
                    is_9600: true,
                    inverted: inv,
                    bits: Vec::with_capacity(748),
                };
                return;
            }
        }

        if proto_filter.allows(DetectedDvProtocol::M17) {
            if match_4fsk_sync_direct(shifter, M17_SYNC_LSF as u64, 16, 0).is_some() {
                self.locked_phase48 = ph;
                self.capture48 = ActiveFrameCapture::M17Body {
                    is_lsf: true,
                    inverted: false,
                    bits: Vec::with_capacity(368),
                };
                return;
            }
            if proto_filter == DvProtocolFilter::M17
                || self.snapshot.active_protocol == Some(DetectedDvProtocol::M17)
            {
                if match_4fsk_sync_direct(shifter, M17_SYNC_STREAM as u64, 16, 1).is_some() {
                    self.locked_phase48 = ph;
                    self.capture48 = ActiveFrameCapture::M17Body {
                        is_lsf: false,
                        inverted: false,
                        bits: Vec::with_capacity(368),
                    };
                    return;
                }
                if match_4fsk_sync_direct(shifter, M17_SYNC_EOT as u64, 16, 0).is_some() {
                    self.sync_hold_samples = 2400;
                }
            }
        }
    }

    fn on_symbol_2400_phase(
        &mut self,
        ph: usize,
        b0: u8,
        b1: u8,
        eye_open: bool,
        mute_encrypted: bool,
    ) {
        self.shifters24[ph] =
            ((self.shifters24[ph] << 2) | ((b0 as u64) << 1) | (b1 as u64)) & u64::MAX;

        if !matches!(self.capture24, ActiveFrameCapture::None) {
            if ph != self.locked_phase24 {
                return;
            }
            let mut is_done = false;
            match &mut self.capture24 {
                ActiveFrameCapture::None => {}
                ActiveFrameCapture::NxdnBody { bits, .. } => {
                    bits.push(b0);
                    bits.push(b1);
                    if bits.len() >= 364 {
                        is_done = true;
                    }
                }
                ActiveFrameCapture::DpmrBody { bits, .. } => {
                    bits.push(b0);
                    bits.push(b1);
                    if bits.len() >= 360 {
                        is_done = true;
                    }
                }
                _ => {}
            }
            if is_done {
                let cap = std::mem::replace(&mut self.capture24, ActiveFrameCapture::None);
                self.finish_captured_frame(cap, DmrSlotFilter::Auto, mute_encrypted);
            }
            return;
        }

        if !eye_open {
            return;
        }
        let shifter = self.shifters24[ph];
        if let Some((_, inv)) = match_4fsk_sync(shifter, DPMR_FS1_24 as u64, 24, 1) {
            self.locked_phase24 = ph;
            self.capture24 = ActiveFrameCapture::DpmrBody {
                inverted: inv,
                bits: Vec::with_capacity(360),
            };
            return;
        }
        if let Some((_, inv)) = match_4fsk_sync(shifter, NXDN_FSW_20 as u64, 20, 0) {
            self.locked_phase24 = ph;
            self.capture24 = ActiveFrameCapture::NxdnBody {
                is_9600: false,
                inverted: inv,
                bits: Vec::with_capacity(364),
            };
        }
    }

    fn finish_captured_frame(
        &mut self,
        cap: ActiveFrameCapture,
        dmr_slot_filter: DmrSlotFilter,
        mute_encrypted: bool,
    ) {
        match cap {
            ActiveFrameCapture::DmrRightHalf {
                kind,
                inverted,
                slot,
                mut prefix156,
                right_bits,
            } => {
                prefix156.extend_from_slice(&right_bits[..108]);
                fix_4fsk_bits_polarity(&mut prefix156, inverted);
                let mut burst = [0u8; 264];
                burst.copy_from_slice(&prefix156[..264]);

                self.current_dmr_slot = slot;
                if !dmr_slot_filter.matches_slot(slot) {
                    return;
                }

                if kind.is_voice() {
                    self.mark_synced(
                        DetectedDvProtocol::Dmr,
                        &format!("DMR TS{slot} CC{}", self.current_dmr_cc),
                        "AMBE+2",
                    );

                    // Check if this is Frame A (has Voice Sync) or superframe Frame B..F (has EMB + 32-bit LC)
                    let mut center48 = 0u64;
                    for i in 0..48 {
                        center48 = (center48 << 1) | (burst[108 + i] as u64);
                    }
                    let is_sync_frame_a = detect_dmr_sync48(center48, 4).is_some();
                    if is_sync_frame_a {
                        let stride = if matches!(kind, DmrSyncKind::BsVoice) {
                            576
                        } else {
                            288
                        };
                        self.dmr_super = DmrSuperframeTracker {
                            active: true,
                            inverted,
                            slot,
                            stride_bits: stride,
                            bits_until_center: stride - 108, // remaining until next burst's bit 156!
                            burst_index: 1,
                            emb_lc_bits: Vec::with_capacity(128),
                        };
                    } else if self.dmr_super.active {
                        // EMB field: bits [108..116) + [148..156), Embedded LC fragment: bits [116..148)
                        let cc = (burst[108] << 3)
                            | (burst[109] << 2)
                            | (burst[110] << 1)
                            | burst[111];
                        let pi = burst[112] != 0;
                        let lcss = (burst[113] << 1) | burst[114];
                        self.current_dmr_cc = cc;
                        if pi {
                            self.snapshot.encrypted = true;
                        }
                        self.snapshot.mode_badge = format!("DMR TS{slot} CC{cc}");
                        self.snapshot.channel_meta = format!("Slot {slot} · Color Code {cc}");

                        if lcss == 1 {
                            self.dmr_super.emb_lc_bits.clear();
                        }
                        if lcss != 0 && self.dmr_super.emb_lc_bits.len() < 128 {
                            self.dmr_super.emb_lc_bits.extend_from_slice(&burst[116..148]);
                            if self.dmr_super.emb_lc_bits.len() == 128 {
                                let mut arr = [0u8; 128];
                                arr.copy_from_slice(&self.dmr_super.emb_lc_bits);
                                if let Some(lc) = decode_dmr_embedded_lc_128(&arr) {
                                    self.apply_dmr_lc(&lc, slot);
                                }
                            }
                        }

                        if self.dmr_super.burst_index < 5 {
                            self.dmr_super.burst_index += 1;
                            self.dmr_super.bits_until_center = self.dmr_super.stride_bits - 108;
                        } else {
                            self.dmr_super.active = false;
                        }
                    }

                    let frames = extract_dmr_voice_frames(&burst);
                    for f72 in &frames {
                        let (pcm8k, errs) = self.vocoder.decode_ambe_plus2_72(f72);
                        self.snapshot.last_ber_percent =
                            0.8 * self.snapshot.last_ber_percent + 0.2 * ((errs as f32 / 47.0) * 100.0);
                        self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                    }
                    self.maybe_record_call_log();
                } else {
                    // DMR Data Burst (Voice LC Header, Terminator with LC, CSBK, Idle)
                    let (cc, dtype) = decode_dmr_slot_type(&burst);
                    self.current_dmr_cc = cc;
                    // dtype 9 = Idle burst on repeater downlink -> update CC/TS silently without opening audio
                    if dtype == 1 || dtype == 2 {
                        self.mark_synced(
                            DetectedDvProtocol::Dmr,
                            &format!("DMR TS{slot} CC{cc}"),
                            "AMBE+2",
                        );
                        self.snapshot.channel_meta = format!("Slot {slot} · Color Code {cc}");
                        if let Some(lc) = decode_dmr_bptc_196_96_lc(&burst) {
                            self.apply_dmr_lc(&lc, slot);
                        }
                        if dtype == 1 {
                            // Voice LC Header is immediately followed on this slot (stride 576 or 288) by Voice Burst A
                            self.active_call_logged = false;
                            self.maybe_record_call_log();
                        } else if dtype == 2 {
                            // Terminator with LC
                            self.dmr_super.active = false;
                            self.sync_hold_samples = 4800;
                        }
                    }
                }
            }

            ActiveFrameCapture::YsfBody { inverted, mut bits } => {
                let mut frame = [0u8; 960];
                for i in 0..40 {
                    frame[i] = ((YSF_SYNC_40 >> (39 - i)) & 1) as u8;
                }
                fix_4fsk_bits_polarity(&mut bits, inverted);
                frame[40..960].copy_from_slice(&bits[..920]);

                let Some(fich) = decode_ysf_fich(&frame[40..240]) else {
                    return;
                };
                let voc_name = if fich.data_type == 3 { "IMBE" } else { "AMBE+2" };
                self.mark_synced(DetectedDvProtocol::C4fmYsf, fich.mode_badge(), voc_name);
                self.snapshot.channel_meta = format!("DG-ID {:02}", fich.dg_id);
                if self.snapshot.target_label.is_empty() {
                    self.snapshot.target_label = format!("DG-ID {:02}", fich.dg_id);
                }

                if fich.frame_indicator == 2 {
                    // YSF Terminator frame
                    self.sync_hold_samples = 4800;
                    return;
                }

                if fich.frame_indicator == 1 {
                    match fich.data_type {
                        2 => {
                            let subframes = extract_ysf_dn_voice_subframes(&frame);
                            for b49 in &subframes {
                                let pcm8k = self.vocoder.decode_ambe_plus2_49(b49, 0);
                                self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                            }
                        }
                        3 => {
                            for sf in 0..5 {
                                let mut b144 = [0u8; 144];
                                b144.copy_from_slice(&frame[240 + sf * 144..240 + (sf + 1) * 144]);
                                let (pcm8k, _) = self.vocoder.decode_imbe_144(&b144);
                                self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                            }
                        }
                        0 => {
                            for sf in 0..5 {
                                let mut b72 = [0u8; 72];
                                b72.copy_from_slice(&frame[240 + sf * 144..240 + sf * 144 + 72]);
                                let (pcm8k, _) = self.vocoder.decode_ambe_plus2_72(&b72);
                                self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                            }
                        }
                        _ => {}
                    }
                    self.maybe_record_call_log();
                }
            }

            ActiveFrameCapture::P25Body {
                inverted,
                mut bits,
                nac,
                duid,
                ..
            } => {
                fix_4fsk_bits_polarity(&mut bits, inverted);
                let duid_lbl = match duid {
                    0x0 => "P25 HDU",
                    0x3 | 0xF => "P25 TDU",
                    0x5 => "P25 LDU1",
                    0x7 => "P25 TSBK",
                    0xA => "P25 LDU2",
                    _ => "P25 C4FM",
                };
                self.mark_synced(DetectedDvProtocol::P25, duid_lbl, "IMBE");
                self.snapshot.channel_meta = format!("NAC 0x{nac:03X}");
                if self.snapshot.target_label.is_empty() {
                    self.snapshot.target_label = format!("NAC {nac:03X}");
                }

                if matches!(duid, 0x3 | 0xF) {
                    self.sync_hold_samples = 4800;
                    return;
                }

                if matches!(duid, 0x5 | 0xA) {
                    let clean = strip_p25_status_symbols(&bits, 1660);
                    // 9 IMBE 144-bit voice frames sit inside LDU1/LDU2 starting after 64-bit NID:
                    // Voice 1..9 interspersed with 40-bit LC/ES hexwords after frames 2..8
                    let mut cursor = 64usize;
                    for vf_idx in 0..9 {
                        if cursor + 144 <= clean.len() {
                            let mut imbe = [0u8; 144];
                            imbe.copy_from_slice(&clean[cursor..cursor + 144]);
                            let (pcm8k, errs) = self.vocoder.decode_imbe_144(&imbe);
                            self.snapshot.last_ber_percent =
                                0.85 * self.snapshot.last_ber_percent + 0.15 * (errs as f32);
                            self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                            cursor += 144;
                            if (1..=6).contains(&vf_idx) {
                                cursor += 40; // skip 4 x 10-bit Hamming LC/ES words
                            } else if vf_idx == 7 {
                                cursor += 32; // LSD (Low Speed Data)
                            }
                        }
                    }
                    self.maybe_record_call_log();
                }
            }

            ActiveFrameCapture::M17Body {
                is_lsf,
                inverted,
                mut bits,
            } => {
                fix_4fsk_bits_polarity(&mut bits, inverted);
                let mut payload = [0u8; 368];
                payload.copy_from_slice(&bits[..368]);

                if is_lsf {
                    let Some(lsf) = decode_m17_lsf(&payload) else {
                        return;
                    };
                    let voc = if lsf.is_codec2_3200 {
                        "Codec2 3200"
                    } else {
                        "Codec2 1600"
                    };
                    self.mark_synced(
                        DetectedDvProtocol::M17,
                        &format!("M17 CAN {}", lsf.can),
                        voc,
                    );
                    self.snapshot.encrypted = lsf.encrypted;
                    if !lsf.src.is_empty() {
                        self.snapshot.source_label = lsf.src;
                    }
                    if !lsf.dst.is_empty() {
                        self.snapshot.target_label = lsf.dst;
                    }
                    self.snapshot.channel_meta = format!("CAN {} · {voc}", lsf.can);
                    self.active_call_logged = false;
                    self.maybe_record_call_log();
                } else {
                    self.mark_synced(DetectedDvProtocol::M17, "M17 STREAM", "Codec2 3200");
                    let (_fn_num, eot, frames) = decode_m17_stream_frame(&payload);
                    for c2 in &frames {
                        let pcm8k = self.vocoder.decode_m17_codec2_64(c2);
                        self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                    }
                    self.maybe_record_call_log();
                    if eot {
                        self.sync_hold_samples = 4800;
                    }
                }
            }

            ActiveFrameCapture::NxdnBody {
                is_9600,
                inverted,
                mut bits,
            } => {
                fix_4fsk_bits_polarity(&mut bits, inverted);
                let lich = bits.get(0..8).map(|s| {
                    s.iter().fold(0u8, |a, &b| (a << 1) | (b & 1))
                }).unwrap_or(0);
                let ran = bits.get(16..22).map(|s| {
                    s.iter().fold(0u8, |a, &b| (a << 1) | (b & 1))
                }).unwrap_or(0);
                let badge = if is_9600 { "NXDN96" } else { "NXDN48" };
                self.mark_synced(DetectedDvProtocol::Nxdn, badge, "AMBE+2");
                self.snapshot.channel_meta = format!("RAN {ran} · LICH 0x{lich:02X}");

                // Last 4 x 72 = 288 bits of the 364-bit NXDN RDCH/RTCH body carry 4 x 20ms AMBE+2 frames
                if bits.len() >= 364 {
                    let v_base = bits.len() - 288;
                    for k in 0..4 {
                        let mut f72 = [0u8; 72];
                        f72.copy_from_slice(&bits[v_base + k * 72..v_base + (k + 1) * 72]);
                        let (pcm8k, _) = self.vocoder.decode_ambe_plus2_72(&f72);
                        self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                    }
                    self.maybe_record_call_log();
                }
            }

            ActiveFrameCapture::DpmrBody { inverted, mut bits } => {
                fix_4fsk_bits_polarity(&mut bits, inverted);
                self.mark_synced(DetectedDvProtocol::Dpmr, "dPMR 446", "AMBE+2");
                if bits.len() >= 288 {
                    for k in 0..4 {
                        let mut f72 = [0u8; 72];
                        f72.copy_from_slice(&bits[k * 72..(k + 1) * 72]);
                        let (pcm8k, _) = self.vocoder.decode_ambe_plus2_72(&f72);
                        self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                    }
                    self.maybe_record_call_log();
                }
            }

            ActiveFrameCapture::None => {}
        }
    }

    fn step_dstar_bit(&mut self, raw_bit: u8, mute_encrypted: bool) {
        match self.dstar.mode {
            DStarStateMode::Searching => {
                let s = self.dstar.shifter24;
                // 1) Radio Header 24-bit sync (normal or inverted)
                if (s ^ DSTAR_HEADER_SYNC_24).count_ones() <= 1
                    || ((s ^ 0x00FF_FFFF) ^ DSTAR_HEADER_SYNC_24).count_ones() <= 1
                {
                    self.dstar.inverted =
                        ((s ^ 0x00FF_FFFF) ^ DSTAR_HEADER_SYNC_24).count_ones() <= 1;
                    self.dstar.mode = DStarStateMode::ReadingHeader660;
                    self.dstar.buf.clear();
                    return;
                }
                // 2) Mid-stream 24-bit Voice Superframe Sync (preceded by 72 voice bits!)
                let match_norm = (s ^ DSTAR_VOICE_SYNC_AIR_24).count_ones() <= 1
                    || (s ^ DSTAR_VOICE_SYNC_STD_24).count_ones() <= 1;
                let s_inv = s ^ 0x00FF_FFFF;
                let match_inv = (s_inv ^ DSTAR_VOICE_SYNC_AIR_24).count_ones() <= 1
                    || (s_inv ^ DSTAR_VOICE_SYNC_STD_24).count_ones() <= 1;
                if match_norm || match_inv {
                    self.dstar.inverted = match_inv && !match_norm;
                    self.dstar.mode = DStarStateMode::StreamingVoice96;
                    self.dstar.buf.clear();
                    self.dstar.frame_in_super = 1;
                    self.dstar.missed_syncs = 0;
                    self.mark_synced(DetectedDvProtocol::DStar, "D-STAR DV", "AMBE");
                }
            }

            DStarStateMode::ReadingHeader660 => {
                let b = (raw_bit & 1) ^ u8::from(self.dstar.inverted);
                self.dstar.buf.push(b);
                if self.dstar.buf.len() >= 660 {
                    if let Some(hdr) = decode_dstar_radio_header(&self.dstar.buf) {
                        self.mark_synced(DetectedDvProtocol::DStar, "D-STAR DV", "AMBE");
                        self.snapshot.source_label = if hdr.my_suffix.is_empty() {
                            hdr.my
                        } else {
                            format!("{}/{}", hdr.my, hdr.my_suffix)
                        };
                        self.snapshot.target_label = hdr.ur;
                        if !hdr.rpt1.is_empty() {
                            self.snapshot.channel_meta = if hdr.rpt2.is_empty() {
                                format!("RPT {}", hdr.rpt1)
                            } else {
                                format!("{} -> {}", hdr.rpt1, hdr.rpt2)
                            };
                        }
                        self.active_call_logged = false;
                        self.maybe_record_call_log();
                        self.dstar.mode = DStarStateMode::StreamingVoice96;
                        self.dstar.buf.clear();
                        self.dstar.frame_in_super = 0; // First voice frame right after header carries sync!
                        self.dstar.missed_syncs = 0;
                    } else {
                        self.dstar.mode = DStarStateMode::Searching;
                        self.dstar.buf.clear();
                    }
                }
            }

            DStarStateMode::StreamingVoice96 => {
                let b = (raw_bit & 1) ^ u8::from(self.dstar.inverted);
                self.dstar.buf.push(b);
                if self.dstar.buf.len() >= 96 {
                    let mut v72 = [0u8; 72];
                    let mut sd24 = [0u8; 24];
                    v72.copy_from_slice(&self.dstar.buf[0..72]);
                    sd24.copy_from_slice(&self.dstar.buf[72..96]);
                    self.dstar.buf.clear();

                    let mut sd_word = 0u32;
                    for &sb in &sd24 {
                        sd_word = (sd_word << 1) | (sb as u32);
                    }
                    // End-of-transmission check (`0x555555` / `0xAAAAAA`)
                    if (sd_word ^ DSTAR_EOT_24).count_ones() <= 1
                        || (sd_word ^ 0xAA_AAAA).count_ones() <= 1
                    {
                        self.dstar.mode = DStarStateMode::Searching;
                        self.sync_hold_samples = 4800;
                        return;
                    }

                    if self.dstar.frame_in_super == 0 {
                        let sync_ok = (sd_word ^ DSTAR_VOICE_SYNC_AIR_24).count_ones() <= 4
                            || (sd_word ^ DSTAR_VOICE_SYNC_STD_24).count_ones() <= 4;
                        if sync_ok {
                            self.dstar.missed_syncs = 0;
                        } else {
                            self.dstar.missed_syncs += 1;
                            if self.dstar.missed_syncs >= 3 {
                                self.dstar.mode = DStarStateMode::Searching;
                                return;
                            }
                        }
                    } else {
                        let sd3 = decode_dstar_slow_data_3bytes(&sd24);
                        // Slow-data 20-byte text message pairs: odd frame has header `0x40..0x43` + 2 chars,
                        // next even frame has 3 chars -> 5 chars per block x 4 blocks = 20-char message!
                        if (self.dstar.frame_in_super & 1) == 1 && (sd3[0] & 0xF0) == 0x40 {
                            let blk = (sd3[0] & 0x03) as usize;
                            self.dstar.sd_text_slots[blk][0] = sd3[1];
                            self.dstar.sd_text_slots[blk][1] = sd3[2];
                            self.dstar.sd_text_mask |= 1 << (blk * 2);
                        } else if (self.dstar.frame_in_super & 1) == 0 {
                            for blk in 0..4 {
                                if (self.dstar.sd_text_mask & (1 << (blk * 2))) != 0
                                    && (self.dstar.sd_text_mask & (1 << (blk * 2 + 1))) == 0
                                {
                                    self.dstar.sd_text_slots[blk][2] = sd3[0];
                                    self.dstar.sd_text_slots[blk][3] = sd3[1];
                                    self.dstar.sd_text_slots[blk][4] = sd3[2];
                                    self.dstar.sd_text_mask |= 1 << (blk * 2 + 1);
                                    break;
                                }
                            }
                            if self.dstar.sd_text_mask != 0 {
                                let mut txt = String::with_capacity(20);
                                for blk in 0..4 {
                                    if (self.dstar.sd_text_mask & (0b11 << (blk * 2))) == (0b11 << (blk * 2))
                                    {
                                        for &ch in &self.dstar.sd_text_slots[blk] {
                                            if (0x20..=0x7E).contains(&ch) {
                                                txt.push(ch as char);
                                            }
                                        }
                                    }
                                }
                                let trimmed = txt.trim();
                                if !trimmed.is_empty() {
                                    self.snapshot.text_message = trimmed.to_string();
                                }
                            }
                        }
                    }

                    self.mark_synced(DetectedDvProtocol::DStar, "D-STAR DV", "AMBE");
                    let (pcm8k, errs) = self.vocoder.decode_dstar_ambe_72(&v72);
                    self.snapshot.last_ber_percent =
                        0.85 * self.snapshot.last_ber_percent + 0.15 * ((errs as f32 / 48.0) * 100.0);
                    self.enqueue_synthesized_8k(&pcm8k, mute_encrypted);
                    self.maybe_record_call_log();

                    self.dstar.frame_in_super = (self.dstar.frame_in_super + 1) % 21;
                }
            }
        }
    }

    fn apply_dmr_lc(&mut self, lc: &DmrLinkControl, slot: u8) {
        self.snapshot.encrypted = lc.pf_encrypted || lc.service_encrypted;
        if lc.source_id > 0 {
            self.snapshot.source_label = format!("{}", lc.source_id);
        }
        if lc.target_id > 0 {
            self.snapshot.target_label = if lc.is_private_call {
                format!("ID {}", lc.target_id)
            } else {
                format!("TG {}", lc.target_id)
            };
        }
        let call_kind = if lc.emergency {
            "EMERG"
        } else if lc.is_private_call {
            "Private"
        } else {
            "Group"
        };
        self.snapshot.channel_meta =
            format!("TS{slot} · CC{} · {call_kind}", self.current_dmr_cc);
    }

    fn mark_synced(&mut self, proto: DetectedDvProtocol, badge: &str, vocoder_name: &str) {
        if self.snapshot.active_protocol != Some(proto) {
            self.snapshot.source_label.clear();
            self.snapshot.target_label.clear();
            self.snapshot.text_message.clear();
            self.snapshot.encrypted = false;
            self.active_call_logged = false;
        }
        self.snapshot.synced = true;
        self.snapshot.active_protocol = Some(proto);
        self.snapshot.mode_badge = badge.to_string();
        self.snapshot.vocoder_badge = vocoder_name.to_string();
        self.snapshot.sync_frames_decoded = self.snapshot.sync_frames_decoded.saturating_add(1);
        self.sync_hold_samples = 33_600; // 700 ms holdover
    }

    fn enqueue_synthesized_8k(&mut self, pcm_8k: &[f32; 160], mute_encrypted: bool) {
        self.snapshot.voice_frames_decoded = self.snapshot.voice_frames_decoded.saturating_add(1);
        if self.snapshot.encrypted && mute_encrypted {
            self.pcm48_queue.extend(std::iter::repeat_n(0.0, 960));
            return;
        }
        self.pcm48_scratch.clear();
        self.vocoder.upsample_8k_to_48k(pcm_8k, &mut self.pcm48_scratch);
        self.pcm48_queue.extend(self.pcm48_scratch.iter().copied());
    }

    fn maybe_record_call_log(&mut self) {
        let Some(proto) = self.snapshot.active_protocol else {
            return;
        };
        if self.active_call_logged {
            if let Some(front) = self.snapshot.recent_calls.front_mut() {
                if front.protocol == proto {
                    if !self.snapshot.source_label.is_empty() {
                        front.source = self.snapshot.source_label.clone();
                    }
                    if !self.snapshot.target_label.is_empty() {
                        front.target = self.snapshot.target_label.clone();
                    }
                    if !self.snapshot.channel_meta.is_empty() {
                        front.extra = self.snapshot.channel_meta.clone();
                    }
                    front.encrypted = self.snapshot.encrypted;
                    front.voice_frames = front.voice_frames.saturating_add(1);
                }
            }
            return;
        }
        self.active_call_logged = true;
        let entry = DvCallLogEntry {
            protocol: proto,
            mode_detail: self.snapshot.mode_badge.clone(),
            source: if self.snapshot.source_label.is_empty() {
                "—".to_string()
            } else {
                self.snapshot.source_label.clone()
            },
            target: if self.snapshot.target_label.is_empty() {
                "—".to_string()
            } else {
                self.snapshot.target_label.clone()
            },
            extra: self.snapshot.channel_meta.clone(),
            encrypted: self.snapshot.encrypted,
            voice_frames: 1,
        };
        if self.snapshot.recent_calls.len() >= 24 {
            self.snapshot.recent_calls.pop_back();
        }
        self.snapshot.recent_calls.push_front(entry);
    }

    /// Injects a genuine modulated 4-FSK / GMSK RF test burst of `proto` through the full
    /// matched-filter + symbol-timing + frame-sync + vocoder pipeline, returning synthesized
    /// `48 000 Hz` speech audio samples so the user hears and sees live decoding immediately.
    pub fn run_self_test_burst(&mut self, proto: DvProtocolFilter) -> Vec<f32> {
        // Start each test burst from a clean matched-filter & timing state while keeping call history
        self.rrc_hist = [0.0; 21];
        self.rrc_pos = 0;
        self.resamp_phase = 0.0;
        self.resamp_prev = 0.0;
        self.afc_offset_state_hz = 0.0;
        self.sample_idx_48k = 0;
        self.prev_centered_hz = 0.0;
        self.current_dmr_cc = 1;
        self.current_dmr_slot = 2;
        self.snapshot.source_label.clear();
        self.snapshot.target_label.clear();
        self.snapshot.text_message.clear();
        self.snapshot.encrypted = false;
        self.reset_tracking();

        let disc_48k = match proto {
            DvProtocolFilter::Auto | DvProtocolFilter::Dmr => {
                build_test_dmr_disc_48k(2_317_001, 231, 2, 1)
            }
            DvProtocolFilter::C4fmYsf => build_test_ysf_disc_48k(0),
            DvProtocolFilter::DStar => build_test_dstar_disc_48k(),
            DvProtocolFilter::M17 => build_test_m17_disc_48k("OM7TEK", "CQCQCQ", 0),
            DvProtocolFilter::P25 => {
                // Build P25 HDU/LDU1 test burst (`NAC 0x293`, `DUID 0x5 = LDU1`)
                let mut bits = Vec::with_capacity(2048);
                for i in (0..48).rev() {
                    bits.push(((P25_SYNC_48 >> i) & 1) as u8);
                }
                let nid_top16: u16 = (0x293 << 4) | 0x05;
                let mut clean_body = vec![0u8; 1700];
                for i in 0..16 {
                    clean_body[i] = ((nid_top16 >> (15 - i)) & 1) as u8;
                }
                // Insert status symbol dibit (0, 0) every 35 clean dibits (after initial 11 dibits post-sync)
                let mut raw_after = Vec::with_capacity(1800);
                let mut sym_idx = 24usize;
                let mut c_idx = 0usize;
                while c_idx + 1 < clean_body.len() {
                    if (sym_idx + 1) % 36 == 0 {
                        raw_after.push(0);
                        raw_after.push(0);
                    } else {
                        raw_after.push(clean_body[c_idx]);
                        raw_after.push(clean_body[c_idx + 1]);
                        c_idx += 2;
                    }
                    sym_idx += 1;
                }
                bits.extend_from_slice(&raw_after);
                modulate_4fsk_disc_48k(&bits, 10, 600.0)
            }
            DvProtocolFilter::NxdnDpmr => {
                let mut bits = Vec::with_capacity(512);
                for i in (0..20).rev() {
                    bits.push(((NXDN_FSW_20 >> i) & 1) as u8);
                }
                bits.resize(20 + 76, 0);
                let v = encode_test_ambe_plus2_72(46, 25, 1, 42);
                for _ in 0..4 {
                    bits.extend_from_slice(&v);
                }
                modulate_4fsk_disc_48k(&bits, 20, 350.0)
            }
        };

        let mut out_audio = Vec::with_capacity(disc_48k.len());
        for &hz in &disc_48k {
            let s = self.process_if_sample(
                hz,
                0.0,
                48_000.0,
                proto,
                DmrSlotFilter::Auto,
                false,
                true,
                true,
            );
            out_audio.push(s);
        }
        // Drain any remaining synthesized speech queued in FIFO
        while let Some(s) = self.pcm48_queue.pop_front() {
            out_audio.push(s);
        }
        out_audio
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_dmr_header_lc_and_synthesizes_ambe2_voice_from_4fsk_rf() {
        let mut dv = DigitalVoiceDecoder::default();
        let audio = dv.run_self_test_burst(DvProtocolFilter::Dmr);
        assert!(dv.snapshot.synced);
        assert_eq!(dv.snapshot.active_protocol, Some(DetectedDvProtocol::Dmr));
        assert_eq!(dv.snapshot.source_label, "2317001");
        assert_eq!(dv.snapshot.target_label, "TG 231");
        assert!(
            dv.snapshot.voice_frames_decoded >= 9,
            "expected >=9 DMR AMBE+2 frames, got {}",
            dv.snapshot.voice_frames_decoded
        );
        let peak = audio.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
        assert!(peak > 0.03, "expected audible synthesized DMR speech, peak={peak}");
    }

    #[test]
    fn decodes_ysf_c4fm_dstar_m17_p25_and_nxdn_end_to_end() {
        // 1. C4FM / YSF DN
        let mut dv_ysf = DigitalVoiceDecoder::default();
        let pcm_ysf = dv_ysf.run_self_test_burst(DvProtocolFilter::C4fmYsf);
        assert_eq!(
            dv_ysf.snapshot.active_protocol,
            Some(DetectedDvProtocol::C4fmYsf)
        );
        assert_eq!(dv_ysf.snapshot.mode_badge, "C4FM DN");
        assert!(dv_ysf.snapshot.voice_frames_decoded >= 5);
        assert!(pcm_ysf.iter().any(|&s| s.abs() > 0.02));

        // 2. D-STAR 4800 bps GMSK + 20-char Slow-Data text
        let mut dv_ds = DigitalVoiceDecoder::default();
        let pcm_ds = dv_ds.run_self_test_burst(DvProtocolFilter::DStar);
        assert_eq!(
            dv_ds.snapshot.active_protocol,
            Some(DetectedDvProtocol::DStar)
        );
        assert_eq!(dv_ds.snapshot.text_message, "TekkSDR D-STAR Ready");
        assert!(dv_ds.snapshot.voice_frames_decoded >= 6);
        assert!(pcm_ds.iter().any(|&s| s.abs() > 0.02));

        // 3. M17 Open Digital Voice (Base-40 callsigns + Codec2 3200)
        let mut dv_m17 = DigitalVoiceDecoder::default();
        let pcm_m17 = dv_m17.run_self_test_burst(DvProtocolFilter::M17);
        assert_eq!(
            dv_m17.snapshot.active_protocol,
            Some(DetectedDvProtocol::M17)
        );
        assert_eq!(dv_m17.snapshot.source_label, "OM7TEK");
        assert_eq!(dv_m17.snapshot.target_label, "ALL");
        assert!(dv_m17.snapshot.voice_frames_decoded >= 4);
        assert!(pcm_m17.iter().any(|&s| s.abs() > 0.02));

        // 4. APCO P25 Phase 1 (NAC 0x293 + LDU1 IMBE)
        let mut dv_p25 = DigitalVoiceDecoder::default();
        let _ = dv_p25.run_self_test_burst(DvProtocolFilter::P25);
        assert_eq!(
            dv_p25.snapshot.active_protocol,
            Some(DetectedDvProtocol::P25)
        );
        assert_eq!(dv_p25.snapshot.channel_meta, "NAC 0x293");
        assert!(dv_p25.snapshot.voice_frames_decoded >= 6);

        // 5. NXDN48 (2400 sym/s 4-FSK)
        let mut dv_nx = DigitalVoiceDecoder::default();
        let pcm_nx = dv_nx.run_self_test_burst(DvProtocolFilter::NxdnDpmr);
        assert_eq!(
            dv_nx.snapshot.active_protocol,
            Some(DetectedDvProtocol::Nxdn)
        );
        assert!(dv_nx.snapshot.voice_frames_decoded >= 4);
        assert!(pcm_nx.iter().any(|&s| s.abs() > 0.02));
    }
}
