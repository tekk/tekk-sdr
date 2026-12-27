//! USRP / UHD (Ettus USRP & MicroPhase ANTSDR E200/E310) WebSocket stream client.
//! Connects to `/ws/usrp` gateway (or custom UHD WS endpoint), exchanging JSON control
//! commands (`open`, `tune`, `gain`) and receiving binary little-endian `CS16` IQ frames.

use num_complex::Complex32;
use serde::{Deserialize, Serialize};

pub const DEFAULT_USRP_IP: &str = "192.168.5.10";

pub const SAMPLE_RATES: &[(u32, &str)] = &[
    (500_000, "0.50 MS/s"),
    (1_000_000, "1.00 MS/s"),
    (2_000_000, "2.00 MS/s"),
    (2_400_000, "2.40 MS/s"),
    (4_000_000, "4.00 MS/s"),
    (8_000_000, "8.00 MS/s"),
    (10_000_000, "10.00 MS/s"),
    (16_000_000, "16.00 MS/s"),
];

pub const ANTENNAS: &[&str] = &["RX2", "TX/RX"];

#[derive(Debug, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum UsrpClientCommand<'a> {
    Open {
        host: &'a str,
        args: &'a str,
        freq: u64,
        rate: u32,
        gain: f32,
        agc: bool,
        antenna: &'a str,
        channel: usize,
    },
    Tune {
        freq: u64,
    },
    Gain {
        gain: f32,
        agc: bool,
        antenna: &'a str,
    },
}

#[derive(Debug, Deserialize)]
pub struct UsrpServerEvent {
    #[serde(rename = "type")]
    pub event_type: String,
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub rate: u32,
    #[serde(default)]
    pub message: String,
}

pub fn encode_open(
    host: &str,
    args: &str,
    freq: u64,
    rate: u32,
    gain: f32,
    agc: bool,
    antenna: &str,
    channel: usize,
) -> Vec<u8> {
    serde_json::to_vec(&UsrpClientCommand::Open {
        host,
        args,
        freq,
        rate,
        gain,
        agc,
        antenna,
        channel,
    })
    .unwrap_or_default()
}

pub fn encode_tune(freq: u64) -> Vec<u8> {
    serde_json::to_vec(&UsrpClientCommand::Tune { freq }).unwrap_or_default()
}

pub fn encode_gain<'a>(gain: f32, agc: bool, antenna: &'a str) -> Vec<u8> {
    serde_json::to_vec(&UsrpClientCommand::Gain { gain, agc, antenna }).unwrap_or_default()
}

pub enum UsrpFrame {
    Event(UsrpServerEvent),
    Iq(Vec<Complex32>),
}

/// Parses either a JSON status/error frame (starting with `{`) or a binary `CS16` (`int16` LE I/Q) frame.
pub fn parse_usrp_ws_frame(bytes: &[u8]) -> Option<UsrpFrame> {
    if bytes.is_empty() {
        return None;
    }
    if bytes[0] == b'{' && bytes.last().copied() == Some(b'}') {
        if let Ok(ev) = serde_json::from_slice::<UsrpServerEvent>(bytes) {
            return Some(UsrpFrame::Event(ev));
        }
    }

    let pairs = bytes.len() / 4;
    if pairs == 0 {
        return None;
    }
    let mut iq = Vec::with_capacity(pairs);
    let scale = 1.0 / 32768.0f32;
    for c in bytes.chunks_exact(4) {
        let i = i16::from_le_bytes([c[0], c[1]]) as f32 * scale;
        let q = i16::from_le_bytes([c[2], c[3]]) as f32 * scale;
        iq.push(Complex32::new(i, q));
    }
    Some(UsrpFrame::Iq(iq))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usrp_json_event_and_cs16_iq() {
        let json = br#"{"type":"info","device":"ANTSDR-E200","rate":2000000,"message":"Streaming"}"#;
        match parse_usrp_ws_frame(json) {
            Some(UsrpFrame::Event(ev)) => {
                assert_eq!(ev.event_type, "info");
                assert_eq!(ev.device, "ANTSDR-E200");
                assert_eq!(ev.rate, 2_000_000);
            }
            _ => panic!("expected UsrpFrame::Event"),
        }

        let mut bin = Vec::new();
        bin.extend_from_slice(&16384i16.to_le_bytes());
        bin.extend_from_slice(&(-16384i16).to_le_bytes());
        match parse_usrp_ws_frame(&bin) {
            Some(UsrpFrame::Iq(iq)) => {
                assert_eq!(iq.len(), 1);
                assert!((iq[0].re - 0.5).abs() < 1e-3);
            }
            _ => panic!("expected UsrpFrame::Iq"),
        }
    }
}
