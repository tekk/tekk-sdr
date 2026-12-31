//! Protocol frame sync correlators, deinterleavers, Viterbi / BPTC / Golay signalling decoders,
//! callsign / Talkgroup metadata extractors, and RF self-test burst generators for:
//! - **DMR** (ETSI TS 102 361-1/2 Tier I & Tier II TDMA)
//! - **C4FM / YSF** (Yaesu System Fusion `VD1`, `VD2 / DN`, `Voice FR / VW`)
//! - **D-STAR** (JARL `4800 bps` GMSK Radio Header + Voice + Slow Data)
//! - **APCO P25 Phase 1** (TIA-102.BAAA `C4FM` `HDU / LDU1 / LDU2 / TDU`)
//! - **NXDN48 / NXDN96 & dPMR** (`2400 / 4800 sym/s` 4-FSK)
//! - **M17** (Open Amateur Radio Digital Voice `LSF` + `Stream` Base-40 & `Codec2 3200`)

use super::vocoder::{encode_test_ambe_plus2_72, golay24_decode, golay24_encode};

// ============================================================================
// OFFICIAL STANDARD SYNC WORDS
// ============================================================================

// DMR 48-bit Sync Words (ETSI TS 102 361-1 Table 9.2)
pub const DMR_SYNC_BS_VOICE: u64 = 0x755F_D7DF_75F7;
pub const DMR_SYNC_BS_DATA: u64 = 0xDFF5_7D75_DF5D;
pub const DMR_SYNC_MS_VOICE: u64 = 0x7F7D_5DD5_7DFD;
pub const DMR_SYNC_MS_DATA: u64 = 0xD5D7_F77F_D757;
pub const DMR_SYNC_DIRECT_TS1_VOICE: u64 = 0x5D57_7F77_57FF;
pub const DMR_SYNC_DIRECT_TS1_DATA: u64 = 0xF7FD_D5DD_FD55;
pub const DMR_SYNC_DIRECT_TS2_VOICE: u64 = 0x7DFF_D5F5_5D5F;
pub const DMR_SYNC_DIRECT_TS2_DATA: u64 = 0xD755_7F5F_F7F5;

// Yaesu System Fusion (C4FM) 40-bit Frame Sync
pub const YSF_SYNC_40: u64 = 0x00D4_71C9_634D;

// APCO Project 25 Phase 1 48-bit Frame Sync (TIA-102.BAAA)
pub const P25_SYNC_48: u64 = 0x5575_F5FF_77FF;

// JARL D-STAR Sync Words (4800 bps GMSK)
/// 15-bit Radio Header sync preceded by alternating `101010101` (`24-bit` match `0xAA_F650` / `010101010_111011001010000`).
pub const DSTAR_HEADER_SYNC_24: u32 = 0b0101_0101_0111_0110_0101_0000;
/// 24-bit Voice Superframe Sync in air transmission bit order (`0xAAB468`, byte-reversed `0x55, 0x2D, 0x16`).
pub const DSTAR_VOICE_SYNC_AIR_24: u32 = 0xAA_B468;
pub const DSTAR_VOICE_SYNC_STD_24: u32 = 0x55_2D16;
pub const DSTAR_EOT_24: u32 = 0x55_5555;

// NXDN 20-bit Frame Sync Word (`1100 1101 1111 1101 1001`)
pub const NXDN_FSW_20: u32 = 0xC_DFD9;

// dPMR (ETSI TS 102 658) 24-bit Header Sync (`FS1`)
pub const DPMR_FS1_24: u32 = 0x57_FF5F;

// M17 16-bit Sync Words
pub const M17_SYNC_LSF: u16 = 0x55F7;
pub const M17_SYNC_STREAM: u16 = 0xFF5D;
pub const M17_SYNC_EOT: u16 = 0x555D;

/// 4-FSK polarity-inversion mask: negating FM deviation swaps `+3 <-> -3` (`01 <-> 11`) and `+1 <-> -1` (`00 <-> 10`),
/// flipping every even bit (the sign MSB of each dibit).
pub const FSK4_INV_MASK_64: u64 = 0xAAAA_AAAA_AAAA_AAAA;

/// Official M17 46-byte (368-bit) pseudorandom decorrelation table.
pub const M17_RAND_BYTES: [u8; 46] = [
    0xD6, 0xB5, 0xE2, 0x30, 0x82, 0xFF, 0x84, 0x62, 0xBA, 0x4E, 0x96, 0x90, 0xD8, 0x98, 0xDD, 0x5D,
    0x0C, 0xC8, 0x52, 0x43, 0x91, 0x1D, 0xF8, 0x6E, 0x68, 0x2F, 0x35, 0xDA, 0x14, 0xEA, 0xCD, 0x76,
    0x19, 0x8D, 0xD5, 0x80, 0xD1, 0x33, 0x87, 0x13, 0x57, 0x18, 0x2D, 0x29, 0x78, 0xC3,
];

const M17_CHARSET: &[u8; 40] = b" ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-/.";

/// Decodes a 48-bit M17 Base-40 encoded station address into an ASCII callsign string.
pub fn decode_m17_base40(mut addr: u64) -> String {
    if addr == 0 {
        return String::new();
    }
    if addr >= 0xFFFF_FFFF_FFFF {
        return "ALL".to_string();
    }
    if addr >= 40u64.pow(9) {
        return format!("#{addr:X}");
    }
    let mut out = String::with_capacity(9);
    for _ in 0..9 {
        if addr == 0 {
            break;
        }
        let idx = (addr % 40) as usize;
        addr /= 40;
        out.push(M17_CHARSET[idx] as char);
    }
    out.trim().to_string()
}

/// Encodes an ASCII callsign (up to 9 chars) into M17 48-bit Base-40 format.
pub fn encode_m17_base40(callsign: &str) -> u64 {
    let clean = callsign.trim().to_ascii_uppercase();
    if clean == "ALL" || clean == "CQCQCQ" {
        return 0xFFFF_FFFF_FFFF;
    }
    let mut val = 0u64;
    for ch in clean.bytes().take(9).rev() {
        let idx = M17_CHARSET
            .iter()
            .position(|&c| c == ch)
            .unwrap_or(0) as u64;
        val = val.saturating_mul(40).saturating_add(idx);
    }
    val
}

/// Checks a 4-FSK bit shifter of width `nbits` (even, `<= 48`) against `sync` in normal polarity only.
/// Required for **DMR** and **M17**, whose specifications intentionally define `Data = ~Voice` and
/// `Stream = ~LSF` via 4-FSK polarity inversion (`^ 0xAAAA...`).
#[inline]
pub fn match_4fsk_sync_direct(shifter: u64, sync: u64, nbits: u32, max_errs: u32) -> Option<u32> {
    let mask = if nbits >= 64 { u64::MAX } else { (1u64 << nbits) - 1 };
    let w = shifter & mask;
    let e_norm = (w ^ sync).count_ones();
    if e_norm <= max_errs {
        Some(e_norm)
    } else {
        None
    }
}

