//! Cut the engine's recording of the note plan into samples, find loops, and write the SoundFont.

use crate::bank::Bank;
use crate::notes::{Kind, Slot, HOLD, SLOT};

const SR: usize = 44100;

pub const GM_NAMES: [&str; 128] = [
    "Acoustic Grand",
    "Bright Acoustic",
    "Electric Grand",
    "Honky-Tonk",
    "Electric Piano 1",
    "Electric Piano 2",
    "Harpsichord",
    "Clavinet",
    "Celesta",
    "Glockenspiel",
    "Music Box",
    "Vibraphone",
    "Marimba",
    "Xylophone",
    "Tubular Bells",
    "Dulcimer",
    "Drawbar Organ",
    "Percussive Organ",
    "Rock Organ",
    "Church Organ",
    "Reed Organ",
    "Accordion",
    "Harmonica",
    "Tango Accordion",
    "Nylon Guitar",
    "Steel Guitar",
    "Jazz Guitar",
    "Clean Guitar",
    "Muted Guitar",
    "Overdrive Guitar",
    "Distortion Guitar",
    "Guitar Harmonics",
    "Acoustic Bass",
    "Finger Bass",
    "Pick Bass",
    "Fretless Bass",
    "Slap Bass 1",
    "Slap Bass 2",
    "Synth Bass 1",
    "Synth Bass 2",
    "Violin",
    "Viola",
    "Cello",
    "Contrabass",
    "Tremolo Strings",
    "Pizzicato Strings",
    "Orchestral Harp",
    "Timpani",
    "String Ensemble 1",
    "String Ensemble 2",
    "Synth Strings 1",
    "Synth Strings 2",
    "Choir Aahs",
    "Voice Oohs",
    "Synth Voice",
    "Orchestra Hit",
    "Trumpet",
    "Trombone",
    "Tuba",
    "Muted Trumpet",
    "French Horn",
    "Brass Section",
    "Synth Brass 1",
    "Synth Brass 2",
    "Soprano Sax",
    "Alto Sax",
    "Tenor Sax",
    "Baritone Sax",
    "Oboe",
    "English Horn",
    "Bassoon",
    "Clarinet",
    "Piccolo",
    "Flute",
    "Recorder",
    "Pan Flute",
    "Blown Bottle",
    "Shakuhachi",
    "Whistle",
    "Ocarina",
    "Square Lead",
    "Sawtooth Lead",
    "Calliope Lead",
    "Chiff Lead",
    "Charang Lead",
    "Voice Lead",
    "Fifths Lead",
    "Bass + Lead",
    "New Age Pad",
    "Warm Pad",
    "Polysynth Pad",
    "Choir Pad",
    "Bowed Pad",
    "Metallic Pad",
    "Halo Pad",
    "Sweep Pad",
    "Rain",
    "Soundtrack",
    "Crystal",
    "Atmosphere",
    "Brightness",
    "Goblins",
    "Echoes",
    "Sci-Fi",
    "Sitar",
    "Banjo",
    "Shamisen",
    "Koto",
    "Kalimba",
    "Bagpipe",
    "Fiddle",
    "Shanai",
    "Tinkle Bell",
    "Agogo",
    "Steel Drums",
    "Woodblock",
    "Taiko Drum",
    "Melodic Tom",
    "Synth Drum",
    "Reverse Cymbal",
    "Guitar Fret Noise",
    "Breath Noise",
    "Seashore",
    "Bird Tweet",
    "Telephone Ring",
    "Helicopter",
    "Applause",
    "Gunshot",
];

pub struct Sample {
    pub slot: usize,
    pub name: String,
    pub data: Vec<f32>,
    pub root: u8,
    pub lp: Option<(usize, usize)>,
    pub release: f64,
}

pub struct Stats {
    pub samples: usize,
    pub loops: usize,
    pub silent: usize,
}

fn rms(a: &[f32]) -> f64 {
    if a.is_empty() {
        return 0.0;
    }
    (a.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / a.len() as f64).sqrt()
}

