//! One flat block of memory covering the phone's main RAM below the firmware and the two MPEH.fls code regions,
//! plus one page at address 0. No MMU, no peripherals: an access anywhere else is a hard fault.

pub const BASE: u32 = 0x4000_0000;
pub const END: u32 = 0x4888_0000;

#[derive(Clone)]
pub struct Bus {
    pub mem: Vec<u8>,
    /// Page at address 0. The synth has a do-while loop (0x482986D4) that, for an empty list, reads list[-1] (= 0)
    /// and then the byte at address 1. On the phone that address holds the word 0x00004001 (seen through gs290-emu),
    /// so the byte is 0x40 and the loop exits harmlessly. Mirror that here.
    pub low: Vec<u8>,
}

impl Default for Bus {
    fn default() -> Self {
        Self::new()
    }
}

impl Bus {
    pub fn new() -> Self {
        let mut low = vec![0u8; 0x1000];
        low[..4].copy_from_slice(&0x0000_4001u32.to_le_bytes());
        Bus {
            mem: vec![0u8; (END - BASE) as usize],
            low,
        }
    }
    #[inline(always)]
    fn off(&self, a: u32, n: u32) -> Option<usize> {
        if a >= BASE && a.wrapping_add(n) <= END {
            Some((a - BASE) as usize)
        } else {
            None
        }
    }
    #[inline(always)]
    pub fn read32(&self, a: u32) -> Option<u32> {
        if a < 0x1000 {
            return Some(u32::from_le_bytes(
                self.low[a as usize..a as usize + 4].try_into().unwrap(),
            ));
        }
        let o = self.off(a, 4)?;
        Some(u32::from_le_bytes(self.mem[o..o + 4].try_into().unwrap()))
    }
    #[inline(always)]
    pub fn read16(&self, a: u32) -> Option<u16> {
        if a < 0x1000 {
            return Some(u16::from_le_bytes([
                self.low[a as usize],
                self.low[a as usize + 1],
            ]));
        }
        let o = self.off(a, 2)?;
        Some(u16::from_le_bytes([self.mem[o], self.mem[o + 1]]))
    }
    #[inline(always)]
    pub fn read8(&self, a: u32) -> Option<u8> {
        if a < 0x1000 {
            return Some(self.low[a as usize]);
        }
        let o = self.off(a, 1)?;
        Some(self.mem[o])
    }
    #[inline(always)]
    pub fn write32(&mut self, a: u32, v: u32) -> bool {
        match self.off(a, 4) {
            Some(o) => {
                self.mem[o..o + 4].copy_from_slice(&v.to_le_bytes());
                true
            }
            None => false,
        }
    }
    #[inline(always)]
    pub fn write16(&mut self, a: u32, v: u16) -> bool {
        match self.off(a, 2) {
            Some(o) => {
                self.mem[o..o + 2].copy_from_slice(&v.to_le_bytes());
                true
            }
            None => false,
        }
    }
    #[inline(always)]
    pub fn write8(&mut self, a: u32, v: u8) -> bool {
        match self.off(a, 1) {
            Some(o) => {
                self.mem[o] = v;
                true
            }
            None => false,
        }
    }
    pub fn slice(&self, a: u32, n: u32) -> &[u8] {
        let o = self.off(a, n).expect("address outside memory");
        &self.mem[o..o + n as usize]
    }
    pub fn load(&mut self, a: u32, data: &[u8]) -> Result<(), String> {
        let o = self
            .off(a, data.len() as u32)
            .ok_or_else(|| format!("region 0x{a:08X}+{} outside memory", data.len()))?;
        self.mem[o..o + data.len()].copy_from_slice(data);
        Ok(())
    }
}
