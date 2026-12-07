//! WebAudio backend for the wasm build: rustysynth MIDI via a chunked lookahead
//! scheduler, hound-decoded WAV SFX as AudioBuffers. Pause suspends the whole
//! AudioContext so the song clock (`current_time`) freezes in lockstep.

use mw_core::AudioCommand;
use mw_pxo::audio::{extract_midi, extract_wav, MidiTrack, WavSfx};
use mw_pxo::PxoFile;
use rustysynth::{MidiFile, MidiFileSequencer, SoundFont, Synthesizer, SynthesizerSettings};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use web_sys::{AudioBuffer, AudioBufferSourceNode, AudioContext, GainNode};

const CHUNK_FRAMES: usize = 4096;
const LOOKAHEAD_SECS: f64 = 0.30;

pub struct WebAudio {
    ctx: AudioContext,
    gain: GainNode,
    sample_rate: u32,
    midi_files: HashMap<MidiTrack, Arc<MidiFile>>,
    wav_sfx: HashMap<WavSfx, AudioBuffer>,
    sequencer: Option<MidiFileSequencer>,
    bgm_playing: bool,
    bgm_start_time: f64,
    next_chunk_time: f64,
    active: Vec<(AudioBufferSourceNode, f64)>,
    pub has_soundfont: bool,
}

impl WebAudio {
    pub fn new(pxo: &PxoFile, sf2_bytes: Option<&[u8]>) -> Result<Self, String> {
        let ctx = AudioContext::new().map_err(|e| format!("AudioContext: {e:?}"))?;
        let sample_rate = ctx.sample_rate() as u32;
        let gain = ctx.create_gain().map_err(|e| format!("gain: {e:?}"))?;
        gain.gain().set_value(6.0 / 7.0);
        gain.connect_with_audio_node(&ctx.destination())
            .map_err(|e| format!("connect: {e:?}"))?;

        let mut midi_files = HashMap::new();
        for track in MidiTrack::ALL {
            if let Ok(bytes) = extract_midi(pxo, track) {
                if let Ok(mf) = MidiFile::new(&mut Cursor::new(bytes)) {
                    midi_files.insert(track, Arc::new(mf));
                }
            }
        }

        let mut wav_sfx = HashMap::new();
        for sfx in WavSfx::ALL {
            if let Ok(bytes) = extract_wav(pxo, sfx) {
                if let Some(samples) = decode_wav_to_stereo_f32(bytes, sample_rate) {
                    if let Some(buf) = stereo_buffer(&ctx, &samples, sample_rate) {
                        wav_sfx.insert(sfx, buf);
                    }
                }
            }
        }

        let mut has_soundfont = false;
        let sequencer = sf2_bytes.and_then(|b| {
            let sf = SoundFont::new(&mut Cursor::new(b)).ok()?;
            let settings = SynthesizerSettings::new(sample_rate as i32);
            let synth = Synthesizer::new(&Arc::new(sf), &settings).ok()?;
            has_soundfont = true;
            Some(MidiFileSequencer::new(synth))
        });

        Ok(Self {
            ctx,
            gain,
            sample_rate,
            midi_files,
            wav_sfx,
            sequencer,
            bgm_playing: false,
            bgm_start_time: 0.0,
            next_chunk_time: 0.0,
            active: Vec::new(),
            has_soundfont,
        })
    }

    pub fn resume_context(&self) {
        if self.ctx.state() == web_sys::AudioContextState::Suspended {
            let _ = self.ctx.resume();
        }
    }

    pub fn handle_command(&mut self, cmd: AudioCommand) {
        match cmd {
            AudioCommand::PlayMidi { track, looping } => {
                self.stop_sources();
                if let Some(mf) = self.midi_files.get(&track).cloned() {
                    if let Some(seq) = self.sequencer.as_mut() {
                        seq.play(&mf, looping);
                    }
                    self.bgm_playing = true;
                    self.bgm_start_time = self.ctx.current_time() + 0.05;
                    self.next_chunk_time = self.bgm_start_time;
                }
            }
            AudioCommand::PlayWav(sfx) => {
                if let Some(buf) = self.wav_sfx.get(&sfx) {
                    if let Ok(src) = self.ctx.create_buffer_source() {
                        src.set_buffer(Some(buf));
                        let _ = src.connect_with_audio_node(&self.gain);
                        let _ = src.start();
                    }
                }
            }
            AudioCommand::StopBgm => {
                if let Some(seq) = self.sequencer.as_mut() {
                    seq.stop();
                }
                self.stop_sources();
                self.bgm_playing = false;
            }
            AudioCommand::PauseBgm => {
                let _ = self.ctx.suspend();
            }
            AudioCommand::ResumeBgm => {
                let _ = self.ctx.resume();
            }
            AudioCommand::SetVolume(v) => {
                self.gain.gain().set_value((v.min(7) as f32) / 7.0);
            }
        }
    }