/// Loop end 50 ms before the end of the held part; start where the 2048 samples before it best match the 2048 before
/// the end (normalised cross-correlation), 0.25..1.5 s earlier.
fn find_loop(y: &[f32]) -> (usize, usize) {
    const W: usize = 2048;
    let e = y.len() - SR / 20;
    let tmpl = &y[e - W..e];
    let tt: f64 = tmpl.iter().map(|&x| (x as f64) * (x as f64)).sum();
    let (lo, hi) = (e - SR * 3 / 2, e - SR / 4);
    let seg = &y[lo - W..hi];
    let mut c2 = vec![0f64; seg.len() + 1];
    for (i, &x) in seg.iter().enumerate() {
        c2[i + 1] = c2[i] + (x as f64) * (x as f64);
    }
    let (mut best, mut bi) = (f64::MIN, 0);
    for i in 0..=seg.len() - W {
        let num: f32 = seg[i..i + W].iter().zip(tmpl).map(|(a, b)| a * b).sum();
        let en = c2[i + W] - c2[i];
        let sc = num as f64 / (en * tt + 1e-9).sqrt();
        if sc > best {
            best = sc;
            bi = i;
        }
    }
    (lo + bi, e)
}

/// `x`: mono recording (L+R)/2 of the note plan.
pub fn slice(x: &[f32], bank: &Bank, slots: &[Slot]) -> (Vec<Sample>, Stats) {
    let slotn = (SLOT * SR as f64) as usize;
    let holdn = (HOLD * SR as f64) as usize;
    // The engine skips the MIDI's leading silence: align on the first audible sample. Pad both ends.
    let first = x.iter().position(|v| v.abs() > 8.0).unwrap_or(0) as i64;
    let shift = first - (slots[0].t * SR as f64) as i64 + SR as i64;
    let mut xp = vec![0f32; SR];
    xp.extend_from_slice(x);
    xp.extend(std::iter::repeat_n(0f32, 10 * SR));
    let (mut out, mut silent) = (Vec::new(), 0);
    for (k, s) in slots.iter().enumerate() {
        let t = (s.t * SR as f64) as i64 + shift - (SR / 10) as i64;
        if t < 0 || t as usize + slotn > xp.len() {
            silent += 1;
            continue;
        }
        let seg = &xp[t as usize..t as usize + slotn];
        let pk = seg.iter().fold(0f32, |m, v| m.max(v.abs()));
        if pk < 50.0 {
            silent += 1;
            continue;
        }
        let thr = (pk * 0.01).max(8.0);
        let on = seg
            .iter()
            .position(|v| v.abs() > thr)
            .unwrap_or(0)
            .saturating_sub(32);
        let mut held: Vec<f32> = seg[on..on + holdn].to_vec();
        let tail = &seg[on + holdn..];
        let rf = rms(&held[holdn - 2205..]);
        let mut rel = 0.05;
        if rf > 1.0 {
            let env: Vec<f64> = (0..tail.len().saturating_sub(441))
                .step_by(441)
                .map(|i| rms(&tail[i..i + 441]))
                .collect();
            let idx = env.iter().position(|&e| e < rf * 1e-3).unwrap_or(env.len());
            rel = idx as f64 * 0.01;
        }
        let melodic = matches!(s.kind, Kind::Melodic { .. });
        let sustained = melodic && rf > rms(&held[..SR / 2]) * 0.03;
        let mut lp = None;
        if sustained {
            let (ls, le) = find_loop(&held);
            let f = 2048.min((le - ls) / 4);
            for j in 0..f {
                let r = if f > 1 {
                    j as f32 / (f - 1) as f32
                } else {
                    1.0
                };
                held[le - f + j] = held[le - f + j] * (1.0 - r) + held[ls - f + j] * r;
            }
            held.truncate(le + 64);
            for j in 0..64 {
                held[le + j] = held[ls + j];
            } // the sample at loop end equals loop start
            lp = Some((ls, le));
        } else {
            let mut end = held.len();
            if let Some(q) = held.iter().rposition(|v| v.abs() > pk * 0.001) {
                end = end.min(q + 256);
            }
            held.truncate(end);
            let f = 441.min(held.len());
            let n = held.len();
            for j in 0..f {
                held[n - f + j] *= 1.0
                    - if f > 1 {
                        j as f32 / (f - 1) as f32
                    } else {
                        1.0
                    };
            }
        }
        let name = match s.kind {
            Kind::Melodic { prog, region } => {
                let p = &bank.programs[prog];
                format!("{} p{:03}", p.regions[region].sample, p.program)
            }
            Kind::Drum { drum } => bank.drums[drum].sample.clone(),
        };
        out.push(Sample {
            slot: k,
            name,
            data: held,
            root: s.key,
            lp,
            release: rel.clamp(0.01, 8.0),
        });
    }
    let loops = out.iter().filter(|s| s.lp.is_some()).count();
    let n = out.len();
    (
        out,
        Stats {
            samples: n,
            loops,
            silent,
        },
    )
}

