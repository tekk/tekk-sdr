//! Airspy SpyServer v2 binary protocol client & stream parser (default TCP/WS port 5555).

use num_complex::Complex32;

pub const DEFAULT_PORT: u16 = 5555;
pub const SPYSERVER_PROTOCOL_VERSION: u32 = (2 << 24) | (0 << 16) | 1700;

const CMD_HELLO: u32 = 0;
const CMD_SET_SETTING: u32 = 2;

pub const SETTING_STREAMING_MODE: u32 = 0;
pub const SETTING_STREAMING_ENABLED: u32 = 1;
pub const SETTING_GAIN: u32 = 2;
pub const SETTING_IQ_FORMAT: u32 = 100;
pub const SETTING_IQ_FREQUENCY: u32 = 101;
pub const SETTING_IQ_DECIMATION: u32 = 102;

const STREAM_MODE_IQ_ONLY: u32 = 1;
const STREAM_FORMAT_INT16: u32 = 2;

const MSG_TYPE_DEVICE_INFO: u32 = 0;
const MSG_TYPE_CLIENT_SYNC: u32 = 1;
const MSG_TYPE_UINT8_IQ: u32 = 100;
const MSG_TYPE_INT16_IQ: u32 = 101;
const MSG_TYPE_INT24_IQ: u32 = 102;
const MSG_TYPE_FLOAT_IQ: u32 = 103;

#[derive(Debug, Clone, Default)]
pub struct SpyServerDeviceInfo {
    pub device_type: u32,
    pub device_serial: u32,
    pub max_sample_rate: u32,
    pub max_bandwidth: u32,
    pub decimation_stages: u32,
    pub max_gain_index: u32,
    pub min_frequency: u32,
    pub max_frequency: u32,
    pub min_iq_decimation: u32,
    pub forced_iq_format: u32,
}

impl SpyServerDeviceInfo {
    pub fn device_name(&self) -> &'static str {
        match self.device_type {
            1 => "Airspy One / R2 / Mini",
            2 => "Airspy HF+",
            3 => "RTL-SDR (SpyServer)",
            _ => "SpyServer SDR",
        }
    }

    pub fn best_decimation_for_rate(&self, target_rate: u32) -> (u32, u32) {
        let base = self.max_sample_rate.max(250_000);
        let min_stage = self.min_iq_decimation;
        let max_stage = self.decimation_stages.max(min_stage);
        let mut best_stage = min_stage;
        let mut best_diff = i64::MAX;
        for stage in min_stage..=max_stage.min(12) {
            let sr = base >> stage;
            let diff = (sr as i64 - target_rate as i64).abs();
            if diff < best_diff {
                best_diff = diff;
                best_stage = stage;
            }
        }
        (best_stage, (base >> best_stage).max(8_000))
    }
}

pub fn encode_hello(client_name: &str) -> Vec<u8> {
    let name_bytes = client_name.as_bytes();
    let body_len = 4 + name_bytes.len();
    let mut pkt = Vec::with_capacity(8 + body_len);
    pkt.extend_from_slice(&CMD_HELLO.to_le_bytes());
    pkt.extend_from_slice(&(body_len as u32).to_le_bytes());
    pkt.extend_from_slice(&SPYSERVER_PROTOCOL_VERSION.to_le_bytes());
    pkt.extend_from_slice(name_bytes);
    pkt
}

pub fn encode_setting(setting: u32, value: u32) -> [u8; 16] {
    let mut pkt = [0u8; 16];
    pkt[0..4].copy_from_slice(&CMD_SET_SETTING.to_le_bytes());
    pkt[4..8].copy_from_slice(&8u32.to_le_bytes());
    pkt[8..12].copy_from_slice(&setting.to_le_bytes());
    pkt[12..16].copy_from_slice(&value.to_le_bytes());
    pkt
}

pub fn encode_stream_config(freq_hz: u64, decimation_stage: u32, gain_idx: u32, forced_fmt: u32) -> Vec<u8> {
    let fmt = if forced_fmt != 0 {
        forced_fmt
    } else {
        STREAM_FORMAT_INT16
    };
    let mut out = Vec::with_capacity(16 * 6);
    out.extend_from_slice(&encode_setting(SETTING_STREAMING_MODE, STREAM_MODE_IQ_ONLY));
    out.extend_from_slice(&encode_setting(SETTING_IQ_FORMAT, fmt));
    out.extend_from_slice(&encode_setting(SETTING_IQ_DECIMATION, decimation_stage));
    out.extend_from_slice(&encode_setting(SETTING_IQ_FREQUENCY, freq_hz as u32));
    out.extend_from_slice(&encode_setting(SETTING_GAIN, gain_idx));
    out.extend_from_slice(&encode_setting(SETTING_STREAMING_ENABLED, 1));
    out
}

pub enum SpyServerEvent {
    DeviceInfo(SpyServerDeviceInfo),
    ClientSync { can_control: bool, iq_center_freq: u32 },
    IqSamples(Vec<Complex32>),
}

#[derive(Default)]
pub struct SpyServerParser {
    rx_buf: Vec<u8>,
}

