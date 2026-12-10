//! Real-time pure-Rust audio backend (`cpal` + optional hardware FLAC recordings via `claxon`
//! + `rustysynth` SoundFont MIDI fallback + `hound` WAV SFX).
//!
//! Exposes a sample-accurate song clock so rhythm gameplay stays locked to the music.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use mw_core::AudioCommand;
use mw_pxo::audio::{extract_midi, extract_wav, MidiTrack, WavSfx};
use mw_pxo::PxoFile;
use rustysynth::{MidiFile, MidiFileSequencer, SoundFont, Synthesizer, SynthesizerSettings};
use std::collections::HashMap;
use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

struct PlayingSfx {
    samples: Arc<Vec<f32>>, // interleaved stereo at output sample rate
    pos: usize,
}

struct ActivePcmBgm {
    samples: Arc<Vec<f32>>, // interleaved stereo at output sample rate
    pos: usize,
    looping: bool,
}

struct MixerState {
    sequencer: Option<MidiFileSequencer>,
    midi_files: HashMap<MidiTrack, Arc<MidiFile>>,
    active_pcm_bgm: Option<ActivePcmBgm>,
    wav_sfx: HashMap<WavSfx, Arc<Vec<f32>>>,
    active_sfx: Vec<PlayingSfx>,
    volume: f32,
    paused: bool,
    bgm_playing: bool,
    tmp_left: Vec<f32>,
    tmp_right: Vec<f32>,
}

pub struct AudioBackend {
    _stream: Option<cpal::Stream>,
    state: Arc<Mutex<MixerState>>,
    sample_rate: u32,
    bgm_frames_played: Arc<AtomicU64>,
    bgm_active: Arc<AtomicBool>,
    recorded_paths: HashMap<MidiTrack, PathBuf>,
    recorded_cache: Mutex<HashMap<MidiTrack, Arc<Vec<f32>>>>,
    pub has_soundfont: bool,
    pub flac_track_count: usize,
}

/// Candidate filenames for each `MidiTrack` in a user-supplied hardware FLAC / Sounds folder.
fn candidate_recorded_names(track: MidiTrack) -> &'static [&'static str] {
    match track {
        MidiTrack::TitleScreen => &["01 - Title Screen.flac"],
        MidiTrack::Level01MorningDew => &["02 - Morning Dew.flac"],
        MidiTrack::Level02Picnic => &["03 - Picnic.flac"],
        MidiTrack::Level03KissOfFlowercula => &["04 - Kiss of Flowercula.flac"],
        MidiTrack::Level04JungleDrum => &["05 - Jungle Drum.flac"],
        MidiTrack::Level05WorshipTheWild => &["06 - Worship the Wild.flac"],
        MidiTrack::Level06KonggasDance => &["07 - Kongga_s Dance.flac", "07 - Kongga's Dance.flac"],
        MidiTrack::Level07FutureCity => &["08 - Future City.flac"],
        MidiTrack::Level08ElectricalParade => &["09 - Electrical Parade.flac"],
        MidiTrack::Level09SpaceInvader => &["10 - Space Invader.flac"],
        MidiTrack::Level10PrinceShutter => &["11 - Prince Shutter.flac"],
        MidiTrack::IntroFanfare => &["12 - Fanfare.flac"],
        MidiTrack::GameOver => &["Game Over.wav", "Game Over.flac"],
        MidiTrack::ScoreCounting => &["Score Counting.wav", "Score Counting.flac"],
        MidiTrack::IntroAttack => &["Intro Attack.wav", "Intro Attack.flac"],
    }
}

/// File name used for a phone-exact render of `track` (the recorded-track name, as `.wav`).
pub fn recorded_wav_name(track: MidiTrack) -> String {
    let n = candidate_recorded_names(track)[0];
    format!("{}.wav", n.rsplit_once('.').map_or(n, |(base, _)| base))
}

fn scan_recorded_tracks(
    music_dir: Option<&Path>,
    sounds_dir: Option<&Path>,
) -> HashMap<MidiTrack, PathBuf> {
    let mut found = HashMap::new();
    let dirs: Vec<&Path> = [music_dir, sounds_dir].into_iter().flatten().collect();
    if dirs.is_empty() {
        return found;
    }
    for track in MidiTrack::ALL {
        'search: for dir in &dirs {
            for name in candidate_recorded_names(track) {
                let p = dir.join(name);
                if p.is_file() {
                    found.insert(track, p);
                    break 'search;
                }
            }
            let p = dir.join(recorded_wav_name(track));
            if p.is_file() {
                found.insert(track, p);
                break 'search;
            }
        }
    }
    found
}

