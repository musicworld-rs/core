//! Extraction of all 15 embedded MIDIs and 7 embedded WAV sound effects from `uncompressed.pxo`.

use crate::{PxoError, PxoFile, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MidiTrack {
    Level01MorningDew,
    Level02Picnic,
    Level03KissOfFlowercula,
    Level04JungleDrum,
    Level05WorshipTheWild,
    Level06KonggasDance,
    Level07FutureCity,
    Level08ElectricalParade,
    Level09SpaceInvader,
    Level10PrinceShutter,
    TitleScreen,
    GameOver,
    IntroFanfare,
    ScoreCounting,
    IntroAttack,
}

impl MidiTrack {
    pub const ALL: [MidiTrack; 15] = [
        Self::Level01MorningDew,
        Self::Level02Picnic,
        Self::Level03KissOfFlowercula,
        Self::Level04JungleDrum,
        Self::Level05WorshipTheWild,
        Self::Level06KonggasDance,
        Self::Level07FutureCity,
        Self::Level08ElectricalParade,
        Self::Level09SpaceInvader,
        Self::Level10PrinceShutter,
        Self::TitleScreen,
        Self::GameOver,
        Self::IntroFanfare,
        Self::ScoreCounting,
        Self::IntroAttack,
    ];

    pub const fn vaddr(self) -> u32 {
        match self {
            Self::Level01MorningDew => 0x01CE90,
            Self::Level02Picnic => 0x022CBD,
            Self::Level03KissOfFlowercula => 0x029A50,
            Self::Level04JungleDrum => 0x030B90,
            Self::Level05WorshipTheWild => 0x036865,
            Self::Level06KonggasDance => 0x03E3C0,
            Self::Level07FutureCity => 0x046134,
            Self::Level08ElectricalParade => 0x04B4A2,
            Self::Level09SpaceInvader => 0x052ECB,
            Self::Level10PrinceShutter => 0x05992E,
            Self::TitleScreen => 0x061DA7,
            Self::GameOver => 0x0625D0,
            Self::IntroFanfare => 0x06283B,
            Self::ScoreCounting => 0x063C17,
            Self::IntroAttack => 0x0C5E5F,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Level01MorningDew => "Morning Dew",
            Self::Level02Picnic => "Picnic",
            Self::Level03KissOfFlowercula => "Kiss of Flowercula",
            Self::Level04JungleDrum => "Jungle Drum",
            Self::Level05WorshipTheWild => "Worship the Wild",
            Self::Level06KonggasDance => "Kongga's Dance",
            Self::Level07FutureCity => "Future City",
            Self::Level08ElectricalParade => "Electrical Parade",
            Self::Level09SpaceInvader => "Space Invader",
            Self::Level10PrinceShutter => "Prince Shutter",
            Self::TitleScreen => "Title Screen",
            Self::GameOver => "Game Over",
            Self::IntroFanfare => "Intro Fanfare",
            Self::ScoreCounting => "Score Counting",
            Self::IntroAttack => "Intro Attack",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WavSfx {
    MenuSelect,
    MenuBack,
    MenuSwitch,
    LevelGrade,
    BossWarning,
    CutsceneBang,
    WorldUnlock,
}

impl WavSfx {
    pub const ALL: [WavSfx; 7] = [
        Self::MenuSelect,
        Self::MenuBack,
        Self::MenuSwitch,
        Self::LevelGrade,
        Self::BossWarning,
        Self::CutsceneBang,
        Self::WorldUnlock,
    ];

    pub const fn vaddr(self) -> u32 {
        match self {
            Self::MenuSelect => 0x063FF1,
            Self::MenuBack => 0x06B49F,
            Self::MenuSwitch => 0x072A5D,
            Self::LevelGrade => 0x076C29,
            Self::BossWarning => 0x08387D,
            Self::CutsceneBang => 0x0932D5,
            Self::WorldUnlock => 0x0AA693,
        }
    }
}

/// Parse an embedded Standard MIDI File (`MThd` + `MTrk` chunks) at `vaddr`.
pub fn extract_midi<'a>(pxo: &'a PxoFile, track: MidiTrack) -> Result<&'a [u8]> {
    let va = track.vaddr();
    let tail = pxo.slice_from(va)?;
    if tail.len() < 14 || &tail[0..4] != b"MThd" {
        return Err(PxoError::InvalidAudioChunk(va));
    }
    let hdr_len = u32::from_be_bytes(tail[4..8].try_into().unwrap()) as usize;
    let ntrks = u16::from_be_bytes(tail[10..12].try_into().unwrap()) as usize;
    let mut pos = 8 + hdr_len;
    for _ in 0..ntrks {
        if pos + 8 > tail.len() || &tail[pos..pos + 4] != b"MTrk" {
            return Err(PxoError::InvalidAudioChunk(va + pos as u32));
        }
        let tlen = u32::from_be_bytes(tail[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8 + tlen;
    }
    if pos > tail.len() {
        return Err(PxoError::OutOfBounds(va, pos));
    }
    Ok(&tail[..pos])
}

/// Parse an embedded RIFF WAV chunk at `vaddr`.
pub fn extract_wav<'a>(pxo: &'a PxoFile, sfx: WavSfx) -> Result<&'a [u8]> {
    let va = sfx.vaddr();
    let tail = pxo.slice_from(va)?;
    if tail.len() < 12 || &tail[0..4] != b"RIFF" || &tail[8..12] != b"WAVE" {
        return Err(PxoError::InvalidAudioChunk(va));
    }
    let riff_size = u32::from_le_bytes(tail[4..8].try_into().unwrap()) as usize;
    let total = 8 + riff_size;
    if total > tail.len() {
        return Err(PxoError::OutOfBounds(va, total));
    }
    Ok(&tail[..total])
}
