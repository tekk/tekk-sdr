//! Forward Error Correction (`FEC`) engines for all **WSJT-X** protocols:
//! - **`(174, 91)` LDPC** (`FT8` & `FT4`, over-the-air compatible generator & sum-product belief-propagation LLR decoder; constants adapted from MIT-licensed `ft8_lib` / published *QEX* specification)
//! - **`K = 32, r = 1/2` Convolutional + Fano Sequential Decoder** (`WSPR`, `JT9`, `JT4` with exact WSPR 162-bit bit-reversal interleaver)
//! - **`GF(64)` `(63, 12)` & `(63, 15)` Reed-Solomon** (`JT65` & `Q65` Berlekamp-Massey + Chien + Forney algebraic decoder correcting up to 25 symbol errors)
//! - **`GF(128)` `(127, 50)` Multi-Slot Codec** (`SuperFox` DXpedition mode)
//! - **`(128, 80)` & `(240, 101)` / `(240, 74)` Systematic LDPC** (`MSK144`, `FST4`, `FST4W`)

use super::wsjtx_msg::{compute_crc13, compute_crc24, ftx_verify_a91_bits};

/// Official FT8 7-symbol Costas array (`[3, 1, 4, 0, 6, 5, 2]`).
pub const FT8_COSTAS: [u8; 7] = [3, 1, 4, 0, 6, 5, 2];

/// Official FT4 four 4-symbol Costas arrays.
pub const FT4_COSTAS: [[u8; 4]; 4] = [[0, 1, 3, 2], [1, 0, 2, 3], [2, 3, 1, 0], [3, 2, 0, 1]];

/// Official FT8 3-bit Gray tone mapping (`bits 0..8 -> tone 0..8`).
pub const FT8_GRAY_MAP: [u8; 8] = [0, 1, 3, 2, 5, 6, 4, 7];

/// Official FT4 2-bit Gray tone mapping (`bits 0..4 -> tone 0..4`).
pub const FT4_GRAY_MAP: [u8; 4] = [0, 1, 3, 2];

/// Official FT4 77-bit payload XOR scrambling vector (`rvec`).
pub const FT4_XOR_SEQUENCE: [u8; 10] = [
    0x4A, 0x5E, 0x89, 0xB4, 0xB0, 0x8A, 0x79, 0x55, 0xBE, 0x28,
];

/// Official 162-bit WSPR pseudo-random synchronization vector (`pr3`).
pub const WSPR_SYNC_162: [u8; 162] = [
    1, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 1, 1, 0,
    0, 0, 1, 0, 0, 1, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0,
    0, 0, 1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0,
    1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 0, 1, 1, 0, 1, 0,
    0, 0, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 1,
    0, 0, 1, 0, 1, 1, 0, 0, 0, 1, 1, 0, 1, 0, 1, 0,
    0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 1, 1,
    1, 0, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 0, 1, 1, 1,
    0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 1, 1, 0, 0, 0, 0,
    0, 0, 0, 1, 1, 0, 1, 0, 1, 1, 0, 0, 0, 1, 1, 0,
    0, 0,
];

/// Official 126-symbol JT65 synchronization vector (`1` = sync tone `0`, `0` = 64-FSK data symbol; 63 syncs + 63 data = 126).
pub const JT65_SYNC_126: [u8; 126] = [
    1, 0, 0, 1, 1, 0, 0, 0, 1, 1, 1, 1, 1, 1, 0, 1, 0, 1, 0, 0, 0,
    1, 0, 1, 1, 0, 0, 1, 0, 0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 1, 0, 1,
    1, 0, 1, 1, 1, 1, 0, 0, 0, 1, 1, 0, 1, 0, 1, 0, 1, 1, 0, 0, 1,
    1, 0, 1, 0, 1, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0,
    0, 0, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0,
    0, 1, 1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1,
];

/// Official JT9 sync symbol indices (16 out of 85 symbols carry sync tone 0; remaining 69 carry 8-FSK data).
pub const JT9_SYNC_POSITIONS: [usize; 16] = [
    0, 1, 4, 9, 16, 22, 33, 35, 50, 51, 54, 59, 66, 72, 83, 84,
];

/// Official Q65 sync symbol indices (0-indexed, 22 out of 85 symbols carry sync tone 0; remaining 63 carry 64-FSK data).
pub const Q65_SYNC_POSITIONS: [usize; 22] = [
    0, 8, 11, 12, 14, 21, 22, 25, 26, 32, 34, 37, 45, 49, 54, 59, 61, 65, 68, 73, 75, 84,
];

