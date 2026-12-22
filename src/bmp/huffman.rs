//! Minimal, hardened ITU-T T.4 1D (Modified Huffman) decoder for OS/2 1-bit BMPs.
//!
//! Encoding OS/2 Huffman 1D is intentionally not supported.
//!
//! Security invariants enforced by [`walk`]:
//! - Zero `unsafe`, zero panics, zero table/run-list heap allocations (only one
//!   packed row buffer of `ceil(width / 8)` bytes).
//! - Exact row count (`height`) and exact row width (`width`); overlong runs
//!   (`x + run > width`) fail immediately, bounding make-up chains to
//!   `<= width / 64` per run.
//! - At most one leading zero-length white run (`x == 0`); interior zero-length
//!   runs are rejected.
//! - At most one EOL per row boundary and no fill-bit floods (`000000000000`).
//! - Truncated streams never synthesize phantom zero bits past EOF.
//! - Cooperative cancellation checked every row and every 64 codewords within a row.
//!
//! ITU-T T.4 Tables 1–3 code definitions cross-checked against MIT-licensed
//! `pdf-rs/fax` (`src/unified/tables.rs`).

use whereat::at;

use crate::{BitmapError, Result};

/// Decoded bilevel scanline (`0` = palette index 0, `1` = palette index 1, MSB-first).
pub(crate) struct Row<'a> {
    index: u32,
    packed: &'a [u8],
}

impl<'a> Row<'a> {
    #[inline]
    pub(crate) fn index(&self) -> u32 {
        self.index
    }

    #[inline]
    pub(crate) fn paint(&self, dst: &mut [u8]) -> core::result::Result<(), ()> {
        let len = self.packed.len();
        let target = dst.get_mut(..len).ok_or(())?;
        target.copy_from_slice(self.packed);
        Ok(())
    }
}

/// Workspace bytes needed for decoding a row of `width` pixels.
pub(super) fn decode_workspace(width: u32) -> usize {
    (width as usize).div_ceil(8)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Unaligned,
    RowStart,
}