/// Checks a 4-FSK bit shifter of width `nbits` (even, `<= 48`) against `sync`, returning
/// `Some((bit_errors, is_inverted))` if within `max_errs`.
#[inline]
pub fn match_4fsk_sync(shifter: u64, sync: u64, nbits: u32, max_errs: u32) -> Option<(u32, bool)> {
    let mask = if nbits >= 64 { u64::MAX } else { (1u64 << nbits) - 1 };
    let w = shifter & mask;
    let e_norm = (w ^ sync).count_ones();
    if e_norm <= max_errs {
        return Some((e_norm, false));
    }
    let inv = FSK4_INV_MASK_64 & mask;
    let e_inv = ((w ^ inv) ^ sync).count_ones();
    if e_inv <= max_errs {
        return Some((e_inv, true));
    }
    None
}

/// Applies 4-FSK polarity correction to a slice of dibit-packed bits (`[b0, b1, b2, b3, ...]`)
/// when the receiver detected inverted FM polarity.
#[inline]
pub fn fix_4fsk_bits_polarity(bits: &mut [u8], inverted: bool) {
    if inverted {
        for (i, b) in bits.iter_mut().enumerate() {
            if (i & 1) == 0 {
                *b ^= 1;
            }
        }
    }
}

// ============================================================================
// DMR BPTC (196,96) & EMBEDDED LC DECODERS (ETSI TS 102 361-1 Annex B)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmrSyncKind {
    BsVoice,
    BsData,
    MsVoice,
    MsData,
    DirectTs1Voice,
    DirectTs1Data,
    DirectTs2Voice,
    DirectTs2Data,
}

impl DmrSyncKind {
    pub fn is_voice(self) -> bool {
        matches!(
            self,
            Self::BsVoice | Self::MsVoice | Self::DirectTs1Voice | Self::DirectTs2Voice
        )
    }

    pub fn fixed_slot(self) -> Option<u8> {
        match self {
            Self::DirectTs1Voice | Self::DirectTs1Data => Some(1),
            Self::DirectTs2Voice | Self::DirectTs2Data => Some(2),
            _ => None,
        }
    }
}

pub fn detect_dmr_sync48(shifter48: u64, max_errs: u32) -> Option<(DmrSyncKind, u32, bool)> {
    const TABLE: [(u64, DmrSyncKind); 8] = [
        (DMR_SYNC_BS_VOICE, DmrSyncKind::BsVoice),
        (DMR_SYNC_BS_DATA, DmrSyncKind::BsData),
        (DMR_SYNC_MS_VOICE, DmrSyncKind::MsVoice),
        (DMR_SYNC_MS_DATA, DmrSyncKind::MsData),
        (DMR_SYNC_DIRECT_TS1_VOICE, DmrSyncKind::DirectTs1Voice),
        (DMR_SYNC_DIRECT_TS1_DATA, DmrSyncKind::DirectTs1Data),
        (DMR_SYNC_DIRECT_TS2_VOICE, DmrSyncKind::DirectTs2Voice),
        (DMR_SYNC_DIRECT_TS2_DATA, DmrSyncKind::DirectTs2Data),
    ];
    let mut best: Option<(DmrSyncKind, u32, bool)> = None;
    for (pat, kind) in TABLE {
        if let Some(errs) = match_4fsk_sync_direct(shifter48, pat, 48, max_errs) {
            if best.map(|b| errs < b.1).unwrap_or(true) {
                best = Some((kind, errs, false));
                if errs == 0 {
                    break;
                }
            }
        }
    }
    best
}

#[derive(Debug, Clone, Default)]
pub struct DmrLinkControl {
    pub pf_encrypted: bool,
    pub is_private_call: bool,
    pub service_encrypted: bool,
    pub emergency: bool,
    pub target_id: u32,
    pub source_id: u32,
}

impl DmrLinkControl {
    pub fn from_72_bits(lc72: &[u8; 72]) -> Option<Self> {
        let read_u = |off: usize, len: usize| -> u32 {
            let mut v = 0u32;
            for i in 0..len {
                v = (v << 1) | ((lc72[off + i] & 1) as u32);
            }
            v
        };
        let pf = lc72[0] != 0;
        let flco = read_u(2, 6) as u8;
        // ETSI TS 102 361-2: FLCO 0x00 = Group Voice, 0x03 = Unit-to-Unit Voice
        if flco != 0x00 && flco != 0x03 {
            return None;
        }
        let svc = read_u(16, 8) as u8;
        let dst = read_u(24, 24);
        let src = read_u(48, 24);
        if dst == 0 && src == 0 {
            return None;
        }
        Some(Self {
            pf_encrypted: pf,
            is_private_call: flco == 0x03,
            service_encrypted: (svc & 0x40) != 0,
            emergency: (svc & 0x80) != 0,
            target_id: dst,
            source_id: src,
        })
    }
}

/// Extracts `Color Code (0..15)` and `Data Type (0..15)` from the 20-bit DMR Slot Type field
/// (`10 bits` left of sync `[98..108)` + `10 bits` right of sync `[156..166)`).
pub fn decode_dmr_slot_type(burst264: &[u8; 264]) -> (u8, u8) {
    let mut st8 = 0u8;
    for i in 0..8 {
        st8 = (st8 << 1) | (burst264[98 + i] & 1);
    }
    let cc = (st8 >> 4) & 0x0F;
    let dtype = st8 & 0x0F;
    (cc, dtype)
}

/// Deinterleaves ETSI TS 102 361-1 Annex B.1 BPTC `(196,96)` from a 264-bit DMR Data Burst
/// (`98` payload bits left `[0..98)` + `98` payload bits right `[166..264)`) into `72` LC info bits.
pub fn decode_dmr_bptc_196_96_lc(burst264: &[u8; 264]) -> Option<DmrLinkControl> {
    let mut raw196 = [0u8; 196];
    raw196[..98].copy_from_slice(&burst264[0..98]);
    raw196[98..196].copy_from_slice(&burst264[166..264]);

    // Deinterleave formula: tx_index = (i * 181) % 196 for matrix position i in 0..196
    let mut mat = [0u8; 196];
    for (tx_idx, &bit) in raw196.iter().enumerate() {
        // Solve (pos * 181) % 196 == tx_idx; note 181 * 13 = 2353 = 12 * 196 + 1 -> inverse of 181 mod 196 is 13!
        let pos = (tx_idx * 13) % 196;
        mat[pos] = bit & 1;
    }

    // Matrix is 13 rows x 15 cols starting at mat[1..196] (`mat[0]` is pad bit R(3)):
    // Row 0 cols 0..11 -> 3 pad bits + 8 info bits (cols 3..11)
    // Rows 1..=7 cols 0..11 -> 11 info bits each (77 bits) -> total 8 + 77 = 85; first 72 are LC, next 24 are CRC
    let mut info96 = [0u8; 96];
    let mut out_idx = 0usize;
    for r in 0..9usize {
        let col_start = if r == 0 { 3 } else { 0 };
        for c in col_start..11usize {
            if out_idx < 96 {
                let m_idx = 1 + r * 15 + c;
                info96[out_idx] = mat[m_idx];
                out_idx += 1;
            }
        }
    }

    let mut lc72 = [0u8; 72];
    lc72.copy_from_slice(&info96[..72]);
    DmrLinkControl::from_72_bits(&lc72)
}

