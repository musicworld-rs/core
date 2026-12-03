//! Audio command interface emitted by `mw-core` and executed by the platform frontend.

use mw_pxo::audio::{MidiTrack, WavSfx};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCommand {
    PlayMidi { track: MidiTrack, looping: bool },
    PlayWav(WavSfx),
    StopBgm,
    PauseBgm,
    ResumeBgm,
    SetVolume(u8), // 0..=7
}
