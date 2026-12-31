//! Standard **WSJT-X** message packers, unpackers, callsign hash cache, and CRCs:
//! - **77-bit payload** (`FT8`, `FT4`, `Q65`, `MSK144`, `FST4`)
//! - **72-bit payload** (`JT65`, `JT9`, `JT4`)
//! - **50-bit payload** (`WSPR`, `FST4W`)

use std::collections::VecDeque;

const MAX22: u32 = 4_194_304;
const NTOKENS: u32 = 2_063_592;
const MAXGRID4: u16 = 32_400;
const NBASE_JT: u32 = 37 * 36 * 10 * 27 * 27 * 27; // 262_177_560

/// Official FT8/FT4 14-bit CRC polynomial (`x^14 + x^13 + x^10 + x^9 + x^8 + x^6 + x^4 + x^2 + x + 1`).
pub const FTX_CRC14_POLY: u16 = 0x2757;

/// Bounded LRU table remembering recent standard/nonstandard amateur callsigns for 22/12/10-bit hash resolution.
#[derive(Debug, Clone, Default)]
pub struct CallsignHashCache {
    entries: VecDeque<(u32, String)>,
}

impl CallsignHashCache {
    pub fn compute_hashes(callsign: &str) -> Option<(u32, u16, u16)> {
        let clean = callsign.trim().to_ascii_uppercase();
        if clean.is_empty() || clean.len() > 11 {
            return None;
        }
        let mut n58: u64 = 0;
        let bytes = clean.as_bytes();
        for i in 0..11 {
            let idx = if i < bytes.len() {
                nchar_alphanum_space_slash(bytes[i])? as u64
            } else {
                0
            };
            n58 = n58 * 38 + idx;
        }
        let n22 = ((47_055_833_459u64.wrapping_mul(n58)) >> (64 - 22)) as u32 & 0x003F_FFFF;
        let n12 = (n22 >> 10) as u16;
        let n10 = (n22 >> 12) as u16;
        Some((n22, n12, n10))
    }

    pub fn save(&mut self, callsign: &str) -> Option<(u32, u16, u16)> {
        let clean = callsign
            .trim()
            .trim_matches(|c| c == '<' || c == '>')
            .to_ascii_uppercase();
        let (n22, n12, n10) = Self::compute_hashes(&clean)?;
        self.entries.retain(|(_, c)| c != &clean);
        if self.entries.len() >= 256 {
            self.entries.pop_back();
        }
        self.entries.push_front((n22, clean));
        Some((n22, n12, n10))
    }

    pub fn lookup(&self, bits: u8, hash: u32) -> String {
        for (n22, call) in &self.entries {
            let m = match bits {
                22 => *n22,
                12 => *n22 >> 10,
                10 => *n22 >> 12,
                _ => *n22,
            };
            if m == hash {
                return format!("<{call}>");
            }
        }
        "<...>".to_string()
    }
}

fn charn_alphanum_space(c: u32) -> char {
    match c {
        0 => ' ',
        1..=10 => (b'0' + (c as u8 - 1)) as char,
        11..=36 => (b'A' + (c as u8 - 11)) as char,
        _ => ' ',
    }
}

fn nchar_alphanum_space(ch: u8) -> Option<u32> {
    match ch {
        b' ' => Some(0),
        b'0'..=b'9' => Some(1 + (ch - b'0') as u32),
        b'A'..=b'Z' => Some(11 + (ch - b'A') as u32),
        _ => None,
    }
}

fn charn_alphanum(c: u32) -> char {
    match c {
        0..=9 => (b'0' + c as u8) as char,
        10..=35 => (b'A' + (c as u8 - 10)) as char,
        _ => '0',
    }
}

fn nchar_alphanum(ch: u8) -> Option<u32> {
    match ch {
        b'0'..=b'9' => Some((ch - b'0') as u32),
        b'A'..=b'Z' => Some(10 + (ch - b'A') as u32),
        _ => None,
    }
}

fn charn_letters_space(c: u32) -> char {
    match c {
        0 => ' ',
        1..=26 => (b'A' + (c as u8 - 1)) as char,
        _ => ' ',
    }
}

