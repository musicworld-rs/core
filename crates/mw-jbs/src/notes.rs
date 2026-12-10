//! The recording plan: one MIDI file that plays every distinct region of the bank once at its root key.

use crate::bank::Bank;

pub const SLOT: f64 = 6.0; // seconds per note
pub const HOLD: f64 = 4.0; // note held for
pub const VEL: u8 = 100;
const TPS: f64 = 960.0; // 480 ppq at 120 bpm

#[derive(Clone, Debug)]
pub enum Kind {
    /// Index into Bank::programs (the first program using that instrument) and region index.
    Melodic {
        prog: usize,
        region: usize,
    },
    Drum {
        drum: usize,
    },
}

#[derive(Clone, Debug)]
pub struct Slot {
    pub kind: Kind,
    pub key: u8,
    /// Note-on time in the MIDI file, seconds.
    pub t: f64,
}

fn vlq(mut n: u32, out: &mut Vec<u8>) {
    let mut b = vec![(n & 0x7F) as u8];
    n >>= 7;
    while n > 0 {
        b.insert(0, 0x80 | (n & 0x7F) as u8);
        n >>= 7;
    }
    out.extend_from_slice(&b);
}

/// Returns (MIDI file bytes, slots).
pub fn plan(bank: &Bank) -> (Vec<u8>, Vec<Slot>) {
    let mut slots = Vec::new();
    let mut seen = Vec::new();
    for (pi, p) in bank.programs.iter().enumerate() {
        if seen.contains(&p.inst) {
            continue;
        }
        seen.push(p.inst);
        for (ri, r) in p.regions.iter().enumerate() {
            slots.push(Slot {
                kind: Kind::Melodic {
                    prog: pi,
                    region: ri,
                },
                key: r.root,
                t: 0.0,
            });
        }
    }
    for (di, d) in bank.drums.iter().enumerate() {
        slots.push(Slot {
            kind: Kind::Drum { drum: di },
            key: d.key,
            t: 0.0,
        });
    }
    let mut ev = Vec::new();
    let mut last = 0u32;
    let mut put = |t: u32, data: &[u8], ev: &mut Vec<u8>| {
        vlq(t - last, ev);
        ev.extend_from_slice(data);
        last = t;
    };
    put(0, &[0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20], &mut ev); // 500000 us per quarter
    for ch in [0u8, 9] {
        put(0, &[0xB0 | ch, 7, 127], &mut ev); // volume
        put(0, &[0xB0 | ch, 10, 64], &mut ev); // pan centre
        put(0, &[0xB0 | ch, 91, 0], &mut ev); // no reverb send
        put(0, &[0xB0 | ch, 93, 0], &mut ev); // no chorus send
    }
    let mut prog: Option<u8> = None;
    for (i, s) in slots.iter_mut().enumerate() {
        s.t = 1.0 + i as f64 * SLOT;
        let t0 = (s.t * TPS) as u32;
        let ch = match s.kind {
            Kind::Drum { .. } => 9u8,
            Kind::Melodic { prog: pi, .. } => {
                let p = bank.programs[pi].program;
                if prog != Some(p) {
                    put(t0 - 10, &[0xC0, p], &mut ev);
                    prog = Some(p);
                }
                0
            }
        };
        put(t0, &[0x90 | ch, s.key, VEL], &mut ev);
        put(t0 + (HOLD * TPS) as u32, &[0x80 | ch, s.key, 0], &mut ev);
    }
    put(
        ((1.0 + slots.len() as f64 * SLOT) * TPS) as u32,
        &[0xFF, 0x2F, 0x00],
        &mut ev,
    );
    let mut f = b"MThd\0\0\0\x06\0\0\0\x01\x01\xE0".to_vec();
    f.extend_from_slice(b"MTrk");
    f.extend_from_slice(&(ev.len() as u32).to_be_bytes());
    f.extend_from_slice(&ev);
    (f, slots)
}