    fn stop_sources(&mut self) {
        for (src, _) in self.active.drain(..) {
            let sched: &web_sys::AudioScheduledSourceNode = src.as_ref();
            let _ = sched.stop();
        }
    }

    /// Render and schedule MIDI chunks up to the lookahead horizon. Call each frame.
    pub fn pump(&mut self) {
        if !self.bgm_playing {
            return;
        }
        let now = self.ctx.current_time();
        self.active.retain(|(_, end)| *end > now);
        let seq = match self.sequencer.as_mut() {
            Some(s) => s,
            None => return,
        };
        let chunk_dur = CHUNK_FRAMES as f64 / self.sample_rate as f64;
        let horizon = now + LOOKAHEAD_SECS;
        let mut left = vec![0f32; CHUNK_FRAMES];
        let mut right = vec![0f32; CHUNK_FRAMES];
        while self.next_chunk_time < horizon {
            seq.render(&mut left, &mut right);
            let buf = match stereo_buffer(&self.ctx, &interleave(&left, &right), self.sample_rate) {
                Some(b) => b,
                None => break,
            };
            let src = match self.ctx.create_buffer_source() {
                Ok(s) => s,
                Err(_) => break,
            };
            src.set_buffer(Some(&buf));
            if src.connect_with_audio_node(&self.gain).is_err() {
                break;
            }
            if src.start_with_when(self.next_chunk_time).is_err() {
                break;
            }
            self.active.push((src, self.next_chunk_time + chunk_dur));
            self.next_chunk_time += chunk_dur;
        }
    }

    pub fn bgm_time_ms(&self) -> Option<f64> {
        if self.bgm_playing && self.ctx.state() == web_sys::AudioContextState::Running {
            Some((self.ctx.current_time() - self.bgm_start_time) * 1000.0)
        } else {
            None
        }
    }
}

fn interleave(left: &[f32], right: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(left.len() * 2);
    for i in 0..left.len() {
        out.push(left[i]);
        out.push(right[i]);
    }
    out
}

fn stereo_buffer(ctx: &AudioContext, interleaved: &[f32], rate: u32) -> Option<AudioBuffer> {
    let frames = interleaved.len() / 2;
    if frames == 0 {
        return None;
    }
    let buf = ctx.create_buffer(2, frames as u32, rate as f32).ok()?;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for f in 0..frames {
        left.push(interleaved[f * 2]);
        right.push(interleaved[f * 2 + 1]);
    }
    buf.copy_to_channel(&left, 0).ok()?;
    buf.copy_to_channel(&right, 1).ok()?;
    Some(buf)
}

fn decode_wav_to_stereo_f32(bytes: &[u8], dst_rate: u32) -> Option<Vec<f32>> {
    let reader = hound::WavReader::new(Cursor::new(bytes)).ok()?;
    let spec = reader.spec();
    let src_ch = spec.channels as usize;
    let src_rate = spec.sample_rate;
    let mono_or_stereo: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => {
            let max = ((1i64 << (spec.bits_per_sample - 1)) as f32).max(1.0);
            if spec.bits_per_sample == 8 {
                reader
                    .into_samples::<i8>()
                    .filter_map(|s| s.ok().map(|v| (v as f32) / 128.0))
                    .collect()
            } else {
                reader
                    .into_samples::<i32>()
                    .filter_map(|s| s.ok().map(|v| (v as f32) / max))
                    .collect()
            }
        }
        hound::SampleFormat::Float => reader
            .into_samples::<f32>()
            .filter_map(|s| s.ok())
            .collect(),
    };
    let src_frames = mono_or_stereo.len() / src_ch.max(1);
    if src_frames == 0 {
        return None;
    }
    let ratio = (src_rate as f64) / (dst_rate as f64);
    let dst_frames = ((src_frames as f64) / ratio).ceil() as usize;
    let mut out = Vec::with_capacity(dst_frames * 2);
    for i in 0..dst_frames {
        let src_pos = (i as f64) * ratio;
        let idx0 = (src_pos as usize).min(src_frames - 1);
        let idx1 = (idx0 + 1).min(src_frames - 1);
        let frac = (src_pos - (idx0 as f64)) as f32;
        let (l0, r0) = if src_ch == 1 {
            let v = mono_or_stereo[idx0];
            (v, v)
        } else {
            (
                mono_or_stereo[idx0 * src_ch],
                mono_or_stereo[idx0 * src_ch + 1],
            )
        };
        let (l1, r1) = if src_ch == 1 {
            let v = mono_or_stereo[idx1];
            (v, v)
        } else {
            (
                mono_or_stereo[idx1 * src_ch],
                mono_or_stereo[idx1 * src_ch + 1],
            )
        };
        out.push(l0 + (l1 - l0) * frac);
        out.push(r0 + (r1 - r0) * frac);
    }
    Some(out)
}