/// Decode an OS/2 Huffman 1D (`BCA_HUFFMAN1D`) raster into packed `BlackIs1` rows.
///
/// Returns the number of compressed input bytes consumed.
pub(crate) fn walk(
    data: &[u8],
    width: u32,
    height: u32,
    mut checkpoint: impl FnMut() -> Result<()>,
    mut row: impl FnMut(Row<'_>) -> Result<()>,
) -> Result<usize> {
    if width == 0 || height == 0 {
        return Err(invalid("OS/2 Huffman dimensions must be non-zero"));
    }
    let row_bytes = (width as usize).div_ceil(8);
    let mut packed = crate::alloc_util::alloc_zeroed(
        crate::alloc_util::AllocPref::CodecDefault,
        true,
        row_bytes,
    )?;

    // OS/2 does not specify byte padding. Prefer contiguous MSB-first rows and
    // accept the byte-aligned-per-row variant when it decodes completely.
    // Validate the full stream before invoking `row` so callers never observe
    // partial rows from a failed alignment attempt or malformed raster.
    for align in [Align::Unaligned, Align::RowStart] {
        let mut reader = BitReader::new(data);
        let mut had_eol = false;
        let mut valid = true;
        for y in 0..height {
            checkpoint()?;
            if align == Align::RowStart && y > 0 && !reader.align_to_byte() {
                valid = false;
                break;
            }
            let saw_eol = match reader.try_consume_eol() {
                Ok(saw) => saw,
                Err(_) => {
                    valid = false;
                    break;
                }
            };
            if y == 0 {
                had_eol = saw_eol;
            } else if had_eol && !saw_eol {
                valid = false;
                break;
            }
            packed.fill(0);
            if !decode_row(&mut reader, width, &mut packed, &mut checkpoint)? {
                valid = false;
                break;
            }
        }
        if !valid || reader.try_consume_eol().is_err() || !reader.align_to_byte() {
            continue;
        }
        let consumed = reader.bytes_read();

        // Winning alignment is valid; replay once to emit rows cleanly.
        let mut reader = BitReader::new(data);
        let mut replay_ok = true;
        for y in 0..height {
            checkpoint()?;
            if align == Align::RowStart && y > 0 {
                let _ = reader.align_to_byte();
            }
            let _ = reader.try_consume_eol();
            packed.fill(0);
            let _ = decode_row(&mut reader, width, &mut packed, &mut checkpoint)?;
            if let Err(error) = row(Row {
                index: y,
                packed: &packed,
            }) {
                // The first alignment may decode a palette index the bitmap
                // cannot represent. Retry byte-aligned rows before failing.
                if align == Align::Unaligned && matches!(error.error(), BitmapError::InvalidData(_))
                {
                    replay_ok = false;
                    break;
                }
                return Err(error);
            }
        }
        if replay_ok {
            return Ok(consumed);
        }
    }
    Err(invalid("invalid OS/2 Huffman raster"))
}

fn decode_row(
    reader: &mut BitReader<'_>,
    width: u32,
    packed: &mut [u8],
    checkpoint: &mut impl FnMut() -> Result<()>,
) -> Result<bool> {
    let mut x = 0u32;
    let mut is_white = true;
    let mut codes = 0u32;

    while x < width {
        let mut run = 0u32;
        loop {
            if codes > 0 && (codes & 63) == 0 {
                checkpoint()?;
            }
            codes = codes.wrapping_add(1);
            let Some(part) = (if is_white {
                reader.decode_white()
            } else {
                reader.decode_black()
            }) else {
                return Ok(false);
            };
            let Some(next_run) = run.checked_add(u32::from(part)) else {
                return Ok(false);
            };
            run = next_run;
            let Some(end) = x.checked_add(run) else {
                return Ok(false);
            };
            if end > width {
                return Ok(false);
            }
            if part < 64 {
                break;
            }
        }
        // Allow at most one leading white(0) so a row can begin with black;
        // reject interior zero-length runs to prevent alternation DoS.
        if run == 0 && !(is_white && x == 0) {
            return Ok(false);
        }
        if !is_white && run > 0 {
            set_bits_msb(packed, x as usize, run as usize);
        }
        x += run;
        is_white = !is_white;
    }
    Ok(true)
}

#[inline]
fn set_bits_msb(dst: &mut [u8], start: usize, len: usize) {
    let end = start + len;
    let first_byte = start / 8;
    let last_byte = (end - 1) / 8;
    let start_bit = (start & 7) as u8;
    let end_bit = ((end - 1) & 7) as u8;
    let first_mask = 0xFFu8 >> start_bit;
    let last_mask = 0xFFu8 << (7 - end_bit);
    if first_byte == last_byte {
        if let Some(b) = dst.get_mut(first_byte) {
            *b |= first_mask & last_mask;
        }
        return;
    }
    if let Some(b) = dst.get_mut(first_byte) {
        *b |= first_mask;
    }
    if let Some(mid) = dst.get_mut(first_byte + 1..last_byte) {
        mid.fill(0xFF);
    }
    if let Some(b) = dst.get_mut(last_byte) {
        *b |= last_mask;
    }
}

fn invalid(msg: &str) -> crate::At<BitmapError> {
    at!(BitmapError::InvalidData(msg.into()))
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    avail: u8,
}

impl<'a> BitReader<'a> {
    #[inline]
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            avail: 0,
        }
    }

    #[inline]
    fn refill(&mut self) {
        while self.avail <= 56 && self.pos < self.data.len() {
            self.buf |= u64::from(self.data[self.pos]) << (56 - self.avail);
            self.avail += 8;
            self.pos += 1;
        }
    }

    #[inline]
    fn bits_read(&self) -> usize {
        self.pos * 8 - usize::from(self.avail)
    }

    #[inline]
    fn bytes_read(&self) -> usize {
        self.bits_read().div_ceil(8)
    }

    /// Consume `0..=7` zero fill bits to reach the next byte boundary.
    /// Returns `false` if any skipped bit is non-zero or input ends mid-pad.
    #[inline]
    fn align_to_byte(&mut self) -> bool {
        let rem = self.bits_read() & 7;
        if rem == 0 {
            return true;
        }
        self.refill();
        let skip = (8 - rem) as u8;
        if skip > self.avail {
            return false;
        }
        let pad = self.buf >> (64 - skip);
        if pad != 0 {
            return false;
        }
        self.buf <<= skip;
        self.avail -= skip;
        true
    }

    /// Consume a single T.4 EOL marker (`000000000001`, 12 bits) if present.
    /// Rejects 12+ consecutive zero bits so fill-bit floods fail immediately.
    #[inline]
    fn try_consume_eol(&mut self) -> core::result::Result<bool, ()> {
        self.refill();
        if self.avail < 12 {
            return Ok(false);
        }
        let top12 = self.buf >> 52;
        if top12 == 1 {
            self.buf <<= 12;
            self.avail -= 12;
            Ok(true)
        } else if top12 == 0 {
            Err(())
        } else {
            Ok(false)
        }
    }

    #[inline]
    fn decode_white(&mut self) -> Option<u16> {
        self.refill();
        let top9 = (self.buf >> 55) as usize;
        let entry = WHITE_MAIN[top9];
        let packed = if entry == SUBTABLE {
            // Length 10..=12 white codes all begin with 7 zero bits.
            let sub = ((self.buf >> 52) & 0x1F) as usize;
            WHITE_EXT[sub]
        } else {
            entry
        };
        self.finish_code(packed)
    }

    #[inline]
    fn decode_black(&mut self) -> Option<u16> {
        self.refill();
        let top9 = (self.buf >> 55) as usize;
        let entry = BLACK_MAIN[top9];
        let packed = if entry == SUBTABLE {
            // Length 10..=13 black codes all begin with 4 zero bits.
            let sub = ((self.buf >> 51) & 0x1FF) as usize;
            BLACK_EXT[sub]
        } else {
            entry
        };
        self.finish_code(packed)
    }

    #[inline]
    fn finish_code(&mut self, packed: u16) -> Option<u16> {
        let len = (packed >> 12) as u8;
        if len == 0 || len > self.avail {
            return None;
        }
        self.buf <<= len;
        self.avail -= len;
        Some(packed & 0x0FFF)
    }
}