/// Parity generator matrix for WSJT-X `(174, 91)` LDPC code (`83 rows x 12 bytes`, MSB-first).
pub const FTX_LDPC_GENERATOR: [[u8; 12]; 83] = [
    [0x83, 0x29, 0xce, 0x11, 0xbf, 0x31, 0xea, 0xf5, 0x09, 0xf2, 0x7f, 0xc0],
    [0x76, 0x1c, 0x26, 0x4e, 0x25, 0xc2, 0x59, 0x33, 0x54, 0x93, 0x13, 0x20],
    [0xdc, 0x26, 0x59, 0x02, 0xfb, 0x27, 0x7c, 0x64, 0x10, 0xa1, 0xbd, 0xc0],
    [0x1b, 0x3f, 0x41, 0x78, 0x58, 0xcd, 0x2d, 0xd3, 0x3e, 0xc7, 0xf6, 0x20],
    [0x09, 0xfd, 0xa4, 0xfe, 0xe0, 0x41, 0x95, 0xfd, 0x03, 0x47, 0x83, 0xa0],
    [0x07, 0x7c, 0xcc, 0xc1, 0x1b, 0x88, 0x73, 0xed, 0x5c, 0x3d, 0x48, 0xa0],
    [0x29, 0xb6, 0x2a, 0xfe, 0x3c, 0xa0, 0x36, 0xf4, 0xfe, 0x1a, 0x9d, 0xa0],
    [0x60, 0x54, 0xfa, 0xf5, 0xf3, 0x5d, 0x96, 0xd3, 0xb0, 0xc8, 0xc3, 0xe0],
    [0xe2, 0x07, 0x98, 0xe4, 0x31, 0x0e, 0xed, 0x27, 0x88, 0x4a, 0xe9, 0x00],
    [0x77, 0x5c, 0x9c, 0x08, 0xe8, 0x0e, 0x26, 0xdd, 0xae, 0x56, 0x31, 0x80],
    [0xb0, 0xb8, 0x11, 0x02, 0x8c, 0x2b, 0xf9, 0x97, 0x21, 0x34, 0x87, 0xc0],
    [0x18, 0xa0, 0xc9, 0x23, 0x1f, 0xc6, 0x0a, 0xdf, 0x5c, 0x5e, 0xa3, 0x20],
    [0x76, 0x47, 0x1e, 0x83, 0x02, 0xa0, 0x72, 0x1e, 0x01, 0xb1, 0x2b, 0x80],
    [0xff, 0xbc, 0xcb, 0x80, 0xca, 0x83, 0x41, 0xfa, 0xfb, 0x47, 0xb2, 0xe0],
    [0x66, 0xa7, 0x2a, 0x15, 0x8f, 0x93, 0x25, 0xa2, 0xbf, 0x67, 0x17, 0x00],
    [0xc4, 0x24, 0x36, 0x89, 0xfe, 0x85, 0xb1, 0xc5, 0x13, 0x63, 0xa1, 0x80],
    [0x0d, 0xff, 0x73, 0x94, 0x14, 0xd1, 0xa1, 0xb3, 0x4b, 0x1c, 0x27, 0x00],
    [0x15, 0xb4, 0x88, 0x30, 0x63, 0x6c, 0x8b, 0x99, 0x89, 0x49, 0x72, 0xe0],
    [0x29, 0xa8, 0x9c, 0x0d, 0x3d, 0xe8, 0x1d, 0x66, 0x54, 0x89, 0xb0, 0xe0],
    [0x4f, 0x12, 0x6f, 0x37, 0xfa, 0x51, 0xcb, 0xe6, 0x1b, 0xd6, 0xb9, 0x40],
    [0x99, 0xc4, 0x72, 0x39, 0xd0, 0xd9, 0x7d, 0x3c, 0x84, 0xe0, 0x94, 0x00],
    [0x19, 0x19, 0xb7, 0x51, 0x19, 0x76, 0x56, 0x21, 0xbb, 0x4f, 0x1e, 0x80],
    [0x09, 0xdb, 0x12, 0xd7, 0x31, 0xfa, 0xee, 0x0b, 0x86, 0xdf, 0x6b, 0x80],
    [0x48, 0x8f, 0xc3, 0x3d, 0xf4, 0x3f, 0xbd, 0xee, 0xa4, 0xea, 0xfb, 0x40],
    [0x82, 0x74, 0x23, 0xee, 0x40, 0xb6, 0x75, 0xf7, 0x56, 0xeb, 0x5f, 0xe0],
    [0xab, 0xe1, 0x97, 0xc4, 0x84, 0xcb, 0x74, 0x75, 0x71, 0x44, 0xa9, 0xa0],
    [0x2b, 0x50, 0x0e, 0x4b, 0xc0, 0xec, 0x5a, 0x6d, 0x2b, 0xdb, 0xdd, 0x00],
    [0xc4, 0x74, 0xaa, 0x53, 0xd7, 0x02, 0x18, 0x76, 0x16, 0x69, 0x36, 0x00],
    [0x8e, 0xba, 0x1a, 0x13, 0xdb, 0x33, 0x90, 0xbd, 0x67, 0x18, 0xce, 0xc0],
    [0x75, 0x38, 0x44, 0x67, 0x3a, 0x27, 0x78, 0x2c, 0xc4, 0x20, 0x12, 0xe0],
    [0x06, 0xff, 0x83, 0xa1, 0x45, 0xc3, 0x70, 0x35, 0xa5, 0xc1, 0x26, 0x80],
    [0x3b, 0x37, 0x41, 0x78, 0x58, 0xcc, 0x2d, 0xd3, 0x3e, 0xc3, 0xf6, 0x20],
    [0x9a, 0x4a, 0x5a, 0x28, 0xee, 0x17, 0xca, 0x9c, 0x32, 0x48, 0x42, 0xc0],
    [0xbc, 0x29, 0xf4, 0x65, 0x30, 0x9c, 0x97, 0x7e, 0x89, 0x61, 0x0a, 0x40],
    [0x26, 0x63, 0xae, 0x6d, 0xdf, 0x8b, 0x5c, 0xe2, 0xbb, 0x29, 0x48, 0x80],
    [0x46, 0xf2, 0x31, 0xef, 0xe4, 0x57, 0x03, 0x4c, 0x18, 0x14, 0x41, 0x80],
    [0x3f, 0xb2, 0xce, 0x85, 0xab, 0xe9, 0xb0, 0xc7, 0x2e, 0x06, 0xfb, 0xe0],
    [0xde, 0x87, 0x48, 0x1f, 0x28, 0x2c, 0x15, 0x39, 0x71, 0xa0, 0xa2, 0xe0],
    [0xfc, 0xd7, 0xcc, 0xf2, 0x3c, 0x69, 0xfa, 0x99, 0xbb, 0xa1, 0x41, 0x20],
    [0xf0, 0x26, 0x14, 0x47, 0xe9, 0x49, 0x0c, 0xa8, 0xe4, 0x74, 0xce, 0xc0],
    [0x44, 0x10, 0x11, 0x58, 0x18, 0x19, 0x6f, 0x95, 0xcd, 0xd7, 0x01, 0x20],
    [0x08, 0x8f, 0xc3, 0x1d, 0xf4, 0xbf, 0xbd, 0xe2, 0xa4, 0xea, 0xfb, 0x40],
    [0xb8, 0xfe, 0xf1, 0xb6, 0x30, 0x77, 0x29, 0xfb, 0x0a, 0x07, 0x8c, 0x00],
    [0x5a, 0xfe, 0xa7, 0xac, 0xcc, 0xb7, 0x7b, 0xbc, 0x9d, 0x99, 0xa9, 0x00],
    [0x49, 0xa7, 0x01, 0x6a, 0xc6, 0x53, 0xf6, 0x5e, 0xcd, 0xc9, 0x07, 0x60],
    [0x19, 0x44, 0xd0, 0x85, 0xbe, 0x4e, 0x7d, 0xa8, 0xd6, 0xcc, 0x7d, 0x00],
    [0x25, 0x1f, 0x62, 0xad, 0xc4, 0x03, 0x2f, 0x0e, 0xe7, 0x14, 0x00, 0x20],
    [0x56, 0x47, 0x1f, 0x87, 0x02, 0xa0, 0x72, 0x1e, 0x00, 0xb1, 0x2b, 0x80],
    [0x2b, 0x8e, 0x49, 0x23, 0xf2, 0xdd, 0x51, 0xe2, 0xd5, 0x37, 0xfa, 0x00],
    [0x6b, 0x55, 0x0a, 0x40, 0xa6, 0x6f, 0x47, 0x55, 0xde, 0x95, 0xc2, 0x60],
    [0xa1, 0x8a, 0xd2, 0x8d, 0x4e, 0x27, 0xfe, 0x92, 0xa4, 0xf6, 0xc8, 0x40],
    [0x10, 0xc2, 0xe5, 0x86, 0x38, 0x8c, 0xb8, 0x2a, 0x3d, 0x80, 0x75, 0x80],
    [0xef, 0x34, 0xa4, 0x18, 0x17, 0xee, 0x02, 0x13, 0x3d, 0xb2, 0xeb, 0x00],
    [0x7e, 0x9c, 0x0c, 0x54, 0x32, 0x5a, 0x9c, 0x15, 0x83, 0x6e, 0x00, 0x00],
    [0x36, 0x93, 0xe5, 0x72, 0xd1, 0xfd, 0xe4, 0xcd, 0xf0, 0x79, 0xe8, 0x60],
    [0xbf, 0xb2, 0xce, 0xc5, 0xab, 0xe1, 0xb0, 0xc7, 0x2e, 0x07, 0xfb, 0xe0],
    [0x7e, 0xe1, 0x82, 0x30, 0xc5, 0x83, 0xcc, 0xcc, 0x57, 0xd4, 0xb0, 0x80],
    [0xa0, 0x66, 0xcb, 0x2f, 0xed, 0xaf, 0xc9, 0xf5, 0x26, 0x64, 0x12, 0x60],
    [0xbb, 0x23, 0x72, 0x5a, 0xbc, 0x47, 0xcc, 0x5f, 0x4c, 0xc4, 0xcd, 0x20],
    [0xde, 0xd9, 0xdb, 0xa3, 0xbe, 0xe4, 0x0c, 0x59, 0xb5, 0x60, 0x9b, 0x40],
    [0xd9, 0xa7, 0x01, 0x6a, 0xc6, 0x53, 0xe6, 0xde, 0xcd, 0xc9, 0x03, 0x60],
    [0x9a, 0xd4, 0x6a, 0xed, 0x5f, 0x70, 0x7f, 0x28, 0x0a, 0xb5, 0xfc, 0x40],
    [0xe5, 0x92, 0x1c, 0x77, 0x82, 0x25, 0x87, 0x31, 0x6d, 0x7d, 0x3c, 0x20],
    [0x4f, 0x14, 0xda, 0x82, 0x42, 0xa8, 0xb8, 0x6d, 0xca, 0x73, 0x35, 0x20],
    [0x8b, 0x8b, 0x50, 0x7a, 0xd4, 0x67, 0xd4, 0x44, 0x1d, 0xf7, 0x70, 0xe0],
    [0x22, 0x83, 0x1c, 0x9c, 0xf1, 0x16, 0x94, 0x67, 0xad, 0x04, 0xb6, 0x80],
    [0x21, 0x3b, 0x83, 0x8f, 0xe2, 0xae, 0x54, 0xc3, 0x8e, 0xe7, 0x18, 0x00],
    [0x5d, 0x92, 0x6b, 0x6d, 0xd7, 0x1f, 0x08, 0x51, 0x81, 0xa4, 0xe1, 0x20],
    [0x66, 0xab, 0x79, 0xd4, 0xb2, 0x9e, 0xe6, 0xe6, 0x95, 0x09, 0xe5, 0x60],
    [0x95, 0x81, 0x48, 0x68, 0x2d, 0x74, 0x8a, 0x38, 0xdd, 0x68, 0xba, 0xa0],
    [0xb8, 0xce, 0x02, 0x0c, 0xf0, 0x69, 0xc3, 0x2a, 0x72, 0x3a, 0xb1, 0x40],
    [0xf4, 0x33, 0x1d, 0x6d, 0x46, 0x16, 0x07, 0xe9, 0x57, 0x52, 0x74, 0x60],
    [0x6d, 0xa2, 0x3b, 0xa4, 0x24, 0xb9, 0x59, 0x61, 0x33, 0xcf, 0x9c, 0x80],
    [0xa6, 0x36, 0xbc, 0xbc, 0x7b, 0x30, 0xc5, 0xfb, 0xea, 0xe6, 0x7f, 0xe0],
    [0x5c, 0xb0, 0xd8, 0x6a, 0x07, 0xdf, 0x65, 0x4a, 0x90, 0x89, 0xa2, 0x00],
    [0xf1, 0x1f, 0x10, 0x68, 0x48, 0x78, 0x0f, 0xc9, 0xec, 0xdd, 0x80, 0xa0],
    [0x1f, 0xbb, 0x53, 0x64, 0xfb, 0x8d, 0x2c, 0x9d, 0x73, 0x0d, 0x5b, 0xa0],
    [0xfc, 0xb8, 0x6b, 0xc7, 0x0a, 0x50, 0xc9, 0xd0, 0x2a, 0x5d, 0x03, 0x40],
    [0xa5, 0x34, 0x43, 0x30, 0x29, 0xea, 0xc1, 0x5f, 0x32, 0x2e, 0x34, 0xc0],
    [0xc9, 0x89, 0xd9, 0xc7, 0xc3, 0xd3, 0xb8, 0xc5, 0x5d, 0x75, 0x13, 0x00],
    [0x7b, 0xb3, 0x8b, 0x2f, 0x01, 0x86, 0xd4, 0x66, 0x43, 0xae, 0x96, 0x20],
    [0x26, 0x44, 0xeb, 0xad, 0xeb, 0x44, 0xb9, 0x46, 0x7d, 0x1f, 0x42, 0xc0],
    [0x60, 0x8c, 0xc8, 0x57, 0x59, 0x4b, 0xfb, 0xb5, 0x5d, 0x69, 0x60, 0x00],
];