fn ck(tag: &[u8], data: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(tag);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() & 1 == 1 {
        out.push(0);
    }
}

fn list(tag: &[u8], body: &[u8], out: &mut Vec<u8>) {
    let mut d = tag.to_vec();
    d.extend_from_slice(body);
    ck(b"LIST", &d, out);
}

fn zstr(s: &str, n: usize) -> Vec<u8> {
    let mut b: Vec<u8> = s
        .bytes()
        .filter(|c| c.is_ascii() && *c >= 0x20)
        .take(n - 1)
        .collect();
    b.resize(n, 0);
    b
}

fn gen(op: u16, v: u16, out: &mut Vec<u8>) {
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&v.to_le_bytes());
}

fn timecents(sec: f64) -> u16 {
    (1200.0 * sec.log2()).round() as i16 as u16
}

/// Write the SoundFont (SF2 2.01). Levels: one global gain so the loudest sample peaks at 29000.
pub fn write(bank: &Bank, slots: &[Slot], samples: &[Sample]) -> Vec<u8> {
    const KEY: u16 = 43;
    const REL: u16 = 38;
    const MODE: u16 = 54;
    const SAMPLE: u16 = 53;
    const INST: u16 = 41;
    const ROOT: u16 = 58;
    let peak = samples
        .iter()
        .flat_map(|s| s.data.iter())
        .fold(0f32, |m, v| m.max(v.abs()))
        .max(1.0);
    let gain = 29000.0 / peak;
    let (mut smpl, mut shdr) = (Vec::new(), Vec::new());
    let mut sid = std::collections::HashMap::new();
    for (i, s) in samples.iter().enumerate() {
        let st = (smpl.len() / 2) as u32;
        for &v in &s.data {
            smpl.extend_from_slice(
                &((v * gain).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes(),
            );
        }
        let en = (smpl.len() / 2) as u32;
        smpl.extend(std::iter::repeat_n(0u8, 92)); // 46 zero samples after each sample (spec)
        let (ls, le) = match s.lp {
            Some((a, b)) => (st + a as u32, st + b as u32),
            None => (st, en - 1),
        };
        shdr.extend_from_slice(&zstr(&s.name, 20));
        for v in [st, en, ls, le, SR as u32] {
            shdr.extend_from_slice(&v.to_le_bytes());
        }
        shdr.extend_from_slice(&[s.root, 0]);
        shdr.extend_from_slice(&0u16.to_le_bytes());
        shdr.extend_from_slice(&1u16.to_le_bytes()); // mono
        sid.insert(s.slot, (i as u16, s));
    }
    shdr.extend_from_slice(&zstr("EOS", 20));
    shdr.extend(std::iter::repeat_n(0u8, 26));
    let (mut inst, mut ibag, mut igen) = (Vec::new(), Vec::new(), Vec::new());
    let mut ninst = 0u16;
    let mut add_inst = |name: &str,
                        zones: Vec<(u8, u8, &Sample, u16)>,
                        inst: &mut Vec<u8>,
                        ibag: &mut Vec<u8>,
                        igen: &mut Vec<u8>|
     -> u16 {
        inst.extend_from_slice(&zstr(name, 20));
        inst.extend_from_slice(&((ibag.len() / 4) as u16).to_le_bytes());
        for (lo, hi, s, id) in zones {
            ibag.extend_from_slice(&((igen.len() / 4) as u16).to_le_bytes());
            ibag.extend_from_slice(&0u16.to_le_bytes());
            gen(KEY, lo as u16 | (hi as u16) << 8, igen);
            gen(REL, timecents(s.release), igen);
            gen(ROOT, s.root as u16, igen);
            gen(MODE, if s.lp.is_some() { 1 } else { 0 }, igen);
            gen(SAMPLE, id, igen);
        }
        ninst += 1;
        ninst - 1
    };
    let mut inst_of: Vec<(u32, u16)> = Vec::new();
    for (pi, p) in bank.programs.iter().enumerate() {
        if inst_of.iter().any(|&(a, _)| a == p.inst) {
            continue;
        }
        let mut zones = Vec::new();
        for (k, s) in slots.iter().enumerate() {
            if let Kind::Melodic { prog, region } = s.kind {
                if prog == pi {
                    if let Some(&(id, smp)) = sid.get(&k) {
                        let r = &p.regions[region];
                        zones.push((r.lo, r.hi, smp, id));
                    }
                }
            }
        }
        let i = add_inst(
            &format!("{:03} {}", p.program, GM_NAMES[p.program as usize]),
            zones,
            &mut inst,
            &mut ibag,
            &mut igen,
        );
        inst_of.push((p.inst, i));
    }
    let mut dz = Vec::new();
    for (k, s) in slots.iter().enumerate() {
        if let Kind::Drum { .. } = s.kind {
            if let Some(&(id, smp)) = sid.get(&k) {
                dz.push((s.key, s.key, smp, id));
            }
        }
    }
    let drum_inst = add_inst("Drum Kit", dz, &mut inst, &mut ibag, &mut igen);
    inst.extend_from_slice(&zstr("EOI", 20));
    inst.extend_from_slice(&((ibag.len() / 4) as u16).to_le_bytes());
    ibag.extend_from_slice(&((igen.len() / 4) as u16).to_le_bytes());
    ibag.extend_from_slice(&0u16.to_le_bytes());
    igen.extend_from_slice(&[0; 4]);
    let (mut phdr, mut pbag, mut pgen) = (Vec::new(), Vec::new(), Vec::new());
    let add_preset = |name: &str,
                      prog: u16,
                      bnk: u16,
                      i: u16,
                      phdr: &mut Vec<u8>,
                      pbag: &mut Vec<u8>,
                      pgen: &mut Vec<u8>| {
        phdr.extend_from_slice(&zstr(name, 20));
        for v in [prog, bnk, (pbag.len() / 4) as u16] {
            phdr.extend_from_slice(&v.to_le_bytes());
        }
        phdr.extend_from_slice(&[0; 12]);
        pbag.extend_from_slice(&((pgen.len() / 4) as u16).to_le_bytes());
        pbag.extend_from_slice(&0u16.to_le_bytes());
        gen(INST, i, pgen);
    };
    for p in &bank.programs {
        let i = inst_of.iter().find(|&&(a, _)| a == p.inst).unwrap().1;
        add_preset(
            GM_NAMES[p.program as usize],
            p.program as u16,
            0,
            i,
            &mut phdr,
            &mut pbag,
            &mut pgen,
        );
    }
    add_preset(
        "Standard Drums",
        0,
        128,
        drum_inst,
        &mut phdr,
        &mut pbag,
        &mut pgen,
    );
    phdr.extend_from_slice(&zstr("EOP", 20));
    for v in [0u16, 0, (pbag.len() / 4) as u16] {
        phdr.extend_from_slice(&v.to_le_bytes());
    }
    phdr.extend_from_slice(&[0; 12]);
    pbag.extend_from_slice(&((pgen.len() / 4) as u16).to_le_bytes());
    pbag.extend_from_slice(&0u16.to_le_bytes());
    pgen.extend_from_slice(&[0; 4]);
    // INFO strings: zero-terminated and padded to an even length inside the chunk (SF2 spec 5.1). Some readers
    // (rustysynth) don't skip a RIFF pad byte, so an odd-length string chunk misaligns everything after it.
    let text = |tag: &[u8], s: &str, out: &mut Vec<u8>| {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        if b.len() & 1 == 1 {
            b.push(0);
        }
        ck(tag, &b, out);
    };
    let mut info = Vec::new();
    ck(b"ifil", &[2, 0, 1, 0], &mut info);
    text(b"isng", "EMU8000", &mut info);
    text(b"INAM", "LG GS290 built-in GM bank", &mut info);
    text(b"ISFT", "gs290-sf2", &mut info);
    text(b"ICMT", "Rendered from your own GS290 firmware by its own synth engine. For private use: do not redistribute.", &mut info);
    let mut pdta = Vec::new();
    ck(b"phdr", &phdr, &mut pdta);
    ck(b"pbag", &pbag, &mut pdta);
    ck(b"pmod", &[0; 10], &mut pdta);
    ck(b"pgen", &pgen, &mut pdta);
    ck(b"inst", &inst, &mut pdta);
    ck(b"ibag", &ibag, &mut pdta);
    ck(b"imod", &[0; 10], &mut pdta);
    ck(b"igen", &igen, &mut pdta);
    ck(b"shdr", &shdr, &mut pdta);
    let mut body = b"sfbk".to_vec();
    list(b"INFO", &info, &mut body);
    let mut sdta = Vec::new();
    ck(b"smpl", &smpl, &mut sdta);
    list(b"sdta", &sdta, &mut body);
    list(b"pdta", &pdta, &mut body);
    let mut f = b"RIFF".to_vec();
    f.extend_from_slice(&(body.len() as u32).to_le_bytes());
    f.extend_from_slice(&body);
    f
}
