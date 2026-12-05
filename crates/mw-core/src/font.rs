//! Proportional system font extracted at runtime from the user's `MusicWorld.pxo`.
//!
//! The original ARM title stores its UI text as three fixed-cell, 1-bpp glyph
//! bitmaps (ink = cleared bit, MSB-first, row-major) covering ASCII `0x20..=0x7F`.
//! They are consumed by the oracle glyph renderer `0x1F3C` (selected by the
//! font-height mode in the text state at `0x0100A62C+0x18`) and laid out by
//! `0x2E4A` with a constant per-mode advance:
//!
//! | mode | cell  | advance | RO table   |
//! |------|-------|---------|------------|
//! | 0    | 3x5   | 4       | 0x010057DF |
//! | 1    | 5x7   | 6       | 0x0100563B |
//! | 2    | 5x11  | 6       | 0x010053A7 |
//!
//! No copyrighted glyph data lives in this repository: the masks are decoded
//! from the PXO the user supplies, exactly like every other sprite asset.

use mw_pxo::PxoFile;
use std::sync::{RwLock, RwLockReadGuard};

/// ASCII `0x20..=0x7F`.
pub const GLYPH_COUNT: usize = 96;

/// Verified RO virtual addresses / cell metrics / advances (oracle `0x1F3C`).
const TABLES: [(u32, usize, usize, i32); 3] = [
    (0x0100_57DF, 3, 5, 4),
    (0x0100_563B, 5, 7, 6),
    (0x0100_53A7, 5, 11, 6),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSize {
    Small,
    Medium,
    Large,
}

/// One decoded face: `GLYPH_COUNT` row-major ink masks (`1` = ink).
#[derive(Debug, Clone)]
pub struct FontFace {
    pub width: usize,
    pub height: usize,
    pub advance: i32,
    pub masks: Vec<u8>,
}

impl FontFace {
    #[inline]
    pub fn ink(&self, ch: u8, gx: i32, gy: i32) -> bool {
        if gx < 0 || gy < 0 || gx >= self.width as i32 || gy >= self.height as i32 {
            return false;
        }
        let idx = (ch as usize).wrapping_sub(0x20);
        if idx >= GLYPH_COUNT {
            return false;
        }
        let off = idx * self.width * self.height + (gy as usize) * self.width + (gx as usize);
        self.masks[off] != 0
    }
}

#[derive(Debug, Clone)]
pub struct FontFamily {
    pub faces: [FontFace; 3],
}

impl FontFamily {
    /// Decode all three faces from the PXO RO segment. `None` if out of bounds.
    pub fn from_pxo(pxo: &PxoFile) -> Option<Self> {
        let mut faces: Vec<FontFace> = Vec::with_capacity(3);
        for &(vaddr, w, h, advance) in TABLES.iter() {
            let bits = w * h * GLYPH_COUNT;
            let nbytes = (bits + 7) / 8;
            let data = pxo.slice(vaddr, nbytes).ok()?;
            let mut masks = vec![0u8; bits];
            for (i, m) in masks.iter_mut().enumerate() {
                let bit = (data[i >> 3] >> (7 - (i & 7))) & 1;
                *m = 1 - bit; // oracle draws where the bit is CLEAR
            }
            faces.push(FontFace {
                width: w,
                height: h,
                advance,
                masks,
            });
        }
        Some(Self {
            faces: [
                faces[0].clone(),
                faces[1].clone(),
                faces[2].clone(),
            ],
        })
    }

    #[inline]
    pub fn face(&self, size: FontSize) -> &FontFace {
        &self.faces[size as usize]
    }
}

static FAMILY: RwLock<Option<FontFamily>> = RwLock::new(None);

/// Publish the decoded family (called once the user's PXO is loaded).
pub fn install(family: FontFamily) {
    if let Ok(mut guard) = FAMILY.write() {
        *guard = Some(family);
    }
}

/// Read access to the installed family (empty until a PXO is loaded).
pub fn lock() -> RwLockReadGuard<'static, Option<FontFamily>> {
    FAMILY.read().unwrap_or_else(|e| e.into_inner())
}