fn nchar_letters_space(ch: u8) -> Option<u32> {
    match ch {
        b' ' => Some(0),
        b'A'..=b'Z' => Some(1 + (ch - b'A') as u32),
        _ => None,
    }
}

fn charn_alphanum_space_slash(c: u32) -> char {
    match c {
        0 => ' ',
        1..=10 => (b'0' + (c as u8 - 1)) as char,
        11..=36 => (b'A' + (c as u8 - 11)) as char,
        37 => '/',
        _ => ' ',
    }
}

fn nchar_alphanum_space_slash(ch: u8) -> Option<u32> {
    match ch {
        b' ' => Some(0),
        b'0'..=b'9' => Some(1 + (ch - b'0') as u32),
        b'A'..=b'Z' => Some(11 + (ch - b'A') as u32),
        b'/' => Some(37),
        _ => None,
    }
}

const FULL_42_CHARS: &[u8; 42] = b" 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ+-./?";

/// Packs a standard 6-character amateur base callsign (`AB0XYZ` / `A0XYZ`) into `0..NBASE_JT`.
pub fn pack_basecall_28(call: &str) -> Option<u32> {
    let s = call.trim().to_ascii_uppercase();
    if s.len() < 3 || s.len() > 7 {
        return None;
    }
    let mut c6 = [b' '; 6];
    let b = s.as_bytes();
    if s.starts_with("3DA0") && (5..=7).contains(&b.len()) {
        c6[0..3].copy_from_slice(b"3D0");
        c6[3..3 + (b.len() - 4)].copy_from_slice(&b[4..]);
    } else if s.starts_with("3X") && b.get(2).is_some_and(|c| c.is_ascii_uppercase()) && b.len() <= 7
    {
        c6[0] = b'Q';
        c6[1..1 + (b.len() - 2)].copy_from_slice(&b[2..]);
    } else if b.get(2).is_some_and(|c| c.is_ascii_digit()) && b.len() <= 6 {
        c6[0..b.len()].copy_from_slice(b);
    } else if b.get(1).is_some_and(|c| c.is_ascii_digit()) && b.len() <= 5 {
        c6[1..1 + b.len()].copy_from_slice(b);
    } else {
        return None;
    }

    let i0 = nchar_alphanum_space(c6[0])?;
    let i1 = nchar_alphanum(c6[1])?;
    let i2 = if c6[2].is_ascii_digit() {
        (c6[2] - b'0') as u32
    } else {
        return None;
    };
    let i3 = nchar_letters_space(c6[3])?;
    let i4 = nchar_letters_space(c6[4])?;
    let i5 = nchar_letters_space(c6[5])?;

    let mut n = i0;
    n = n * 36 + i1;
    n = n * 10 + i2;
    n = n * 27 + i3;
    n = n * 27 + i4;
    n = n * 27 + i5;
    Some(n)
}

pub fn unpack_basecall_28(mut n: u32) -> Option<String> {
    if n >= NBASE_JT {
        return None;
    }
    let c5 = charn_letters_space(n % 27);
    n /= 27;
    let c4 = charn_letters_space(n % 27);
    n /= 27;
    let c3 = charn_letters_space(n % 27);
    n /= 27;
    let c2 = (b'0' + (n % 10) as u8) as char;
    n /= 10;
    let c1 = charn_alphanum(n % 36);
    n /= 36;
    let c0 = charn_alphanum_space(n % 37);

    let raw: String = [c0, c1, c2, c3, c4, c5].into_iter().collect();
    let out = if let Some(rest) = raw.strip_prefix("3D0") {
        if !rest.starts_with(' ') {
            format!("3DA0{}", rest.trim())
        } else {
            raw.trim().to_string()
        }
    } else if raw.starts_with('Q') && c1.is_ascii_alphabetic() {
        format!("3X{}", raw[1..].trim())
    } else {
        raw.trim().to_string()
    };
    if out.len() >= 3 {
        Some(out)
    } else {
        None
    }
}

