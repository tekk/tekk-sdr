//! Pure-Rust port of `rtl_433`'s `bitbuffer_t` (`bitbuffer.c`) and bit/CRC utilities (`bit_util.c`).

pub const BITBUF_ROWS: usize = 32;
pub const BITBUF_COLS: usize = 64; // 512 bits per row

#[derive(Debug, Clone)]
pub struct BitBuffer {
    pub num_rows: usize,
    pub bb: [[u8; BITBUF_COLS]; BITBUF_ROWS],
    pub bits_per_row: [u16; BITBUF_ROWS],
    pub syncs_before_row: [u16; BITBUF_ROWS],
}

impl Default for BitBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl BitBuffer {
    pub fn new() -> Self {
        Self {
            num_rows: 1,
            bb: [[0u8; BITBUF_COLS]; BITBUF_ROWS],
            bits_per_row: [0u16; BITBUF_ROWS],
            syncs_before_row: [0u16; BITBUF_ROWS],
        }
    }

    pub fn clear(&mut self) {
        self.num_rows = 1;
        self.bb[0].fill(0);
        self.bits_per_row.fill(0);
        self.syncs_before_row.fill(0);
    }

    pub fn has_data(&self) -> bool {
        self.bits_per_row[0] > 0 || self.num_rows > 1
    }

    #[inline]
    pub fn add_bit(&mut self, bit: u8) {
        if self.num_rows == 0 {
            self.num_rows = 1;
        }
        let row = self.num_rows - 1;
        let bit_pos = self.bits_per_row[row] as usize;
        if bit_pos < BITBUF_COLS * 8 {
            let col_idx = bit_pos / 8;
            let bit_idx = 7 - (bit_pos % 8);
            if bit != 0 {
                self.bb[row][col_idx] |= 1 << bit_idx;
            } else {
                self.bb[row][col_idx] &= !(1 << bit_idx);
            }
            self.bits_per_row[row] += 1;
        }
    }

    pub fn add_row(&mut self) {
        if self.num_rows == 0 {
            self.num_rows = 1;
        }
        let cur = self.num_rows - 1;
        if self.bits_per_row[cur] > 0 && self.num_rows < BITBUF_ROWS {
            self.num_rows += 1;
            let next = self.num_rows - 1;
            self.bb[next].fill(0);
            self.bits_per_row[next] = 0;
            self.syncs_before_row[next] = 0;
        }
    }

    pub fn add_sync(&mut self) {
        if self.num_rows == 0 {
            self.num_rows = 1;
        }
        let cur = self.num_rows - 1;
        if self.bits_per_row[cur] > 0 {
            self.add_row();
        }
        let target = self.num_rows - 1;
        self.syncs_before_row[target] = self.syncs_before_row[target].saturating_add(1);
    }

    pub fn invert(&mut self) {
        for r in 0..self.num_rows {
            let nbytes = (self.bits_per_row[r] as usize).div_ceil(8);
            for b in &mut self.bb[r][..nbytes] {
                *b = !*b;
            }
            let rem = (self.bits_per_row[r] % 8) as u8;
            if rem != 0 && nbytes > 0 {
                let mask = 0xFFu8 << (8 - rem);
                self.bb[r][nbytes - 1] &= mask;
            }
        }
    }

    #[inline]
    pub fn bit_at(&self, row: usize, bit_pos: usize) -> u8 {
        if row >= self.num_rows || bit_pos >= self.bits_per_row[row] as usize {
            return 0;
        }
        (self.bb[row][bit_pos / 8] >> (7 - (bit_pos % 8))) & 1
    }

    pub fn extract_bytes(&self, row: usize, bit_offset: usize, dst: &mut [u8], num_bits: usize) {
        dst.fill(0);
        if row >= self.num_rows {
            return;
        }
        let avail = (self.bits_per_row[row] as usize).saturating_sub(bit_offset);
        let take = num_bits.min(avail).min(dst.len() * 8);
        for i in 0..take {
            if self.bit_at(row, bit_offset + i) != 0 {
                dst[i / 8] |= 1 << (7 - (i % 8));
            }
        }
    }

