//! Clean-room decompressor for compressed LG PXE (`PXO4`) 8 KB paged binaries
//! (such as raw `MusicWorld.pxo` straight off an LG Cookie Fresh / GS290).
//!
//! ## Format Specification (reverse-engineered from `MusicWorld.pxo` vs `uncompressed.pxo`)
//! - The compressed file is split into independent `0x2000` (8,192-byte) pages (the final page
//!   may be shorter, and unused trailing bytes within a page are padded with `0xFF`).
//! - Each page begins with a 4-byte little-endian header word `w0`:
//!   - Page 0: total uncompressed file size in bytes (e.g. `8,443,061` = `0x0080_D4B5`).
//!   - Page `k >= 1`: uncompressed output size of page `k`.
//! - Immediately following `w0` (`page_offset + 4`) is an LZ77 stream driven by a lazily-refilled
//!   MSB-first 32-bit little-endian bitstream:
//!   1. **Streaming literal run:** `step = 1`; while `read_bit() == 1`, copy `step << read_bit()`
//!      literal bytes from the stream directly into the output buffer, then `step <<= 1`.
//!   2. **Match distance (`d0 = read_byte()`):**
//!      - `d0 & 0x80 != 0`: read `d1 = read_byte()`, `dist = ((d0 & 0x7F) << 8) | d1`.
//!        - `dist == 0` (`0x80 0x00`) terminates the page.
//!        - Otherwise `last_long_dist = dist`, `mlen = read_varint() + 3`.
//!      - `d0 == 0`: repeat `dist = last_long_dist`, `mlen = read_varint() + 3`.
//!      - `1 <= d0 < 16`: `dist = d0`, `mlen = read_varint() + 2`.
//!      - `16 <= d0 < 128`: `dist = 2 * d0 - 16` (even distances `16..=238`), `mlen = read_varint() + 2`.
//!   3. Copy `mlen` bytes from `out[out.len() - dist]` one byte at a time (overlapping RLE allowed).

use crate::{PxoError, Result};

pub const PAGE_SIZE: usize = 0x2000;

/// Returns `true` if `raw` looks like a compressed LG PXO4 archive (4-byte uncompressed length,
/// 4-byte initial control word, and literal `b"PXO4"` at offset 8).
pub fn is_compressed_pxo(raw: &[u8]) -> bool {
    raw.len() >= 12 && &raw[0..4] != b"PXO4" && &raw[8..12] == b"PXO4"
}

struct PageBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bits: u32,
    nbits: u8,
}

impl<'a> PageBitReader<'a> {
    fn new(data: &'a [u8], start: usize) -> Self {
        Self {
            data,
            pos: start,
            bits: 0,
            nbits: 0,
        }
    }

    #[inline]
    fn read_bit(&mut self) -> Result<u32> {
        if self.nbits == 0 {
            if self.pos + 4 > self.data.len() {
                return Err(PxoError::DecompressionFailed(format!(
                    "unexpected EOF reading 32-bit control word at 0x{:x}",
                    self.pos
                )));
            }
            self.bits = u32::from_le_bytes([
                self.data[self.pos],
                self.data[self.pos + 1],
                self.data[self.pos + 2],
                self.data[self.pos + 3],
            ]);
            self.pos += 4;
            self.nbits = 32;
        }
        let bit = (self.bits >> 31) & 1;
        self.bits <<= 1;
        self.nbits -= 1;
        Ok(bit)
    }

    #[inline]
    fn read_byte(&mut self) -> Result<u8> {
        if self.pos >= self.data.len() {
            return Err(PxoError::DecompressionFailed(format!(
                "unexpected EOF reading byte at 0x{:x}",
                self.pos
            )));
        }
        let b = self.data[self.pos];
        self.pos += 1;
        Ok(b)
    }

    #[inline]
    fn read_varint(&mut self) -> Result<usize> {
        let mut total: usize = 0;
        let mut step: usize = 1;
        while self.read_bit()? == 1 {
            let b = self.read_bit()? as usize;
            total = total
                .checked_add(step << b)
                .ok_or_else(|| PxoError::DecompressionFailed("varint overflow".into()))?;
            step = step
                .checked_shl(1)
                .ok_or_else(|| PxoError::DecompressionFailed("varint step overflow".into()))?;
        }
        Ok(total)
    }
}