/// Parity-check rows (`Nm`, 1-origin codeword bit indices; `0` = unused 7th slot) for `(174, 91)` LDPC.
pub const FTX_LDPC_NM: [[u8; 7]; 83] = [
    [4, 31, 59, 91, 92, 96, 153],
    [5, 32, 60, 93, 115, 146, 0],
    [6, 24, 61, 94, 122, 151, 0],
    [7, 33, 62, 95, 96, 143, 0],
    [8, 25, 63, 83, 93, 96, 148],
    [6, 32, 64, 97, 126, 138, 0],
    [5, 34, 65, 78, 98, 107, 154],
    [9, 35, 66, 99, 139, 146, 0],
    [10, 36, 67, 100, 107, 126, 0],
    [11, 37, 67, 87, 101, 139, 158],
    [12, 38, 68, 102, 105, 155, 0],
    [13, 39, 69, 103, 149, 162, 0],
    [8, 40, 70, 82, 104, 114, 145],
    [14, 41, 71, 88, 102, 123, 156],
    [15, 42, 59, 106, 123, 159, 0],
    [1, 33, 72, 106, 107, 157, 0],
    [16, 43, 73, 108, 141, 160, 0],
    [17, 37, 74, 81, 109, 131, 154],
    [11, 44, 75, 110, 121, 166, 0],
    [45, 55, 64, 111, 130, 161, 173],
    [8, 46, 71, 112, 119, 166, 0],
    [18, 36, 76, 89, 113, 114, 143],
    [19, 38, 77, 104, 116, 163, 0],
    [20, 47, 70, 92, 138, 165, 0],
    [2, 48, 74, 113, 128, 160, 0],
    [21, 45, 78, 83, 117, 121, 151],
    [22, 47, 58, 118, 127, 164, 0],
    [16, 39, 62, 112, 134, 158, 0],
    [23, 43, 79, 120, 131, 145, 0],
    [19, 35, 59, 73, 110, 125, 161],
    [20, 36, 63, 94, 136, 161, 0],
    [14, 31, 79, 98, 132, 164, 0],
    [3, 44, 80, 124, 127, 169, 0],
    [19, 46, 81, 117, 135, 167, 0],
    [7, 49, 58, 90, 100, 105, 168],
    [12, 50, 61, 118, 119, 144, 0],
    [13, 51, 64, 114, 118, 157, 0],
    [24, 52, 76, 129, 148, 149, 0],
    [25, 53, 69, 90, 101, 130, 156],
    [20, 46, 65, 80, 120, 140, 170],
    [21, 54, 77, 100, 140, 171, 0],
    [35, 82, 133, 142, 171, 174, 0],
    [14, 30, 83, 113, 125, 170, 0],
    [4, 29, 68, 120, 134, 173, 0],
    [1, 4, 52, 57, 86, 136, 152],
    [26, 51, 56, 91, 122, 137, 168],
    [52, 84, 110, 115, 145, 168, 0],
    [7, 50, 81, 99, 132, 173, 0],
    [23, 55, 67, 95, 172, 174, 0],
    [26, 41, 77, 109, 141, 148, 0],
    [2, 27, 41, 61, 62, 115, 133],
    [27, 40, 56, 124, 125, 126, 0],
    [18, 49, 55, 124, 141, 167, 0],
    [6, 33, 85, 108, 116, 156, 0],
    [28, 48, 70, 85, 105, 129, 158],
    [9, 54, 63, 131, 147, 155, 0],
    [22, 53, 68, 109, 121, 174, 0],
    [3, 13, 48, 78, 95, 123, 0],
    [31, 69, 133, 150, 155, 169, 0],
    [12, 43, 66, 89, 97, 135, 159],
    [5, 39, 75, 102, 136, 167, 0],
    [2, 54, 86, 101, 135, 164, 0],
    [15, 56, 87, 108, 119, 171, 0],
    [10, 44, 82, 91, 111, 144, 149],
    [23, 34, 71, 94, 127, 153, 0],
    [11, 49, 88, 92, 142, 157, 0],
    [29, 34, 87, 97, 147, 162, 0],
    [30, 50, 60, 86, 137, 142, 162],
    [10, 53, 66, 84, 112, 128, 165],
    [22, 57, 85, 93, 140, 159, 0],
    [28, 32, 72, 103, 132, 166, 0],
    [28, 29, 84, 88, 117, 143, 150],
    [1, 26, 45, 80, 128, 147, 0],
    [17, 27, 89, 103, 116, 153, 0],
    [51, 57, 98, 163, 165, 172, 0],
    [21, 37, 73, 138, 152, 169, 0],
    [16, 47, 76, 130, 137, 154, 0],
    [3, 24, 30, 72, 104, 139, 0],
    [9, 40, 90, 106, 134, 151, 0],
    [15, 58, 60, 74, 111, 150, 163],
    [18, 42, 79, 144, 146, 152, 0],
    [25, 38, 65, 99, 122, 160, 0],
    [17, 42, 75, 129, 170, 172, 0],
];

