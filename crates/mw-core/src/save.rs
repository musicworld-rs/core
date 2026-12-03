//! Binary-compatible `MusicWorld.txt` (4096-byte `i32[1024]`) save data persistence.

use std::fs;
use std::path::Path;

pub const SAVE_FILE_BYTES: usize = 4096;
pub const SAVE_MAGIC: i32 = 171; // Observed in original `MusicWorld.txt` word 0

#[derive(Debug, Clone)]
pub struct SaveData {
    pub sync_idx: usize,              // 0..=4 (-100..+100 ms)
    pub sound_on: bool,               // word 10
    pub tutorial_seen: bool,          // word 14
    pub story_unlocked_stage: usize,  // 0..=9 (0 = Stage 1 unlocked, 9 = all 10 unlocked)
    pub freeplay_unlocked: bool,      // word 16
    pub hard_unlocked: bool,          // word 17
    pub crazy_unlocked: bool,         // word 18
    /// High scores `[song: 10][diff: 3]` (Easy, Normal, Hard)
    pub high_scores: [[u32; 3]; 10],
    /// DJ Mode high scores `[song: 10][diff: 3]`
    pub dj_scores: [[u32; 3]; 10],
    /// Crazy Mode high scores `[song: 10]`
    pub crazy_scores: [u32; 10],
}

impl Default for SaveData {
    fn default() -> Self {
        Self {
            sync_idx: 2,
            sound_on: true,
            tutorial_seen: false,
            story_unlocked_stage: 0,
            freeplay_unlocked: false,
            hard_unlocked: false,
            crazy_unlocked: false,
            high_scores: [[0; 3]; 10],
            dj_scores: [[0; 3]; 10],
            crazy_scores: [0; 10],
        }
    }
}

impl SaveData {
    pub fn to_bytes(&self) -> [u8; SAVE_FILE_BYTES] {
        let mut words = [0i32; 1024];
        words[0] = SAVE_MAGIC;
        words[9] = self.sync_idx as i32;
        words[10] = if self.sound_on { 1 } else { 0 };
        words[11] = 2;
        words[12] = 2;
        words[13] = 2;
        words[14] = if self.tutorial_seen { 1 } else { 0 };
        words[15] = self.story_unlocked_stage as i32;
        words[16] = if self.freeplay_unlocked { 1 } else { 0 };
        words[17] = if self.hard_unlocked { 1 } else { 0 };
        words[18] = if self.crazy_unlocked { 1 } else { 0 };

        // Store scores starting at word 64
        for s in 0..10 {
            for d in 0..3 {
                words[64 + s * 3 + d] = self.high_scores[s][d] as i32;
                words[128 + s * 3 + d] = self.dj_scores[s][d] as i32;
            }
            words[192 + s] = self.crazy_scores[s] as i32;
        }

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
        let mut words = [0i32; 1024];
        for i in 0..1024 {
            words[i] = i32::from_le_bytes(bytes[i * 4..(i + 1) * 4].try_into().unwrap());
        }
        if words[0] != SAVE_MAGIC {
            return Self::default();
        }
        let mut data = Self::default();
        data.sync_idx = (words[9].clamp(0, 4)) as usize;
        data.sound_on = words[10] != 0;
        data.tutorial_seen = words[14] != 0;
        data.story_unlocked_stage = (words[15].clamp(0, 9)) as usize;
        data.freeplay_unlocked = words[16] != 0;
        data.hard_unlocked = words[17] != 0;
        data.crazy_unlocked = words[18] != 0;
        for s in 0..10 {
            for d in 0..3 {
                data.high_scores[s][d] = words[64 + s * 3 + d].max(0) as u32;
                data.dj_scores[s][d] = words[128 + s * 3 + d].max(0) as u32;
            }
            data.crazy_scores[s] = words[192 + s].max(0) as u32;
        }
        data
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
