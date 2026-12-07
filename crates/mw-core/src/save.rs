//! Exact 1:1 binary-compatible `MusicWorld.txt` (4096-byte `u32[1024]`) save data persistence
//! matching `0x0173ac40`, `SaveHighScore` (`0x0f3e6`), `LoadHighScore` (`0x0f51e`),
//! `SaveStoryProgress` (`0x0f3dc`), and all unlock predicates (`0x12388..0x125e4`).

use crate::gameplay::PlayMode;
use std::fs;
use std::path::Path;

pub const SAVE_FILE_BYTES: usize = 4096;
pub const SAVE_MAGIC: u32 = 0x0000_00AB; // 171 (`0x18262`)

const STORY_BASE_WORD: usize = 0x21; // +0x084
const DJ_BASE_WORD: usize = 0xD5; // +0x354
const CRAZY_BASE_WORD: usize = 0x189; // +0x624
const DIFF_STRIDE_WORDS: usize = 60; // 10 songs * 6 words
const REC_WORDS: usize = 6;

/// Exact 6-word high-score record stored per `(mode_bank, diff, song)` (`0x0f3e6` / `0x0f51e`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HighScoreRecord {
    /// Result row 0 (`GAME_CTX+0x00`: Great/Good count)
    pub stat0: u32,
    /// Result row 1 (`GAME_CTX+0x04`: Perfect count)
    pub stat1: u32,
    /// Result row 2 (`GAME_CTX+0x08`: Combo points)
    pub stat2: u32,
    /// Result row 3 (`GAME_CTX+0x0c`: Max combo)
    pub stat3: u32,
    /// Saved high score (`GAME_CTX+0x10`)
    pub high_score: u32,
    /// Saved rank `0..=6` (`S..=F`, `GAME_CTX+0x14`)
    pub rank: u32,
}

#[derive(Debug, Clone)]
pub struct SaveData {
    /// `word[9]` (`0..=5`, default `2`)
    pub volume: usize,
    /// `word[10]` (`0`=OFF, `1`=ON, default `1`)
    pub vibration: bool,
    /// `word[11]` (`0..=4`, default `2` -> `-2..+2` / `-100..+100` cs)
    pub note_sync_idx: usize,
    /// `word[12]` (`0..=4`, default `2` -> `-400..+400` ms drift)
    pub sound_sync_idx: usize,
    /// `word[13]` (`1` = show tutorial, `2` = tutorial seen)
    pub tutorial_seen: bool,
    /// `word[25]` (`0`=Easy, `1`=Normal, `2`=Hard)
    pub story_continue_diff: usize,
    /// `word[26]` (`0..=10`; `1..=9` = active mid-story continue)
    pub story_continue_stage: usize,

    /// Story + FreePlay high-score bank `[diff: 3][song: 10]` (`word[0x21..0xd4]`).
    pub story_records: [[HighScoreRecord; 10]; 3],
    /// DJ Mode high-score bank `[diff: 3][song: 10]` (`word[0xd5..0x188]`).
    pub dj_records: [[HighScoreRecord; 10]; 3],
    /// Crazy Mode high-score bank `[diff: 3][song: 10]` (`word[0x189..0x23c]`).
    pub crazy_records: [[HighScoreRecord; 10]; 3],

    /// Optional runtime override (`--unlock-all` CLI flag) — never written to `MusicWorld.txt`.
    pub unlock_all: bool,
}

impl Default for SaveData {
    fn default() -> Self {
        Self {
            volume: 2,
            vibration: true,
            note_sync_idx: 2,
            sound_sync_idx: 2,
            tutorial_seen: false,
            story_continue_diff: 0,
            story_continue_stage: 0,
            story_records: [[HighScoreRecord::default(); 10]; 3],
            dj_records: [[HighScoreRecord::default(); 10]; 3],
            crazy_records: [[HighScoreRecord::default(); 10]; 3],
            unlock_all: false,
        }
    }
}