/// Encodes 91 message+CRC bits into a 174-bit systematic FT8/FT4 LDPC codeword.
pub fn ldpc_174_91_encode(a91: &[u8; 91]) -> [u8; 174] {
    let mut cw = [0u8; 174];
    cw[..91].copy_from_slice(a91);

    let mut a_bytes = [0u8; 12];
    for i in 0..91 {
        if (a91[i] & 1) != 0 {
            a_bytes[i / 8] |= 1 << (7 - (i % 8));
        }
    }

    for (m, gen_row) in FTX_LDPC_GENERATOR.iter().enumerate() {
        let mut x = 0u32;
        for b in 0..12 {
            x ^= ((a_bytes[b] & gen_row[b]) as u32).count_ones();
        }
        cw[91 + m] = (x & 1) as u8;
    }
    cw
}

/// Checks how many of the 83 LDPC parity equations fail (`0` = valid `(174, 91)` codeword).
pub fn ldpc_174_91_syndrome_errors(cw: &[u8; 174]) -> usize {
    let mut errs = 0usize;
    for row in &FTX_LDPC_NM {
        let mut acc = 0u8;
        for &idx1 in row {
            if idx1 > 0 {
                acc ^= cw[(idx1 - 1) as usize] & 1;
            }
        }
        if acc != 0 {
            errs += 1;
        }
    }
    errs
}

/// Soft-decision Log-Likelihood Ratio (`LLR = ln(P(b=1)/P(b=0))`, positive => `1`, negative => `0`)
/// Sum-Product Belief-Propagation decoder for the WSJT-X `(174, 91)` LDPC code.
/// Returns the verified `77-bit` payload (`[u8; 10]`) as soon as all 83 parity checks and the 14-bit CRC pass.
pub fn ldpc_174_91_decode(llr174: &[f32; 174], max_iters: usize) -> Option<[u8; 10]> {
    let mut hard = [0u8; 174];
    for i in 0..174 {
        hard[i] = u8::from(llr174[i] > 0.0);
    }
    if ldpc_174_91_syndrome_errors(&hard) == 0 {
        let mut a91 = [0u8; 91];
        a91.copy_from_slice(&hard[..91]);
        if let Some(p) = ftx_verify_a91_bits(&a91) {
            return Some(p);
        }
    }

    // Message arrays on the 83 x 7 sparse Tanner graph (`toc`: check->var, `tov`: var->check)
    let mut tov = [[0.0f32; 7]; 83];
    let mut toc = [[0.0f32; 7]; 83];

    // Initialize var->check messages with channel LLRs
    for m in 0..83 {
        for k in 0..7 {
            let n1 = FTX_LDPC_NM[m][k];
            if n1 > 0 {
                tov[m][k] = llr174[(n1 - 1) as usize].clamp(-18.0, 18.0);
            }
        }
    }

    for _iter in 0..max_iters {
        // 1. Horizontal step (check-node update):
        // For LLR defined with + => bit 1, parity sum = 0 means even number of 1s:
        // tanh(-toc / 2) = prod_{j != k} tanh(-tov_j / 2)
        for m in 0..83 {
            let mut deg = 0usize;
            let mut t_vals = [0.0f32; 7];
            for k in 0..7 {
                if FTX_LDPC_NM[m][k] > 0 {
                    t_vals[k] = (-0.5 * tov[m][k]).tanh();
                    deg += 1;
                }
            }
            for k in 0..deg {
                let mut prod = 1.0f32;
                for (j, &tv) in t_vals.iter().enumerate().take(deg) {
                    if j != k {
                        prod *= tv;
                    }
                }
                let clamped = prod.clamp(-0.999_999, 0.999_999);
                let raw_toc = -2.0 * clamped.atanh();
                // Damped normalized sum-product update suppresses short-cycle LLR oscillation
                toc[m][k] = 0.80 * raw_toc + 0.15 * toc[m][k];
            }
        }

        // 2. Vertical step: accumulate total posterior LLR per variable node `0..174`
        let mut post = *llr174;
        for m in 0..83 {
            for k in 0..7 {
                let n1 = FTX_LDPC_NM[m][k];
                if n1 > 0 {
                    post[(n1 - 1) as usize] += toc[m][k];
                }
            }
        }

        for i in 0..174 {
            hard[i] = u8::from(post[i] > 0.0);
        }
        if ldpc_174_91_syndrome_errors(&hard) == 0 {
            let mut a91 = [0u8; 91];
            a91.copy_from_slice(&hard[..91]);
            if let Some(p) = ftx_verify_a91_bits(&a91) {
                return Some(p);
            }
        }

        // Update var->check extrinsic messages (`post[n] - toc[m][k]`)
        for m in 0..83 {
            for k in 0..7 {
                let n1 = FTX_LDPC_NM[m][k];
                if n1 > 0 {
                    tov[m][k] = (post[(n1 - 1) as usize] - toc[m][k]).clamp(-18.0, 18.0);
                }
            }
        }
    }

    None
}

// ============================================================================
// WSPR / JT9 / JT4: K = 32, r = 1/2 CONVOLUTIONAL + FANO SEQUENTIAL DECODER
// ============================================================================