fn pack28_wsjtx(token: &str, hashes: &mut CallsignHashCache) -> Option<(u32, u8, u8)> {
    let t = token.trim().to_ascii_uppercase();
    match t.as_str() {
        "DE" => return Some((0, 0, 1)),
        "QRZ" => return Some((1, 0, 1)),
        "CQ" => return Some((2, 0, 1)),
        _ => {}
    }
    if let Some(arg) = t.strip_prefix("CQ ") {
        let arg = arg.trim();
        if arg.len() == 3 && arg.bytes().all(|b| b.is_ascii_digit()) {
            let v: u32 = arg.parse().ok()?;
            return Some((3 + v, 0, 1));
        }
        if (1..=4).contains(&arg.len()) && arg.bytes().all(|b| b.is_ascii_uppercase()) {
            let mut m = 0u32;
            for b in arg.bytes() {
                m = m * 27 + (b - b'A' + 1) as u32;
            }
            return Some((1003 + m, 0, 1));
        }
    }

    let (base, ip, i3) = if let Some(b) = t.strip_suffix("/R") {
        (b, 1u8, 1u8)
    } else if let Some(b) = t.strip_suffix("/P") {
        (b, 1u8, 2u8)
    } else {
        (t.as_str(), 0u8, 1u8)
    };

    if let Some(n_base) = pack_basecall_28(base) {
        let _ = hashes.save(&t);
        return Some((NTOKENS + MAX22 + n_base, ip, i3));
    }

    let clean = t.trim_matches(|c| c == '<' || c == '>');
    let (n22, _, _) = hashes.save(clean)?;
    Some((NTOKENS + n22, 0, 1))
}

fn unpack28_wsjtx(n28: u32, ip: u8, i3: u8, hashes: &mut CallsignHashCache) -> Option<String> {
    if n28 < NTOKENS {
        return match n28 {
            0 => Some("DE".to_string()),
            1 => Some("QRZ".to_string()),
            2 => Some("CQ".to_string()),
            3..=1002 => Some(format!("CQ {:03}", n28 - 3)),
            1003..=532_443 => {
                let mut n = n28 - 1003;
                let mut chars = [' '; 4];
                for i in (0..4).rev() {
                    chars[i] = charn_letters_space(n % 27);
                    n /= 27;
                }
                let s: String = chars.into_iter().collect();
                Some(format!("CQ {}", s.trim()))
            }
            _ => None,
        };
    }
    let rem = n28 - NTOKENS;
    if rem < MAX22 {
        return Some(hashes.lookup(22, rem));
    }
    let mut call = unpack_basecall_28(rem - MAX22)?;
    if ip != 0 {
        if i3 == 1 {
            call.push_str("/R");
        } else if i3 == 2 {
            call.push_str("/P");
        }
    }
    let _ = hashes.save(&call);
    Some(call)
}

fn pack_grid_or_report(extra: &str) -> (u16, u8) {
    let e = extra.trim().to_ascii_uppercase();
    if e.is_empty() {
        return (MAXGRID4 + 1, 0);
    }
    match e.as_str() {
        "RRR" => return (MAXGRID4 + 2, 0),
        "RR73" => return (MAXGRID4 + 3, 0),
        "73" => return (MAXGRID4 + 4, 0),
        _ => {}
    }
    let (ir, body) = if let Some(rest) = e.strip_prefix("R ") {
        (1u8, rest.trim())
    } else if e.starts_with("R+") || e.starts_with("R-") {
        (1u8, &e[1..])
    } else {
        (0u8, e.as_str())
    };

    let b = body.as_bytes();
    if b.len() == 4
        && (b'A'..=b'R').contains(&b[0])
        && (b'A'..=b'R').contains(&b[1])
        && b[2].is_ascii_digit()
        && b[3].is_ascii_digit()
        && body != "RR73"
    {
        let g = ((b[0] - b'A') as u16) * 1800
            + ((b[1] - b'A') as u16) * 100
            + ((b[2] - b'0') as u16) * 10
            + ((b[3] - b'0') as u16);
        return (g, ir);
    }

    if let Ok(db) = body.parse::<i16>() {
        let clamped = db.clamp(-30, 49);
        let irpt = (35 + clamped) as u16;
        return (MAXGRID4 + irpt, ir);
    }

    (MAXGRID4 + 1, 0)
}

