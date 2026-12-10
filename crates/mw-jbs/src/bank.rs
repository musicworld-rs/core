//! The built-in GM bank's tables, read from the loaded firmware (addresses for the supported MPEH.fls).

use crate::mem::Bus;

const SAMPLE_TABLE: u32 = 0x4864_292C; // 28-byte entries: name ptr, data ptr, size, flags
const MELODIC: u32 = 0x4864_6D5C; // u32[128] -> instrument {u32 region count, u32 region list}
const DRUMS: u32 = 0x4864_6F5C; // u32[drum count] -> drum entry (+0x1C: sample entry)
/// RW data (after scatter-load): first drum key, drum count, program count.
const DIMS: u32 = 0x4018_0A30;

#[derive(Clone, Debug)]
pub struct Region {
    pub lo: u8,
    pub hi: u8,
    pub root: u8,
    /// The firmware's sample file name, e.g. "PIAN_041".
    pub sample: String,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub program: u8,
    /// Address of the instrument record: programs that share one share everything.
    pub inst: u32,
    pub regions: Vec<Region>,
}

#[derive(Clone, Debug)]
pub struct Drum {
    pub key: u8,
    pub sample: String,
}

pub struct Bank {
    pub programs: Vec<Program>,
    pub drums: Vec<Drum>,
}

fn w(bus: &Bus, a: u32) -> u32 {
    bus.read32(a)
        .unwrap_or_else(|| panic!("bank table read outside memory at 0x{a:08X}"))
}

fn cstr(bus: &Bus, a: u32) -> String {
    let mut s = String::new();
    let mut p = a;
    while let Some(c) = bus.read8(p) {
        if c == 0 || s.len() > 31 {
            break;
        }
        s.push(c as char);
        p += 1;
    }
    s
}

fn sample_name(bus: &Bus, entry: u32) -> String {
    if entry < SAMPLE_TABLE || !(entry - SAMPLE_TABLE).is_multiple_of(28) {
        return format!("S_{entry:08X}");
    }
    cstr(bus, w(bus, entry))
        .trim_end_matches(".jbs")
        .to_string()
}

pub fn read(bus: &Bus) -> Result<Bank, String> {
    let (first_drum, ndrums, nprog) = (w(bus, DIMS), w(bus, DIMS + 4), w(bus, DIMS + 8));
    if nprog != 128 || ndrums == 0 || ndrums > 128 || first_drum + ndrums > 128 {
        return Err(format!(
            "unexpected bank dimensions ({first_drum}, {ndrums}, {nprog})"
        ));
    }
    let mut programs = Vec::new();
    for p in 0..nprog {
        let inst = w(bus, MELODIC + 4 * p);
        let (n, list) = (w(bus, inst), w(bus, inst + 4));
        if n == 0 || n > 64 {
            return Err(format!("program {p}: bad region count {n}"));
        }
        let mut regions = Vec::new();
        for i in 0..n {
            let r = w(bus, list + 4 * i);
            let b = |k: u32| bus.read8(r + k).unwrap_or(0);
            regions.push(Region {
                hi: b(0),
                lo: b(1),
                root: b(2),
                sample: sample_name(bus, w(bus, r + 12)),
            });
        }
        programs.push(Program {
            program: p as u8,
            inst,
            regions,
        });
    }
    let mut drums = Vec::new();
    for i in 0..ndrums {
        let e = w(bus, DRUMS + 4 * i);
        drums.push(Drum {
            key: (first_drum + i) as u8,
            sample: sample_name(bus, w(bus, e + 0x1C)),
        });
    }
    Ok(Bank { programs, drums })
}