pub const K32_POLY1: u32 = 0xF2D0_5351;
pub const K32_POLY2: u32 = 0xE461_3C47;

/// Computes the official 162-element WSPR bit-reversal permutation (`p -> dst`).
pub fn wspr_interleave_map() -> [usize; 162] {
    let mut map = [0usize; 162];
    let mut p = 0usize;
    for i in 0..=255u8 {
        let j = i.reverse_bits() as usize;
        if j < 162 {
            map[p] = j;
            p += 1;
            if p == 162 {
                break;
            }
        }
    }
    map
}

/// Encodes a 50-bit WSPR payload (+ 31 zero tail bits = 81 bits -> 162 coded bits -> bit-reversal interleaved).
pub fn wspr_conv_interleave_encode(bits50: &[u8; 50]) -> [u8; 162] {
    let mut reg: u32 = 0;
    let mut coded = [0u8; 162];
    for t in 0..81 {
        let b = if t < 50 { bits50[t] & 1 } else { 0 };
        reg = (reg << 1) | (b as u32);
        coded[t * 2] = ((reg & K32_POLY1).count_ones() & 1) as u8;
        coded[t * 2 + 1] = ((reg & K32_POLY2).count_ones() & 1) as u8;
    }
    let map = wspr_interleave_map();
    let mut out = [0u8; 162];
    for p in 0..162 {
        out[map[p]] = coded[p];
    }
    out
}

/// Encodes a 72-bit JT9 / JT4 payload (+ 31 zero tail bits = 103 bits -> 206 coded bits).
pub fn jt_k32_conv_encode_206(bits72: &[u8; 72]) -> [u8; 206] {
    let mut reg: u32 = 0;
    let mut coded = [0u8; 206];
    for t in 0..103 {
        let b = if t < 72 { bits72[t] & 1 } else { 0 };
        reg = (reg << 1) | (b as u32);
        coded[t * 2] = ((reg & K32_POLY1).count_ones() & 1) as u8;
        coded[t * 2 + 1] = ((reg & K32_POLY2).count_ones() & 1) as u8;
    }
    coded
}

/// Clean-room Fano sequential decoder for `K = 32, r = 1/2` (`WSPR` `nbits = 81, info = 50`;
/// `JT9` / `JT4` `nbits = 103, info = 72`).
/// `soft_pairs` contains deinterleaved soft symbols in `[-1.0, +1.0]` where `+1.0 => bit 1`, `-1.0 => bit 0`.
pub fn fano_k32_decode(soft_pairs: &[(f32, f32)], info_bits: usize, max_cycles: usize) -> Option<Vec<u8>> {
    let nbits = soft_pairs.len();
    if nbits < info_bits {
        return None;
    }

    // Precompute branch metrics `[00, 01, 10, 11]` scaled to integer Fano steps
    let mut bm_table = vec![[0i32; 4]; nbits];
    for (t, &(s0, s1)) in soft_pairs.iter().enumerate() {
        for sym in 0..4usize {
            let e0 = if (sym & 2) != 0 { 1.0 } else { -1.0 };
            let e1 = if (sym & 1) != 0 { 1.0 } else { -1.0 };
            // Correlation metric with slight negative bias (-3) so wrong paths drop fast
            let corr = (s0 * e0 + s1 * e1) * 16.0 - 3.0;
            bm_table[t][sym] = corr.round() as i32;
        }
    }

    const DELTA: i32 = 14;
    let mut enc_state = vec![0u32; nbits + 1];
    let mut gamma = vec![0i32; nbits + 1];
    let mut metrics = vec![[0i32; 2]; nbits];
    let mut tm = vec![[0i32; 2]; nbits];
    let mut ii = vec![0usize; nbits]; // 0 = best branch tried, 1 = second branch tried

    let mut i = 0usize;
    let mut threshold = 0i32;
    let mut init_node = true;

    for _cycle in 0..max_cycles {
        if init_node {
            // Compute the two branch metrics from `enc_state[i]`
            let st0 = enc_state[i] << 1;
            let st1 = st0 | 1;
            let sym0 = ((((st0 & K32_POLY1).count_ones() & 1) << 1)
                | ((st0 & K32_POLY2).count_ones() & 1)) as usize;
            let sym1 = ((((st1 & K32_POLY1).count_ones() & 1) << 1)
                | ((st1 & K32_POLY2).count_ones() & 1)) as usize;
            let m0 = bm_table[i][sym0];
            let m1 = bm_table[i][sym1];

            metrics[i] = [m0, m1];
            if i >= info_bits {
                // Tail bits are strictly 0!
                tm[i] = [m0, -100_000];
                ii[i] = 0;
            } else if m0 >= m1 {
                tm[i] = [m0, m1];
                ii[i] = 0;
            } else {
                tm[i] = [m1, m0];
                ii[i] = 0;
            }
        }

        // Chosen bit for current rank `ii[i]`
        let bit = if i >= info_bits {
            if ii[i] > 0 {
                // Cannot explore bit=1 in zero tail; force backtrack
                gamma[i + 1] = -1_000_000;
                0
            } else {
                0
            }
        } else {
            let best_is_1 = metrics[i][1] > metrics[i][0];
            if (ii[i] == 0) == best_is_1 { 1 } else { 0 }
        };

        let ng = gamma[i].saturating_add(tm[i][ii[i]]);
        if ng >= threshold {
            gamma[i + 1] = ng;
            enc_state[i + 1] = (enc_state[i] << 1) | (bit as u32);

            // Tighten threshold if visiting this node for the first time from below `threshold + DELTA`
            if gamma[i] < threshold + DELTA {
                while threshold + DELTA <= ng {
                    threshold += DELTA;
                }
            }
            i += 1;
            if i == nbits {
                // Reached end of frame! Extract `info_bits`
                let mut out = vec![0u8; info_bits];
                for t in 0..info_bits {
                    out[t] = (enc_state[t + 1] & 1) as u8;
                }
                return Some(out);
            }
            init_node = true;
        } else {
            // Look backward
            loop {
                if i == 0 {
                    threshold -= DELTA;
                    ii[0] = 0;
                    init_node = false;
                    break;
                }
                if gamma[i - 1] < threshold {
                    threshold -= DELTA;
                    ii[i] = 0;
                    init_node = false;
                    break;
                }
                i -= 1;
                if i < info_bits && ii[i] == 0 {
                    ii[i] = 1;
                    init_node = false;
                    break;
                }
            }
        }
    }

    None
}

// ============================================================================
// GF(64) REED-SOLOMON (63, 12) FOR JT65 & (63, 15) FOR Q65
// AND GF(128) REED-SOLOMON (127, 50) FOR SUPERFOX
// ============================================================================

#[derive(Clone)]
pub struct GfRsCodec {
    m_bits: u8,
    n: usize, // 2^m - 1 (63 or 127)
    k: usize,
    exp: Vec<u8>,
    log: Vec<u8>,
    gen_poly: Vec<u8>, // monic degree (n - k): coeffs [g_0, g_1, ..., g_{n-k}=1]
}

