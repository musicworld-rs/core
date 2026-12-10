//! Minimal read-only FAT12/FAT16 reader for the phone's CUST disk image.
//!
//! Only walks the one directory path it is asked for, so a dump taken from someone's own phone
//! (which can hold their personal files on the same disk) is never read beyond that path.

pub struct Fat<'a> {
    d: &'a [u8],
    bps: usize,
    spc: usize,
    fat_off: usize,
    root_off: usize,
    root_len: usize,
    data_off: usize,
    fat12: bool,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub cluster: u32,
    pub size: u32,
}

fn u16le(b: &[u8], o: usize) -> usize {
    u16::from_le_bytes([b[o], b[o + 1]]) as usize
}

impl<'a> Fat<'a> {
    /// Find a FAT12/16 boot sector near the start of `img` (within the first 64 KB).
    pub fn find(img: &'a [u8]) -> Option<Self> {
        (0..img.len().min(0x10000).saturating_sub(512)).find_map(|o| Self::at(&img[o..]))
    }

    fn at(d: &'a [u8]) -> Option<Self> {
        if d.len() < 512 || d[510] != 0x55 || d[511] != 0xAA {
            return None;
        }
        let kind = &d[54..59];
        let fat12 = kind == b"FAT12";
        if !fat12 && kind != b"FAT16" {
            return None;
        }
        let bps = u16le(d, 11);
        let spc = d[13] as usize;
        let res = u16le(d, 14);
        let nfats = d[16] as usize;
        let nroot = u16le(d, 17);
        let spf = u16le(d, 22);
        if !matches!(bps, 512 | 1024 | 2048 | 4096) || spc == 0 || nfats == 0 {
            return None;
        }
        let root_off = (res + nfats * spf) * bps;
        let root_len = nroot * 32;
        let fs = Self {
            d,
            bps,
            spc,
            fat_off: res * bps,
            root_off,
            root_len,
            data_off: root_off + root_len,
            fat12,
        };
        (fs.data_off <= d.len()).then_some(fs)
    }

    fn next(&self, c: u32) -> u32 {
        let c = c as usize;
        if self.fat12 {
            let o = self.fat_off + c + c / 2;
            if o + 1 >= self.d.len() {
                return 0xFFFF;
            }
            let v = u16le(self.d, o) as u32;
            let v = if c & 1 == 1 { v >> 4 } else { v & 0xFFF };
            if v >= 0xFF8 {
                0xFFFF
            } else {
                v
            }
        } else {
            let o = self.fat_off + c * 2;
            if o + 1 >= self.d.len() {
                0xFFFF
            } else {
                u16le(self.d, o) as u32
            }
        }
    }

    /// Read a cluster chain, truncated to `size` if given.
    pub fn read(&self, first: u32, size: Option<usize>) -> Vec<u8> {
        let csize = self.bps * self.spc;
        let mut out = Vec::new();
        let mut c = first;
        let mut guard = 0;
        while (2..0xFFF8).contains(&c) && guard < 1 << 20 {
            let o = self.data_off + (c as usize - 2) * csize;
            if o >= self.d.len() {
                break;
            }
            out.extend_from_slice(&self.d[o..(o + csize).min(self.d.len())]);
            if size.is_some_and(|s| out.len() >= s) {
                break;
            }
            c = self.next(c);
            guard += 1;
        }
        if let Some(s) = size {
            out.truncate(s);
        }
        out
    }

    fn entries(raw: &[u8]) -> Vec<Entry> {
        let mut out = Vec::new();
        let mut lfn = String::new();
        for e in raw.as_chunks::<32>().0 {
            match e[0] {
                0 => break,
                0xE5 => {
                    lfn.clear();
                    continue;
                }
                _ => {}
            }
            if e[11] == 0x0F {
                let units: Vec<u16> = [&e[1..11], &e[14..26], &e[28..32]]
                    .concat()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&u| u != 0 && u != 0xFFFF)
                    .collect();
                lfn = String::from_utf16_lossy(&units) + &lfn;
                continue;
            }
            let name = if lfn.is_empty() {
                let base = String::from_utf8_lossy(&e[..8]).trim_end().to_string();
                let ext = String::from_utf8_lossy(&e[8..11]).trim_end().to_string();
                if ext.is_empty() {
                    base
                } else {
                    format!("{base}.{ext}")
                }
            } else {
                std::mem::take(&mut lfn)
            };
            lfn.clear();
            if e[11] & 0x08 != 0 {
                continue; // volume label
            }
            out.push(Entry {
                name,
                is_dir: e[11] & 0x10 != 0,
                cluster: u16le(e, 26) as u32,
                size: u32::from_le_bytes(e[28..32].try_into().unwrap()),
            });
        }
        out
    }

    /// List one directory by path (case-insensitive, `/`-separated), descending only along it.
    pub fn list(&self, path: &str) -> Option<Vec<Entry>> {
        let mut dir = Self::entries(self.d.get(self.root_off..self.root_off + self.root_len)?);
        for part in path.split('/').filter(|p| !p.is_empty()) {
            let e = dir
                .iter()
                .find(|e| e.is_dir && e.name.eq_ignore_ascii_case(part))?;
            dir = Self::entries(&self.read(e.cluster, None));
        }
        Some(dir)
    }
}
