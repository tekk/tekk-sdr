use num_complex::Complex32;
use serde::{Deserialize, Serialize};

pub const DEFAULT_WS_IQ_URL: &str = "ws://192.168.1.50:8080/iq";

pub const WS_SAMPLE_RATES: &[(u32, &str)] = &[
    (250_000, "0.25 MS/s"),
    (500_000, "0.50 MS/s"),
    (1_000_000, "1.00 MS/s"),
    (1_536_000, "1.536 MS/s"),
    (2_000_000, "2.00 MS/s"),
    (2_400_000, "2.40 MS/s"),
    (3_000_000, "3.00 MS/s"),
    (6_000_000, "6.00 MS/s"),
    (10_000_000, "10.00 MS/s"),
];

/// Binary complex I/Q sample formats supported over browser-native `WebSocket` (`ws://` / `wss://`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WsIqFormat {
    #[default]
    Cs16Le,
    Cu8,
    Cs8,
    Cf32Le,
}

impl WsIqFormat {
    pub const ALL: [WsIqFormat; 4] = [
        WsIqFormat::Cs16Le,
        WsIqFormat::Cu8,
        WsIqFormat::Cs8,
        WsIqFormat::Cf32Le,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WsIqFormat::Cs16Le => "CS16 (int16 LE)",
            WsIqFormat::Cu8 => "CU8 (uint8)",
            WsIqFormat::Cs8 => "CS8 (int8)",
            WsIqFormat::Cf32Le => "CF32 (float32 LE)",
        }
    }

    pub fn bytes_per_complex_sample(self) -> usize {
        match self {
            WsIqFormat::Cu8 | WsIqFormat::Cs8 => 2,
            WsIqFormat::Cs16Le => 4,
            WsIqFormat::Cf32Le => 8,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum WsControlCommand {
    Open { freq: u64, sample_rate: u32 },
    Tune { freq: u64 },
}

pub fn encode_ws_open_json(freq_hz: u64, sample_rate_hz: u32) -> String {
    serde_json::to_string(&WsControlCommand::Open {
        freq: freq_hz,
        sample_rate: sample_rate_hz,
    })
    .unwrap_or_default()
}

pub fn encode_ws_tune_json(freq_hz: u64) -> String {
    serde_json::to_string(&WsControlCommand::Tune { freq: freq_hz }).unwrap_or_default()
}

#[derive(Debug, Deserialize)]
pub struct WsServerEvent {
    #[serde(rename = "type", default)]
    pub event_type: String,
    #[serde(default)]
    pub rate: u32,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default)]
    pub message: String,
}

pub enum WsStreamEvent {
    Info { rate_hz: Option<u32>, message: String },
    Error(String),
}

/// Stateful WebSocket binary I/Q parser that preserves alignment across arbitrary frame sizes
/// and recognizes optional JSON metadata/error messages.
#[derive(Default)]
pub struct WsIqStreamParser {
    carry: Vec<u8>,
}