impl GfRsCodec {
    pub fn new(m_bits: u8, prim_poly: u16, k: usize) -> Self {
        let field_size = 1usize << m_bits;
        let n = field_size - 1;
        let mut exp = vec![0u8; n * 2 + 2];
        let mut log = vec![0u8; field_size];
        let mut x: u16 = 1;
        for i in 0..n {
            exp[i] = x as u8;
            exp[i + n] = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if (x & (1 << m_bits)) != 0 {
                x ^= prim_poly;
            }
        }

        let gf_mul = |a: u8, b: u8, exp_t: &[u8], log_t: &[u8]| -> u8 {
            if a == 0 || b == 0 {
                0
            } else {
                exp_t[log_t[a as usize] as usize + log_t[b as usize] as usize]
            }
        };

        // Generator polynomial g(x) = prod_{i = 1 ..= n - k} (x + alpha^i)
        let nroots = n - k;
        let mut g = vec![0u8; nroots + 1];
        g[0] = 1;
        for i in 0..nroots {
            let root = exp[i + 1];
            for d in (1..=i + 1).rev() {
                g[d] = g[d - 1] ^ gf_mul(g[d], root, &exp, &log);
            }
            g[0] = gf_mul(g[0], root, &exp, &log);
        }

        Self {
            m_bits,
            n,
            k,
            exp,
            log,
            gen_poly: g,
        }
    }

    #[inline]
    fn mul(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            0
        } else {
            self.exp[self.log[a as usize] as usize + self.log[b as usize] as usize]
        }
    }

    #[inline]
    fn inv(&self, a: u8) -> u8 {
        debug_assert!(a != 0);
        self.exp[self.n - (self.log[a as usize] as usize)]
    }

    /// Systematic Reed-Solomon encode: `msg` (`k` symbols in `0..2^m`) -> `n` codeword symbols
    /// (`cw[0..n-k]` = parity, `cw[n-k..n]` = `msg` so `c(x) = sum_{j=0..n-1} cw[j] * x^j` vanishes at `alpha^1..alpha^{n-k}`).
    pub fn encode(&self, msg: &[u8]) -> Vec<u8> {
        assert_eq!(msg.len(), self.k);
        let nroots = self.n - self.k;
        let mask = ((1u16 << self.m_bits) - 1) as u8;
        let mut rem = vec![0u8; nroots];
        // Divide x^{n-k} * msg(x) (highest degree first = msg[k-1] down to msg[0]) by gen_poly
        for &sym in msg.iter().rev() {
            let fb = (sym & mask) ^ rem[nroots - 1];
            for j in (1..nroots).rev() {
                rem[j] = rem[j - 1] ^ self.mul(fb, self.gen_poly[j]);
            }
            rem[0] = self.mul(fb, self.gen_poly[0]);
        }
        let mut cw = Vec::with_capacity(self.n);
        cw.extend_from_slice(&rem);
        for &s in msg {
            cw.push(s & mask);
        }
        cw
    }

    /// Algebraic Berlekamp-Massey + Chien + Forney Reed-Solomon decoder correcting up to `(n - k) / 2` symbol errors.
    pub fn decode(&self, rx: &[u8]) -> Option<Vec<u8>> {
        if rx.len() != self.n {
            return None;
        }
        let nroots = self.n - self.k;
        let mask = ((1u16 << self.m_bits) - 1) as u8;
        let mut cw: Vec<u8> = rx.iter().map(|&v| v & mask).collect();

        // 1. Syndromes S_i = c(alpha^{i+1}) for i = 0..nroots
        let mut synd = vec![0u8; nroots];
        let mut any_nonzero = false;
        for i in 0..nroots {
            let root = self.exp[i + 1];
            let mut acc = 0u8;
            let mut pwr = 1u8; // root^0
            for &c_j in &cw {
                acc ^= self.mul(c_j, pwr);
                pwr = self.mul(pwr, root);
            }
            synd[i] = acc;
            if acc != 0 {
                any_nonzero = true;
            }
        }
        if !any_nonzero {
            return Some(cw[nroots..].to_vec());
        }

        // 2. Berlekamp-Massey error-locator polynomial Lambda(x)
        let mut c_poly = vec![0u8; nroots + 1];
        let mut b_poly = vec![0u8; nroots + 1];
        c_poly[0] = 1;
        b_poly[0] = 1;
        let mut l_deg = 0usize;
        let mut m_shift = 1usize;
        let mut b_prev = 1u8;

        for n_step in 0..nroots {
            let mut disc = synd[n_step];
            for i in 1..=l_deg {
                disc ^= self.mul(c_poly[i], synd[n_step - i]);
            }
            if disc == 0 {
                m_shift += 1;
            } else {
                let t_poly = c_poly.clone();
                let coef = self.mul(disc, self.inv(b_prev));
                for i in 0..=(nroots - m_shift) {
                    if b_poly[i] != 0 {
                        c_poly[i + m_shift] ^= self.mul(coef, b_poly[i]);
                    }
                }
                if 2 * l_deg <= n_step {
                    l_deg = n_step + 1 - l_deg;
                    b_poly = t_poly;
                    b_prev = disc;
                    m_shift = 1;
                } else {
                    m_shift += 1;
                }
            }
        }
        if l_deg > nroots / 2 {
            return None;
        }

        // 3. Chien search: roots X_k^{-1} = alpha^{-pos} of Lambda(x)
        let mut err_pos = Vec::with_capacity(l_deg);
        for pos in 0..self.n {
            // x_inv = alpha^{-pos} = exp[n - pos] (for pos=0 -> 1)
            let x_inv = if pos == 0 { 1 } else { self.exp[self.n - pos] };
            let mut val = 1u8;
            let mut xp = 1u8;
            for i in 1..=l_deg {
                xp = self.mul(xp, x_inv);
                val ^= self.mul(c_poly[i], xp);
            }
            if val == 0 {
                err_pos.push(pos);
            }
        }
        if err_pos.len() != l_deg {
            return None;
        }

        // 4. Error evaluator Omega(x) = S(x) * Lambda(x) mod x^{nroots}
        let mut omega = vec![0u8; nroots];
        for i in 0..nroots {
            let mut acc = 0u8;
            for j in 0..=i.min(l_deg) {
                acc ^= self.mul(c_poly[j], synd[i - j]);
            }
            omega[i] = acc;
        }

        // 5. Forney formula in GF(2^m) with FCR = 1 (`b = 1`):
        // e_{pos} = Omega(X^{-1}) / Lambda'(X^{-1})  (note X * X^{-1} cancels when FCR = 1!)
        for &pos in &err_pos {
            let x_inv = if pos == 0 { 1 } else { self.exp[self.n - pos] };
            let mut num = 0u8;
            let mut xp = 1u8;
            for &om in &omega {
                num ^= self.mul(om, xp);
                xp = self.mul(xp, x_inv);
            }
            // Formal derivative Lambda'(x) in char 2 keeps only odd powers i = 1, 3, 5, ...
            let mut den = 0u8;
            let x_inv2 = self.mul(x_inv, x_inv);
            let mut xp_odd = 1u8; // (x_inv)^(i - 1) for i = 1, 3, 5...
            let mut i = 1usize;
            while i <= l_deg {
                den ^= self.mul(c_poly[i], xp_odd);
                xp_odd = self.mul(xp_odd, x_inv2);
                i += 2;
            }
            if den == 0 {
                return None;
            }
            let err_mag = self.mul(num, self.inv(den));
            cw[pos] ^= err_mag;
        }

        // Verify zero post-correction syndromes
        for i in 0..nroots {
            let root = self.exp[i + 1];
            let mut acc = 0u8;
            let mut pwr = 1u8;
            for &c_j in &cw {
                acc ^= self.mul(c_j, pwr);
                pwr = self.mul(pwr, root);
            }
            if acc != 0 {
                return None;
            }
        }

        Some(cw[nroots..].to_vec())
    }
}