// ── Compile-time ITU-T T.4 Tables 1–3 lookup tables (~3.1 KiB) ──────────────

const INVALID: u16 = 0;
const SUBTABLE: u16 = 1;

#[inline]
const fn pack_run(len: u8, run: u16) -> u16 {
    ((len as u16) << 12) | run
}

/// `(run_length, code_bits, bit_len)` for ITU-T T.4 white runs (Tables 1–3).
const WHITE_ENTRIES: [(u16, u16, u8); 104] = [
    (0, 53, 8),
    (1, 7, 6),
    (2, 7, 4),
    (3, 8, 4),
    (4, 11, 4),
    (5, 12, 4),
    (6, 14, 4),
    (7, 15, 4),
    (8, 19, 5),
    (9, 20, 5),
    (10, 7, 5),
    (11, 8, 5),
    (12, 8, 6),
    (13, 3, 6),
    (14, 52, 6),
    (15, 53, 6),
    (16, 42, 6),
    (17, 43, 6),
    (18, 39, 7),
    (19, 12, 7),
    (20, 8, 7),
    (21, 23, 7),
    (22, 3, 7),
    (23, 4, 7),
    (24, 40, 7),
    (25, 43, 7),
    (26, 19, 7),
    (27, 36, 7),
    (28, 24, 7),
    (29, 2, 8),
    (30, 3, 8),
    (31, 26, 8),
    (32, 27, 8),
    (33, 18, 8),
    (34, 19, 8),
    (35, 20, 8),
    (36, 21, 8),
    (37, 22, 8),
    (38, 23, 8),
    (39, 40, 8),
    (40, 41, 8),
    (41, 42, 8),
    (42, 43, 8),
    (43, 44, 8),
    (44, 45, 8),
    (45, 4, 8),
    (46, 5, 8),
    (47, 10, 8),
    (48, 11, 8),
    (49, 82, 8),
    (50, 83, 8),
    (51, 84, 8),
    (52, 85, 8),
    (53, 36, 8),
    (54, 37, 8),
    (55, 88, 8),
    (56, 89, 8),
    (57, 90, 8),
    (58, 91, 8),
    (59, 74, 8),
    (60, 75, 8),
    (61, 50, 8),
    (62, 51, 8),
    (63, 52, 8),
    (64, 27, 5),
    (128, 18, 5),
    (192, 23, 6),
    (256, 55, 7),
    (320, 54, 8),
    (384, 55, 8),
    (448, 100, 8),
    (512, 101, 8),
    (576, 104, 8),
    (640, 103, 8),
    (704, 204, 9),
    (768, 205, 9),
    (832, 210, 9),
    (896, 211, 9),
    (960, 212, 9),
    (1024, 213, 9),
    (1088, 214, 9),
    (1152, 215, 9),
    (1216, 216, 9),
    (1280, 217, 9),
    (1344, 218, 9),
    (1408, 219, 9),
    (1472, 152, 9),
    (1536, 153, 9),
    (1600, 154, 9),
    (1664, 24, 6),
    (1728, 155, 9),
    (1792, 8, 11),
    (1856, 12, 11),
    (1920, 13, 11),
    (1984, 18, 12),
    (2048, 19, 12),
    (2112, 20, 12),
    (2176, 21, 12),
    (2240, 22, 12),
    (2304, 23, 12),
    (2368, 28, 12),
    (2432, 29, 12),
    (2496, 30, 12),
    (2560, 31, 12),
];