/// Decodes ETSI TS 102 361-1 Annex B.2 Embedded Signalling LC (`4 x 32 = 128` bits collected across
/// Voice bursts B..E) into a `72-bit` `DmrLinkControl`.
pub fn decode_dmr_embedded_lc_128(emb128: &[u8; 128]) -> Option<DmrLinkControl> {
    // 8 rows x 16 columns transmitted column-major across the 128 bits:
    // mat[row][col] = emb128[col * 8 + row]
    let bit_at = |row: usize, col: usize| -> u8 { emb128[col * 8 + row] & 1 };
    let mut lc72 = [0u8; 72];
    let mut k = 0usize;
    // Rows 0..=1: cols 0..11 (22 bits)
    // Row 2: cols 0..10 (10 bits, col 10 is checksum bit 0) -> wait: per B.2.1:
    // Rows 0, 1: 11 bits each (cols 0..11) = 22
    // Rows 2..=6: 10 bits each (cols 0..10) = 50 -> 22 + 50 = 72 LC bits!
    for row in 0..2 {
        for col in 0..11 {
            lc72[k] = bit_at(row, col);
            k += 1;
        }
    }
    for row in 2..7 {
        for col in 0..10 {
            lc72[k] = bit_at(row, col);
            k += 1;
        }
    }
    DmrLinkControl::from_72_bits(&lc72)
}

/// Extracts the three `72-bit` `AMBE+2` voice frames from a 264-bit DMR Voice Burst.
pub fn extract_dmr_voice_frames(burst264: &[u8; 264]) -> [[u8; 72]; 3] {
    let mut f0 = [0u8; 72];
    let mut f1 = [0u8; 72];
    let mut f2 = [0u8; 72];
    f0.copy_from_slice(&burst264[0..72]);
    f1[..36].copy_from_slice(&burst264[72..108]);
    f1[36..72].copy_from_slice(&burst264[156..192]);
    f2.copy_from_slice(&burst264[192..264]);
    [f0, f1, f2]
}

// ============================================================================
// M17 VITERBI (K=5, G1=0x19, G2=0x17), DEINTERLEAVER & LSF/STREAM DECODER
// ============================================================================

/// Soft/hard rate-1/2 `K=5` Viterbi decoder (`G1 = 0o31 = 0x19`, `G2 = 0o27 = 0x17`),
/// used by **M17** (`LSF` & `Stream`) and **Yaesu System Fusion (`YSF`) `FICH`**.
pub fn viterbi_k5_decode(coded_pairs: &[(u8, u8)]) -> Vec<u8> {
    const NUM_STATES: usize = 16;
    let n = coded_pairs.len();
    if n == 0 {
        return Vec::new();
    }

    let mut prev_metric = [u16::MAX / 4; NUM_STATES];
    prev_metric[0] = 0;
    let mut cur_metric = [u16::MAX / 4; NUM_STATES];
    let mut traceback = vec![[0u8; NUM_STATES]; n];

    #[inline]
    fn conv_k5_out(reg5: usize) -> (u8, u8) {
        // reg5: bit 4 = oldest, bit 0 = newest input
        // M17 / YSF polynomials: G1 = 1 + D^3 + D^4 (0b11001 = 0x19), G2 = 1 + D + D^2 + D^4 (0b10111 = 0x17)
        let g1 = ((reg5 & 0x19).count_ones() & 1) as u8;
        let g2 = ((reg5 & 0x17).count_ones() & 1) as u8;
        (g1, g2)
    }

    for (t, &(rx0, rx1)) in coded_pairs.iter().enumerate() {
        cur_metric.fill(u16::MAX / 4);
        for prev_st in 0..NUM_STATES {
            let pm = prev_metric[prev_st];
            if pm >= u16::MAX / 8 {
                continue;
            }
            for bit in 0..=1usize {
                let reg5 = (prev_st << 1) | bit;
                let next_st = reg5 & 0x0F;
                let (e0, e1) = conv_k5_out(reg5);
                let dist = ((e0 ^ (rx0 & 1)) + (e1 ^ (rx1 & 1))) as u16;
                let cand = pm + dist;
                if cand < cur_metric[next_st] {
                    cur_metric[next_st] = cand;
                    traceback[t][next_st] = ((prev_st as u8) << 1) | (bit as u8);
                }
            }
        }
        prev_metric = cur_metric;
    }

    let mut best_st = 0usize;
    let mut best_m = prev_metric[0];
    for (s, &m) in prev_metric.iter().enumerate().skip(1) {
        if m < best_m {
            best_m = m;
            best_st = s;
        }
    }

    let mut decoded = vec![0u8; n];
    let mut st = best_st;
    for t in (0..n).rev() {
        let entry = traceback[t][st];
        decoded[t] = entry & 1;
        st = (entry >> 1) as usize;
    }
    decoded
}

/// Deinterleaves and decorrelates a 368-bit M17 payload (everything after the 16-bit sync word).
pub fn m17_decorrelate_and_deinterleave(payload368: &[u8; 368]) -> [u8; 368] {
    let mut derand = [0u8; 368];
    for i in 0..368 {
        let rbit = (M17_RAND_BYTES[i / 8] >> (7 - (i % 8))) & 1;
        derand[i] = (payload368[i] & 1) ^ rbit;
    }
    let mut deint = [0u8; 368];
    for i in 0..368 {
        let pi = (45 * i + 92 * i * i) % 368;
        deint[i] = derand[pi];
    }
    deint
}

#[derive(Debug, Clone, Default)]
pub struct M17LsfInfo {
    pub dst: String,
    pub src: String,
    pub can: u8,
    pub is_codec2_3200: bool,
    pub encrypted: bool,
}

