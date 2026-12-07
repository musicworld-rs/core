//! Song metadata and 1:1 beatmap/chart loader extracted directly from `uncompressed.pxo`.

use crate::audio::MidiTrack;
use crate::{PxoFile, Result};

/// Address of the 10-entry song BPM table in `RO` (`int32[10]`).
pub const SONG_BPM_TABLE_ADDR: u32 = 0x0C6484;
/// Address of the 30-entry raw chart event count table in `RO` (`int32[30]`).
pub const EVENT_COUNT_TABLE_ADDR: u32 = 0x0C64AC;
/// Address of the 30-entry playable note count table in `RO` (`int32[30]`, accuracy & puzzle denominator).
pub const NOTE_COUNT_TABLE_ADDR: u32 = 0x0C6524;
/// Address of the 30-entry DJ-mode extra note count table in `RO` (`int32[30]`).
pub const DJ_EXTRA_COUNT_TABLE_ADDR: u32 = 0x0C659C;
/// Address of the 10-entry song duration table (in milliseconds) in `RO` (`uint32[10]`).
pub const SONG_DURATION_TABLE_ADDR: u32 = 0x0C6614;
/// Address of the 5-level user Note Sync table (in 10 ms centiseconds: `-100, -50, 0, +50, +100`).
pub const USER_SYNC_TABLE_ADDR: u32 = 0x01CA28;
/// Address of the 5-level user Sound Sync drift table (in 10 ms centiseconds: `-100, -50, 0, +50, +100`).
pub const USER_DRIFT_TABLE_ADDR: u32 = 0x01CA3C;
/// Address of the 10-entry per-song lead lookahead table (`100 ms` units; multiplied by `10` for cs).
pub const SONG_LEAD_TABLE_ADDR: u32 = 0x01CA50;
/// Address of the 10-entry per-song boss-trigger extra delay ticks (`[0,0,0,0,0,1,0,0,0,0]`).
pub const BOSS_DELAY_TABLE_ADDR: u32 = 0x01CA78;
/// Address of the 10-entry per-song chart offset table (in 10 ms centiseconds).
pub const SONG_OFFSET_TABLE_ADDR: u32 = 0x01CAA0;
/// Base address of the 30 beatmaps: `[difficulty: 3][song: 10][note: 200]` (44 bytes/note).
pub const BEATMAP_TABLE_ADDR: u32 = 0x0C663C;
pub const CHART_STRIDE_BYTES: u32 = 0x2260; // 200 * 44 bytes
pub const NOTE_STRIDE_BYTES: u32 = 44; // 11 * i32
pub const MAX_NOTES_PER_CHART: usize = 200;

/// Exact RO `USER_SYNC_TABLE` (`0x01ca28`) in 10ms centiseconds.
pub const USER_SYNC_CS: [i32; 5] = [-100, -50, 0, 50, 100];
/// Exact RO `USER_DRIFT_TABLE` (`0x01ca3c`) in 10ms centiseconds.
pub const USER_DRIFT_CS: [i32; 5] = [-100, -50, 0, 50, 100];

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

    pub const fn from_index(i: usize) -> Self {
        match i {
            0 => Self::Easy,
            1 => Self::Normal,
            _ => Self::Hard,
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
    /// Per-song chart offset in 10 ms centiseconds (`0x01caa0`).
    pub lead_offset_10ms: i32,
    /// Per-song lookahead lead in 100 ms units (`0x01ca50`, multiplied by 10 for cs).
    pub lead_100ms: i32,
    /// Per-song extra ticks for `type=5`/`type=9` (`0x01ca78`: `1` on Kongga, `0` otherwise).
    pub boss_delay_ticks: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartEvent {
    pub measure: i32,
    pub sub_num: i32,
    pub sub_den: i32,
    /// Raw beatmap event type:
    /// - `1` = Standard Tap Tuney (`sub = 2,3,4,5`, vibration strength only)
    /// - `2` = Big Tuney (`sub = 6` start, `7` & `8` consumed inline for bounce delta)
    /// - `3` = Bonus Scratch (`sub = 2,12`, paired start/end)
    /// - `4` = Drag Note (`sub = 9,12`, paired start/end)
    /// - `5` = Boss Attack Trigger (`sub = 12` -> `SetBossState(2)` on boss songs in non-DJ)
    /// - `8` = No-op Spacer (`sub = 10,11` -> `obj_type = 9`)
    pub event_type: i32,
    pub subtype: i32,
    /// Launch X percentage (`0..100` of 240px width).
    pub start_x_pct: i32,
    /// Drag arch shape ID (`0..15`) for `event_type == 4`.
    pub param6: i32,
    pub param7: i32,
    /// Target apex X percentage (`0..100` of 240px width).
    pub target_x_pct: i32,
    /// Target apex Y percentage (`0..100` of 400px height upward from bottom).
    pub target_y_pct: i32,
    pub extra: i32,
    /// Exact integer centisecond timestamp (`0x191ee` formula, without user sync offset).
    pub base_time_cs: i32,
    /// Exact integer centisecond timestamp including `user_sync_cs`.
    pub time_cs: i32,
    /// Equivalent timestamp in milliseconds (`time_cs * 10`).
    pub time_ms: i64,
}

impl ChartEvent {
    pub fn is_playable(&self) -> bool {
        matches!(self.event_type, 1..=4)
    }

    pub fn screen_x(&self) -> i32 {
        (self.target_x_pct * 240) / 100
    }

    pub fn start_screen_x(&self) -> i32 {
        (self.start_x_pct * 240) / 100
    }
}

#[derive(Debug, Clone)]
pub struct SongChart {
    pub song: SongMeta,
    pub difficulty: Difficulty,
    /// Total playable notes (`RO[0x0c6524 + chart*4]`).
    pub total_notes: i32,
    /// Extra note count added in DJ Mode (`RO[0x0c659c + chart*4]`).
    pub dj_extra_notes: i32,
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

/// Exact 10 song display titles matching `RO_0x0c645c`.
pub const SONG_TITLES: [&str; 10] = [
    "morning dew",
    "picnic",
    "kiss of Floweracula",
    "jungle drum",
    "worship the wild",
    "Kongga's dance",
    "future city",
    "electrical parade",
    "space invader",
    "Prince Shutter",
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
        lead_100ms: 0,
        boss_delay_ticks: 0,
    }; 10];
    for i in 0..10 {
        let bpm = pxo.read_i32(SONG_BPM_TABLE_ADDR + (i as u32) * 4)?;
        let duration_ms = pxo.read_u32(SONG_DURATION_TABLE_ADDR + (i as u32) * 4)?;
        let lead_offset_10ms = pxo.read_i32(SONG_OFFSET_TABLE_ADDR + (i as u32) * 4)?;
        let lead_100ms = pxo.read_i32(SONG_LEAD_TABLE_ADDR + (i as u32) * 4)?;
        let boss_delay_ticks = pxo.read_i32(BOSS_DELAY_TABLE_ADDR + (i as u32) * 4)?;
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
            lead_100ms,
            boss_delay_ticks,
        };
    }
    Ok(out)
}

