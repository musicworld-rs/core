//! Song metadata and 1:1 beatmap/chart loader extracted from `uncompressed.pxo`.

use crate::audio::MidiTrack;
use crate::{PxoFile, Result};

/// Address of the 10-entry song BPM table in `RO` (`int32[10]`).
pub const SONG_BPM_TABLE_ADDR: u32 = 0x0C6484;
/// Address of the 10-entry song duration table (in milliseconds) in `RO` (`uint32[10]`).
pub const SONG_DURATION_TABLE_ADDR: u32 = 0x0C6614;
/// Address of the 10-entry per-song timing lead offset table (in 10 ms units) in `RO`.
pub const SONG_OFFSET_TABLE_ADDR: u32 = 0x01CAA0;
/// Address of the 5-level user sync offset table (in 10 ms units: -100, -50, 0, +50, +100).
pub const USER_SYNC_TABLE_ADDR: u32 = 0x01CA28;
/// Base address of the 30 beatmaps: `[difficulty: 3][song: 10][note: 200]` (44 bytes/note).
pub const BEATMAP_TABLE_ADDR: u32 = 0x0C663C;
pub const CHART_STRIDE_BYTES: u32 = 0x2260; // 200 * 44 bytes
pub const NOTE_STRIDE_BYTES: u32 = 44; // 11 * i32
pub const MAX_NOTES_PER_CHART: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Difficulty {
    Easy = 0,
    Normal = 1,
    Hard = 2,
}