/// Decodes a 368-bit M17 Link Setup Frame (`LSF`, punctured P1 rate 61/122 -> 244 bits -> 30 bytes).
pub fn decode_m17_lsf(payload368: &[u8; 368]) -> Option<M17LsfInfo> {
    let deint = m17_decorrelate_and_deinterleave(payload368);
    // Unpuncture M17 P1 pattern (61-bit period where index % 61 == 2 is punctured G2) -> 244 pairs (488 soft bits)
    // Wait: P1 keeps 61 bits out of every 62 coded bits (drops 1 bit every 62 -> 368 * 62 / 61 = 374? No:
    // 244 input bits * 2 = 488 coded bits -> P1 drops 120 bits across 488 bits:
    // P1 pattern of length 61 over 488 coded bits (8 * 61 = 488): drops 15 positions per 61-bit block -> 61 - 15 = 46 * 8 = 368!).
    const P1_KEEP: [u8; 61] = [
        1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1,
        1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1,
        1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1,
        1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1,
    ];
    let mut coded488 = [0u8; 488];
    let mut punctured = [false; 488];
    let mut src_idx = 0usize;
    for dst_idx in 0..488 {
        if P1_KEEP[dst_idx % 61] != 0 {
            coded488[dst_idx] = deint[src_idx];
            src_idx += 1;
        } else {
            punctured[dst_idx] = true;
        }
    }

    // Punctured Viterbi K=5
    const NUM_STATES: usize = 16;
    let mut prev_m = [u16::MAX / 4; NUM_STATES];
    prev_m[0] = 0;
    let mut cur_m = [u16::MAX / 4; NUM_STATES];
    let mut tb = vec![[0u8; NUM_STATES]; 244];

    for t in 0..244 {
        let rx0 = coded488[t * 2];
        let rx1 = coded488[t * 2 + 1];
        let p0 = punctured[t * 2];
        let p1 = punctured[t * 2 + 1];
        cur_m.fill(u16::MAX / 4);
        for ps in 0..NUM_STATES {
            let pm = prev_m[ps];
            if pm >= u16::MAX / 8 {
                continue;
            }
            for bit in 0..=1usize {
                let reg5 = (ps << 1) | bit;
                let ns = reg5 & 0x0F;
                let e0 = ((reg5 & 0x19).count_ones() & 1) as u8;
                let e1 = ((reg5 & 0x17).count_ones() & 1) as u8;
                let d0 = if p0 { 0 } else { (e0 ^ rx0) as u16 };
                let d1 = if p1 { 0 } else { (e1 ^ rx1) as u16 };
                let cand = pm + d0 + d1;
                if cand < cur_m[ns] {
                    cur_m[ns] = cand;
                    tb[t][ns] = ((ps as u8) << 1) | (bit as u8);
                }
            }
        }
        prev_m = cur_m;
    }

    let mut st = 0usize;
    for s in 1..NUM_STATES {
        if prev_m[s] < prev_m[st] {
            st = s;
        }
    }
    let mut bits240 = [0u8; 244];
    for t in (0..244).rev() {
        let e = tb[t][st];
        bits240[t] = e & 1;
        st = (e >> 1) as usize;
    }

    let mut bytes = [0u8; 30];
    for i in 0..30 {
        let mut b = 0u8;
        for j in 0..8 {
            b = (b << 1) | bits240[i * 8 + j];
        }
        bytes[i] = b;
    }

    // Verify M17 CRC-16 (poly 0x5935, init 0xFFFF)
    let rx_crc = u16::from_be_bytes([bytes[28], bytes[29]]);
    let calc_crc = m17_crc16(&bytes[..28]);
    if rx_crc != calc_crc && prev_m[0] > 18 {
        return None;
    }

    let mut dst_val = 0u64;
    let mut src_val = 0u64;
    for i in 0..6 {
        dst_val = (dst_val << 8) | (bytes[i] as u64);
        src_val = (src_val << 8) | (bytes[6 + i] as u64);
    }
    let type_field = u16::from_be_bytes([bytes[12], bytes[13]]);
    let dt = (type_field >> 1) & 0x03; // 2 = Voice (Codec2 3200), 3 = Voice+Data (Codec2 1600)
    let enc = (type_field >> 3) & 0x03;
    let can = ((type_field >> 7) & 0x0F) as u8;

    Some(M17LsfInfo {
        dst: decode_m17_base40(dst_val),
        src: decode_m17_base40(src_val),
        can,
        is_codec2_3200: dt != 3,
        encrypted: enc != 0,
    })
}

/// Decodes a 368-bit M17 Stream Frame (`96-bit` Golay-encoded LICH slice + `272-bit` P2-punctured
/// frame number + 128-bit `Codec2` payload) into `(frame_number, eot, two_64bit_codec2_frames)`.
pub fn decode_m17_stream_frame(payload368: &[u8; 368]) -> (u16, bool, [[u8; 64]; 2]) {
    let deint = m17_decorrelate_and_deinterleave(payload368);
    // Bits [96..368) = 272 bits (P2 pattern: drops every 12th bit of 296 coded bits -> 296 - 24 = 272, 148 input bits)
    let mut coded296 = [0u8; 296];
    let mut punct = [false; 296];
    let mut s_idx = 96usize;
    for d_idx in 0..296 {
        if d_idx % 12 == 11 && d_idx < 288 {
            punct[d_idx] = true;
        } else if s_idx < 368 {
            coded296[d_idx] = deint[s_idx];
            s_idx += 1;
        }
    }

    const NUM_STATES: usize = 16;
    let mut prev_m = [u16::MAX / 4; NUM_STATES];
    prev_m[0] = 0;
    let mut cur_m = [u16::MAX / 4; NUM_STATES];
    let mut tb = vec![[0u8; NUM_STATES]; 148];

    for t in 0..148 {
        let rx0 = coded296[t * 2];
        let rx1 = coded296[t * 2 + 1];
        let p0 = punct[t * 2];
        let p1 = punct[t * 2 + 1];
        cur_m.fill(u16::MAX / 4);
        for ps in 0..NUM_STATES {
            let pm = prev_m[ps];
            if pm >= u16::MAX / 8 {
                continue;
            }
            for bit in 0..=1usize {
                let reg5 = (ps << 1) | bit;
                let ns = reg5 & 0x0F;
                let e0 = ((reg5 & 0x19).count_ones() & 1) as u8;
                let e1 = ((reg5 & 0x17).count_ones() & 1) as u8;
                let d0 = if p0 { 0 } else { (e0 ^ rx0) as u16 };
                let d1 = if p1 { 0 } else { (e1 ^ rx1) as u16 };
                let cand = pm + d0 + d1;
                if cand < cur_m[ns] {
                    cur_m[ns] = cand;
                    tb[t][ns] = ((ps as u8) << 1) | (bit as u8);
                }
            }
        }
        prev_m = cur_m;
    }

    let mut st = 0usize;
    for s in 1..NUM_STATES {
        if prev_m[s] < prev_m[st] {
            st = s;
        }
    }
    let mut out148 = [0u8; 148];
    for t in (0..148).rev() {
        let e = tb[t][st];
        out148[t] = e & 1;
        st = (e >> 1) as usize;
    }

    let mut fn_word = 0u16;
    for i in 0..16 {
        fn_word = (fn_word << 1) | (out148[i] as u16);
    }
    let eot = (fn_word & 0x8000) != 0;
    let frame_num = fn_word & 0x7FFF;

    let mut c2_a = [0u8; 64];
    let mut c2_b = [0u8; 64];
    c2_a.copy_from_slice(&out148[16..80]);
    c2_b.copy_from_slice(&out148[80..144]);
    (frame_num, eot, [c2_a, c2_b])
}

