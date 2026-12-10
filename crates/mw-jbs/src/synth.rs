//! Runs the GS290's JBS synth (ARM code inside MPEH.fls) on the small interpreter: the same call sequence
//! gs290-emu's `jbs` script command uses, with buffers handed out by the host and no phone OS.

use crate::cpu::{Cpu, StepOutcome, MODE_SVC};
use crate::mem::{Bus, BASE, END};

const SIZE_INST: u32 = 0x4821_2240; // (params, &size)
const SIZE_SCR: u32 = 0x4821_23FC; // (params, &size)
const CREATE: u32 = 0x4821_2560; // (inst, input_desc, params)
const RENDER: u32 = 0x4821_295C; // (inst, scratch, 0, 100, [sp]=0, [sp+4]=out, [sp+8]=&done) -> 384 stereo frames
const OUT_LEN: u32 = 0x4000;
/// Calls return here; the run loop stops before fetching it.
const RET: u32 = BASE;
/// Heap and stack live in the firmware's large zero-init RAM area (0x40186BF8..0x4671D030), unused without the OS.
const HEAP: u32 = 0x4100_0000;
const STACK_TOP: u32 = 0x4400_0000;
/// The firmware's scatter-load table (ARM startup): 16-byte entries (load, exec, size, handler). Entries with the copy
/// handler put the initial values of RW data into RAM. The synth reads three of those words (the bank dimensions
/// 35 / 47 / 128 at 0x40180A30); without them it believes the bank has no programs or drums. Zero-init entries need
/// nothing: flat memory starts zeroed.
const SCATTER: (u32, u32) = (0x4761_D294, 0x4761_D394);
const SCATTER_COPY: u32 = 0x46FA_97B4;

/// FNV-1a 64 over the scatter-load data, the engine code and the bank, for the supported firmware
/// (MPEH.fls sha256 8e85dcde69b1c7ada9ad70d7f7ea0eeec374ba703dbaf852266425142ef0ce7c).
pub const KNOWN_HASH: u64 = 0xd1d5e70f964e3a6e;
const HASH_RANGES: [(u32, u32); 3] = [
    (0x4761_D294, 0x476A_AA30),
    (0x4820_0000, 0x482E_0000),
    (0x4862_F000, 0x4887_0000),
];

#[derive(Clone)]
pub struct Synth {
    pub cpu: Cpu,
    pub bus: Bus,
    heap: u32,
    /// Guest instructions executed so far.
    pub steps: u64,
}