impl SaveData {
    pub fn record(&self, mode: PlayMode, diff: usize, song: usize) -> HighScoreRecord {
        let d = diff.min(2);
        let s = song.min(9);
        match mode {
            PlayMode::Story | PlayMode::FreePlay => self.story_records[d][s],
            PlayMode::DjMode => self.dj_records[d][s],
            PlayMode::Crazy => self.crazy_records[d][s],
        }
    }

    pub fn record_mut(&mut self, mode: PlayMode, diff: usize, song: usize) -> &mut HighScoreRecord {
        let d = diff.min(2);
        let s = song.min(9);
        match mode {
            PlayMode::Story | PlayMode::FreePlay => &mut self.story_records[d][s],
            PlayMode::DjMode => &mut self.dj_records[d][s],
            PlayMode::Crazy => &mut self.crazy_records[d][s],
        }
    }

    /// Exact `0x17928..0x17948`: updates record ONLY when `rec.high_score > saved.high_score`.
    pub fn submit_record(
        &mut self,
        mode: PlayMode,
        diff: usize,
        song: usize,
        rec: HighScoreRecord,
    ) -> bool {
        let slot = self.record_mut(mode, diff, song);
        if rec.high_score > slot.high_score {
            *slot = rec;
            true
        } else {
            false
        }
    }

    // -------------------------------------------------------------------------
    // Exact Unlock Predicates (`0x12388..0x125e4`)
    // -------------------------------------------------------------------------

    /// `IsFreePlayLocked` (`0x1239e`): locked until Stage 1 (song 0) cleared on Easy OR Normal.
    pub fn is_freeplay_locked(&self) -> bool {
        if self.unlock_all {
            return false;
        }
        self.story_records[0][0].high_score == 0 && self.story_records[1][0].high_score == 0
    }

    /// `IsCrazyLocked` (`0x12388`): locked until Stage 10 (song 9) cleared on Easy OR Normal.
    pub fn is_crazy_locked(&self) -> bool {
        if self.unlock_all {
            return false;
        }
        self.story_records[0][9].high_score == 0 && self.story_records[1][9].high_score == 0
    }

    /// `IsHardLocked_125b2(2)`: in Story/FreePlay/DJ, Hard is locked until Stage 10 cleared on Normal.
    pub fn is_diff_locked(&self, mode: PlayMode, diff: usize) -> bool {
        if self.unlock_all {
            return false;
        }
        match mode {
            PlayMode::Crazy => {
                // `IsDiffLocked_1259c(diff)`: Crazy diff `d` requires Story Stage 10 on diff `d`!
                self.story_records[diff.min(2)][9].high_score == 0
            }
            PlayMode::Story | PlayMode::FreePlay | PlayMode::DjMode => {
                if diff >= 2 {
                    self.story_records[1][9].high_score == 0
                } else {
                    false
                }
            }
        }
    }

    /// `IsSongLocked` (`0x125ce`): only applies to FreePlay (`mode == 1`).
    pub fn is_song_locked(&self, mode: PlayMode, diff: usize, song: usize) -> bool {
        if self.unlock_all || mode != PlayMode::FreePlay {
            return false;
        }
        self.story_records[diff.min(2)][song.min(9)].high_score == 0
    }

    /// Exact `SaveStoryProgress(diff, song)` (`0x0f3dc`).
    pub fn save_story_progress(&mut self, diff: usize, cleared_song: usize) {
        self.story_continue_diff = diff.min(2);
        self.story_continue_stage = (cleared_song + 1).min(10);
    }

    /// Exact `ResetStoryProgress` (`0x0fdee`).
    pub fn reset_story_progress(&mut self) {
        self.story_continue_diff = 0;
        self.story_continue_stage = 0;
    }

    pub fn has_story_continue(&self) -> bool {
        self.story_continue_stage > 0 && self.story_continue_stage < 10
    }