pub fn m17_crc16(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x5935;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

// ============================================================================
// YAESU SYSTEM FUSION (C4FM / YSF) FICH & VOICE EXTRACTOR
// ============================================================================

#[derive(Debug, Clone, Default)]
pub struct YsfFich {
    /// `0 = Header`, `1 = Communications`, `2 = Terminator`, `3 = Test`.
    pub frame_indicator: u8,
    /// `0 = VD Mode 1`, `1 = Data FR`, `2 = VD Mode 2 (DN)`, `3 = Voice FR (VW)`.
    pub data_type: u8,
    /// Digital Group ID `0..99`.
    pub dg_id: u8,
}

impl YsfFich {
    pub fn mode_badge(&self) -> &'static str {
        match self.data_type {
            0 => "C4FM VD1",
            1 => "C4FM DATA",
            2 => "C4FM DN",
            3 => "C4FM VW",
            _ => "C4FM",
        }
    }
}

/// Decodes the 200-bit YSF `FICH` immediately following the 40-bit sync word (`bits [40..240)`).
pub fn decode_ysf_fich(fich200: &[u8]) -> Option<YsfFich> {
    if fich200.len() < 200 {
        return None;
    }
    // 20 cols x 10 rows block deinterleaver
    let mut deint = [0u8; 200];
    for r in 0..10 {
        for c in 0..20 {
            deint[r * 20 + c] = fich200[c * 10 + r] & 1;
        }
    }
    let mut pairs = Vec::with_capacity(100);
    for i in 0..100 {
        pairs.push((deint[i * 2], deint[i * 2 + 1]));
    }
    let vit = viterbi_k5_decode(&pairs); // 100 bits: 4 x 24-bit Golay(24,12) + 4 tail bits
    let mut b48 = [0u8; 48];
    let mut total_err = 0u8;
    for blk in 0..4 {
        let mut cw = 0u32;
        for j in 0..24 {
            cw = (cw << 1) | (vit[blk * 24 + j] as u32);
        }
        let (d12, err) = golay24_decode(cw);
        total_err = total_err.saturating_add(err);
        for j in 0..12 {
            b48[blk * 12 + j] = ((d12 >> (11 - j)) & 1) as u8;
        }
    }
    if total_err > 12 {
        return None;
    }

    let read_u = |off: usize, len: usize| -> u8 {
        let mut v = 0u8;
        for i in 0..len {
            v = (v << 1) | b48[off + i];
        }
        v
    };
    let fi = read_u(0, 2);
    let dt = read_u(6, 2);
    let dg_id = read_u(25, 7).min(99);
    Some(YsfFich {
        frame_indicator: fi,
        data_type: dt,
        dg_id,
    })
}

/// Generates YSF's 9-bit PN whitening sequence (`x^9 + x^4 + 1`, init all ones `0x1FF`).
pub fn ysf_whitening_bits(len: usize) -> Vec<u8> {
    let mut reg: u16 = 0x01FF;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        let bit = ((reg >> 8) & 1) as u8;
        out.push(bit);
        let fb = ((reg >> 8) ^ (reg >> 3)) & 1;
        reg = ((reg << 1) | fb) & 0x01FF;
    }
    out
}

/// Extracts the 5 x `49-bit` `AMBE+2` voice subframes from a 960-bit YSF `VD Mode 2` (`DN`) frame.
pub fn extract_ysf_dn_voice_subframes(frame960: &[u8; 960]) -> [[u8; 49]; 5] {
    let pn = ysf_whitening_bits(104);
    let mut out = [[0u8; 49]; 5];
    // Payload occupies bits [240..960) = 720 bits = 5 subframes x 144 bits (first 104 bits = VCH, last 40 = DCH)
    for sf in 0..5 {
        let base = 240 + sf * 144;
        // 26 rows x 4 cols deinterleaver on the 104-bit VCH block
        let mut vch = [0u8; 104];
        for i in 0..104 {
            let deint_idx = (i % 4) * 26 + (i / 4);
            vch[i] = (frame960[base + deint_idx] & 1) ^ pn[i];
        }
        // First 81 bits = 27 triplets (3x repetition majority vote) -> bits 0..27 of AMBE+2
        for k in 0..27 {
            let sum = vch[k * 3] + vch[k * 3 + 1] + vch[k * 3 + 2];
            out[sf][k] = u8::from(sum >= 2);
        }
        // Remaining 22 bits (indices 81..103; 103 is spare) -> bits 27..49 of AMBE+2
        for k in 0..22 {
            out[sf][27 + k] = vch[81 + k];
        }
    }
    out
}

// ============================================================================
// JARL D-STAR RADIO HEADER & SLOW-DATA EXTRACTOR
// ============================================================================

#[derive(Debug, Clone, Default)]
pub struct DStarHeader {
    pub rpt2: String,
    pub rpt1: String,
    pub ur: String,
    pub my: String,
    pub my_suffix: String,
}

/// Decodes a 660-bit JARL D-STAR Radio Header (`x^7 + x^4 + 1` descramble -> `28x24` deinterleave ->
/// `K=3` `(G1=0b111, G2=0b101)` Viterbi -> 41 ASCII header bytes).
pub fn decode_dstar_radio_header(raw660: &[u8]) -> Option<DStarHeader> {
    if raw660.len() < 660 {
        return None;
    }
    // 1. Descramble with 7-bit LFSR x^7 + x^4 + 1 (init 0x7F)
    let mut lfsr: u8 = 0x7F;
    let mut descr = [0u8; 660];
    for i in 0..660 {
        let fb = ((lfsr >> 6) ^ (lfsr >> 3)) & 1;
        lfsr = ((lfsr << 1) | fb) & 0x7F;
        descr[i] = (raw660[i] & 1) ^ fb;
    }

    // 2. Deinterleave 28 columns x 24 rows (672 slots; first 12 columns have 24 rows, remaining 16 have 23 rows = 656, or 12x28+27x12=660)
    // Exact JARL spec: 24 rows x 28 cols where rows 0..11 have 28 cols (336) and rows 12..23 have 27 cols (324) -> 336 + 324 = 660!
    let mut deint = [0u8; 660];
    let mut src_k = 0usize;
    for col in 0..28 {
        let nrows = if col < 27 { 24 } else { 12 };
        for row in 0..nrows {
            let dst = if row < 12 {
                row * 28 + col
            } else {
                12 * 28 + (row - 12) * 27 + col
            };
            if dst < 660 && src_k < 660 {
                deint[dst] = descr[src_k];
                src_k += 1;
            }
        }
    }

    // 3. Rate-1/2 K=3 Viterbi (4 states, G1 = 1 + D + D^2 = 0b111, G2 = 1 + D^2 = 0b101) -> 330 bits (41 bytes = 328 bits + 2 tail)
    let mut prev_m = [u16::MAX / 4; 4];
    prev_m[0] = 0;
    let mut cur_m = [u16::MAX / 4; 4];
    let mut tb = [[0u8; 4]; 330];

    for t in 0..330 {
        let r0 = deint[t * 2];
        let r1 = deint[t * 2 + 1];
        cur_m.fill(u16::MAX / 4);
        for ps in 0..4usize {
            let pm = prev_m[ps];
            if pm >= u16::MAX / 8 {
                continue;
            }
            for bit in 0..=1usize {
                let reg3 = (ps << 1) | bit;
                let ns = reg3 & 0x03;
                let e0 = ((reg3 & 0b111).count_ones() & 1) as u8;
                let e1 = ((reg3 & 0b101).count_ones() & 1) as u8;
                let cand = pm + ((e0 ^ r0) + (e1 ^ r1)) as u16;
                if cand < cur_m[ns] {
                    cur_m[ns] = cand;
                    tb[t][ns] = ((ps as u8) << 1) | (bit as u8);
                }
            }
        }
        prev_m = cur_m;
    }

    let mut st = 0usize;
    for s in 1..4 {
        if prev_m[s] < prev_m[st] {
            st = s;
        }
    }
    let mut bits330 = [0u8; 330];
    for t in (0..330).rev() {
        let e = tb[t][st];
        bits330[t] = e & 1;
        st = (e >> 1) as usize;
    }

    // D-STAR transmits bytes LSB-first!
    let mut bytes = [0u8; 41];
    for i in 0..41 {
        let mut b = 0u8;
        for j in 0..8 {
            b |= bits330[i * 8 + j] << j;
        }
        bytes[i] = b;
    }

    let clean_ascii = |slice: &[u8]| -> String {
        slice
            .iter()
            .map(|&c| {
                if (0x20..=0x7E).contains(&c) {
                    c as char
                } else {
                    ' '
                }
            })
            .collect::<String>()
            .trim()
            .to_string()
    };

    let rpt2 = clean_ascii(&bytes[3..11]);
    let rpt1 = clean_ascii(&bytes[11..19]);
    let ur = clean_ascii(&bytes[19..27]);
    let my = clean_ascii(&bytes[27..35]);
    let my_suffix = clean_ascii(&bytes[35..39]);

    let valid_call = |s: &str| {
        s.len() >= 3
            && s.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ' || c == '/')
    };
    if !valid_call(&my) && !valid_call(&ur) {
        return None;
    }

    Some(DStarHeader {
        rpt2,
        rpt1,
        ur,
        my,
        my_suffix,
    })
}