fn fnv(bus: &Bus) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &(a, b) in &HASH_RANGES {
        for &x in bus.slice(a, b - a) {
            h ^= x as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

impl Synth {
    /// Load the firmware's code regions (`(load address, bytes)`, as in `MPEH.fls`) and run its
    /// RW-data initialisation. Returns the synth and the firmware's engine hash; the caller
    /// decides what to do when it isn't [`KNOWN_HASH`].
    pub fn from_regions(regions: &[(u32, &[u8])]) -> Result<(Self, u64), String> {
        let mut bus = Bus::new();
        let mut n = 0;
        for &(addr, data) in regions {
            if addr == 0x46C0_0000 || addr == 0x4780_0000 {
                bus.load(addr, data)?;
                n += 1;
            }
        }
        if n != 2 {
            return Err(
                "the firmware does not contain the two code regions (0x46C00000, 0x47800000)"
                    .into(),
            );
        }
        let h = fnv(&bus);
        let mut t = SCATTER.0;
        while t < SCATTER.1 {
            let e = bus.slice(t, 16);
            let w = |k: usize| u32::from_le_bytes(e[4 * k..4 * k + 4].try_into().unwrap());
            let (ld, ex, sz, f) = (w(0), w(1), w(2), w(3));
            if f == SCATTER_COPY && ex >= BASE && ex.wrapping_add(sz) <= END {
                let data = bus.slice(ld, sz).to_vec();
                bus.load(ex, &data)?;
            }
            t += 16;
        }
        let mut cpu = Cpu::new(0);
        cpu.switch_mode(MODE_SVC);
        Ok((
            Synth {
                cpu,
                bus,
                heap: HEAP,
                steps: 0,
            },
            h,
        ))
    }

    /// Hand out guest memory (16-byte aligned, zeroed). Never freed: one Synth renders one job.
    pub fn alloc(&mut self, size: u32) -> u32 {
        let a = self.heap;
        self.heap = (self.heap + size + 15) & !15;
        assert!(self.heap < STACK_TOP - 0x10_0000, "guest heap exhausted");
        a
    }

    fn write(&mut self, a: u32, data: &[u8]) {
        self.bus.load(a, data).expect("write outside memory");
    }

    fn u32at(&self, a: u32) -> u32 {
        u32::from_le_bytes(self.bus.slice(a, 4).try_into().unwrap())
    }

    /// Call guest function `func` with r0..r3 and extra stack words; returns r0.
    pub fn call(&mut self, func: u32, args: [u32; 4], stack: &[u32]) -> Result<u32, String> {
        let sp = (STACK_TOP - 4 * stack.len() as u32) & !7;
        for (k, &w) in stack.iter().enumerate() {
            self.bus.write32(sp + 4 * k as u32, w);
        }
        self.cpu.r[..4].copy_from_slice(&args);
        self.cpu.r[13] = sp;
        self.cpu.r[14] = RET;
        self.cpu.set_pc_interwork(func);
        loop {
            if self.cpu.r[15] == RET {
                return Ok(self.cpu.r[0]);
            }
            self.steps += 1;
            if let StepOutcome::Halted(why) = self.cpu.step(&mut self.bus) {
                return Err(format!(
                    "guest stopped ({why}) in call to 0x{func:08X} at pc=0x{:08X}",
                    self.cpu.r[15]
                ));
            }
        }
    }
}

/// Render a MIDI file (ptype 2 = SMF, 4 = iMelody, 5 = XMF) to interleaved stereo s16 PCM at 44.1 kHz.
/// The engine starts at the first note (it skips leading silence). `progress` is called about every 10 s of audio.
pub fn render(
    s: &mut Synth,
    ptype: u8,
    input: &[u8],
    max_secs: u32,
    progress: &mut dyn FnMut(f64),
) -> Result<Vec<u8>, String> {
    let mut pcm = Vec::new();
    render_with(s, ptype, input, max_secs, progress, &mut |b| {
        pcm.extend_from_slice(b)
    })?;
    Ok(pcm)
}

/// Like [`render`], but hands each block of PCM to `sink` instead of collecting it.
pub fn render_with(
    s: &mut Synth,
    ptype: u8,
    input: &[u8],
    max_secs: u32,
    progress: &mut dyn FnMut(f64),
    sink: &mut dyn FnMut(&[u8]),
) -> Result<(), String> {
    let misc = s.alloc(0x100);
    let file = s.alloc(input.len() as u32 + 16);
    let out = s.alloc(OUT_LEN);
    s.write(file, input);
    let mut p = vec![0u8; 0x20];
    p[0] = ptype;
    p[2..4].copy_from_slice(&64u16.to_le_bytes()); // voices
    p[4] = 2; // channels
    p[6..8].copy_from_slice(&0x400u16.to_le_bytes());
    s.write(misc, &p);
    let mut d = vec![0u8; 0x20];
    d[0..4].copy_from_slice(&file.to_le_bytes());
    d[0xC..0x10].copy_from_slice(&(input.len() as u32).to_le_bytes());
    s.write(misc + 0x20, &d);
    if s.call(SIZE_INST, [misc, misc + 0x40, 0, 0], &[])? != 0 {
        return Err("instance size query failed".into());
    }
    if s.call(SIZE_SCR, [misc, misc + 0x44, 0, 0], &[])? != 0 {
        return Err("scratch size query failed".into());
    }
    let (isz, ssz) = (s.u32at(misc + 0x40), s.u32at(misc + 0x44));
    let inst = s.alloc(isz);
    let scr = s.alloc(ssz);
    let r = s.call(CREATE, [inst, misc + 0x20, misc, 0], &[])?;
    if r != 0 {
        return Err(format!(
            "engine create failed (0x{r:08X}); is this a MIDI file?"
        ));
    }
    let mut total = 0usize;
    let mut frame: Option<usize> = None;
    let mut next_report = 10.0;
    loop {
        if frame.is_none() {
            s.write(out, &[0xA5; OUT_LEN as usize]); // sentinel, to measure how much one render writes
        }
        s.write(misc + 0x48, &[0; 4]);
        let r = s.call(RENDER, [inst, scr, 0, 100], &[0, out, misc + 0x48])?;
        let buf = s.bus.slice(out, OUT_LEN);
        let n = *frame.get_or_insert_with(|| {
            buf.iter()
                .rposition(|&b| b != 0xA5)
                .map(|p| (p + 4) & !3)
                .unwrap_or(0)
        });
        sink(&buf[..n]);
        total += n;
        let done = s.bus.slice(misc + 0x48, 1)[0];
        let secs = total as f64 / (44100.0 * 4.0);
        if secs >= next_report {
            progress(secs);
            next_report += 10.0;
        }
        if r != 0 || done != 0 || n == 0 || secs >= max_secs as f64 {
            break;
        }
    }
    Ok(())
}

/// A 44.1 kHz 16-bit PCM WAV file.
pub fn wav(pcm: &[u8], channels: u16) -> Vec<u8> {
    let n = pcm.len() as u32;
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + n).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&channels.to_le_bytes());
    w.extend_from_slice(&44100u32.to_le_bytes());
    w.extend_from_slice(&(44100 * 2 * channels as u32).to_le_bytes());
    w.extend_from_slice(&(2 * channels).to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&n.to_le_bytes());
    w.extend_from_slice(pcm);
    w
}