/// Exact `0x191ee` integer centisecond timestamp calculation for a beatmap entry.
#[inline]
pub fn calc_event_time_cs(
    measure: i32,
    sub_num: i32,
    sub_den: i32,
    bpm: i32,
    song_offset_cs: i32,
    user_sync_cs: i32,
) -> i32 {
    let bpm = bpm.max(1);
    let m_cs = (measure * 24_000) / bpm;
    let s_cs = if sub_den > 0 {
        ((sub_num * 24_000) / bpm) / sub_den
    } else {
        0
    };
    m_cs + s_cs + song_offset_cs + user_sync_cs
}

/// Load a beatmap chart for `(song_index 0..10, difficulty)` directly from `uncompressed.pxo`.
/// `user_sync_idx`: `0..=4` indexing `USER_SYNC_CS` (`[-100, -50, 0, +50, +100]` cs).
pub fn load_chart_with_sync_idx(
    pxo: &PxoFile,
    song: SongMeta,
    difficulty: Difficulty,
    user_sync_idx: usize,
) -> Result<SongChart> {
    let user_sync_cs = USER_SYNC_CS[user_sync_idx.min(4)];
    load_chart_cs(pxo, song, difficulty, user_sync_cs)
}

/// Compatibility wrapper taking milliseconds (`user_sync_ms / 10` cs).
pub fn load_chart(
    pxo: &PxoFile,
    song: SongMeta,
    difficulty: Difficulty,
    user_sync_ms: i32,
) -> Result<SongChart> {
    load_chart_cs(pxo, song, difficulty, user_sync_ms / 10)
}

pub fn load_chart_cs(
    pxo: &PxoFile,
    song: SongMeta,
    difficulty: Difficulty,
    user_sync_cs: i32,
) -> Result<SongChart> {
    let chart_idx = (difficulty as u32) * 10 + (song.index as u32);
    let base = BEATMAP_TABLE_ADDR + chart_idx * CHART_STRIDE_BYTES;
    let event_count = pxo
        .read_i32(EVENT_COUNT_TABLE_ADDR + chart_idx * 4)?
        .clamp(0, MAX_NOTES_PER_CHART as i32) as usize;
    let total_notes = pxo.read_i32(NOTE_COUNT_TABLE_ADDR + chart_idx * 4)?.max(1);
    let dj_extra_notes = pxo
        .read_i32(DJ_EXTRA_COUNT_TABLE_ADDR + chart_idx * 4)?
        .max(0);
    let mut events = Vec::with_capacity(event_count);

    for k in 0..event_count {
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

        let base_time_cs = calc_event_time_cs(
            measure,
            sub_num,
            sub_den,
            song.bpm,
            song.lead_offset_10ms,
            0,
        );
        let time_cs = base_time_cs + user_sync_cs;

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
            base_time_cs,
            time_cs,
            time_ms: (time_cs as i64) * 10,
        });
    }

    Ok(SongChart {
        song,
        difficulty,
        total_notes,
        dj_extra_notes,
        events,
    })
}
