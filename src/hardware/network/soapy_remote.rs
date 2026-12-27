//! SoapySDR Remote (`SoapySDRServer`, default port 55132) RPC framing & IQ stream parser.
//! Supports standard `SOAP` (`0x534F4150`) big-endian RPC stream frames as well as raw CS16/CF32
//! WebSocket IQ stream frames from SoapySDR WebSocket forwarders.

use num_complex::Complex32;

pub const DEFAULT_PORT: u16 = 55132;
pub const SOAPY_HEADER_MAGIC: u32 = 0x534f_4150; // "SOAP"

// SoapyRemote RPC call types
const RPC_FIND_DEVICES: u32 = 1;
const RPC_MAKE_DEVICE: u32 = 2;
const RPC_SET_SAMPLE_RATE: u32 = 30;
const RPC_SET_FREQUENCY: u32 = 34;
const RPC_SET_GAIN_MODE: u32 = 24;
const RPC_SET_GAIN: u32 = 26;
const RPC_SETUP_STREAM_BY_TCP: u32 = 11;
const RPC_ACTIVATE_STREAM: u32 = 14;

// SoapyRPCPacker XDR tags
const TAG_STRING: u8 = 5;
const TAG_FLOAT64: u8 = 4;
const TAG_INT64: u8 = 3;
const TAG_BOOL: u8 = 1;

fn pack_string(buf: &mut Vec<u8>, s: &str) {
    buf.push(TAG_STRING);
    let b = s.as_bytes();
    buf.extend_from_slice(&(b.len() as u32).to_be_bytes());
    buf.extend_from_slice(b);
}

fn pack_f64(buf: &mut Vec<u8>, v: f64) {
    buf.push(TAG_FLOAT64);
    buf.extend_from_slice(&v.to_be_bytes());
}

fn pack_i64(buf: &mut Vec<u8>, v: i64) {
    buf.push(TAG_INT64);
    buf.extend_from_slice(&v.to_be_bytes());
}

fn pack_bool(buf: &mut Vec<u8>, v: bool) {
    buf.push(TAG_BOOL);
    buf.push(if v { 1 } else { 0 });
}

pub fn wrap_soap_packet(rpc_call_id: u32, payload: &[u8]) -> Vec<u8> {
    let total_len = (12 + payload.len()) as u32;
    let mut pkt = Vec::with_capacity(total_len as usize);
    pkt.extend_from_slice(&SOAPY_HEADER_MAGIC.to_be_bytes());
    pkt.extend_from_slice(&rpc_call_id.to_be_bytes());
    pkt.extend_from_slice(&total_len.to_be_bytes());
    pkt.extend_from_slice(payload);
    pkt
}

pub fn encode_handshake_and_start(
    driver_args: &str,
    freq_hz: u64,
    sample_rate_hz: u32,
    auto_gain: bool,
    gain_db: f64,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);

    let mut p = Vec::new();
    pack_string(&mut p, driver_args);
    out.extend_from_slice(&wrap_soap_packet(RPC_FIND_DEVICES, &p));
    out.extend_from_slice(&wrap_soap_packet(RPC_MAKE_DEVICE, &p));

    out.extend_from_slice(&encode_set_sample_rate(sample_rate_hz));
    out.extend_from_slice(&encode_set_frequency(freq_hz));
    out.extend_from_slice(&encode_set_gain(auto_gain, gain_db));

    // Request CS16 RX stream (direction = SOAPY_SDR_RX = 1, format = "CS16")
    let mut sp = Vec::new();
    pack_i64(&mut sp, 1);
    pack_string(&mut sp, "CS16");
    out.extend_from_slice(&wrap_soap_packet(RPC_SETUP_STREAM_BY_TCP, &sp));

    let mut ap = Vec::new();
    pack_i64(&mut ap, 0); // flags = 0
    out.extend_from_slice(&wrap_soap_packet(RPC_ACTIVATE_STREAM, &ap));

    out
}

pub fn encode_set_frequency(freq_hz: u64) -> Vec<u8> {
    let mut p = Vec::new();
    pack_i64(&mut p, 1); // SOAPY_SDR_RX
    pack_i64(&mut p, 0); // channel 0
    pack_f64(&mut p, freq_hz as f64);
    wrap_soap_packet(RPC_SET_FREQUENCY, &p)
}