impl WsIqStreamParser {
    pub fn ingest(
        &mut self,
        bytes: &[u8],
        format: WsIqFormat,
        out: &mut Vec<Complex32>,
    ) -> Option<WsStreamEvent> {
        if bytes.is_empty() {
            return None;
        }
        if self.carry.is_empty()
            && bytes.len() <= 2048
            && bytes[0] == b'{'
            && bytes.last().copied() == Some(b'}')
        {
            if let Ok(ev) = serde_json::from_slice::<WsServerEvent>(bytes) {
                if !ev.event_type.is_empty() || !ev.message.is_empty() {
                    if ev.event_type == "error" {
                        return Some(WsStreamEvent::Error(if ev.message.is_empty() {
                            "Remote WebSocket SDR reported an error".into()
                        } else {
                            ev.message
                        }));
                    }
                    let rate = if ev.rate > 0 {
                        Some(ev.rate)
                    } else if ev.sample_rate > 0 {
                        Some(ev.sample_rate)
                    } else {
                        None
                    };
                    return Some(WsStreamEvent::Info {
                        rate_hz: rate,
                        message: ev.message,
                    });
                }
            }
        }

        let stride = format.bytes_per_complex_sample();
        let buf: &[u8];
        let mut combined = Vec::new();
        if self.carry.is_empty() {
            buf = bytes;
        } else {
            combined.reserve(self.carry.len() + bytes.len());
            combined.extend_from_slice(&self.carry);
            combined.extend_from_slice(bytes);
            self.carry.clear();
            buf = &combined;
        }

        let usable_len = (buf.len() / stride) * stride;
        let usable = &buf[..usable_len];
        if usable_len < buf.len() {
            self.carry.extend_from_slice(&buf[usable_len..]);
        }

        out.reserve(usable_len / stride);
        match format {
            WsIqFormat::Cu8 => {
                let scale = 1.0 / 127.5f32;
                for c in usable.chunks_exact(2) {
                    let i = (c[0] as f32 - 127.5) * scale;
                    let q = (c[1] as f32 - 127.5) * scale;
                    out.push(Complex32::new(i, q));
                }
            }
            WsIqFormat::Cs8 => {
                let scale = 1.0 / 128.0f32;
                for c in usable.chunks_exact(2) {
                    let i = (c[0] as i8) as f32 * scale;
                    let q = (c[1] as i8) as f32 * scale;
                    out.push(Complex32::new(i, q));
                }
            }
            WsIqFormat::Cs16Le => {
                let scale = 1.0 / 32768.0f32;
                for c in usable.chunks_exact(4) {
                    let i = i16::from_le_bytes([c[0], c[1]]) as f32 * scale;
                    let q = i16::from_le_bytes([c[2], c[3]]) as f32 * scale;
                    out.push(Complex32::new(i, q));
                }
            }
            WsIqFormat::Cf32Le => {
                for c in usable.chunks_exact(8) {
                    let i = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                    let q = f32::from_le_bytes([c[4], c[5], c[6], c[7]]);
                    if i.is_finite() && q.is_finite() {
                        out.push(Complex32::new(i.clamp(-4.0, 4.0), q.clamp(-4.0, 4.0)));
                    }
                }
            }
        }
        None
    }
}

/// Address space classification matching Chrome's Local Network Access (LNA) lattice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AddressSpaceKind {
    Loopback,
    Local,
    Public,
}

/// Browser permission state for Chrome's `local-network` / `loopback-network` LNA prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LocalNetworkPermState {
    #[default]
    Unknown,
    Prompt,
    Granted,
    Denied,
    NotRequired,
}