impl AudioBackend {
    pub fn new(
        pxo: &PxoFile,
        sf2_path: Option<&Path>,
        music_dir: Option<&Path>,
        sounds_dir: Option<&Path>,
    ) -> Self {
        let host = cpal::default_host();
        let device = host.default_output_device();

        let (sample_rate, config, channels) = match &device {
            Some(dev) => match dev.default_output_config() {
                Ok(cfg) => {
                    let sr = cfg.sample_rate().0;
                    let ch = cfg.channels() as usize;
                    (sr, Some(cfg), ch)
                }
                Err(_) => (44100, None, 2),
            },
            None => (44100, None, 2),
        };

        // Pre-parse all 15 embedded MIDIs straight from PXO RO memory
        let mut midi_files = HashMap::new();
        for track in MidiTrack::ALL {
            if let Ok(bytes) = extract_midi(pxo, track) {
                let mut cur = Cursor::new(bytes);
                if let Ok(mf) = MidiFile::new(&mut cur) {
                    midi_files.insert(track, Arc::new(mf));
                }
            }
        }

        // Pre-decode all 7 embedded WAV SFX straight from PXO RO memory & resample to output rate
        let mut wav_sfx = HashMap::new();
        for sfx in WavSfx::ALL {
            if let Ok(bytes) = extract_wav(pxo, sfx) {
                if let Some(decoded) = decode_wav_to_stereo_f32(bytes, sample_rate) {
                    wav_sfx.insert(sfx, Arc::new(decoded));
                }
            }
        }

        // Load optional user-supplied SoundFont (.sf2) into pure-Rust RustySynth
        let mut has_soundfont = false;
        let sequencer = sf2_path.and_then(|p| {
            let mut f = File::open(p).ok()?;
            let sf = Arc::new(SoundFont::new(&mut f).ok()?);
            let settings = SynthesizerSettings::new(sample_rate as i32);
            let synth = Synthesizer::new(&sf, &settings).ok()?;
            has_soundfont = true;
            Some(MidiFileSequencer::new(synth))
        });

        let recorded_paths = scan_recorded_tracks(music_dir, sounds_dir);
        let flac_track_count = recorded_paths.len();

        let state = Arc::new(Mutex::new(MixerState {
            sequencer,
            midi_files,
            active_pcm_bgm: None,
            wav_sfx,
            active_sfx: Vec::new(),
            volume: 6.0 / 7.0,
            paused: false,
            bgm_playing: false,
            tmp_left: Vec::new(),
            tmp_right: Vec::new(),
        }));

        let bgm_frames_played = Arc::new(AtomicU64::new(0));
        let bgm_active = Arc::new(AtomicBool::new(false));

        let stream = if let (Some(dev), Some(cfg)) = (device, config) {
            let st = Arc::clone(&state);
            let frames_counter = Arc::clone(&bgm_frames_played);
            let active_flag = Arc::clone(&bgm_active);
            let out_ch = channels.max(1);
            let stream_cfg: cpal::StreamConfig = cfg.into();

            let built = dev.build_output_stream(
                &stream_cfg,
                move |data: &mut [f32], _| {
                    let n_frames = data.len() / out_ch;
                    data.fill(0.0);

                    let Ok(mut guard) = st.try_lock() else {
                        return;
                    };

                    let vol = guard.volume;
                    if guard.bgm_playing && !guard.paused {
                        let MixerState {
                            sequencer,
                            active_pcm_bgm,
                            tmp_left,
                            tmp_right,
                            ..
                        } = &mut *guard;

                        if let Some(pcm) = active_pcm_bgm.as_mut() {
                            let total_frames = pcm.samples.len() / 2;
                            if total_frames > 0 {
                                let mut written = 0;
                                while written < n_frames {
                                    let avail = total_frames.saturating_sub(pcm.pos);
                                    if avail == 0 {
                                        if pcm.looping {
                                            pcm.pos = 0;
                                            continue;
                                        } else {
                                            *active_pcm_bgm = None;
                                            break;
                                        }
                                    }
                                    let take = avail.min(n_frames - written);
                                    for k in 0..take {
                                        let si = (pcm.pos + k) * 2;
                                        let l = pcm.samples[si] * vol;
                                        let r = pcm.samples[si + 1] * vol;
                                        let dst = written + k;
                                        if out_ch == 1 {
                                            data[dst] += (l + r) * 0.5;
                                        } else {
                                            data[dst * out_ch] += l;
                                            data[dst * out_ch + 1] += r;
                                        }
                                    }
                                    pcm.pos += take;
                                    written += take;
                                }
                            } else {
                                *active_pcm_bgm = None;
                            }
                        } else {
                            if tmp_left.len() < n_frames {
                                tmp_left.resize(n_frames, 0.0);
                                tmp_right.resize(n_frames, 0.0);
                            }
                            if let Some(seq) = sequencer.as_mut() {
                                seq.render(&mut tmp_left[..n_frames], &mut tmp_right[..n_frames]);
                                for i in 0..n_frames {
                                    let l = tmp_left[i] * vol;
                                    let r = tmp_right[i] * vol;
                                    if out_ch == 1 {
                                        data[i] += (l + r) * 0.5;
                                    } else {
                                        data[i * out_ch] += l;
                                        data[i * out_ch + 1] += r;
                                    }
                                }
                            }
                        }
                        frames_counter.fetch_add(n_frames as u64, Ordering::Relaxed);
                        active_flag.store(true, Ordering::Relaxed);
                    } else {
                        active_flag.store(false, Ordering::Relaxed);
                    }

                    // Mix active WAV SFX
                    let mut i = 0;
                    while i < guard.active_sfx.len() {
                        let sfx = &mut guard.active_sfx[i];
                        let avail_frames = (sfx.samples.len().saturating_sub(sfx.pos)) / 2;
                        let count = avail_frames.min(n_frames);
                        for f in 0..count {
                            let l = sfx.samples[sfx.pos + f * 2] * vol;
                            let r = sfx.samples[sfx.pos + f * 2 + 1] * vol;
                            if out_ch == 1 {
                                data[f] += (l + r) * 0.5;
                            } else {
                                data[f * out_ch] += l;
                                data[f * out_ch + 1] += r;
                            }
                        }
                        sfx.pos += count * 2;
                        if sfx.pos >= sfx.samples.len() {
                            guard.active_sfx.swap_remove(i);
                        } else {
                            i += 1;
                        }
                    }

                    // Soft clip
                    for sample in data.iter_mut() {
                        *sample = sample.clamp(-1.0, 1.0);
                    }
                },
                |err| eprintln!("[AUDIO] Stream error: {err}"),
                None,
            );

            match built {
                Ok(s) => {
                    let _ = s.play();
                    Some(s)
                }
                Err(e) => {
                    eprintln!("[AUDIO] Could not start output stream: {e}");
                    None
                }
            }
        } else {
            None
        };

        Self {
            _stream: stream,
            state,
            sample_rate,
            bgm_frames_played,
            bgm_active,
            recorded_paths,
            recorded_cache: Mutex::new(HashMap::new()),
            has_soundfont,
            flac_track_count,
        }
    }