    /// Searches `row` starting at `start_bit` for `pattern` (`pattern_bits` MSB-aligned).
    /// Returns the bit index of the start of `pattern`, or `bits_per_row[row]` if not found.
    pub fn search(
        &self,
        row: usize,
        start_bit: usize,
        pattern: &[u8],
        pattern_bits: usize,
    ) -> usize {
        if row >= self.num_rows || pattern_bits == 0 {
            return 0;
        }
        let row_len = self.bits_per_row[row] as usize;
        if start_bit + pattern_bits > row_len {
            return row_len;
        }
        'outer: for pos in start_bit..=(row_len - pattern_bits) {
            for k in 0..pattern_bits {
                let p_bit = (pattern[k / 8] >> (7 - (k % 8))) & 1;
                if self.bit_at(row, pos + k) != p_bit {
                    continue 'outer;
                }
            }
            return pos;
        }
        row_len
    }

    /// Finds the first row with `>= min_bits` that repeats identically at least `min_repeats` times.
    pub fn find_repeated_row(&self, min_repeats: usize, min_bits: u16) -> Option<usize> {
        for r in 0..self.num_rows {
            let bits = self.bits_per_row[r];
            if bits < min_bits {
                continue;
            }
            let mut count = 0usize;
            for r2 in r..self.num_rows {
                if self.bits_per_row[r2] == bits && rows_equal_bits(&self.bb[r], &self.bb[r2], bits)
                {
                    count += 1;
                    if count >= min_repeats {
                        return Some(r);
                    }
                }
            }
        }
        None
    }

    /// IEEE / G.E. Thomas Manchester decoding (`01` -> `1`, `10` -> `0`) starting at `(row, bit_pos)`.
    /// Returns the bit position where Manchester transitions stopped.
    pub fn manchester_decode(
        &self,
        row: usize,
        mut bit_pos: usize,
        out: &mut BitBuffer,
        max_bits: usize,
    ) -> usize {
        out.clear();
        if row >= self.num_rows {
            return bit_pos;
        }
        let row_len = self.bits_per_row[row] as usize;
        let mut produced = 0usize;
        while bit_pos + 1 < row_len && produced < max_bits {
            let b0 = self.bit_at(row, bit_pos);
            let b1 = self.bit_at(row, bit_pos + 1);
            if b0 == b1 {
                break;
            }
            // In rtl_433 `bitbuffer_manchester_decode`: `10` -> 0, `01` -> 1 (or inverted by caller)
            out.add_bit(b1);
            bit_pos += 2;
            produced += 1;
        }
        bit_pos
    }
}

fn rows_equal_bits(a: &[u8; BITBUF_COLS], b: &[u8; BITBUF_COLS], num_bits: u16) -> bool {
    let full = (num_bits / 8) as usize;
    if a[..full] != b[..full] {
        return false;
    }
    let rem = (num_bits % 8) as u8;
    if rem == 0 {
        return true;
    }
    let mask = 0xFFu8 << (8 - rem);
    (a[full] & mask) == (b[full] & mask)
}

#[inline]
pub fn reverse8(mut x: u8) -> u8 {
    x = ((x & 0xF0) >> 4) | ((x & 0x0F) << 4);
    x = ((x & 0xCC) >> 2) | ((x & 0x33) << 2);
    x = ((x & 0xAA) >> 1) | ((x & 0x55) << 1);
    x
}

#[inline]
pub fn reflect4(mut x: u8) -> u8 {
    x = ((x & 0xCC) >> 2) | ((x & 0x33) << 2);
    x = ((x & 0xAA) >> 1) | ((x & 0x55) << 1);
    x
}

pub fn reflect_nibbles(msg: &mut [u8]) {
    for b in msg {
        *b = reflect4(*b);
    }
}

pub fn crc4(message: &[u8], polynomial: u8, init: u8) -> u8 {
    let mut remainder: u16 = (init as u16) << 4;
    let poly: u16 = (polynomial as u16) << 4;
    for &byte in message {
        remainder ^= byte as u16;
        for _ in 0..8 {
            if (remainder & 0x80) != 0 {
                remainder = (remainder << 1) ^ poly;
            } else {
                remainder <<= 1;
            }
        }
    }
    ((remainder >> 4) & 0x0F) as u8
}

pub fn crc8(message: &[u8], polynomial: u8, init: u8) -> u8 {
    let mut remainder = init;
    for &byte in message {
        remainder ^= byte;
        for _ in 0..8 {
            if (remainder & 0x80) != 0 {
                remainder = (remainder << 1) ^ polynomial;
            } else {
                remainder <<= 1;
            }
        }
    }
    remainder
}

pub fn crc16(message: &[u8], polynomial: u16, init: u16) -> u16 {
    let mut remainder = init;
    for &byte in message {
        remainder ^= (byte as u16) << 8;
        for _ in 0..8 {
            if (remainder & 0x8000) != 0 {
                remainder = (remainder << 1) ^ polynomial;
            } else {
                remainder <<= 1;
            }
        }
    }
    remainder
}

pub fn lfsr_digest8(message: &[u8], gen: u8, mut key: u8) -> u8 {
    let mut sum: u8 = 0;
    for &data in message {
        for bit in (0..8).rev() {
            if ((data >> bit) & 1) != 0 {
                sum ^= key;
            }
            if (key & 1) != 0 {
                key = (key >> 1) ^ gen;
            } else {
                key >>= 1;
            }
        }
    }
    sum
}

pub fn lfsr_digest8_reflect(message: &[u8], gen: u8, mut key: u8) -> u8 {
    let mut sum: u8 = 0;
    for &data in message.iter().rev() {
        for bit in 0..8 {
            if ((data >> bit) & 1) != 0 {
                sum ^= key;
            }
            if (key & 0x80) != 0 {
                key = (key << 1) ^ gen;
            } else {
                key <<= 1;
            }
        }
    }
    sum
}

#[inline]
pub fn add_bytes(message: &[u8]) -> u32 {
    message.iter().map(|&b| b as u32).sum()
}

#[inline]
pub fn add_nibbles(message: &[u8]) -> u32 {
    message
        .iter()
        .map(|&b| ((b >> 4) as u32) + ((b & 0x0F) as u32))
        .sum()
}

#[inline]
pub fn parity8(mut byte: u8) -> u8 {
    byte ^= byte >> 4;
    byte &= 0x0F;
    ((0x6996u16 >> byte) & 1) as u8
}