impl Difficulty {
    pub const ALL: [Difficulty; 3] = [Self::Easy, Self::Normal, Self::Hard];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Easy => "Easy",
            Self::Normal => "Normal",
            Self::Hard => "Hard",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SongMeta {
    pub index: usize,
    pub world: usize,
    pub is_boss: bool,
    pub track: MidiTrack,
    pub bpm: i32,
    pub duration_ms: u32,
    /// Per-song chart offset in 10 ms units (from `0x01caa0`).
    pub lead_offset_10ms: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartEvent {
    pub measure: i32,
    pub sub_num: i32,
    pub sub_den: i32,
    /// Note category: `1` = playable note, `8` = stage/camera/boss event.
    pub event_type: i32,
    /// Subtype (for `event_type == 1`: `2`=Tap, `3`=Drag, `4`/`5`=Consecutive/Scratch, etc.).
    pub subtype: i32,
    /// Start X percentage (0..100 of 240px width).
    pub start_x_pct: i32,
    pub param6: i32,
    pub param7: i32,
    /// Target X percentage (0..100 of 240px width).
    pub target_x_pct: i32,
    /// Target Y percentage (0..100 of 400px height).
    pub target_y_pct: i32,
    pub extra: i32,
    /// Precomputed hit time in milliseconds (matching `0x0e0c6` formula).
    pub time_ms: i64,
}

impl ChartEvent {
    pub fn is_playable(&self) -> bool {
        self.event_type == 1
    }

    pub fn screen_x(&self) -> i32 {
        (self.target_x_pct * 240) / 100
    }

    /// Original game measures target Y upward from bottom of the 240x400 stage
    /// (verified via oracle: Song 1 Note 1 `ty=65` draws target sparkle at `y=127`).
    pub fn screen_y(&self) -> i32 {
        (387 - self.target_y_pct * 4).clamp(56, 345)
    }

    pub fn start_screen_x(&self) -> i32 {
        (self.start_x_pct * 240) / 100
    }
}

#[derive(Debug, Clone)]
pub struct SongChart {
    pub song: SongMeta,
    pub difficulty: Difficulty,
    pub events: Vec<ChartEvent>,
}

const SONG_TRACKS: [MidiTrack; 10] = [
    MidiTrack::Level01MorningDew,
    MidiTrack::Level02Picnic,
    MidiTrack::Level03KissOfFlowercula,
    MidiTrack::Level04JungleDrum,
    MidiTrack::Level05WorshipTheWild,
    MidiTrack::Level06KonggasDance,
    MidiTrack::Level07FutureCity,
    MidiTrack::Level08ElectricalParade,
    MidiTrack::Level09SpaceInvader,
    MidiTrack::Level10PrinceShutter,
];

/// Read all 10 song metadata entries from `pxo`.
pub fn load_song_table(pxo: &PxoFile) -> Result<[SongMeta; 10]> {
    let mut out = [SongMeta {
        index: 0,
        world: 0,
        is_boss: false,
        track: MidiTrack::Level01MorningDew,
        bpm: 120,
        duration_ms: 0,
        lead_offset_10ms: 0,
    }; 10];
    for i in 0..10 {
        let bpm = pxo.read_i32(SONG_BPM_TABLE_ADDR + (i as u32) * 4)?;
        let duration_ms = pxo.read_u32(SONG_DURATION_TABLE_ADDR + (i as u32) * 4)?;
        let lead_offset_10ms = pxo.read_i32(SONG_OFFSET_TABLE_ADDR + (i as u32) * 4)?;
        let (world, is_boss) = match i {
            0..=2 => (0, i == 2),
            3..=5 => (1, i == 5),
            6..=8 => (2, i == 8),
            _ => (3, true),
        };
        out[i] = SongMeta {
            index: i,
            world,
            is_boss,
            track: SONG_TRACKS[i],
            bpm,
            duration_ms,
            lead_offset_10ms,
        };
    }
    Ok(out)
}

/// Load a beatmap chart for `(song_index 0..10, difficulty)` directly from `uncompressed.pxo`.
pub fn load_chart(
    pxo: &PxoFile,
    song: SongMeta,
    difficulty: Difficulty,
    user_sync_ms: i32,
) -> Result<SongChart> {
    let chart_idx = (difficulty as u32) * 10 + (song.index as u32);
    let base = BEATMAP_TABLE_ADDR + chart_idx * CHART_STRIDE_BYTES;
    let bpm = song.bpm.max(1) as i64;
    let mut events = Vec::new();

    for k in 0..MAX_NOTES_PER_CHART {
        let addr = base + (k as u32) * NOTE_STRIDE_BYTES;
        let measure = pxo.read_i32(addr)?;
        let sub_num = pxo.read_i32(addr + 4)?;
        let sub_den = pxo.read_i32(addr + 8)?;
        let event_type = pxo.read_i32(addr + 12)?;
        if measure == 0 && sub_den == 0 && event_type == 0 {
            break;
        }
        let subtype = pxo.read_i32(addr + 16)?;
        let start_x_pct = pxo.read_i32(addr + 20)?;
        let param6 = pxo.read_i32(addr + 24)?;
        let param7 = pxo.read_i32(addr + 28)?;
        let target_x_pct = pxo.read_i32(addr + 32)?;
        let target_y_pct = pxo.read_i32(addr + 36)?;
        let extra = pxo.read_i32(addr + 40)?;

        // Exact 0x0e0c6 formula scaled from 10ms ticks to exact milliseconds:
        //   ticks_10ms = (measure * 24000)/bpm + ((sub_num * 24000)/bpm)/sub_den + lead_offset_10ms
        let measure_ms = (measure as i64 * 240_000) / bpm;
        let sub_ms = if sub_den > 0 {
            ((sub_num as i64 * 240_000) / bpm) / (sub_den as i64)
        } else {
            0
        };
        let time_ms = measure_ms + sub_ms + (song.lead_offset_10ms as i64) * 10 + user_sync_ms as i64;

        events.push(ChartEvent {
            measure,
            sub_num,
            sub_den,
            event_type,
            subtype,
            start_x_pct,
            param6,
            param7,
            target_x_pct,
            target_y_pct,
            extra,
            time_ms,
        });
    }

    Ok(SongChart {
        song,
        difficulty,
        events,
    })
}