    /// Lazily decode and cache a hardware-recorded `.flac` or `.wav` file off the audio thread.
    fn load_recorded_track(&self, track: MidiTrack) -> Option<Arc<Vec<f32>>> {
        if let Ok(cache) = self.recorded_cache.lock() {
            if let Some(hit) = cache.get(&track) {
                return Some(Arc::clone(hit));
            }
        }
        let path = self.recorded_paths.get(&track)?;
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let decoded = if ext == "flac" {
            decode_flac_to_stereo_f32(path, self.sample_rate)?
        } else {
            let bytes = std::fs::read(path).ok()?;
            decode_wav_to_stereo_f32(&bytes, self.sample_rate)?
        };
        let arc = Arc::new(decoded);
        if let Ok(mut cache) = self.recorded_cache.lock() {
            cache.insert(track, Arc::clone(&arc));
        }
        Some(arc)
    }

    pub fn handle_command(&self, cmd: AudioCommand) {
        // Decode any hardware FLAC/WAV before locking the real-time mixer mutex.
        let preloaded_pcm = if let AudioCommand::PlayMidi { track, .. } = cmd {
            self.load_recorded_track(track)
        } else {
            None
        };

        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        match cmd {
            AudioCommand::PlayMidi { track, looping } => {
                if let Some(samples) = preloaded_pcm {
                    if let Some(seq) = guard.sequencer.as_mut() {
                        seq.stop();
                    }
                    guard.active_pcm_bgm = Some(ActivePcmBgm {
                        samples,
                        pos: 0,
                        looping,
                    });
                    guard.bgm_playing = true;
                    guard.paused = false;
                    self.bgm_frames_played.store(0, Ordering::Relaxed);
                } else if let Some(mf) = guard.midi_files.get(&track).cloned() {
                    guard.active_pcm_bgm = None;
                    if let Some(seq) = guard.sequencer.as_mut() {
                        seq.play(&mf, looping);
                    }
                    guard.bgm_playing = true;
                    guard.paused = false;
                    self.bgm_frames_played.store(0, Ordering::Relaxed);
                }
            }
            AudioCommand::PlayWav(sfx) => {
                if let Some(samples) = guard.wav_sfx.get(&sfx).cloned() {
                    guard.active_sfx.push(PlayingSfx { samples, pos: 0 });
                }
            }
            AudioCommand::StopBgm => {
                guard.active_pcm_bgm = None;
                if let Some(seq) = guard.sequencer.as_mut() {
                    seq.stop();
                }
                guard.bgm_playing = false;
                guard.paused = false;
                self.bgm_frames_played.store(0, Ordering::Relaxed);
            }
            AudioCommand::PauseBgm => {
                guard.paused = true;
            }
            AudioCommand::ResumeBgm => {
                guard.paused = false;
            }
            AudioCommand::SetVolume(v) => {
                guard.volume = (v.min(7) as f32) / 7.0;
            }
        }
    }

