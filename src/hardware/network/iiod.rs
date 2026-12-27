//! ADALM-Pluto / `libiio` (`iiod`, default port 30431) network protocol client & stream state machine.

use num_complex::Complex32;

use crate::hardware::webusb::plutosdr::{build_iiod_writeattr, convert_ad9361_i16_iq};

pub const DEFAULT_PORT: u16 = 30431;
pub const READBUF_CHUNK_BYTES: usize = 65_536;

pub fn build_initial_iiod_batch(
    freq_hz: u64,
    sample_rate_hz: u32,
    auto_gain: bool,
    gain_db: i32,
) -> (Vec<u8>, usize) {
    let mut batch = Vec::with_capacity(512);
    let mut expected_replies = 0usize;

    let lo = freq_hz.clamp(70_000_000, 6_000_000_000);
    let sr = sample_rate_hz.clamp(521_000, 20_000_000);
    let bw = ((sr as u64 * 85) / 100).clamp(200_000, 20_000_000);

    batch.extend_from_slice(&build_iiod_writeattr(
        "ad9361-phy",
        "OUTPUT altvoltage0",
        "frequency",
        &lo.to_string(),
    ));
    expected_replies += 1;

    batch.extend_from_slice(&build_iiod_writeattr(
        "ad9361-phy",
        "INPUT voltage0",
        "sampling_frequency",
        &sr.to_string(),
    ));
    expected_replies += 1;

    batch.extend_from_slice(&build_iiod_writeattr(
        "ad9361-phy",
        "INPUT voltage0",
        "rf_bandwidth",
        &bw.to_string(),
    ));
    expected_replies += 1;

    let mode = if auto_gain { "slow_attack" } else { "manual" };
    batch.extend_from_slice(&build_iiod_writeattr(
        "ad9361-phy",
        "INPUT voltage0",
        "gain_control_mode",
        mode,
    ));
    expected_replies += 1;

    if !auto_gain {
        batch.extend_from_slice(&build_iiod_writeattr(
            "ad9361-phy",
            "INPUT voltage0",
            "hardwaregain",
            &gain_db.clamp(-3, 71).to_string(),
        ));
        expected_replies += 1;
    }

    // Open 16384-sample RX DMA ring with voltage0_i (bit 0) + voltage0_q (bit 1) = mask 00000003
    batch.extend_from_slice(b"OPEN cf-ad9361-lpc 16384 00000003\r\n");
    expected_replies += 1;

    (batch, expected_replies)
}

pub fn build_readbuf_cmd() -> Vec<u8> {
    format!("READBUF cf-ad9361-lpc {}\r\n", READBUF_CHUNK_BYTES).into_bytes()
}

/// Parses pipelined `iiod` integer reply lines and `READBUF` binary blocks across arbitrary TCP/WS chunks.
pub struct IiodStreamParser {
    rx_buf: Vec<u8>,
    pub pending_cmd_acks: usize,
    reading_payload_bytes: Option<usize>,
    expecting_mask_line: bool,
}

impl IiodStreamParser {
    pub fn new(initial_cmd_acks: usize) -> Self {
        Self {
            rx_buf: Vec::with_capacity(READBUF_CHUNK_BYTES * 2),
            pending_cmd_acks: initial_cmd_acks,
            reading_payload_bytes: None,
            expecting_mask_line: false,
        }
    }

    /// Returns `(decoded_iq_chunks, need_next_readbuf_request)`.
    pub fn ingest(&mut self, data: &[u8]) -> (Vec<Vec<Complex32>>, bool) {
        self.rx_buf.extend_from_slice(data);
        let mut out_chunks = Vec::new();
        let mut request_next = false;

        loop {
            if let Some(expected_len) = self.reading_payload_bytes {
                if self.expecting_mask_line {
                    // Check if an 8-digit hex channel mask line precedes the binary payload
                    if self.rx_buf.len() < 10 {
                        break;
                    }
                    if let Some(nl) = self.rx_buf.iter().take(12).position(|&b| b == b'\n') {
                        let line = &self.rx_buf[..nl];
                        if line
                            .iter()
                            .all(|b| b.is_ascii_hexdigit() || *b == b'\r')
                            && !line.is_empty()
                        {
                            self.rx_buf.drain(..=nl);
                        }
                    }
                    self.expecting_mask_line = false;
                }

                if self.rx_buf.len() < expected_len {
                    break;
                }
                let mut iq = Vec::new();
                convert_ad9361_i16_iq(&self.rx_buf[..expected_len], &mut iq);
                self.rx_buf.drain(..expected_len);
                self.reading_payload_bytes = None;
                if !iq.is_empty() {
                    out_chunks.push(iq);
                }
                request_next = true;
                continue;
            }

            let Some(nl_pos) = self.rx_buf.iter().position(|&b| b == b'\n') else {
                break;
            };
            let line_str = std::str::from_utf8(&self.rx_buf[..nl_pos])
                .unwrap_or("")
                .trim()
                .to_string();
            self.rx_buf.drain(..=nl_pos);

            if self.pending_cmd_acks > 0 {
                self.pending_cmd_acks -= 1;
                if self.pending_cmd_acks == 0 {
                    request_next = true;
                }
                continue;
            }

            if let Ok(len_val) = line_str.parse::<isize>() {
                if len_val > 0 {
                    self.reading_payload_bytes = Some(len_val as usize);
                    self.expecting_mask_line = true;
                } else {
                    request_next = true;
                }
            }
        }

        (out_chunks, request_next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iiod_parser_consumes_acks_and_readbuf_frame() {
        let (_batch, acks) = build_initial_iiod_batch(100_100_000, 2_400_000, true, 40);
        let mut parser = IiodStreamParser::new(acks);

        for _ in 0..acks - 1 {
            let (chunks, req) = parser.ingest(b"0\n");
            assert!(chunks.is_empty());
            assert!(!req);
        }
        let (chunks, req) = parser.ingest(b"0\n");
        assert!(chunks.is_empty());
        assert!(req, "should request first READBUF after final init ack");

        let mut frame = b"8\n00000003\n".to_vec();
        frame.extend_from_slice(&1024i16.to_le_bytes());
        frame.extend_from_slice(&(-1024i16).to_le_bytes());
        frame.extend_from_slice(&512i16.to_le_bytes());
        frame.extend_from_slice(&(-512i16).to_le_bytes());

        let (chunks, req2) = parser.ingest(&frame);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), 2);
        assert!(req2);
    }
}
