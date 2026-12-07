//! Exact 1:1 Com2uS sprite & palette decoder (matching `0x0675e` & `0x03994` / `0x03c9a`).

use crate::{PxoError, PxoFile, Result};

/// Bits per pixel indexed by `format = flags & 0x0F` (from `0x0100a424`).
const BPP_TABLE: [u8; 16] = [0, 0, 1, 2, 4, 1, 2, 4, 8, 1, 2, 4, 8, 0, 1, 3];

/// Decoded Com2uS palettized sprite with exact anchor hotspot and transparency key.
#[derive(Debug, Clone)]
pub struct Sprite {
    pub vaddr: u32,
    pub format: u8,
    pub bpp: u8,
    pub width: u16,
    pub height: u16,
    pub anchor_x: i16,
    pub anchor_y: i16,
    /// Transparent palette index (`Some(0)` when transparent, `None` when opaque).
    pub transparent_index: Option<u8>,
    /// Raw RGB888 palette entries (up to 256).
    pub palette_rgb: Vec<[u8; 3]>,
    /// Precomputed RGB565 palettes for all 7 brightness levels (`0..=6`, `3` = normal).
    pub palettes_565: [Vec<u16>; 7],
    /// Unpacked palette indices, row-major (`width * height` bytes).
    pub pixels: Vec<u8>,
}

/// Apply the exact Music World brightness/fade formula (`0x03994`) and pack to RGB565.
///
/// - `brightness == 3`: normal (100%)
/// - `brightness < 3` (`0..=2`): fade toward white
/// - `brightness > 3` (`4..=6`): fade toward black
#[inline]
pub fn rgb888_to_rgb565_with_brightness(r: u8, g: u8, b: u8, brightness: i32) -> u16 {
    let br = brightness.clamp(0, 6);
    let adjust = |c: u8| -> u8 {
        let ci = c as i32;
        if br < 3 {
            let delta = ((255 - ci) * (3 - br)) / 4;
            (ci + delta).clamp(0, 255) as u8
        } else if br > 3 {
            let delta = (ci * (br - 3)) / 4;
            (ci - delta).clamp(0, 255) as u8
        } else {
            c
        }
    };
    let rr = (adjust(r) as u16) >> 3;
    let gg = (adjust(g) as u16) >> 2;
    let bb = (adjust(b) as u16) >> 3;
    (rr << 11) | (gg << 5) | bb
}