fn unpack_grid_or_report(igrid4: u16, ir: u8) -> Option<String> {
    if igrid4 < MAXGRID4 {
        let mut n = igrid4;
        let d3 = (b'0' + (n % 10) as u8) as char;
        n /= 10;
        let d2 = (b'0' + (n % 10) as u8) as char;
        n /= 10;
        let d1 = (b'A' + (n % 18) as u8) as char;
        n /= 18;
        let d0 = (b'A' + (n % 18) as u8) as char;
        let grid: String = [d0, d1, d2, d3].into_iter().collect();
        return Some(if ir != 0 {
            format!("R {grid}")
        } else {
            grid
        });
    }
    let off = igrid4 - MAXGRID4;
    match off {
        1 => Some(String::new()),
        2 => Some("RRR".to_string()),
        3 => Some("RR73".to_string()),
        4 => Some("73".to_string()),
        5..=85 => {
            let db = (off as i32) - 35;
            if ir != 0 {
                Some(format!("R{db:+03}"))
            } else {
                Some(format!("{db:+03}"))
            }
        }
        _ => None,
    }
}

/// Packs a standard WSJT-X message (`"CQ OM7TEK JN98"`, `"CQ DX OM7TEK JN98"`,
/// `"OK1ABC OM7TEK -11"`, `"OM7TEK OK1ABC RR73"`, or 13-char Free Text) into `77` bits (`[u8; 10]`, MSB-first, low 3 bits of byte 9 = 0).
pub fn pack_wsjtx_77(message: &str, hashes: &mut CallsignHashCache) -> [u8; 10] {
    let norm = message
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    let parts: Vec<&str> = norm.split(' ').filter(|s| !s.is_empty()).collect();

    if parts.len() >= 2 {
        let (call_to, rest_idx) = if parts[0] == "CQ"
            && parts.len() >= 3
            && (parts[1].len() <= 4
                && (parts[1].bytes().all(|b| b.is_ascii_uppercase())
                    || (parts[1].len() == 3 && parts[1].bytes().all(|b| b.is_ascii_digit()))))
            && pack_basecall_28(parts[1]).is_none()
        {
            (format!("CQ {}", parts[1]), 2usize)
        } else {
            (parts[0].to_string(), 1usize)
        };

        if rest_idx < parts.len() {
            let call_de = parts[rest_idx];
            let extra = if rest_idx + 1 < parts.len() {
                parts[rest_idx + 1..].join(" ")
            } else {
                String::new()
            };

            if let (Some((n28a, ipa, i3a)), Some((n28b, ipb, i3b))) = (
                pack28_wsjtx(&call_to, hashes),
                pack28_wsjtx(call_de, hashes),
            ) {
                let a_is_std_or_explicit_hash =
                    n28a < NTOKENS || n28a >= NTOKENS + MAX22 || call_to.starts_with('<');
                let b_is_std_or_explicit_hash =
                    n28b < NTOKENS || n28b >= NTOKENS + MAX22 || call_de.starts_with('<');
                // Genuine WSJT-X standard frames require at least one standard callsign/CQ token
                // (two arbitrary non-callsign words <= 13 chars are Type 0.0 Free Text!)
                if a_is_std_or_explicit_hash || b_is_std_or_explicit_hash {
                    let i3 = i3a.max(i3b);
                    let n29a = (n28a << 1) | (ipa as u32);
                    let n29b = (n28b << 1) | (ipb as u32);
                    let (igrid4, ir) = pack_grid_or_report(&extra);

                    let mut p = [0u8; 10];
                    p[0] = (n29a >> 21) as u8;
                    p[1] = (n29a >> 13) as u8;
                    p[2] = (n29a >> 5) as u8;
                    p[3] = ((n29a as u8 & 0x1F) << 3) | ((n29b >> 26) as u8 & 0x07);
                    p[4] = (n29b >> 18) as u8;
                    p[5] = (n29b >> 10) as u8;
                    p[6] = (n29b >> 2) as u8;
                    p[7] = (((n29b as u8) & 0x03) << 6)
                        | ((ir & 1) << 5)
                        | (((igrid4 >> 10) as u8) & 0x1F);
                    p[8] = (igrid4 >> 2) as u8;
                    p[9] = (((igrid4 as u8) & 0x03) << 6) | ((i3 & 0x07) << 3);
                    return p;
                }
            }
        }
    }

    // Fallback: Type 0.0 71-bit Base-42 13-character Free Text
    let mut b71 = [0u8; 9];
    let mut padded = [b' '; 13];
    for (dst, src) in padded.iter_mut().zip(norm.bytes().take(13)) {
        *dst = src;
    }
    for &ch in &padded {
        let digit = FULL_42_CHARS
            .iter()
            .position(|&c| c == ch)
            .unwrap_or(0) as u16;
        let mut carry = digit;
        for byte in b71.iter_mut().rev() {
            let v = (*byte as u16) * 42 + carry;
            *byte = (v & 0xFF) as u8;
            carry = v >> 8;
        }
    }
    // Left-shift 71-bit integer by 1 bit into bits [0..71) of `p`, leaving n3=0, i3=0 in bits [71..77)
    let mut p = [0u8; 10];
    for i in 0..9 {
        let next_msb = if i + 1 < 9 { b71[i + 1] >> 7 } else { 0 };
        p[i] = (b71[i] << 1) | next_msb;
    }
    p[9] = 0; // n3 = 0, i3 = 0
    p
}