    // -------------------------------------------------------------------------
    // Exact 4096-byte `MusicWorld.txt` Serialization (`0x0173ac40`)
    // -------------------------------------------------------------------------
    fn write_bank(words: &mut [u32; 1024], base: usize, bank: &[[HighScoreRecord; 10]; 3]) {
        for (d, diff_row) in bank.iter().enumerate() {
            for (s, &r) in diff_row.iter().enumerate() {
                let off = base + d * DIFF_STRIDE_WORDS + s * REC_WORDS;
                words[off] = r.stat0;
                words[off + 1] = r.stat1;
                words[off + 2] = r.stat2;
                words[off + 3] = r.stat3;
                words[off + 4] = r.high_score;
                words[off + 5] = r.rank;
            }
        }
    }

    fn read_bank(words: &[u32; 1024], base: usize) -> [[HighScoreRecord; 10]; 3] {
        let mut bank = [[HighScoreRecord::default(); 10]; 3];
        for (d, diff_row) in bank.iter_mut().enumerate() {
            for (s, slot) in diff_row.iter_mut().enumerate() {
                let off = base + d * DIFF_STRIDE_WORDS + s * REC_WORDS;
                *slot = HighScoreRecord {
                    stat0: words[off],
                    stat1: words[off + 1],
                    stat2: words[off + 2],
                    stat3: words[off + 3],
                    high_score: words[off + 4],
                    rank: words[off + 5].min(6),
                };
            }
        }
        bank
    }

    pub fn to_bytes(&self) -> [u8; SAVE_FILE_BYTES] {
        let mut words = [0u32; 1024];
        words[0] = SAVE_MAGIC;
        words[9] = self.volume.min(5) as u32;
        words[10] = u32::from(self.vibration);
        words[11] = self.note_sync_idx.min(4) as u32;
        words[12] = self.sound_sync_idx.min(4) as u32;
        words[13] = if self.tutorial_seen { 2 } else { 1 };
        words[25] = self.story_continue_diff.min(2) as u32;
        words[26] = self.story_continue_stage.min(10) as u32;

        Self::write_bank(&mut words, STORY_BASE_WORD, &self.story_records);
        Self::write_bank(&mut words, DJ_BASE_WORD, &self.dj_records);
        Self::write_bank(&mut words, CRAZY_BASE_WORD, &self.crazy_records);

        let mut out = [0u8; SAVE_FILE_BYTES];
        for (i, w) in words.iter().enumerate() {
            out[i * 4..(i + 1) * 4].copy_from_slice(&w.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Self {
        if bytes.len() < SAVE_FILE_BYTES {
            return Self::default();
        }
        let mut words = [0u32; 1024];
        for i in 0..1024 {
            words[i] = u32::from_le_bytes(bytes[i * 4..(i + 1) * 4].try_into().unwrap());
        }
        if words[0] != SAVE_MAGIC || words[13] == 0 {
            return Self::default();
        }
        Self {
            volume: (words[9] as usize).min(5),
            vibration: words[10] != 0,
            note_sync_idx: (words[11] as usize).min(4),
            sound_sync_idx: (words[12] as usize).min(4),
            tutorial_seen: words[13] >= 2,
            story_continue_diff: (words[25] as usize).min(2),
            story_continue_stage: (words[26] as usize).min(10),
            story_records: Self::read_bank(&words, STORY_BASE_WORD),
            dj_records: Self::read_bank(&words, DJ_BASE_WORD),
            crazy_records: Self::read_bank(&words, CRAZY_BASE_WORD),
            unlock_all: false,
        }
    }

    pub fn load_file(path: impl AsRef<Path>) -> Self {
        match fs::read(path) {
            Ok(b) => Self::from_bytes(&b),
            Err(_) => Self::default(),
        }
    }

    pub fn save_file(&self, path: impl AsRef<Path>) {
        if let Some(parent) = path.as_ref().parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(path, self.to_bytes());
    }
}