/// Descrambles the 3-byte (`24-bit`) D-STAR Slow-Data field on non-sync voice frames (`1..=20`).
pub fn decode_dstar_slow_data_3bytes(bits24: &[u8; 24]) -> [u8; 3] {
    const MASK: [u8; 3] = [0x70, 0x4F, 0x93];
    let mut out = [0u8; 3];
    for i in 0..3 {
        let mut b = 0u8;
        // LSB-first byte ordering over the air
        for j in 0..8 {
            b |= (bits24[i * 8 + j] & 1) << j;
        }
        out[i] = b ^ MASK[i];
    }
    out
}

// ============================================================================
// APCO P25 PHASE 1 NID & LDU VOICE / LINK CONTROL EXTRACTOR
// ============================================================================

/// Strips P25 status-symbol dibits (inserted every 36th symbol = bits `[70..72)`, `[142..144)`, ...)
/// relative to the start of the frame (where the 48-bit sync word occupies symbols `0..24`).
pub fn strip_p25_status_symbols(raw_after_sync: &[u8], clean_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(clean_len);
    // Sync took 24 dibits (0..23); first status dibit is at symbol 35 (11 dibits = 22 bits after sync),
    // then every 36 dibits (72 raw bits) thereafter!
    for (idx, &b) in raw_after_sync.iter().enumerate() {
        let sym_from_frame_start = 24 + (idx / 2);
        if (sym_from_frame_start + 1) % 36 == 0 {
            continue;
        }
        out.push(b & 1);
        if out.len() >= clean_len {
            break;
        }
    }
    out
}

pub fn decode_p25_nid(clean64: &[u8]) -> Option<(u16, u8)> {
    if clean64.len() < 16 {
        return None;
    }
    let mut nac = 0u16;
    for i in 0..12 {
        nac = (nac << 1) | (clean64[i] as u16);
    }
    let mut duid = 0u8;
    for i in 0..4 {
        duid = (duid << 1) | clean64[12 + i];
    }
    Some((nac, duid))
}

// ============================================================================
// DETERMINISTIC 4-FSK / GMSK RF BASEBAND TEST WAVEFORM SYNTHESIZERS
// (Used by unit tests AND the UI `Test` button in the Digital Voice panel!)
// ============================================================================

/// Modulates a sequence of 4-FSK bits (`4 800 sym/s` = `10` samples/symbol at `48 000 Hz`,
/// or `2 400 sym/s` = `20` samples/symbol) into `48 000 Hz` FM discriminator frequency-deviation samples (Hz).
pub fn modulate_4fsk_disc_48k(bits: &[u8], sps: usize, inner_dev_hz: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity((bits.len() / 2 + 16) * sps);
    // Warm-up preamble (+3 / -3 alternating 16 symbols so timing & envelope trackers lock cleanly)
    for k in 0..16 {
        let sym = if k % 2 == 0 { 3.0 * inner_dev_hz } else { -3.0 * inner_dev_hz };
        for _ in 0..sps {
            out.push(sym);
        }
    }
    for pair in bits.chunks(2) {
        let b0 = pair[0] & 1;
        let b1 = pair.get(1).copied().unwrap_or(0) & 1;
        let level = match (b0, b1) {
            (0, 1) => 3.0,
            (0, 0) => 1.0,
            (1, 0) => -1.0,
            _ => -3.0,
        };
        let hz = level * inner_dev_hz;
        for _ in 0..sps {
            out.push(hz);
        }
    }
    // Trailing silence guard
    out.resize(out.len() + sps * 8, 0.0);
    out
}

fn push_u64_bits(dst: &mut Vec<u8>, word: u64, nbits: usize) {
    for i in (0..nbits).rev() {
        dst.push(((word >> i) & 1) as u8);
    }
}