/// Unpacks a 77-bit WSJT-X payload (`[u8; 10]`, MSB-first) into human-readable message text.
pub fn unpack_wsjtx_77(payload: &[u8; 10], hashes: &mut CallsignHashCache) -> Option<String> {
    let i3 = (payload[9] >> 3) & 0x07;
    let n3 = ((payload[8] & 0x01) << 2) | ((payload[9] >> 6) & 0x03);

    match i3 {
        1 | 2 => {
            let n29a = ((payload[0] as u32) << 21)
                | ((payload[1] as u32) << 13)
                | ((payload[2] as u32) << 5)
                | ((payload[3] >> 3) as u32);
            let n29b = (((payload[3] & 0x07) as u32) << 26)
                | ((payload[4] as u32) << 18)
                | ((payload[5] as u32) << 10)
                | ((payload[6] as u32) << 2)
                | ((payload[7] >> 6) as u32);
            let ir = (payload[7] >> 5) & 1;
            let igrid4 = (((payload[7] & 0x1F) as u16) << 10)
                | ((payload[8] as u16) << 2)
                | ((payload[9] >> 6) as u16);

            let c1 = unpack28_wsjtx(n29a >> 1, (n29a & 1) as u8, i3, hashes)?;
            let c2 = unpack28_wsjtx(n29b >> 1, (n29b & 1) as u8, i3, hashes)?;
            let ex = unpack_grid_or_report(igrid4, ir)?;
            if ex.is_empty() {
                Some(format!("{c1} {c2}"))
            } else {
                Some(format!("{c1} {c2} {ex}"))
            }
        }
        4 => {
            // Nonstandard 58-bit + 12-bit hashed callsign message
            let n12 = ((payload[0] as u16) << 4) | ((payload[1] >> 4) as u16);
            let n58 = (((payload[1] & 0x0F) as u64) << 54)
                | ((payload[2] as u64) << 46)
                | ((payload[3] as u64) << 38)
                | ((payload[4] as u64) << 30)
                | ((payload[5] as u64) << 22)
                | ((payload[6] as u64) << 14)
                | ((payload[7] as u64) << 6)
                | ((payload[8] >> 2) as u64);
            let iflip = (payload[8] >> 1) & 1;
            let nrpt = ((payload[8] & 1) << 1) | (payload[9] >> 7);
            let icq = (payload[9] >> 6) & 1;

            let mut v = n58;
            let mut chars = [' '; 11];
            for i in (0..11).rev() {
                chars[i] = charn_alphanum_space_slash((v % 38) as u32);
                v /= 38;
            }
            let c_full: String = chars.into_iter().collect::<String>().trim().to_string();
            if c_full.len() >= 3 {
                let _ = hashes.save(&c_full);
            }
            let c_hash = hashes.lookup(12, n12 as u32);
            let (call_1, call_2) = if iflip != 0 {
                (c_full, c_hash)
            } else {
                (c_hash, c_full)
            };
            if icq != 0 {
                Some(format!("CQ {call_2}"))
            } else {
                let ex = match nrpt {
                    1 => " RRR",
                    2 => " RR73",
                    3 => " 73",
                    _ => "",
                };
                Some(format!("{call_1} {call_2}{ex}"))
            }
        }
        0 if n3 == 0 => {
            // Free Text (71-bit Base-42)
            let mut b71 = [0u8; 9];
            let mut carry = 0u8;
            for i in 0..9 {
                b71[i] = (carry << 7) | (payload[i] >> 1);
                carry = payload[i] & 1;
            }
            let mut out = [b' '; 13];
            for idx in (0..13).rev() {
                let mut rem = 0u16;
                for byte in &mut b71 {
                    rem = (rem << 8) | (*byte as u16);
                    *byte = (rem / 42) as u8;
                    rem %= 42;
                }
                out[idx] = FULL_42_CHARS[rem as usize];
            }
            let s = String::from_utf8_lossy(&out).trim().to_string();
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        }
        0 if n3 == 5 => {
            // 71-bit Hex Telemetry
            let mut b71 = [0u8; 9];
            let mut carry = 0u8;
            for i in 0..9 {
                b71[i] = (carry << 7) | (payload[i] >> 1);
                carry = payload[i] & 1;
            }
            let mut hex = String::with_capacity(18);
            for b in b71 {
                hex.push_str(&format!("{b:02X}"));
            }
            Some(hex)
        }
        _ => None,
    }
}

