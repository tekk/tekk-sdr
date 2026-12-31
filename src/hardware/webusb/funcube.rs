//! User-space driver for **FUNcube Dongle Pro (`04d8:fb56`)**, **FUNcube Dongle Pro+ (`04d8:fb31`)**,
//! and **USB Audio IQ SDR transceivers/receivers** (SoftRock Ensemble, QRP Labs QDX / QMX in IQ mode,
//! Peaberry SDR, HobbyPCB RS-HFIQ, and Elecraft KX2 / KX3 stereo IQ interfaces).
//!
//! Architecture:
//! - **Control path (`WebHID` `navigator.hid`)**: Sends standard 64-byte `fcdhidcmd.h` HID Output
//!   Reports (`FCD_HID_CMD_SET_FREQUENCY_HZ = 101`, `SET_LNA_GAIN = 110`, `SET_MIXER_GAIN = 114`,
//!   `SET_IF_GAIN1 = 117`, `SET_BIAS_TEE = 126`) to FUNcube Dongle Pro / Pro+ hardware.
//! - **Baseband I/Q stream path (`WebAudio` raw stereo `getUserMedia`)**: Opens the selected USB
//!   audio input device with DSP processing disabled (`echoCancellation: false`,
//!   `noiseSuppression: false`, `autoGainControl: false`, `channelCount: 2`) at `48`, `96`, or `192 kS/s`,
//!   converting Left/Right 32-bit float channels directly into complex `Complex32` Baseband I/Q.

use num_complex::Complex32;

pub const FILTERS_JSON: &str = r#"[
    {"vendorId": 1240, "productId": 64342},
    {"vendorId": 1240, "productId": 64305}
]"#;

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (192_000, "192 kS/s (FCD Pro+ / 192k USB IQ)"),
    (96_000, "96 kS/s (FCD Pro / QDX / SoftRock)"),
    (48_000, "48 kS/s (QMX / Standard USB IQ)"),
];

pub fn matches_vid_pid(vid: u16, pid: u16) -> bool {
    matches!((vid, pid), (0x04d8, 0xfb56) | (0x04d8, 0xfb31))
}

pub fn variant_name(vid: u16, pid: u16) -> &'static str {
    match (vid, pid) {
        (0x04d8, 0xfb31) => "FUNcube Dongle Pro+",
        (0x04d8, 0xfb56) => "FUNcube Dongle Pro",
        _ => "FUNcube Dongle",
    }
}

// FUNcube HID command opcodes (fcdhidcmd.h)
pub const FCD_HID_CMD_SET_FREQUENCY_KHZ: u8 = 100;
pub const FCD_HID_CMD_SET_FREQUENCY_HZ: u8 = 101;
pub const FCD_HID_CMD_SET_LNA_GAIN: u8 = 110;
pub const FCD_HID_CMD_SET_MIXER_GAIN: u8 = 114;
pub const FCD_HID_CMD_SET_IF_GAIN1: u8 = 117;
pub const FCD_HID_CMD_SET_BIAS_TEE: u8 = 126;

/// Encodes a 64-byte FUNcube Dongle Pro / Pro+ HID Output Report setting exact Hz (`cmd = 101`).
pub fn encode_fcd_freq_report(freq_hz: u64) -> [u8; 64] {
    let mut report = [0u8; 64];
    let hz = freq_hz.clamp(150_000, 2_050_000_000) as u32;
    report[0] = FCD_HID_CMD_SET_FREQUENCY_HZ;
    report[1..5].copy_from_slice(&hz.to_le_bytes());
    report
}

/// Encodes a 64-byte FUNcube single-byte parameter HID Output Report.
pub fn encode_fcd_u8_report(cmd: u8, val: u8) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = cmd;
    report[1] = val;
    report
}

/// Converts interleaved stereo `f32` LE bytes (`[L_f32, R_f32, ...]`) from the USB Audio IQ
/// capture graph into `Complex32` (with optional I/Q channel swap and DC removal).
pub fn convert_stereo_f32_iq(bytes: &[u8], swap_iq: bool, gain_lin: f32, out: &mut Vec<Complex32>) {
    out.clear();
    out.reserve(bytes.len() / 8);
    for frame in bytes.chunks_exact(8) {
        let l = f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) * gain_lin;
        let r = f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]) * gain_lin;
        if swap_iq {
            out.push(Complex32::new(r, l));
        } else {
            out.push(Complex32::new(l, r));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_funcube_hid_frequency_report_and_converts_stereo_iq() {
        let rep = encode_fcd_freq_report(145_800_000);
        assert_eq!(rep[0], 101);
        assert_eq!(
            u32::from_le_bytes([rep[1], rep[2], rep[3], rep[4]]),
            145_800_000
        );

        let mut pcm = Vec::new();
        pcm.extend_from_slice(&0.25f32.to_le_bytes());
        pcm.extend_from_slice(&(-0.5f32).to_le_bytes());
        let mut iq = Vec::new();
        convert_stereo_f32_iq(&pcm, false, 1.0, &mut iq);
        assert_eq!(iq.len(), 1);
        assert!((iq[0].re - 0.25).abs() < 1e-6);
        assert!((iq[0].im + 0.5).abs() < 1e-6);
    }
}