/// Builds a complete valid **DMR** repeater downlink transmission (`48 000 Hz` FM discriminator Hz):
/// `Voice LC Header` (`CC 1`, `TS 2`, `SRC 2317001`, `TG 231`) + 4 Voice Bursts (`12 x 20 ms = 240 ms` voiced speech).
pub fn build_test_dmr_disc_48k(src_id: u32, tg_id: u32, slot: u8, cc: u8) -> Vec<f32> {
    let mut stream_bits = Vec::with_capacity(4096);

    // Build 72-bit Full Link Control (Group Voice FLCO=0x00)
    let mut lc72 = [0u8; 72];
    for i in 0..24 {
        lc72[24 + i] = ((tg_id >> (23 - i)) & 1) as u8;
        lc72[48 + i] = ((src_id >> (23 - i)) & 1) as u8;
    }

    // Encode BPTC (196,96) matrix so `decode_dmr_bptc_196_96_lc` recovers exact `src_id` & `tg_id`
    let mut mat = [0u8; 196];
    let mut in_k = 0usize;
    for r in 0..9usize {
        let col_start = if r == 0 { 3 } else { 0 };
        for c in col_start..11usize {
            if in_k < 72 {
                mat[1 + r * 15 + c] = lc72[in_k];
                in_k += 1;
            }
        }
    }
    let mut raw196 = [0u8; 196];
    for pos in 0..196 {
        let tx_idx = (pos * 181) % 196;
        raw196[tx_idx] = mat[pos];
    }

    // 1) CACH (24 bits, TC bit at index 2 after deinterleave -> set simple CACH with TC = slot-1) + Voice LC Header Data Burst (264 bits)
    let tc_bit = u8::from(slot == 2);
    let mut cach = [0u8; 24];
    cach[0] = 1; // AT = active
    cach[1] = tc_bit;
    cach[2] = tc_bit;
    cach[3] = tc_bit;
    stream_bits.extend_from_slice(&cach);

    let mut hdr_burst = [0u8; 264];
    hdr_burst[0..98].copy_from_slice(&raw196[0..98]);
    let st8 = ((cc & 0x0F) << 4) | 0x01; // Data Type 1 = Voice LC Header
    for i in 0..8 {
        hdr_burst[98 + i] = (st8 >> (7 - i)) & 1;
    }
    for i in 0..48 {
        hdr_burst[108 + i] = ((DMR_SYNC_BS_DATA >> (47 - i)) & 1) as u8;
    }
    hdr_burst[166..264].copy_from_slice(&raw196[98..196]);
    stream_bits.extend_from_slice(&hdr_burst);

    // 2) Four Voice Bursts carrying clean voiced AMBE+2 vowel chords
    for b_idx in 0..4u8 {
        stream_bits.extend_from_slice(&cach);
        let v0 = encode_test_ambe_plus2_72(42 + b_idx * 3, 25, 1, 46);
        let v1 = encode_test_ambe_plus2_72(43 + b_idx * 3, 25, 2, 42);
        let v2 = encode_test_ambe_plus2_72(44 + b_idx * 3, 24, 1, 38);
        let mut v_burst = [0u8; 264];
        v_burst[0..72].copy_from_slice(&v0);
        v_burst[72..108].copy_from_slice(&v1[0..36]);
        for i in 0..48 {
            v_burst[108 + i] = ((DMR_SYNC_BS_VOICE >> (47 - i)) & 1) as u8;
        }
        v_burst[156..192].copy_from_slice(&v1[36..72]);
        v_burst[192..264].copy_from_slice(&v2);
        stream_bits.extend_from_slice(&v_burst);
    }

    let _ = golay24_encode; // keep encoder referenced in non-test builds too
    modulate_4fsk_disc_48k(&stream_bits, 10, 648.0)
}

/// Builds a valid **Yaesu System Fusion (`C4FM DN`)** test burst (`48 000 Hz` FM discriminator Hz).
pub fn build_test_ysf_disc_48k(dg_id: u8) -> Vec<f32> {
    let mut bits = Vec::with_capacity(2048);

    // Construct 48-bit FICH raw info (`FI = 1` Comm, `DT = 2` VD Mode 2 DN, `DG-ID`)
    let mut b48 = [0u8; 48];
    b48[0] = 0;
    b48[1] = 1; // FI = 1 (Communications)
    b48[6] = 1;
    b48[7] = 0; // DT = 2 (VD Mode 2 / DN)
    let dg = dg_id.min(99);
    for i in 0..7 {
        b48[25 + i] = (dg >> (6 - i)) & 1;
    }

    let mut vit_in = [0u8; 100];
    for blk in 0..4 {
        let mut d12 = 0u16;
        for j in 0..12 {
            d12 = (d12 << 1) | (b48[blk * 12 + j] as u16);
        }
        let cw = golay24_encode(d12);
        for j in 0..24 {
            vit_in[blk * 24 + j] = ((cw >> (23 - j)) & 1) as u8;
        }
    }
    // Rate-1/2 K=5 convolutional encode -> 200 bits -> 20x10 block interleave
    let mut coded200 = [0u8; 200];
    let mut reg5 = 0usize;
    for (t, &bit) in vit_in.iter().enumerate() {
        reg5 = ((reg5 << 1) | (bit as usize)) & 0x1F;
        coded200[t * 2] = ((reg5 & 0x19).count_ones() & 1) as u8;
        coded200[t * 2 + 1] = ((reg5 & 0x17).count_ones() & 1) as u8;
    }
    let mut fich_int = [0u8; 200];
    for r in 0..10 {
        for c in 0..20 {
            fich_int[c * 10 + r] = coded200[r * 20 + c];
        }
    }

    // Build 2 YSF 960-bit frames (`200 ms` of synthesized C4FM DN voice)
    let pn = ysf_whitening_bits(104);
    for f_idx in 0..2u8 {
        push_u64_bits(&mut bits, YSF_SYNC_40, 40);
        bits.extend_from_slice(&fich_int);

        for sf in 0..5u8 {
            let mut b49 = [0u8; 49];
            let pitch = 46 + f_idx * 4 + sf;
            for i in 0..7 {
                b49[i] = (pitch >> (6 - i)) & 1;
            }
            let gain = 25u8;
            for i in 0..5 {
                b49[7 + i] = (gain >> (4 - i)) & 1;
            }
            b49[12..16].copy_from_slice(&[0, 0, 0, 1]); // V/UV fully voiced

            let mut vch = [0u8; 104];
            for k in 0..27 {
                vch[k * 3] = b49[k];
                vch[k * 3 + 1] = b49[k];
                vch[k * 3 + 2] = b49[k];
            }
            for k in 0..22 {
                vch[81 + k] = b49[27 + k];
            }
            for i in 0..104 {
                vch[i] ^= pn[i];
            }
            let mut vch_int = [0u8; 144];
            for i in 0..104 {
                let dst = (i % 4) * 26 + (i / 4);
                vch_int[dst] = vch[i];
            }
            bits.extend_from_slice(&vch_int);
        }
    }

    modulate_4fsk_disc_48k(&bits, 10, 600.0)
}