/// Computes WSJT-X 14-bit CRC (`0x2757`) over `num_bits` MSB-first bits.
pub fn ftx_compute_crc14(bytes: &[u8], num_bits: usize) -> u16 {
    const TOPBIT: u16 = 1 << 13;
    let mut rem: u16 = 0;
    let mut idx_byte = 0usize;
    for idx_bit in 0..num_bits {
        if idx_bit % 8 == 0 {
            let b = bytes.get(idx_byte).copied().unwrap_or(0);
            rem ^= (b as u16) << 6;
            idx_byte += 1;
        }
        if (rem & TOPBIT) != 0 {
            rem = (rem << 1) ^ FTX_CRC14_POLY;
        } else {
            rem <<= 1;
        }
    }
    rem & 0x3FFF
}

/// Appends the 14-bit FT8/FT4 CRC (computed over the 77-bit payload zero-extended to 82 bits)
/// to produce 91 systematic message+CRC bits (`[u8; 91]`, 1 bit per element).
pub fn ftx_payload77_to_a91_bits(payload77: &[u8; 10]) -> [u8; 91] {
    let mut a = [0u8; 12];
    a[..10].copy_from_slice(payload77);
    a[9] &= 0xF8;
    a[10] = 0;
    let crc = ftx_compute_crc14(&a, 82);
    a[9] |= ((crc >> 11) & 0x07) as u8;
    a[10] = ((crc >> 3) & 0xFF) as u8;
    a[11] = ((crc & 0x07) << 5) as u8;

    let mut bits91 = [0u8; 91];
    for i in 0..91 {
        bits91[i] = (a[i / 8] >> (7 - (i % 8))) & 1;
    }
    bits91
}

