//! Clean-room parser for LG PXE (`PXO4`) Music World binaries.
//!
//! This crate contains zero copyrighted assets: users provide their own
//! `MusicWorld.pxo` or `uncompressed.pxo` (and optionally `LG GS290 Soundfont.sf2`) at runtime.

mod anchors;
pub mod audio;
pub mod decompress;
pub mod reloc;
pub mod songs;
pub mod sprite;

use std::borrow::Cow;
use std::fs;
use std::path::Path;
use thiserror::Error;

pub const SCREEN_WIDTH: usize = 240;
pub const SCREEN_HEIGHT: usize = 400;

#[derive(Debug, Error)]
pub enum PxoError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("file is too small ({0} bytes)")]
    TooSmall(usize),
    #[error("failed to decompress paged PXO4 binary: {0}")]
    DecompressionFailed(String),
    #[error("invalid PXO4 magic: expected b\"PXO4\", got {0:?}")]
    InvalidMagic([u8; 4]),
    #[error("invalid PXE header bounds: pxe_off=0x{0:x}, pxe_end=0x{1:x}, file_len=0x{2:x}")]
    InvalidBounds(u32, u32, usize),
    #[error("virtual address 0x{0:08x} (len {1}) is out of bounds")]
    OutOfBounds(u32, usize),
    #[error("invalid sprite format {0} at 0x{1:08x}")]
    InvalidSpriteFormat(u8, u32),
    #[error("invalid audio chunk at 0x{0:08x}")]
    InvalidAudioChunk(u32),
}

pub type Result<T> = std::result::Result<T, PxoError>;

/// Parsed 32-byte LG PXE executable header (at `pxe_offset` inside `uncompressed.pxo`).
#[derive(Debug, Clone, Copy)]
pub struct PxeHeader {
    pub magic: u32,
    pub ro_size: u32,
    pub rw_base: u32,
    pub zi_start: u32,
    pub zi_end: u32,
    pub entry_set_api: u32,
    pub entry_app: u32,
}

/// Loaded `uncompressed.pxo` image providing virtual-address access to RO and RW segments.
#[derive(Debug, Clone)]
pub struct PxoFile {
    pub header: PxeHeader,
    /// Read-only segment mapped at virtual address `0x0000_0000`.
    pub ro: Vec<u8>,
    /// Initialized read-write segment (all sprites, tables, palettes) mapped at `header.rw_base`.
    pub rw: Vec<u8>,
    /// Translation from reference-build addresses (all constants) to this build.
    pub reloc: reloc::Reloc,
}

impl PxoFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let bytes = fs::read(path)?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self> {
        if raw.len() < 0x30 {
            return Err(PxoError::TooSmall(raw.len()));
        }
        // Auto-detect and decompress raw paged MusicWorld.pxo transparently!
        let buf: Cow<'_, [u8]> = if &raw[0..4] == b"PXO4" {
            Cow::Borrowed(raw)
        } else if decompress::is_compressed_pxo(raw) {
            Cow::Owned(decompress::decompress_pxo(raw)?)
        } else {
            return Err(PxoError::InvalidMagic([raw[0], raw[1], raw[2], raw[3]]));
        };
        let raw = buf.as_ref();

        let pxe_off = u32::from_le_bytes(raw[0x0C..0x10].try_into().unwrap());
        let pxe_end = u32::from_le_bytes(raw[0x2C..0x30].try_into().unwrap());
        if pxe_off >= pxe_end || (pxe_end as usize) > raw.len() {
            return Err(PxoError::InvalidBounds(pxe_off, pxe_end, raw.len()));
        }

        let img = &raw[pxe_off as usize..pxe_end as usize];
        if img.len() < 32 {
            return Err(PxoError::TooSmall(img.len()));
        }

        let read_u32 = |off: usize| u32::from_le_bytes(img[off..off + 4].try_into().unwrap());
        let header = PxeHeader {
            magic: read_u32(0x00),
            ro_size: read_u32(0x04),
            rw_base: read_u32(0x08),
            zi_start: read_u32(0x0C),
            zi_end: read_u32(0x14),
            entry_set_api: read_u32(0x18),
            entry_app: read_u32(0x1C),
        };

        let ro_size = header.ro_size as usize;
        let rw_size = header.zi_start.saturating_sub(header.rw_base) as usize;
        if ro_size + rw_size > img.len() {
            return Err(PxoError::InvalidBounds(pxe_off, pxe_end, raw.len()));
        }

        let ro = img[..ro_size].to_vec();
        let rw = img[ro_size..ro_size + rw_size].to_vec();
        let reloc = reloc::Reloc::build(&ro, &rw, header.rw_base, header.zi_end);
        Ok(Self {
            header,
            ro,
            rw,
            reloc,
        })
    }

    /// Borrow a contiguous byte slice starting at virtual address `vaddr`.
    /// Bytes at a reference-build address (translated to this build).
    pub fn slice(&self, vaddr: u32, len: usize) -> Result<&[u8]> {
        let va = self.reloc.map(vaddr) as usize;
        if va < self.ro.len() && va + len <= self.ro.len() {
            return Ok(&self.ro[va..va + len]);
        }
        let rw_base = self.header.rw_base as usize;
        if va >= rw_base {
            let off = va - rw_base;
            if off + len <= self.rw.len() {
                return Ok(&self.rw[off..off + len]);
            }
        }
        Err(PxoError::OutOfBounds(vaddr, len))
    }

    /// Borrow all remaining bytes in the segment starting at `vaddr`.
    /// Bytes from a reference-build address (translated to this build) to the end of its segment.
    pub fn slice_from(&self, vaddr: u32) -> Result<&[u8]> {
        let va = self.reloc.map(vaddr) as usize;
        if va < self.ro.len() {
            return Ok(&self.ro[va..]);
        }
        let rw_base = self.header.rw_base as usize;
        if va >= rw_base {
            let off = va - rw_base;
            if off <= self.rw.len() {
                return Ok(&self.rw[off..]);
            }
        }
        Err(PxoError::OutOfBounds(vaddr, 1))
    }

    pub fn read_u8(&self, vaddr: u32) -> Result<u8> {
        Ok(self.slice(vaddr, 1)?[0])
    }

    pub fn read_u16(&self, vaddr: u32) -> Result<u16> {
        let b = self.slice(vaddr, 2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u32(&self, vaddr: u32) -> Result<u32> {
        let b = self.slice(vaddr, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Read a pointer stored in the file, returned as a reference-build address so it can be
    /// passed back to [`Self::slice`] or used alongside the constants.
    pub fn read_ptr(&self, vaddr: u32) -> Result<u32> {
        Ok(self.reloc.unmap(self.read_u32(vaddr)?))
    }

    pub fn read_i32(&self, vaddr: u32) -> Result<i32> {
        Ok(self.read_u32(vaddr)? as i32)
    }

    pub fn read_cstr(&self, vaddr: u32) -> Result<String> {
        let tail = self.slice_from(vaddr)?;
        let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
        Ok(String::from_utf8_lossy(&tail[..end]).into_owned())
    }
}
