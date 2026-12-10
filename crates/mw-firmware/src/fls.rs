//! Infineon FLS container (`0x03E8` TLV records), as used by `MPEH.fls` and the CUST disk image.

/// One payload region and the address the phone loads it at.
#[derive(Debug, Clone)]
pub struct Region {
    pub load_addr: u32,
    pub data: Vec<u8>,
}

fn u32le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

/// True if `raw` starts like an FLS container.
pub fn is_fls(raw: &[u8]) -> bool {
    raw.len() >= 8 && u32le(raw, 0) == 0x03E8
}

/// Payload regions of an FLS container, paired with their load addresses where the container
/// has a load table (code images) or address 0 where it doesn't (disk images).
pub fn regions(raw: &[u8]) -> Vec<Region> {
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    let mut table: Vec<u32> = Vec::new();
    let mut off = 0usize;
    while off + 8 <= raw.len() {
        let kind = u32le(raw, off);
        let len = u32le(raw, off + 4) as usize;
        if len < 8 || off + len > raw.len() {
            break;
        }
        match kind {
            0x000C if len >= 40 => chunks.push(raw[off + 40..off + len].to_vec()),
            0x000F => {
                // Load table: 0x01FEDABE, then (addr, max_size, actual_size, 0) entries.
                let sec = &raw[off..off + len];
                let magic = 0x01FE_DABEu32.to_le_bytes();
                if let Some(pos) = sec.windows(4).position(|w| w == magic) {
                    let mut p = pos + 4;
                    while p + 16 <= sec.len() {
                        let (addr, max, act) =
                            (u32le(sec, p), u32le(sec, p + 4), u32le(sec, p + 8));
                        if addr == 0 && max == 0 && act == 0 {
                            break;
                        }
                        table.push(addr);
                        p += 16;
                    }
                }
            }
            _ => {}
        }
        off += len;
    }
    chunks
        .into_iter()
        .enumerate()
        .map(|(i, data)| Region {
            load_addr: table.get(i).copied().unwrap_or(0),
            data,
        })
        .collect()
}