/// Verifies the 14-bit CRC on 91 decoded LDPC message bits, returning the valid 77-bit payload (`[u8; 10]`).
pub fn ftx_verify_a91_bits(bits91: &[u8; 91]) -> Option<[u8; 10]> {
    // Reject all-zero codeword
    if bits91.iter().all(|&b| b == 0) {
        return None;
    }
    let mut a = [0u8; 12];
    for i in 0..91 {
        if (bits91[i] & 1) != 0 {
            a[i / 8] |= 1 << (7 - (i % 8));
        }
    }
    let rx_crc = (((a[9] & 0x07) as u16) << 11) | ((a[10] as u16) << 3) | ((a[11] >> 5) as u16);
    let mut check_buf = a;
    check_buf[9] &= 0xF8;
    check_buf[10] = 0;
    let calc_crc = ftx_compute_crc14(&check_buf, 82);
    if rx_crc != calc_crc {
        return None;
    }
    let mut p = [0u8; 10];
    p.copy_from_slice(&check_buf[..10]);
    Some(p)
}

/// Packs a legacy **72-bit** JT message (`JT65`, `JT9`, `JT4`: `28-bit Call1 + 28-bit Call2 + 16-bit Grid/Report`).
pub fn pack_jt_72(call1: &str, call2: &str, extra: &str) -> [u8; 72] {
    let encode_c28 = |c: &str| -> u32 {
        let u = c.trim().to_ascii_uppercase();
        match u.as_str() {
            "CQ" => NBASE_JT + 1,
            "QRZ" => NBASE_JT + 2,
            _ => pack_basecall_28(&u).unwrap_or(NBASE_JT + 1),
        }
    };
    let n1 = encode_c28(call1);
    let n2 = encode_c28(call2);
    let (ig, ir) = pack_grid_or_report(extra);
    let g16 = ((ir as u16 & 1) << 15) | (ig & 0x7FFF);

    let mut out = [0u8; 72];
    for i in 0..28 {
        out[i] = ((n1 >> (27 - i)) & 1) as u8;
        out[28 + i] = ((n2 >> (27 - i)) & 1) as u8;
    }
    for i in 0..16 {
        out[56 + i] = ((g16 >> (15 - i)) & 1) as u8;
    }
    out
}

pub fn unpack_jt_72(bits72: &[u8; 72]) -> Option<String> {
    let mut n1 = 0u32;
    let mut n2 = 0u32;
    for i in 0..28 {
        n1 = (n1 << 1) | ((bits72[i] & 1) as u32);
        n2 = (n2 << 1) | ((bits72[28 + i] & 1) as u32);
    }
    let mut g16 = 0u16;
    for i in 0..16 {
        g16 = (g16 << 1) | ((bits72[56 + i] & 1) as u16);
    }
    let decode_c28 = |n: u32| -> Option<String> {
        if n == NBASE_JT + 1 {
            Some("CQ".to_string())
        } else if n == NBASE_JT + 2 {
            Some("QRZ".to_string())
        } else {
            unpack_basecall_28(n)
        }
    };
    let c1 = decode_c28(n1)?;
    let c2 = decode_c28(n2)?;
    let ex = unpack_grid_or_report(g16 & 0x7FFF, ((g16 >> 15) & 1) as u8)?;
    if ex.is_empty() {
        Some(format!("{c1} {c2}"))
    } else {
        Some(format!("{c1} {c2} {ex}"))
    }
}

/// Packs an official **50-bit WSPR / FST4W** beacon payload (`28-bit Call + 15-bit Grid + 7-bit Power_dBm`).
pub fn pack_wspr_50(callsign: &str, grid4: &str, dbm: u8) -> Option<[u8; 50]> {
    let n_call = pack_basecall_28(callsign)?;
    let g = grid4.trim().to_ascii_uppercase();
    let gb = g.as_bytes();
    if gb.len() < 4
        || !(b'A'..=b'R').contains(&gb[0])
        || !(b'A'..=b'R').contains(&gb[1])
        || !gb[2].is_ascii_digit()
        || !gb[3].is_ascii_digit()
    {
        return None;
    }
    // Official K1JT WSPR grid formula:
    // lon_deg_idx = (179 - 10*(g0 - 'A') - (g2 - '0')), lat_deg_idx = 10*(g1 - 'A') + (g3 - '0')
    let lon_idx = 179i32 - 10 * ((gb[0] - b'A') as i32) - ((gb[2] - b'0') as i32);
    let lat_idx = 10 * ((gb[1] - b'A') as i32) + ((gb[3] - b'0') as i32);
    let n_grid = (lon_idx * 180 + lat_idx) as u32;
    let n_pwr = (dbm.min(60) + 64) as u32; // bit 6 = 1 flag for standard WSPR Type 1 message
    let m22 = (n_grid << 7) | (n_pwr & 0x7F);

    let mut bits = [0u8; 50];
    for i in 0..28 {
        bits[i] = ((n_call >> (27 - i)) & 1) as u8;
    }
    for i in 0..22 {
        bits[28 + i] = ((m22 >> (21 - i)) & 1) as u8;
    }
    Some(bits)
}