pub fn encode_set_sample_rate(sample_rate_hz: u32) -> Vec<u8> {
    let mut p = Vec::new();
    pack_i64(&mut p, 1); // SOAPY_SDR_RX
    pack_i64(&mut p, 0); // channel 0
    pack_f64(&mut p, sample_rate_hz as f64);
    wrap_soap_packet(RPC_SET_SAMPLE_RATE, &p)
}

pub fn encode_set_gain(auto_gain: bool, gain_db: f64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut gm = Vec::new();
    pack_i64(&mut gm, 1);
    pack_i64(&mut gm, 0);
    pack_bool(&mut gm, auto_gain);
    out.extend_from_slice(&wrap_soap_packet(RPC_SET_GAIN_MODE, &gm));

    if !auto_gain {
        let mut g = Vec::new();
        pack_i64(&mut g, 1);
        pack_i64(&mut g, 0);
        pack_f64(&mut g, gain_db);
        out.extend_from_slice(&wrap_soap_packet(RPC_SET_GAIN, &g));
    }
    out
}

#[derive(Default)]
pub struct SoapyStreamParser {
    rx_buf: Vec<u8>,
    detected_raw_mode: Option<bool>,
}

impl SoapyStreamParser {
    pub fn ingest(&mut self, data: &[u8], out_iq: &mut Vec<Complex32>) {
        out_iq.clear();
        if data.is_empty() {
            return;
        }
        self.rx_buf.extend_from_slice(data);

        if self.detected_raw_mode.is_none() && self.rx_buf.len() >= 4 {
            let magic = u32::from_be_bytes([
                self.rx_buf[0],
                self.rx_buf[1],
                self.rx_buf[2],
                self.rx_buf[3],
            ]);
            self.detected_raw_mode = Some(magic != SOAPY_HEADER_MAGIC);
        }

        match self.detected_raw_mode {
            Some(false) => {
                // Standard SOAP framed packets
                while self.rx_buf.len() >= 12 {
                    let magic = u32::from_be_bytes([
                        self.rx_buf[0],
                        self.rx_buf[1],
                        self.rx_buf[2],
                        self.rx_buf[3],
                    ]);
                    if magic != SOAPY_HEADER_MAGIC {
                        self.rx_buf.clear();
                        break;
                    }
                    let hdr_word = u32::from_be_bytes([
                        self.rx_buf[4],
                        self.rx_buf[5],
                        self.rx_buf[6],
                        self.rx_buf[7],
                    ]);
                    let total_len = u32::from_be_bytes([
                        self.rx_buf[8],
                        self.rx_buf[9],
                        self.rx_buf[10],
                        self.rx_buf[11],
                    ]) as usize;

                    if !(12..=16 * 1024 * 1024).contains(&total_len) {
                        self.rx_buf.clear();
                        break;
                    }
                    if self.rx_buf.len() < total_len {
                        break;
                    }

                    let body = &self.rx_buf[12..total_len];
                    // Stream data packets carry stream flag or large sample payloads
                    if (hdr_word & 0xFF00_0000 != 0 || hdr_word >= 100) && body.len() >= 16 {
                        let scale = 1.0 / 32768.0f32;
                        for c in body.chunks_exact(4) {
                            let i = i16::from_le_bytes([c[0], c[1]]) as f32 * scale;
                            let q = i16::from_le_bytes([c[2], c[3]]) as f32 * scale;
                            out_iq.push(Complex32::new(i, q));
                        }
                    }
                    self.rx_buf.drain(..total_len);
                }
            }
            Some(true) => {
                // Direct CS16 LE IQ stream over WebSocket
                let usable = self.rx_buf.len() & !3;
                let scale = 1.0 / 32768.0f32;
                out_iq.reserve(usable / 4);
                for c in self.rx_buf[..usable].chunks_exact(4) {
                    let i = i16::from_le_bytes([c[0], c[1]]) as f32 * scale;
                    let q = i16::from_le_bytes([c[2], c[3]]) as f32 * scale;
                    out_iq.push(Complex32::new(i, q));
                }
                self.rx_buf.drain(..usable);
            }
            None => {}
        }
    }
}