impl LocalNetworkPermState {
    pub fn from_js_str(s: &str) -> Self {
        match s.trim() {
            "granted" => Self::Granted,
            "prompt" => Self::Prompt,
            "denied" => Self::Denied,
            "not_required" => Self::NotRequired,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LnaPermissionSnapshot {
    #[serde(default)]
    pub origin_space: String,
    #[serde(default)]
    pub local_network: String,
    #[serde(default)]
    pub loopback_network: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConnectedSocketInfo {
    pub id: u32,
    pub transport: String,
}

/// Strips optional `ws://` / `wss://` / `http://` / `https://` scheme, path, and `:port`
/// so address-space classifiers receive a clean IP or hostname.
pub fn extract_bare_host(input: &str) -> String {
    let mut s = input.trim();
    for prefix in ["ws://", "wss://", "http://", "https://"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
            break;
        }
    }
    if let Some((before_slash, _)) = s.split_once('/') {
        s = before_slash;
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((ipv6, _)) = rest.split_once(']') {
            return ipv6.trim().to_string();
        }
    }
    if s.matches(':').count() == 1 {
        if let Some((h, _port)) = s.split_once(':') {
            return h.trim().to_string();
        }
    }
    s.trim().to_string()
}

/// Extracts an explicit `:port` from a URL or `host:port` string if present.
pub fn extract_port_or_default(input: &str, default_port: u16) -> u16 {
    let mut s = input.trim();
    let mut scheme_default = default_port;
    if let Some(rest) = s.strip_prefix("wss://").or_else(|| s.strip_prefix("https://")) {
        s = rest;
        scheme_default = 443;
    } else if let Some(rest) = s.strip_prefix("ws://").or_else(|| s.strip_prefix("http://")) {
        s = rest;
        scheme_default = 80;
    }
    if let Some((before_slash, _)) = s.split_once('/') {
        s = before_slash;
    }
    if let Some(rest) = s.strip_prefix('[') {
        if let Some((_, after_bracket)) = rest.split_once(']') {
            if let Some(p_str) = after_bracket.strip_prefix(':') {
                if let Ok(p) = p_str.trim().parse::<u16>() {
                    if p > 0 {
                        return p;
                    }
                }
            }
            return scheme_default;
        }
    }
    if s.matches(':').count() == 1 {
        if let Some((_h, p_str)) = s.split_once(':') {
            if let Ok(p) = p_str.trim().parse::<u16>() {
                if p > 0 {
                    return p;
                }
            }
        }
    }
    scheme_default
}

/// Classifies a target host into Chrome's Local Network Access address spaces (`Loopback`, `Local`, `Public`).
pub fn classify_host_space(input: &str) -> AddressSpaceKind {
    let host = extract_bare_host(input).to_ascii_lowercase();
    let host = host.trim_end_matches('.');
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host == "::1"
        || host == "0:0:0:0:0:0:0:1"
    {
        return AddressSpaceKind::Loopback;
    }

    let parts: Vec<u8> = host
        .split('.')
        .filter_map(|p| p.parse::<u8>().ok())
        .collect();
    if parts.len() == 4 && host.split('.').count() == 4 {
        return match (parts[0], parts[1]) {
            (127, _) => AddressSpaceKind::Loopback,
            (10, _) => AddressSpaceKind::Local,
            (192, 168) => AddressSpaceKind::Local,
            (172, b) if (16..=31).contains(&b) => AddressSpaceKind::Local,
            (169, 254) => AddressSpaceKind::Local,
            (100, b) if (64..=127).contains(&b) => AddressSpaceKind::Local,
            _ => AddressSpaceKind::Public,
        };
    }

    if host.contains(':') {
        if host.starts_with("fc")
            || host.starts_with("fd")
            || host.starts_with("fe8")
            || host.starts_with("fe9")
            || host.starts_with("fea")
            || host.starts_with("feb")
        {
            return AddressSpaceKind::Local;
        }
        return AddressSpaceKind::Public;
    }

    if !host.contains('.')
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".home")
        || host.ends_with(".home.arpa")
        || host.ends_with(".internal")
        || host.ends_with(".intranet")
    {
        return AddressSpaceKind::Local;
    }

    AddressSpaceKind::Public
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_lna_address_spaces_and_parses_ws_iq_frames() {
        assert_eq!(
            extract_bare_host("ws://192.168.1.50:8080/iq"),
            "192.168.1.50"
        );
        assert_eq!(
            extract_port_or_default("ws://192.168.1.50:8080/iq", 80),
            8080
        );
        assert_eq!(classify_host_space("ws://127.0.0.1:8080/iq"), AddressSpaceKind::Loopback);
        assert_eq!(classify_host_space("ws://192.168.1.50:8080/iq"), AddressSpaceKind::Local);
        assert_eq!(classify_host_space("ws://sdr.local:8080/iq"), AddressSpaceKind::Local);
        assert_eq!(classify_host_space("wss://sdr.om7tek.com/iq"), AddressSpaceKind::Public);

        // Verify split-chunk CS16 I/Q parsing and JSON control event handling
        let mut parser = WsIqStreamParser::default();
        let mut out = Vec::new();
        let info = br#"{"type":"info","rate":2400000,"message":"WebSocket IQ live"}"#;
        match parser.ingest(info, WsIqFormat::Cs16Le, &mut out) {
            Some(WsStreamEvent::Info { rate_hz, message }) => {
                assert_eq!(rate_hz, Some(2_400_000));
                assert_eq!(message, "WebSocket IQ live");
            }
            _ => panic!("expected WsStreamEvent::Info"),
        }
        assert!(out.is_empty());

        let mut raw = Vec::new();
        raw.extend_from_slice(&16384i16.to_le_bytes());
        raw.extend_from_slice(&(-16384i16).to_le_bytes());
        // Feed split across 3 bytes + 1 byte
        assert!(parser.ingest(&raw[..3], WsIqFormat::Cs16Le, &mut out).is_none());
        assert_eq!(out.len(), 0);
        assert!(parser.ingest(&raw[3..], WsIqFormat::Cs16Le, &mut out).is_none());
        assert_eq!(out.len(), 1);
        assert!((out[0].re - 0.5).abs() < 1e-3);
        assert!((out[0].im + 0.5).abs() < 1e-3);
    }
}