pub fn unpack_wspr_50(bits50: &[u8; 50]) -> Option<String> {
    let mut n_call = 0u32;
    for i in 0..28 {
        n_call = (n_call << 1) | ((bits50[i] & 1) as u32);
    }
    let mut m22 = 0u32;
    for i in 0..22 {
        m22 = (m22 << 1) | ((bits50[28 + i] & 1) as u32);
    }
    let call = unpack_basecall_28(n_call)?;
    let n_grid = m22 >> 7;
    let n_pwr = m22 & 0x7F;
    if n_grid >= 32_400 || n_pwr < 64 {
        return None;
    }
    let lon_idx = (n_grid / 180) as i32;
    let lat_idx = (n_grid % 180) as i32;
    let lon_rev = 179 - lon_idx;
    if !(0..180).contains(&lon_rev) {
        return None;
    }
    let g0 = (b'A' + (lon_rev / 10) as u8) as char;
    let g2 = (b'0' + (lon_rev % 10) as u8) as char;
    let g1 = (b'A' + (lat_idx / 10) as u8) as char;
    let g3 = (b'0' + (lat_idx % 10) as u8) as char;
    let dbm = n_pwr - 64;
    Some(format!("{call} {g0}{g1}{g2}{g3} {dbm}"))
}

/// 13-bit CRC (`0x15D7`) used for 90-bit (`77 + 13`) Q65 / MSK144 validation.
pub fn compute_crc13(bits77: &[u8; 77]) -> u16 {
    let mut crc: u16 = 0;
    for &b in bits77 {
        let fb = ((crc >> 12) & 1) ^ ((b & 1) as u16);
        crc = (crc << 1) & 0x1FFF;
        if fb != 0 {
            crc ^= 0x15D7;
        }
    }
    crc
}

/// 24-bit CRC (`0x72818B`) used for FST4 (`77 + 24 = 101`) & FST4W (`50 + 24 = 74`).
pub fn compute_crc24(bits: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for &b in bits {
        let fb = ((crc >> 23) & 1) ^ ((b & 1) as u32);
        crc = (crc << 1) & 0x00FF_FFFF;
        if fb != 0 {
            crc ^= 0x72_818B;
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_and_unpacks_wsjtx_77_jt72_and_wspr50_roundtrip() {
        let mut cache = CallsignHashCache::default();
        for msg in [
            "CQ OM7TEK JN98",
            "CQ DX OM7TEK JN98",
            "OK1ABC OM7TEK -12",
            "OM7TEK OK1ABC R+04",
            "OK1ABC OM7TEK RR73",
            "TEKKSDR HF73",
        ] {
            let p77 = pack_wsjtx_77(msg, &mut cache);
            let a91 = ftx_payload77_to_a91_bits(&p77);
            let verified = ftx_verify_a91_bits(&a91).expect("CRC14 valid");
            let decoded = unpack_wsjtx_77(&verified, &mut cache).expect("unpack77");
            assert_eq!(decoded, msg);
        }

        let jt = pack_jt_72("CQ", "OM7TEK", "JN98");
        assert_eq!(unpack_jt_72(&jt).as_deref(), Some("CQ OM7TEK JN98"));

        let wspr = pack_wspr_50("OM7TEK", "JN98", 30).expect("pack wspr");
        assert_eq!(unpack_wspr_50(&wspr).as_deref(), Some("OM7TEK JN98 30"));
    }
}