/// `(run_length, code_bits, bit_len)` for ITU-T T.4 black runs (Tables 1–3).
const BLACK_ENTRIES: [(u16, u16, u8); 104] = [
    (0, 55, 10),
    (1, 2, 3),
    (2, 3, 2),
    (3, 2, 2),
    (4, 3, 3),
    (5, 3, 4),
    (6, 2, 4),
    (7, 3, 5),
    (8, 5, 6),
    (9, 4, 6),
    (10, 4, 7),
    (11, 5, 7),
    (12, 7, 7),
    (13, 4, 8),
    (14, 7, 8),
    (15, 24, 9),
    (16, 23, 10),
    (17, 24, 10),
    (18, 8, 10),
    (19, 103, 11),
    (20, 104, 11),
    (21, 108, 11),
    (22, 55, 11),
    (23, 40, 11),
    (24, 23, 11),
    (25, 24, 11),
    (26, 202, 12),
    (27, 203, 12),
    (28, 204, 12),
    (29, 205, 12),
    (30, 104, 12),
    (31, 105, 12),
    (32, 106, 12),
    (33, 107, 12),
    (34, 210, 12),
    (35, 211, 12),
    (36, 212, 12),
    (37, 213, 12),
    (38, 214, 12),
    (39, 215, 12),
    (40, 108, 12),
    (41, 109, 12),
    (42, 218, 12),
    (43, 219, 12),
    (44, 84, 12),
    (45, 85, 12),
    (46, 86, 12),
    (47, 87, 12),
    (48, 100, 12),
    (49, 101, 12),
    (50, 82, 12),
    (51, 83, 12),
    (52, 36, 12),
    (53, 55, 12),
    (54, 56, 12),
    (55, 39, 12),
    (56, 40, 12),
    (57, 88, 12),
    (58, 89, 12),
    (59, 43, 12),
    (60, 44, 12),
    (61, 90, 12),
    (62, 102, 12),
    (63, 103, 12),
    (64, 15, 10),
    (128, 200, 12),
    (192, 201, 12),
    (256, 91, 12),
    (320, 51, 12),
    (384, 52, 12),
    (448, 53, 12),
    (512, 108, 13),
    (576, 109, 13),
    (640, 74, 13),
    (704, 75, 13),
    (768, 76, 13),
    (832, 77, 13),
    (896, 114, 13),
    (960, 115, 13),
    (1024, 116, 13),
    (1088, 117, 13),
    (1152, 118, 13),
    (1216, 119, 13),
    (1280, 82, 13),
    (1344, 83, 13),
    (1408, 84, 13),
    (1472, 85, 13),
    (1536, 90, 13),
    (1600, 91, 13),
    (1664, 100, 13),
    (1728, 101, 13),
    (1792, 8, 11),
    (1856, 12, 11),
    (1920, 13, 11),
    (1984, 18, 12),
    (2048, 19, 12),
    (2112, 20, 12),
    (2176, 21, 12),
    (2240, 22, 12),
    (2304, 23, 12),
    (2368, 28, 12),
    (2432, 29, 12),
    (2496, 30, 12),
    (2560, 31, 12),
];

const fn build_main<const N: usize>(entries: &[(u16, u16, u8); N]) -> [u16; 512] {
    let mut table = [INVALID; 512];
    let mut i = 0;
    while i < N {
        let (run, bits, len) = entries[i];
        if len <= 9 {
            let shift = 9 - len;
            let base = (bits as usize) << shift;
            let count = 1usize << shift;
            let val = pack_run(len, run);
            let mut k = 0;
            while k < count {
                table[base + k] = val;
                k += 1;
            }
        }
        i += 1;
    }
    // Mark only prefixes that actually belong to >9-bit codewords.
    let mut i = 0;
    while i < N {
        let (_, bits, len) = entries[i];
        if len > 9 {
            let prefix = (bits >> (len - 9)) as usize;
            table[prefix] = SUBTABLE;
        }
        i += 1;
    }
    table
}