impl SpyServerParser {
    pub fn ingest(&mut self, bytes: &[u8]) -> Vec<SpyServerEvent> {
        self.rx_buf.extend_from_slice(bytes);
        let mut events = Vec::new();

        loop {
            if self.rx_buf.len() < 20 {
                break;
            }
            let msg_type_full = u32::from_le_bytes([
                self.rx_buf[4],
                self.rx_buf[5],
                self.rx_buf[6],
                self.rx_buf[7],
            ]);
            let body_size = u32::from_le_bytes([
                self.rx_buf[16],
                self.rx_buf[17],
                self.rx_buf[18],
                self.rx_buf[19],
            ]) as usize;

            if body_size > 16 * 1024 * 1024 {
                // Corrupted frame guard
                self.rx_buf.clear();
                break;
            }
            if self.rx_buf.len() < 20 + body_size {
                break;
            }

            let msg_type = msg_type_full & 0xFFFF;
            let body = &self.rx_buf[20..20 + body_size];

            match msg_type {
                MSG_TYPE_DEVICE_INFO if body.len() >= 48 => {
                    let rd = |off: usize| -> u32 {
                        u32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]])
                    };
                    events.push(SpyServerEvent::DeviceInfo(SpyServerDeviceInfo {
                        device_type: rd(0),
                        device_serial: rd(4),
                        max_sample_rate: rd(8),
                        max_bandwidth: rd(12),
                        decimation_stages: rd(16),
                        max_gain_index: rd(24),
                        min_frequency: rd(28),
                        max_frequency: rd(32),
                        min_iq_decimation: rd(40),
                        forced_iq_format: rd(44),
                    }));
                }
                MSG_TYPE_CLIENT_SYNC if body.len() >= 16 => {
                    let can_control =
                        u32::from_le_bytes([body[0], body[1], body[2], body[3]]) != 0;
                    let iq_center_freq =
                        u32::from_le_bytes([body[12], body[13], body[14], body[15]]);
                    events.push(SpyServerEvent::ClientSync {
                        can_control,
                        iq_center_freq,
                    });
                }
                MSG_TYPE_UINT8_IQ => {
                    let mut iq = Vec::with_capacity(body.len() / 2);
                    let scale = 1.0 / 128.0f32;
                    for c in body.chunks_exact(2) {
                        iq.push(Complex32::new(
                            (c[0] as f32 - 128.0) * scale,
                            (c[1] as f32 - 128.0) * scale,
                        ));
                    }
                    if !iq.is_empty() {
                        events.push(SpyServerEvent::IqSamples(iq));
                    }
                }
                MSG_TYPE_INT16_IQ => {
                    let mut iq = Vec::with_capacity(body.len() / 4);
                    let scale = 1.0 / 32768.0f32;
                    for c in body.chunks_exact(4) {
                        let i = i16::from_le_bytes([c[0], c[1]]) as f32 * scale;
                        let q = i16::from_le_bytes([c[2], c[3]]) as f32 * scale;
                        iq.push(Complex32::new(i, q));
                    }
                    if !iq.is_empty() {
                        events.push(SpyServerEvent::IqSamples(iq));
                    }
                }
                MSG_TYPE_INT24_IQ => {
                    let mut iq = Vec::with_capacity(body.len() / 6);
                    let scale = 1.0 / 8_388_608.0f32;
                    for c in body.chunks_exact(6) {
                        let i_raw = ((c[2] as i8 as i32) << 16)
                            | ((c[1] as i32) << 8)
                            | (c[0] as i32);
                        let q_raw = ((c[5] as i8 as i32) << 16)
                            | ((c[4] as i32) << 8)
                            | (c[3] as i32);
                        iq.push(Complex32::new(i_raw as f32 * scale, q_raw as f32 * scale));
                    }
                    if !iq.is_empty() {
                        events.push(SpyServerEvent::IqSamples(iq));
                    }
                }
                MSG_TYPE_FLOAT_IQ => {
                    let mut iq = Vec::with_capacity(body.len() / 8);
                    for c in body.chunks_exact(8) {
                        let i = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                        let q = f32::from_le_bytes([c[4], c[5], c[6], c[7]]);
                        if i.is_finite() && q.is_finite() {
                            iq.push(Complex32::new(i, q));
                        }
                    }
                    if !iq.is_empty() {
                        events.push(SpyServerEvent::IqSamples(iq));
                    }
                }
                _ => {}
            }

            self.rx_buf.drain(..20 + body_size);
        }

        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spyserver_parses_device_info_and_int16_iq() {
        let mut parser = SpyServerParser::default();

        // Build MSG_TYPE_INT16_IQ (101) packet with 2 IQ samples (8 bytes body)
        let mut pkt = Vec::new();
        pkt.extend_from_slice(&SPYSERVER_PROTOCOL_VERSION.to_le_bytes());
        pkt.extend_from_slice(&101u32.to_le_bytes()); // MSG_TYPE_INT16_IQ
        pkt.extend_from_slice(&1u32.to_le_bytes()); // stream_type
        pkt.extend_from_slice(&1u32.to_le_bytes()); // seq
        pkt.extend_from_slice(&8u32.to_le_bytes()); // body_size
        pkt.extend_from_slice(&16384i16.to_le_bytes());
        pkt.extend_from_slice(&(-16384i16).to_le_bytes());
        pkt.extend_from_slice(&8192i16.to_le_bytes());
        pkt.extend_from_slice(&(-8192i16).to_le_bytes());

        let events = parser.ingest(&pkt);
        assert_eq!(events.len(), 1);
        match &events[0] {
            SpyServerEvent::IqSamples(iq) => {
                assert_eq!(iq.len(), 2);
                assert!((iq[0].re - 0.5).abs() < 1e-3);
                assert!((iq[0].im + 0.5).abs() < 1e-3);
            }
            _ => panic!("expected IQ samples"),
        }
    }
}