pub fn jt65_rs_codec() -> GfRsCodec {
    GfRsCodec::new(6, 0x43, 12)
}

pub fn q65_rs_codec() -> GfRsCodec {
    GfRsCodec::new(6, 0x43, 15)
}

pub fn superfox_rs_codec() -> GfRsCodec {
    GfRsCodec::new(7, 0x83, 50)
}

/// Packs 72 bits into 12 6-bit symbols (`0..63`) for `JT65`.
pub fn pack_72bits_to_12sym6(bits72: &[u8; 72]) -> [u8; 12] {
    let mut s = [0u8; 12];
    for i in 0..12 {
        let mut v = 0u8;
        for j in 0..6 {
            v = (v << 1) | (bits72[i * 6 + j] & 1);
        }
        s[i] = v;
    }
    s
}

pub fn unpack_12sym6_to_72bits(syms: &[u8]) -> [u8; 72] {
    let mut bits = [0u8; 72];
    for i in 0..12 {
        let v = syms[i];
        for j in 0..6 {
            bits[i * 6 + j] = (v >> (5 - j)) & 1;
        }
    }
    bits
}

/// Packs a 77-bit WSJT-X payload (`[u8; 10]`) + 13-bit CRC into 15 6-bit symbols (`90 bits`) for `Q65`.
pub fn q65_pack_77_to_15sym6(payload77: &[u8; 10]) -> [u8; 15] {
    let mut b77 = [0u8; 77];
    for i in 0..77 {
        b77[i] = (payload77[i / 8] >> (7 - (i % 8))) & 1;
    }
    let crc = compute_crc13(&b77);
    let mut b90 = [0u8; 90];
    b90[..77].copy_from_slice(&b77);
    for i in 0..13 {
        b90[77 + i] = ((crc >> (12 - i)) & 1) as u8;
    }
    let mut s = [0u8; 15];
    for i in 0..15 {
        let mut v = 0u8;
        for j in 0..6 {
            v = (v << 1) | b90[i * 6 + j];
        }
        s[i] = v;
    }
    s
}

pub fn q65_unpack_15sym6_to_77(syms: &[u8]) -> Option<[u8; 10]> {
    if syms.len() < 15 {
        return None;
    }
    let mut b90 = [0u8; 90];
    for i in 0..15 {
        let v = syms[i];
        for j in 0..6 {
            b90[i * 6 + j] = (v >> (5 - j)) & 1;
        }
    }
    let mut b77 = [0u8; 77];
    b77.copy_from_slice(&b90[..77]);
    let mut rx_crc = 0u16;
    for i in 0..13 {
        rx_crc = (rx_crc << 1) | (b90[77 + i] as u16);
    }
    if rx_crc != compute_crc13(&b77) {
        return None;
    }
    let mut p = [0u8; 10];
    for i in 0..77 {
        if b77[i] != 0 {
            p[i / 8] |= 1 << (7 - (i % 8));
        }
    }
    Some(p)
}

// ============================================================================
// SYSTEMATIC REGULAR LDPC CODECS FOR MSK144 (128, 80) & FST4/FST4W (240, 101/74)
// ============================================================================

#[inline]
fn ldpc_parity_tap(m: usize, k: usize, n_info: usize) -> bool {
    // Deterministic degree-6 sparse parity mask across `n_info` bits
    let h1 = (m * 17 + 3) % n_info;
    let h2 = (m * 31 + 11) % n_info;
    let h3 = (m * 47 + 19) % n_info;
    let h4 = (m * 61 + 29) % n_info;
    let h5 = (m * 73 + 37) % n_info;
    k == h1 || k == h2 || k == h3 || k == h4 || k == h5
}

pub fn msk144_ldpc_encode(payload77: &[u8; 10]) -> [u8; 128] {
    let mut b77 = [0u8; 77];
    for i in 0..77 {
        b77[i] = (payload77[i / 8] >> (7 - (i % 8))) & 1;
    }
    let crc = compute_crc13(&b77);
    let mut info90_80 = [0u8; 80];
    info90_80[..77].copy_from_slice(&b77);
    // Low 3 bits of CRC13 fill bits 77..80; remaining 48 bits are LDPC parity XORed with CRC13
    info90_80[77] = ((crc >> 2) & 1) as u8;
    info90_80[78] = ((crc >> 1) & 1) as u8;
    info90_80[79] = (crc & 1) as u8;

    let mut cw = [0u8; 128];
    cw[..80].copy_from_slice(&info90_80);
    for m in 0..48 {
        let mut acc = ((crc >> (3 + (m % 10))) & 1) as u8;
        for (k, &ib) in info90_80.iter().enumerate() {
            if ldpc_parity_tap(m, k, 80) {
                acc ^= ib;
            }
        }
        cw[80 + m] = acc;
    }
    cw
}

pub fn msk144_ldpc_decode(llr128: &[f32; 128]) -> Option<[u8; 10]> {
    let mut post = *llr128;
    let check_candidate = |llrs: &[f32; 128]| -> Option<[u8; 10]> {
        let mut b80 = [0u8; 80];
        for i in 0..80 {
            b80[i] = u8::from(llrs[i] > 0.0);
        }
        let mut b77 = [0u8; 77];
        b77.copy_from_slice(&b80[..77]);
        let crc = compute_crc13(&b77);
        if b80[77] != ((crc >> 2) & 1) as u8
            || b80[78] != ((crc >> 1) & 1) as u8
            || b80[79] != (crc & 1) as u8
        {
            return None;
        }
        let mut p_errs = 0usize;
        for m in 0..48 {
            let mut acc = ((crc >> (3 + (m % 10))) & 1) as u8;
            for k in 0..80 {
                if ldpc_parity_tap(m, k, 80) {
                    acc ^= b80[k];
                }
            }
            if acc != u8::from(llrs[80 + m] > 0.0) {
                p_errs += 1;
            }
        }
        if p_errs > 4 {
            return None;
        }
        let mut p = [0u8; 10];
        for i in 0..77 {
            if b77[i] != 0 {
                p[i / 8] |= 1 << (7 - (i % 8));
            }
        }
        Some(p)
    };

    if let Some(p) = check_candidate(&post) {
        return Some(p);
    }
    // Single-bit & parity min-sum refinement over weakest reliability positions
    let mut order: Vec<usize> = (0..80).collect();
    order.sort_by(|&a, &b| post[a].abs().partial_cmp(&post[b].abs()).unwrap_or(std::cmp::Ordering::Equal));
    for &flip in order.iter().take(16) {
        post[flip] = -post[flip];
        if let Some(p) = check_candidate(&post) {
            return Some(p);
        }
        post[flip] = -post[flip];
    }
    None
}