const fn build_ext<const N: usize, const M: usize>(
    entries: &[(u16, u16, u8); N],
    ext_len: u8,
) -> [u16; M] {
    let mut table = [INVALID; M];
    let mut i = 0;
    while i < N {
        let (run, bits, len) = entries[i];
        if len > 9 {
            let shift = ext_len - len;
            let base = (bits as usize) << shift;
            let count = 1usize << shift;
            let val = pack_run(len, run);
            let mut k = 0;
            while k < count {
                table[base + k] = val;
                k += 1;
            }
        }
        i += 1;
    }
    table
}

const WHITE_MAIN: [u16; 512] = build_main(&WHITE_ENTRIES);
const WHITE_EXT: [u16; 32] = build_ext(&WHITE_ENTRIES, 12);
const BLACK_MAIN: [u16; 512] = build_main(&BLACK_ENTRIES);
const BLACK_EXT: [u16; 512] = build_ext(&BLACK_ENTRIES, 13);

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    fn push_bits(out: &mut Vec<u8>, acc: &mut u64, nbits: &mut u8, bits: u16, len: u8) {
        *acc = (*acc << len) | u64::from(bits);
        *nbits += len;
        while *nbits >= 8 {
            *nbits -= 8;
            out.push((*acc >> *nbits) as u8);
        }
    }

    fn flush_bits(out: &mut Vec<u8>, acc: &mut u64, nbits: &mut u8) {
        if *nbits > 0 {
            out.push((*acc << (8 - *nbits)) as u8);
            *acc = 0;
            *nbits = 0;
        }
    }

    fn code_for(entries: &[(u16, u16, u8); 104], run: u16) -> (u16, u8) {
        let (_, bits, len) = entries.iter().copied().find(|(r, _, _)| *r == run).unwrap();
        (bits, len)
    }

    fn encode_run(out: &mut Vec<u8>, acc: &mut u64, nbits: &mut u8, white: bool, mut run: u32) {
        let entries = if white {
            &WHITE_ENTRIES
        } else {
            &BLACK_ENTRIES
        };
        while run >= 64 {
            let chunk = if run >= 2560 { 2560 } else { (run / 64) * 64 };
            let (bits, len) = code_for(entries, chunk as u16);
            push_bits(out, acc, nbits, bits, len);
            run -= chunk;
        }
        let (bits, len) = code_for(entries, run as u16);
        push_bits(out, acc, nbits, bits, len);
    }

    #[test]
    fn every_t4_codeword_round_trips_through_luts() {
        for &(run, bits, len) in &WHITE_ENTRIES {
            let mut buf = Vec::new();
            let (mut acc, mut nb) = (0u64, 0u8);
            push_bits(&mut buf, &mut acc, &mut nb, bits, len);
            push_bits(&mut buf, &mut acc, &mut nb, 0x3FF, 10);
            flush_bits(&mut buf, &mut acc, &mut nb);
            let mut r = BitReader::new(&buf);
            assert_eq!(r.decode_white(), Some(run), "white run {run}");
            assert_eq!(r.bits_read(), usize::from(len), "white len for run {run}");
        }
        for &(run, bits, len) in &BLACK_ENTRIES {
            let mut buf = Vec::new();
            let (mut acc, mut nb) = (0u64, 0u8);
            push_bits(&mut buf, &mut acc, &mut nb, bits, len);
            push_bits(&mut buf, &mut acc, &mut nb, 0x3FF, 10);
            flush_bits(&mut buf, &mut acc, &mut nb);
            let mut r = BitReader::new(&buf);
            assert_eq!(r.decode_black(), Some(run), "black run {run}");
            assert_eq!(r.bits_read(), usize::from(len), "black len for run {run}");
        }
    }

    #[test]
    fn rejects_adversarial_streams() {
        // 1. Zero-bit / fill-bit flood.
        let zeros = vec![0u8; 4096];
        assert!(walk(&zeros, 16, 4, || Ok(()), |_| Ok(())).is_err());

        // 2. Overlong run pushing past row width.
        let mut overlong = Vec::new();
        let (mut acc, mut nb) = (0u64, 0u8);
        encode_run(&mut overlong, &mut acc, &mut nb, true, 17);
        flush_bits(&mut overlong, &mut acc, &mut nb);
        assert!(walk(&overlong, 16, 1, || Ok(()), |_| Ok(())).is_err());

        // 3. Interior zero-length black run (DoS alternation).
        let mut zero_run = Vec::new();
        let (mut acc, mut nb) = (0u64, 0u8);
        encode_run(&mut zero_run, &mut acc, &mut nb, true, 4);
        encode_run(&mut zero_run, &mut acc, &mut nb, false, 0);
        encode_run(&mut zero_run, &mut acc, &mut nb, true, 4);
        flush_bits(&mut zero_run, &mut acc, &mut nb);
        assert!(walk(&zero_run, 8, 1, || Ok(()), |_| Ok(())).is_err());

        // 4. Truncated stream (empty / cut mid-codeword).
        assert!(walk(&[], 8, 1, || Ok(()), |_| Ok(())).is_err());
        let mut valid = Vec::new();
        let (mut acc, mut nb) = (0u64, 0u8);
        encode_run(&mut valid, &mut acc, &mut nb, true, 0);
        encode_run(&mut valid, &mut acc, &mut nb, false, 3000);
        flush_bits(&mut valid, &mut acc, &mut nb);
        for cut in 0..valid.len() {
            assert!(walk(&valid[..cut], 3000, 1, || Ok(()), |_| Ok(())).is_err());
        }

        // 5. Non-zero trailing garbage bits in final partial byte.
        let mut dirty = Vec::new();
        let (mut acc, mut nb) = (0u64, 0u8);
        encode_run(&mut dirty, &mut acc, &mut nb, true, 2); // 0111 (4 bits)
        push_bits(&mut dirty, &mut acc, &mut nb, 0xF, 4); // dirty pad bits
        flush_bits(&mut dirty, &mut acc, &mut nb);
        assert!(walk(&dirty, 2, 1, || Ok(()), |_| Ok(())).is_err());

        // 6. Cooperative cancellation fires mid-row on wide scanlines.
        let mut wide = Vec::new();
        let (mut acc, mut nb) = (0u64, 0u8);
        for _ in 0..100 {
            encode_run(&mut wide, &mut acc, &mut nb, true, 1);
            encode_run(&mut wide, &mut acc, &mut nb, false, 1);
        }
        flush_bits(&mut wide, &mut acc, &mut nb);
        let mut checks = 0u32;
        let res = walk(
            &wide,
            200,
            1,
            || {
                checks += 1;
                if checks >= 2 {
                    Err(at!(BitmapError::Cancelled(enough::StopReason::Cancelled)))
                } else {
                    Ok(())
                }
            },
            |_| Ok(()),
        );
        assert!(matches!(
            res.unwrap_err().error(),
            BitmapError::Cancelled(_)
        ));
    }

    #[test]
    fn decodes_leading_black_and_row_aligned_streams() {
        // Row 0: 0 white + 17 black; Row 1: 17 white (byte-aligned with zero pad).
        let mut data = Vec::new();
        let (mut acc, mut nb) = (0u64, 0u8);
        encode_run(&mut data, &mut acc, &mut nb, true, 0);
        encode_run(&mut data, &mut acc, &mut nb, false, 17);
        flush_bits(&mut data, &mut acc, &mut nb);
        encode_run(&mut data, &mut acc, &mut nb, true, 17);
        flush_bits(&mut data, &mut acc, &mut nb);

        let mut rows = Vec::new();
        let consumed = walk(
            &data,
            17,
            2,
            || Ok(()),
            |row| {
                let mut buf = vec![0u8; 3];
                row.paint(&mut buf).unwrap();
                rows.push(buf);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(consumed, data.len());
        assert_eq!(rows[0], [0xFF, 0xFF, 0x80]);
        assert_eq!(rows[1], [0x00, 0x00, 0x00]);
    }

    #[test]
    fn decodes_wide_chained_makeup_runs_accurately() {
        // 3000-pixel row: 2700 white (2560 + 128 + 12) + 300 black (256 + 44).
        let mut data = Vec::new();
        let (mut acc, mut nb) = (0u64, 0u8);
        encode_run(&mut data, &mut acc, &mut nb, true, 2700);
        encode_run(&mut data, &mut acc, &mut nb, false, 300);
        flush_bits(&mut data, &mut acc, &mut nb);

        let mut out = vec![0u8; 3000usize.div_ceil(8)];
        walk(
            &data,
            3000,
            1,
            || Ok(()),
            |row| {
                row.paint(&mut out).unwrap();
                Ok(())
            },
        )
        .unwrap();
        for x in 0..3000usize {
            let bit = (out[x / 8] >> (7 - x % 8)) & 1;
            let expected = u8::from(x >= 2700);
            assert_eq!(bit, expected, "mismatch at x={x}");
        }
    }
}