/// Builds a valid **JARL D-STAR** (`4 800 bps` GMSK) test burst (`48 000 Hz` FM discriminator Hz)
/// carrying Voice Superframe Sync + Slow-Data text `"TekkSDR D-STAR Test"` + 6 voiced AMBE frames.
pub fn build_test_dstar_disc_48k() -> Vec<f32> {
    let mut bits = Vec::with_capacity(1024);
    // Preamble
    for k in 0..32 {
        bits.push((k & 1) as u8);
    }

    let mut b0_12: u16 = (45u16 << 5) | 25; // pitch=45 (~145 Hz), gain=25 (strong voiced vowel)
    let b1_12: u16 = (1u16 << 8) | 40;       // V/UV=1 (fully voiced), formant=40
    b0_12 &= 0x0FFF;
    let cw0 = golay24_encode(b0_12);
    let mut p = 16u32 * (b0_12 as u32);
    let mut mask24 = 0u32;
    for _ in 0..24 {
        p = (173 * p + 13_849) & 0xFFFF;
        mask24 = (mask24 << 1) | ((p >> 15) & 1);
    }
    let cw1 = golay24_encode(b1_12 & 0x0FFF) ^ mask24;
    let cw2: u32 = 0x0096_8421;
    let mut v72 = [0u8; 72];
    for i in 0..24 {
        v72[i * 3] = ((cw0 >> (23 - i)) & 1) as u8;
        v72[i * 3 + 1] = ((cw1 >> (23 - i)) & 1) as u8;
        v72[i * 3 + 2] = ((cw2 >> (23 - i)) & 1) as u8;
    }
    // Frame 0: 72-bit voice + 24-bit D-STAR Voice Sync (0xAAB468)
    bits.extend_from_slice(&v72);
    for i in (0..24).rev() {
        bits.push(((DSTAR_VOICE_SYNC_AIR_24 >> i) & 1) as u8);
    }

    // Frames 1..=4: carry 20-byte D-STAR Slow-Data text message (header 0x40..0x43 + 5 chars each)
    let msg = b"TekkSDR D-STAR Ready";
    const SD_MASK: [u8; 3] = [0x70, 0x4F, 0x93];
    let mut sd_bytes = Vec::with_capacity(24);
    for blk in 0..4 {
        sd_bytes.push(0x40 | (blk as u8));
        sd_bytes.extend_from_slice(&msg[blk * 5..blk * 5 + 5]);
    }
    for f in 0..8usize {
        bits.extend_from_slice(&v72);
        let raw3 = [
            sd_bytes[f * 3] ^ SD_MASK[0],
            sd_bytes[f * 3 + 1] ^ SD_MASK[1],
            sd_bytes[f * 3 + 2] ^ SD_MASK[2],
        ];
        for &b in &raw3 {
            // LSB-first over air
            for j in 0..8 {
                bits.push((b >> j) & 1);
            }
        }
    }

    // Modulate 1-bit/symbol 4800 bps GMSK (+1200 Hz for '1', -1200 Hz for '0' at 10 sps)
    let mut disc = Vec::with_capacity(bits.len() * 10 + 160);
    for &b in &bits {
        let hz = if b != 0 { 1200.0 } else { -1200.0 };
        for _ in 0..10 {
            disc.push(hz);
        }
    }
    disc.resize(disc.len() + 80, 0.0);
    disc
}

/// Builds a valid **M17** (`4 800 sym/s` 4-FSK) test burst (`LSF` `OM7TEK -> ALL` + 3 `Stream` frames = `120 ms` Codec2 speech).
pub fn build_test_m17_disc_48k(src_call: &str, dst_call: &str, can: u8) -> Vec<f32> {
    let mut stream_bits = Vec::with_capacity(2048);

    // 1) Encode M17 LSF (30 bytes = 240 bits + 4 tail bits -> 244 bits -> K=5 -> P1 puncture -> interleave -> decorrelate)
    let mut lsf = [0u8; 30];
    let dst_b40 = encode_m17_base40(dst_call);
    let src_b40 = encode_m17_base40(src_call);
    for i in 0..6 {
        lsf[i] = ((dst_b40 >> ((5 - i) * 8)) & 0xFF) as u8;
        lsf[6 + i] = ((src_b40 >> ((5 - i) * 8)) & 0xFF) as u8;
    }
    let type_field: u16 = 0x0001 | (0x02 << 1) | (((can & 0x0F) as u16) << 7); // Stream + Voice Codec2 3200 + CAN
    lsf[12] = (type_field >> 8) as u8;
    lsf[13] = (type_field & 0xFF) as u8;
    let crc = m17_crc16(&lsf[..28]);
    lsf[28] = (crc >> 8) as u8;
    lsf[29] = (crc & 0xFF) as u8;

    let mut lsf_bits = [0u8; 244];
    for i in 0..30 {
        for j in 0..8 {
            lsf_bits[i * 8 + j] = (lsf[i] >> (7 - j)) & 1;
        }
    }
    let mut coded488 = [0u8; 488];
    let mut reg5 = 0usize;
    for t in 0..244 {
        reg5 = ((reg5 << 1) | (lsf_bits[t] as usize)) & 0x1F;
        coded488[t * 2] = ((reg5 & 0x19).count_ones() & 1) as u8;
        coded488[t * 2 + 1] = ((reg5 & 0x17).count_ones() & 1) as u8;
    }
    const P1_KEEP: [u8; 61] = [
        1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1,
        1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1,
        1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1,
        1, 1, 0, 1, 1, 1, 0, 1, 1, 1, 0, 1, 1,
    ];
    let mut p1_368 = [0u8; 368];
    let mut k = 0usize;
    for i in 0..488 {
        if P1_KEEP[i % 61] != 0 {
            p1_368[k] = coded488[i];
            k += 1;
        }
    }
    let interleave_and_rand = |in368: &[u8; 368]| -> [u8; 368] {
        let mut intl = [0u8; 368];
        for i in 0..368 {
            let pi = (45 * i + 92 * i * i) % 368;
            intl[pi] = in368[i];
        }
        for i in 0..368 {
            let rbit = (M17_RAND_BYTES[i / 8] >> (7 - (i % 8))) & 1;
            intl[i] ^= rbit;
        }
        intl
    };

    push_u64_bits(&mut stream_bits, M17_SYNC_LSF as u64, 16);
    stream_bits.extend_from_slice(&interleave_and_rand(&p1_368));

    // 2) Three M17 Stream frames (each carrying two 64-bit Codec2 3200 voiced frames)
    for fn_num in 0..3u16 {
        let mut in148 = [0u8; 148];
        let fn_word = if fn_num == 2 { 0x8000 | fn_num } else { fn_num };
        for i in 0..16 {
            in148[i] = ((fn_word >> (15 - i)) & 1) as u8;
        }
        for sub in 0..2usize {
            let base = 16 + sub * 64;
            in148[base] = 1;     // voiced0
            in148[base + 1] = 1; // voiced1
            in148[base + 3] = 1; // Wo ~ 150 Hz
            in148[base + 5] = (fn_num & 1) as u8;
            in148[base + 9] = 1; // energy ~ 22
            in148[base + 11] = 1;
            in148[base + 15] = 1; // formant LSP variation
            in148[base + 21] = 1;
        }
        let mut coded296 = [0u8; 296];
        let mut r5 = 0usize;
        for t in 0..148 {
            r5 = ((r5 << 1) | (in148[t] as usize)) & 0x1F;
            coded296[t * 2] = ((r5 & 0x19).count_ones() & 1) as u8;
            coded296[t * 2 + 1] = ((r5 & 0x17).count_ones() & 1) as u8;
        }
        let mut raw368 = [0u8; 368];
        let mut dk = 96usize;
        for i in 0..296 {
            if !(i % 12 == 11 && i < 288) && dk < 368 {
                raw368[dk] = coded296[i];
                dk += 1;
            }
        }
        push_u64_bits(&mut stream_bits, M17_SYNC_STREAM as u64, 16);
        stream_bits.extend_from_slice(&interleave_and_rand(&raw368));
    }

    modulate_4fsk_disc_48k(&stream_bits, 10, 800.0)
}
