//! Phone-exact audio from your own firmware.
//!
//! The GS290 plays MIDI through a synth engine in its firmware. Its instrument bank is a
//! sinusoidal model (no recorded samples), so the only exact way to hear it is to run that
//! engine. This crate does, on a small built-in ARM interpreter with flat memory and no phone OS:
//!
//! * [`Engine::render_midi`] plays a MIDI file (e.g. the game's music) exactly as the phone does.
//! * [`Engine::build_soundfont`] plays every instrument region once and cuts the recording into a
//!   SoundFont (`.sf2`) using the bank's own key ranges, for use where running the engine is too
//!   slow.
//!
//! Nothing from the firmware is contained here; everything is read from the code regions the
//! caller supplies. Audio produced from someone's firmware is for their own use.

pub mod bank;
pub mod cpu;
pub mod mem;
pub mod notes;
pub mod sf2;
pub mod synth;

pub use synth::KNOWN_HASH;

/// Progress reports from the long-running calls.
#[derive(Debug, Clone, Copy)]
pub enum Progress {
    /// Seconds of audio rendered so far, and the expected total.
    Rendered { done: f64, total: f64 },
    /// Cutting samples and writing the SoundFont.
    Building,
}

/// A loaded synth engine, ready to render. Cheap to keep; each job runs on a fresh copy.
pub struct Engine {
    base: synth::Synth,
    /// Hash of the engine code, bank and RW data; [`KNOWN_HASH`] for the supported firmware.
    pub hash: u64,
}

impl Engine {
    /// Load from the firmware's code regions (`(load address, bytes)`, as in `MPEH.fls`).
    /// Refuses firmware whose engine is not the supported one: on other firmware the engine sits
    /// at other addresses, and running it blind could produce garbage or never finish.
    pub fn load(regions: &[(u32, &[u8])]) -> Result<Self, String> {
        let (base, hash) = synth::Synth::from_regions(regions)?;
        if hash != KNOWN_HASH {
            return Err(format!(
                "synth engine not recognised (hash {hash:016x}); only the GS290 V09d engine is supported so far"
            ));
        }
        Ok(Self { base, hash })
    }

    /// Render a Standard MIDI File to interleaved stereo 16-bit PCM at 44.1 kHz.
    /// `expect_secs` is only used for progress reports; rendering stops at the end of the song
    /// or after `max_secs`.
    pub fn render_midi(
        &self,
        midi: &[u8],
        expect_secs: f64,
        max_secs: u32,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Vec<i16>, String> {
        let mut s = self.base.clone();
        let mut pcm = Vec::with_capacity((expect_secs * 44100.0 * 2.0) as usize);
        synth::render_with(
            &mut s,
            2,
            midi,
            max_secs,
            &mut |t| {
                progress(Progress::Rendered {
                    done: t,
                    total: expect_secs,
                })
            },
            &mut |b| pcm.extend(b.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c))),
        )?;
        Ok(pcm)
    }

    /// Build a SoundFont of the instrument bank (about 285 samples, roughly 4 minutes of work).
    pub fn build_soundfont(
        &self,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(Vec<u8>, sf2::Stats), String> {
        let mut s = self.base.clone();
        let bank = bank::read(&s.bus)?;
        let (mid, slots) = notes::plan(&bank);
        let total = 1.0 + slots.len() as f64 * notes::SLOT;
        let mut mono: Vec<f32> = Vec::with_capacity((total * 44100.0) as usize + 44100);
        synth::render_with(
            &mut s,
            2,
            &mid,
            total as u32 + 10,
            &mut |t| progress(Progress::Rendered { done: t, total }),
            &mut |b| {
                for f in b.as_chunks::<4>().0 {
                    let l = i16::from_le_bytes([f[0], f[1]]) as f32;
                    let r = i16::from_le_bytes([f[2], f[3]]) as f32;
                    mono.push((l + r) * 0.5);
                }
            },
        )?;
        progress(Progress::Building);
        let (samples, stats) = sf2::slice(&mono, &bank, &slots);
        if stats.samples == 0 {
            return Err("the engine produced no audio".into());
        }
        Ok((sf2::write(&bank, &slots, &samples), stats))
    }
}

/// A 44.1 kHz 16-bit PCM WAV file from interleaved samples.
pub fn wav(pcm: &[i16], channels: u16) -> Vec<u8> {
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    synth::wav(&bytes, channels)
}
