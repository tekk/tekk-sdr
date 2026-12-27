//! `rtl_tcp` binary wire protocol parser & command encoder (default TCP/WS port 1234).

use num_complex::Complex32;

pub const DEFAULT_PORT: u16 = 1234;

pub const CMD_SET_FREQ: u8 = 0x01;
pub const CMD_SET_SAMPLE_RATE: u8 = 0x02;
pub const CMD_SET_GAIN_MODE: u8 = 0x03;
pub const CMD_SET_GAIN: u8 = 0x04;
pub const CMD_SET_FREQ_CORRECTION: u8 = 0x05;
pub const CMD_SET_AGC_MODE: u8 = 0x08;
pub const CMD_SET_DIRECT_SAMPLING: u8 = 0x09;
pub const CMD_SET_OFFSET_TUNING: u8 = 0x0a;
pub const CMD_SET_BIAS_TEE: u8 = 0x0e;

#[inline]
pub fn encode_command(cmd: u8, param: u32) -> [u8; 5] {
    let be = param.to_be_bytes();
    [cmd, be[0], be[1], be[2], be[3]]
}

pub fn encode_initial_setup(
    freq_hz: u64,
    sample_rate: u32,
    auto_gain: bool,
    rtl_agc: bool,
    gain_tenths_db: i32,
    ppm: i32,
    direct_sampling: u8,
    offset_tuning: bool,
    bias_tee: bool,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(45);
    out.extend_from_slice(&encode_command(CMD_SET_SAMPLE_RATE, sample_rate));
    out.extend_from_slice(&encode_command(CMD_SET_FREQ, freq_hz as u32));
    out.extend_from_slice(&encode_command(
        CMD_SET_FREQ_CORRECTION,
        ppm as i32 as u32,
    ));
    out.extend_from_slice(&encode_command(
        CMD_SET_DIRECT_SAMPLING,
        direct_sampling as u32,
    ));
    out.extend_from_slice(&encode_command(
        CMD_SET_OFFSET_TUNING,
        if offset_tuning { 1 } else { 0 },
    ));
    out.extend_from_slice(&encode_command(
        CMD_SET_AGC_MODE,
        if rtl_agc { 1 } else { 0 },
    ));
    out.extend_from_slice(&encode_command(
        CMD_SET_GAIN_MODE,
        if auto_gain { 0 } else { 1 },
    ));
    if !auto_gain {
        out.extend_from_slice(&encode_command(
            CMD_SET_GAIN,
            gain_tenths_db.max(0) as u32,
        ));
    }
    out.extend_from_slice(&encode_command(
        CMD_SET_BIAS_TEE,
        if bias_tee { 1 } else { 0 },
    ));
    out
}

pub fn tuner_name(tuner_type: u32) -> &'static str {
    match tuner_type {
        1 => "E4000",
        2 => "FC0012",
        3 => "FC0013",
        4 => "FC2580",
        5 => "R820T/R820T2",
        6 => "R828D",
        _ => "Generic RTL2832U",
    }
}

/// Stateful stream parser that handles the 12-byte `RTL0` handshake header and preserves
/// any trailing odd byte across TCP/WebSocket chunks so I/Q channels never swap.
#[derive(Debug, Default)]
pub struct RtlTcpStreamParser {
    header_checked: bool,
    header_buf: Vec<u8>,
    leftover_i: Option<u8>,
    pub detected_tuner: Option<(&'static str, u32)>,
}

impl RtlTcpStreamParser {
    pub fn ingest(&mut self, mut data: &[u8], out_iq: &mut Vec<Complex32>) {
        out_iq.clear();
        if data.is_empty() {
            return;
        }

        if !self.header_checked {
            let need = 12usize.saturating_sub(self.header_buf.len());
            let take = need.min(data.len());
            self.header_buf.extend_from_slice(&data[..take]);
            data = &data[take..];

            if self.header_buf.len() < 12 {
                return;
            }
            self.header_checked = true;

            if &self.header_buf[0..4] == b"RTL0" {
                let t_type = u32::from_be_bytes([
                    self.header_buf[4],
                    self.header_buf[5],
                    self.header_buf[6],
                    self.header_buf[7],
                ]);
                let g_cnt = u32::from_be_bytes([
                    self.header_buf[8],
                    self.header_buf[9],
                    self.header_buf[10],
                    self.header_buf[11],
                ]);
                self.detected_tuner = Some((tuner_name(t_type), g_cnt));
                self.header_buf.clear();
            } else {
                // Server omitted RTL0 magic (raw u8 IQ stream): replay those 12 bytes as IQ
                let hdr = std::mem::take(&mut self.header_buf);
                self.push_u8_stream(&hdr, out_iq);
            }
        }

        self.push_u8_stream(data, out_iq);
    }

    fn push_u8_stream(&mut self, mut bytes: &[u8], out_iq: &mut Vec<Complex32>) {
        if bytes.is_empty() {
            return;
        }
        let scale = 1.0 / 127.5f32;
        out_iq.reserve(bytes.len() / 2 + 1);

        if let Some(prev_i) = self.leftover_i.take() {
            let q = bytes[0];
            out_iq.push(Complex32::new(
                (prev_i as f32 - 127.5) * scale,
                (q as f32 - 127.5) * scale,
            ));
            bytes = &bytes[1..];
        }

        let pairs = bytes.chunks_exact(2);
        let rem = pairs.remainder();
        for pair in pairs {
            out_iq.push(Complex32::new(
                (pair[0] as f32 - 127.5) * scale,
                (pair[1] as f32 - 127.5) * scale,
            ));
        }
        if let Some(&last_i) = rem.first() {
            self.leftover_i = Some(last_i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtl_tcp_parser_handles_split_header_and_odd_chunks() {
        let mut parser = RtlTcpStreamParser::default();
        let mut iq = Vec::new();

        // Send first 6 bytes of RTL0 header
        parser.ingest(b"RTL0\x00\x00", &mut iq);
        assert!(iq.is_empty());

        // Send remaining 6 header bytes + 3 IQ bytes (1 pair + 1 odd byte)
        parser.ingest(&[0x00, 0x05, 0x00, 0x00, 0x00, 29, 255, 0, 200], &mut iq);
        assert_eq!(parser.detected_tuner, Some(("R820T/R820T2", 29)));
        assert_eq!(iq.len(), 1);
        assert!(iq[0].re > 0.99 && iq[0].im < -0.99);

        // Next chunk begins with Q partner for leftover I=200
        parser.ingest(&[55], &mut iq);
        assert_eq!(iq.len(), 1);
        assert!(iq[0].re > 0.5 && iq[0].im < -0.5);
    }
}