fn decompress_page(page: &[u8], page_idx: usize, expected_len: Option<usize>) -> Result<Vec<u8>> {
    if page.len() < 8 {
        return Err(PxoError::DecompressionFailed(format!(
            "page {} too small ({} bytes)",
            page_idx,
            page.len()
        )));
    }
    let mut br = PageBitReader::new(page, 4);
    let mut out = Vec::with_capacity(expected_len.unwrap_or(0x4000));
    let mut last_long_dist: usize = 0;

    loop {
        // 1. Streaming literal run
        let mut lstep: usize = 1;
        while br.read_bit()? == 1 {
            let b = br.read_bit()? as usize;
            let count = lstep << b;
            if br.pos + count > page.len() {
                return Err(PxoError::DecompressionFailed(format!(
                    "page {} literal run ({} bytes) exceeds page bounds at 0x{:x}",
                    page_idx, count, br.pos
                )));
            }
            out.extend_from_slice(&page[br.pos..br.pos + count]);
            br.pos += count;
            lstep = lstep
                .checked_shl(1)
                .ok_or_else(|| PxoError::DecompressionFailed("literal step overflow".into()))?;
        }

        // 2. Match distance & length
        let d0 = br.read_byte()?;
        let (dist, mlen) = if (d0 & 0x80) != 0 {
            let d1 = br.read_byte()?;
            let dist = (((d0 & 0x7F) as usize) << 8) | (d1 as usize);
            if dist == 0 {
                // End-of-page marker (0x80 0x00)
                break;
            }
            last_long_dist = dist;
            (dist, br.read_varint()? + 3)
        } else if d0 == 0 {
            (last_long_dist, br.read_varint()? + 3)
        } else {
            let d = d0 as usize;
            let dist = if d < 16 { d } else { 2 * d - 16 };
            (dist, br.read_varint()? + 2)
        };

        if dist == 0 || dist > out.len() {
            return Err(PxoError::DecompressionFailed(format!(
                "page {} invalid backreference dist={} at out_len={} (pos=0x{:x})",
                page_idx,
                dist,
                out.len(),
                br.pos
            )));
        }

        // 3. Byte-wise overlapping LZ77 copy
        out.reserve(mlen);
        for _ in 0..mlen {
            let b = out[out.len() - dist];
            out.push(b);
        }
    }

    if let Some(exp) = expected_len {
        if out.len() != exp {
            return Err(PxoError::DecompressionFailed(format!(
                "page {} length mismatch: got {} bytes, header expected {}",
                page_idx,
                out.len(),
                exp
            )));
        }
    }
    Ok(out)
}

/// Decompresses a raw paged LG `MusicWorld.pxo` into the exact byte-for-byte `uncompressed.pxo`
/// image (`b"PXO4"...`).
pub fn decompress_pxo(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.len() < 12 {
        return Err(PxoError::TooSmall(raw.len()));
    }
    let total_uncompressed = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    if total_uncompressed < 0x30 || total_uncompressed > 64 * 1024 * 1024 {
        return Err(PxoError::DecompressionFailed(format!(
            "implausible uncompressed size {} in header",
            total_uncompressed
        )));
    }

    let mut out = Vec::with_capacity(total_uncompressed);
    let num_pages = (raw.len() + PAGE_SIZE - 1) / PAGE_SIZE;

    for page_idx in 0..num_pages {
        let start = page_idx * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(raw.len());
        let page = &raw[start..end];
        let expected_page_len = if page_idx == 0 {
            None
        } else {
            if page.len() < 4 {
                return Err(PxoError::DecompressionFailed(format!(
                    "truncated page {} header",
                    page_idx
                )));
            }
            Some(u32::from_le_bytes([page[0], page[1], page[2], page[3]]) as usize)
        };
        let chunk = decompress_page(page, page_idx, expected_page_len)?;
        out.extend_from_slice(&chunk);
    }

    if out.len() != total_uncompressed {
        return Err(PxoError::DecompressionFailed(format!(
            "total uncompressed size mismatch: got {}, header expected {}",
            out.len(),
            total_uncompressed
        )));
    }
    if !out.starts_with(b"PXO4") {
        return Err(PxoError::DecompressionFailed(
            "decompressed output does not begin with PXO4 magic".into(),
        ));
    }
    Ok(out)
}