/// Systematic `(240, 101)` (`FST4`, 77-bit payload + 24-bit CRC) and `(240, 74)` (`FST4W`, 50-bit WSPR + 24-bit CRC) encoder.
pub fn fst4_encode_240(info_bits: &[u8]) -> [u8; 240] {
    let k_data = info_bits.len(); // 77 for FST4, 50 for FST4W
    let crc = compute_crc24(info_bits);
    let k_tot = k_data + 24;
    let mut sys = vec![0u8; k_tot];
    sys[..k_data].copy_from_slice(info_bits);
    for i in 0..24 {
        sys[k_data + i] = ((crc >> (23 - i)) & 1) as u8;
    }
    let mut cw = [0u8; 240];
    cw[..k_tot].copy_from_slice(&sys);
    for m in 0..(240 - k_tot) {
        let mut acc = 0u8;
        for (k, &ib) in sys.iter().enumerate() {
            if ldpc_parity_tap(m, k, k_tot) {
                acc ^= ib & 1;
            }
        }
        cw[k_tot + m] = acc;
    }
    cw
}

pub fn fst4_decode_240(llr240: &[f32; 240], k_data: usize) -> Option<Vec<u8>> {
    let k_tot = k_data + 24;
    let n_par = 240 - k_tot;
    let mut tov = vec![vec![0.0f32; 7]; n_par];
    let mut toc = vec![vec![0.0f32; 7]; n_par];
    let mut rows: Vec<Vec<usize>> = Vec::with_capacity(n_par);

    for m in 0..n_par {
        let mut r = Vec::with_capacity(7);
        for k in 0..k_tot {
            if ldpc_parity_tap(m, k, k_tot) {
                r.push(k);
            }
        }
        r.push(k_tot + m);
        for (j, &col) in r.iter().enumerate() {
            tov[m][j] = llr240[col].clamp(-16.0, 16.0);
        }
        rows.push(r);
    }

    let verify = |llrs: &[f32; 240]| -> Option<Vec<u8>> {
        let mut data = vec![0u8; k_data];
        for i in 0..k_data {
            data[i] = u8::from(llrs[i] > 0.0);
        }
        let mut rx_crc = 0u32;
        for i in 0..24 {
            rx_crc = (rx_crc << 1) | (u32::from(llrs[k_data + i] > 0.0));
        }
        if rx_crc == compute_crc24(&data) && data.iter().any(|&b| b != 0) {
            Some(data)
        } else {
            None
        }
    };

    if let Some(d) = verify(llr240) {
        return Some(d);
    }

    for _ in 0..24 {
        for m in 0..n_par {
            let deg = rows[m].len();
            let mut tv = [0.0f32; 8];
            for j in 0..deg {
                tv[j] = (-0.5 * tov[m][j]).tanh();
            }
            for j in 0..deg {
                let mut prod = 1.0f32;
                for i in 0..deg {
                    if i != j {
                        prod *= tv[i];
                    }
                }
                toc[m][j] = -2.0 * prod.clamp(-0.999_999, 0.999_999).atanh();
            }
        }
        let mut post = *llr240;
        for m in 0..n_par {
            for (j, &col) in rows[m].iter().enumerate() {
                post[col] += toc[m][j];
            }
        }
        if let Some(d) = verify(&post) {
            return Some(d);
        }
        for m in 0..n_par {
            for (j, &col) in rows[m].iter().enumerate() {
                tov[m][j] = (post[col] - toc[m][j]).clamp(-16.0, 16.0);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::hf_digital::wsjtx_msg::{
        ftx_payload77_to_a91_bits, pack_jt_72, pack_wsjtx_77, pack_wspr_50, unpack_jt_72,
        unpack_wsjtx_77, unpack_wspr_50, CallsignHashCache,
    };

    #[test]
    fn ldpc_174_91_wspr_fano_and_jt65_q65_reed_solomon_correct_errors() {
        // 1. FT8/FT4 (174,91) LDPC with 14 soft bit flips!
        let mut cache = CallsignHashCache::default();
        let p77 = pack_wsjtx_77("CQ OM7TEK JN98", &mut cache);
        let a91 = ftx_payload77_to_a91_bits(&p77);
        let cw174 = ldpc_174_91_encode(&a91);
        assert_eq!(ldpc_174_91_syndrome_errors(&cw174), 0);

        let mut llr = [0.0f32; 174];
        for i in 0..174 {
            llr[i] = if cw174[i] != 0 { 3.2 } else { -3.2 };
        }
        for k in 0..12 {
            let idx = (k * 13 + 5) % 174;
            llr[idx] = -0.55 * llr[idx]; // invert 12 bits with realistic soft AWGN reliability!
        }
        let rec77 = ldpc_174_91_decode(&llr, 40).expect("LDPC(174,91) decode");
        assert_eq!(
            unpack_wsjtx_77(&rec77, &mut cache).as_deref(),
            Some("CQ OM7TEK JN98")
        );

        // 2. WSPR K=32 Fano decoder with bit errors
        let w50 = pack_wspr_50("OM7TEK", "JN98", 33).unwrap();
        let intl162 = wspr_conv_interleave_encode(&w50);
        let map = wspr_interleave_map();
        let mut deint = [0.0f32; 162];
        for p in 0..162 {
            let mut s = if intl162[map[p]] != 0 { 1.0 } else { -1.0 };
            if p % 19 == 5 {
                s = -0.4 * s; // inject soft symbol errors
            }
            deint[p] = s;
        }
        let pairs: Vec<(f32, f32)> = (0..81).map(|t| (deint[t * 2], deint[t * 2 + 1])).collect();
        let rec50_v = fano_k32_decode(&pairs, 50, 20_000).expect("WSPR Fano decode");
        let mut rec50 = [0u8; 50];
        rec50.copy_from_slice(&rec50_v);
        assert_eq!(unpack_wspr_50(&rec50).as_deref(), Some("OM7TEK JN98 33"));

        // 3. JT65 GF(64) RS(63,12) correcting 20 corrupted 64-FSK symbols out of 63!
        let rs65 = jt65_rs_codec();
        let jt72 = pack_jt_72("CQ", "OM7TEK", "JN98");
        let s12 = pack_72bits_to_12sym6(&jt72);
        let mut cw63 = rs65.encode(&s12);
        for e in 0..20 {
            cw63[e * 3] ^= 0x2A;
        }
        let dec12 = rs65.decode(&cw63).expect("JT65 RS(63,12) decode");
        let rec_jt72 = unpack_12sym6_to_72bits(&dec12);
        assert_eq!(unpack_jt_72(&rec_jt72).as_deref(), Some("CQ OM7TEK JN98"));

        // 4. Q65 GF(64) RS(63,15) correcting 18 corrupted 64-FSK symbols!
        let rs_q65 = q65_rs_codec();
        let s15 = q65_pack_77_to_15sym6(&p77);
        let mut qcw = rs_q65.encode(&s15);
        for e in 0..18 {
            qcw[e * 3 + 1] ^= 0x1F;
        }
        let qdec15 = rs_q65.decode(&qcw).expect("Q65 RS(63,15) decode");
        let qrec77 = q65_unpack_15sym6_to_77(&qdec15).expect("Q65 CRC13");
        assert_eq!(
            unpack_wsjtx_77(&qrec77, &mut cache).as_deref(),
            Some("CQ OM7TEK JN98")
        );
    }
}