    /// Sample-accurate elapsed BGM position in milliseconds (when audio stream is running).
    pub fn bgm_time_ms(&self) -> Option<f64> {
        if self._stream.is_some() && self.bgm_active.load(Ordering::Relaxed) {
            let frames = self.bgm_frames_played.load(Ordering::Relaxed);
            Some((frames as f64 * 1000.0) / (self.sample_rate as f64))
        } else {
            None
        }
    }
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

    // Linear resample into interleaved stereo at `dst_rate`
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

fn decode_flac_to_stereo_f32(path: &Path, dst_rate: u32) -> Option<Vec<f32>> {
    let mut reader = claxon::FlacReader::open(path).ok()?;
    let info = reader.streaminfo();
    let src_ch = info.channels as usize;
    let src_rate = info.sample_rate;
    let bps = info.bits_per_sample;
    if src_ch == 0 || src_rate == 0 || bps == 0 || bps > 32 {
        return None;
    }
    let scale = 1.0 / ((1i64 << (bps - 1)) as f32);
    let interleaved: Vec<f32> = reader
        .samples()
        .filter_map(|s| s.ok().map(|v| (v as f32) * scale))
        .collect();
    let src_frames = interleaved.len() / src_ch;
    if src_frames == 0 {
        return None;
    }

    // Fast path when already stereo at output sample rate
    if src_ch == 2 && src_rate == dst_rate {
        return Some(interleaved);
    }

    // Linear resample to interleaved stereo at `dst_rate`
    let ratio = (src_rate as f64) / (dst_rate as f64);
    let dst_frames = ((src_frames as f64) / ratio).ceil() as usize;
    let mut out = Vec::with_capacity(dst_frames * 2);
    for i in 0..dst_frames {
        let src_pos = (i as f64) * ratio;
        let idx0 = (src_pos as usize).min(src_frames - 1);
        let idx1 = (idx0 + 1).min(src_frames - 1);
        let frac = (src_pos - (idx0 as f64)) as f32;

        let (l0, r0) = if src_ch == 1 {
            let v = interleaved[idx0];
            (v, v)
        } else {
            (interleaved[idx0 * src_ch], interleaved[idx0 * src_ch + 1])
        };
        let (l1, r1) = if src_ch == 1 {
            let v = interleaved[idx1];
            (v, v)
        } else {
            (interleaved[idx1 * src_ch], interleaved[idx1 * src_ch + 1])
        };
        out.push(l0 + (l1 - l0) * frac);
        out.push(r0 + (r1 - r0) * frac);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_flac_scanner_and_decoder_when_local_files_present() {
        let music_dir = Path::new("../../../Music-World/Music World/Music/FLAC");
        let sounds_dir = Path::new("../../../Music-World/Music World/Sounds");
        if !music_dir.is_dir() {
            return;
        }
        let found = scan_recorded_tracks(Some(music_dir), Some(sounds_dir));
        assert_eq!(found.len(), 15, "all 12 FLACs + 3 MIDI-SFX WAVs should map");
        let title_path = found.get(&MidiTrack::TitleScreen).expect("title flac");
        let pcm = decode_flac_to_stereo_f32(title_path, 44100).expect("decode title flac");
        assert!(
            pcm.len() > 44100 * 2 * 5,
            "decoded title FLAC should be >5s stereo"
        );
        let peak = pcm.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
        assert!(peak > 0.05 && peak <= 1.05, "normalized FLAC peak={peak}");
    }
}