impl Sprite {
    /// Decode a Com2uS sprite resource at `vaddr` inside `pxo`.
    pub fn decode(pxo: &PxoFile, vaddr: u32) -> Result<Self> {
        let data = pxo.slice_from(vaddr)?;
        if data.len() < 7 {
            return Err(PxoError::OutOfBounds(vaddr, 7));
        }
        let flags = data[0];
        let format = flags & 0x0F;
        let bpp = BPP_TABLE[format as usize];
        if !matches!(bpp, 1 | 2 | 4 | 8) {
            return Err(PxoError::InvalidSpriteFormat(format, vaddr));
        }

        let large_hdr = (flags & 0x80) != 0;
        let (width, height, anchor_x, anchor_y, pal_off): (u16, u16, i16, i16, usize) =
            if !large_hdr {
                let w = data[1] as u16;
                let h = data[2] as u16;
                // Original code: `if v > 0x80 { v -= 256 }`
                let ax = if data[3] > 0x80 {
                    (data[3] as i16) - 256
                } else {
                    data[3] as i16
                };
                let ay = if data[4] > 0x80 {
                    (data[4] as i16) - 256
                } else {
                    data[4] as i16
                };
                (w, h, ax, ay, 5)
            } else {
                if data.len() < 11 {
                    return Err(PxoError::OutOfBounds(vaddr, 11));
                }
                let w = u16::from_le_bytes([data[1], data[2]]);
                let h = u16::from_le_bytes([data[3], data[4]]);
                let raw_ax = u16::from_le_bytes([data[5], data[6]]);
                let raw_ay = u16::from_le_bytes([data[7], data[8]]);
                // Exact original ARM binary (`0x4688..0x46a4`, literal `[0x4a84] = -65535`):
                // `if raw > 0x8000 { raw - 65535 } else { raw }`!
                let ax = if raw_ax > 0x8000 {
                    ((raw_ax as i32) - 65535) as i16
                } else {
                    raw_ax as i16
                };
                let ay = if raw_ay > 0x8000 {
                    ((raw_ay as i32) - 65535) as i16
                } else {
                    raw_ay as i16
                };
                (w, h, ax, ay, 9)
            };

        let (transparent_index, palette_rgb, pix_off) = if format >= 9 {
            // Inline RGB888 palette: [has_trans, num_colors, R,G,B * num_colors, pixels...]
            let has_trans = data[pal_off] != 0;
            let raw_cnt = data[pal_off + 1] as usize;
            let num_colors = if raw_cnt == 0 { 256 } else { raw_cnt };
            let pal_start = pal_off + 2;
            let pal_bytes = num_colors * 3;
            if pal_start + pal_bytes > data.len() {
                return Err(PxoError::OutOfBounds(vaddr, pal_start + pal_bytes));
            }
            let mut pal = Vec::with_capacity(num_colors);
            for i in 0..num_colors {
                let base = pal_start + i * 3;
                pal.push([data[base], data[base + 1], data[base + 2]]);
            }
            let trans = if has_trans { Some(0u8) } else { None };
            (trans, pal, pal_start + pal_bytes)
        } else {
            // Formats 2..=8 reference the 256-entry RGBX8888 master palette at 0x0100_22AC
            // (matching 0x03c9a / 0x03bdc; master index 4 = magenta transparency key).
            const MASTER_PAL_VADDR: u32 = 0x0100_22AC;
            let master_rgb = |idx: u8| -> [u8; 3] {
                if let Ok(s) = pxo.slice(MASTER_PAL_VADDR + (idx as u32) * 4, 3) {
                    [s[0], s[1], s[2]]
                } else {
                    [idx, idx, idx]
                }
            };
            let n = 1usize << bpp;
            let mut pal = Vec::with_capacity(n);
            let mut trans: Option<u8> = None;
            let hdr_off = [0, 0, 6, 7, 5, 7, 9, 21, 5][format as usize];
            let po = (pal_off - 5) + hdr_off;
            match format {
                2 => {
                    // 1-bpp: 2 nibble indices packed into data[pal_off]
                    let b = data.get(pal_off).copied().unwrap_or(0);
                    for (slot, m_idx) in [(0u8, b >> 4), (1u8, b & 0x0F)] {
                        if m_idx == 4 {
                            trans = Some(slot);
                        }
                        pal.push(master_rgb(m_idx));
                    }
                }
                3 => {
                    // 2-bpp: 4 nibble indices packed into data[pal_off..pal_off+2]
                    let b0 = data.get(pal_off).copied().unwrap_or(0);
                    let b1 = data.get(pal_off + 1).copied().unwrap_or(0);
                    let idxs = [b0 >> 4, b0 & 0x0F, b1 >> 4, b1 & 0x0F];
                    for (slot, m_idx) in idxs.into_iter().enumerate() {
                        if m_idx == 4 {
                            trans = Some(slot as u8);
                        }
                        pal.push(master_rgb(m_idx));
                    }
                }
                5..=7 => {
                    // 1/2/4-bpp: 2, 4, or 16 byte indices into the 256-color master palette
                    for slot in 0..n {
                        let m_idx = data.get(pal_off + slot).copied().unwrap_or(0);
                        if m_idx == 4 {
                            trans = Some(slot as u8);
                        }
                        pal.push(master_rgb(m_idx));
                    }
                }
                4 | 8 => {
                    // Direct master palette entries 0..n
                    for slot in 0..n {
                        if slot == 4 {
                            trans = Some(4);
                        }
                        pal.push(master_rgb(slot as u8));
                    }
                }
                _ => {
                    for i in 0..n {
                        let c = ((i * 255) / (n - 1).max(1)) as u8;
                        pal.push([c, c, c]);
                    }
                    trans = Some(0);
                }
            }
            (trans, pal, po)
        };

        // Unpack packed 1/2/4/8-bpp bitmap (MSB-first within each byte, matching 0x032da).
        let w = width as usize;
        let h = height as usize;
        let row_bits = w * (bpp as usize);
        let mask = ((1u16 << bpp) - 1) as u8;
        let total_bits = row_bits * h;
        let total_bytes = (total_bits + 7) >> 3;
        if pix_off + total_bytes > data.len() {
            return Err(PxoError::OutOfBounds(vaddr, pix_off + total_bytes));
        }

        let src = &data[pix_off..pix_off + total_bytes];
        let mut pixels = vec![0u8; w * h];
        if bpp == 8 {
            pixels.copy_from_slice(&src[..w * h]);
        } else {
            for y in 0..h {
                let row_bit_base = y * row_bits;
                let dst_row = y * w;
                for x in 0..w {
                    let bit_pos = row_bit_base + x * (bpp as usize);
                    let byte = src[bit_pos >> 3];
                    let shift = (8 - bpp) - ((bit_pos & 7) as u8);
                    pixels[dst_row + x] = (byte >> shift) & mask;
                }
            }
        }

        let palettes_565: [Vec<u16>; 7] = std::array::from_fn(|br| {
            palette_rgb
                .iter()
                .map(|&[r, g, b]| rgb888_to_rgb565_with_brightness(r, g, b, br as i32))
                .collect()
        });

        Ok(Self {
            vaddr,
            format,
            bpp,
            width,
            height,
            anchor_x,
            anchor_y,
            transparent_index,
            palette_rgb,
            palettes_565,
            pixels,
        })
    }

    /// Return the precomputed brightness-adjusted RGB565 palette table (zero allocation).
    #[inline]
    pub fn rgb565_palette(&self, brightness: i32) -> &[u16] {
        &self.palettes_565[brightness.clamp(0, 6) as usize]
    }
}
