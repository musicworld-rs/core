//! Clean-room 1:1 Music World state machine (`mw-core`) matching `0x0a524..0x1b450`.
//!
//! Covers Splash (`0x00`), Title (`0x01`), MainMenu (`0x02`), StoryContinue (`0x03`),
//! Settings (`0x04`), Instructions 5/6-page (`0x05`), HighScores 3-step (`0x07->0x08->0x06`),
//! GameMode (`0x0d`), Difficulty (`0x0e`), SongSelect (`0x0f`), IntroCutscene (`0x10`),
//! JukeBox (`0x11`), WorldMap + Boss Warning Siren + Boss Pre-Battle Comics (`0x0a/4`),
//! Gameplay (`0x0a/1`), Pause (`0x0b`), Result (`0x0a/2`), GameOver (`0x0a/3`), and
//! Grand Ending + 15-line Credits (`0x0a/5`).

use crate::assets::{addr, AssetBank};
use crate::audio::AudioCommand;
use crate::boss::is_boss_song;
use crate::gameplay::{GameplaySession, PlayMode, StageResult};
use crate::renderer::{BlendMode, ClipRect, Renderer};
use crate::save::{HighScoreRecord, SaveData};
use mw_pxo::audio::{MidiTrack, WavSfx};
use mw_pxo::songs::{
    load_chart_with_sync_idx, load_song_table, Difficulty, SongMeta, SONG_TITLES, USER_SYNC_CS,
};
use mw_pxo::{PxoFile, Result, SCREEN_HEIGHT, SCREEN_WIDTH};
use std::path::PathBuf;

const HALF_W: i32 = (SCREEN_WIDTH / 2) as i32; // 120
const HALF_H: i32 = (SCREEN_HEIGHT / 2) as i32; // 200

/// Menu / state animation tick: the original drives its frame counter from a 10 ms
/// repeating timer (100 Hz), measured directly in the ARM oracle. The gameplay
/// session keeps its own 50 ms logic cadence via `GameplaySession::update` —
/// play-testing confirms note flight feels correct at 20 Hz while menus need 100 Hz.
const MENU_TICK_MS: f64 = 10.0;

/// Exact 6 non-boss songs playable in DJ Mode (`0x1b1fe..0x1b21c`).
const DJ_SONGS: [usize; 6] = [0, 1, 3, 4, 6, 7];

/// Exact Intro Comic 9-panel coordinates (`RO_0x106f24`).
const INTRO_COMIC_POS: [(i32, i32); 9] = [
    (4, 10),
    (4, 54),
    (19, 123),
    (4, 250),
    (37, 10),
    (70, 10),
    (7, 90),
    (4, 177),
    (27, 340),
];

/// Exact Boss Pre-Battle Comic panel counts (`RO_0x106ff8 = [5, 4, 4, 4]`) & coordinates (`RO_0x106f70`).
const BOSS_COMIC_COUNTS: [usize; 4] = [5, 4, 4, 4];
const BOSS_COMIC_STARTS: [usize; 4] = [0, 5, 9, 13];
const BOSS_COMIC_POS: [(i32, i32); 17] = [
    // World 0: Flowercula (5 panels)
    (4, 4),
    (67, 4),
    (151, 4),
    (4, 106),
    (67, 94),
    // World 1: Kongga (4 panels)
    (4, 4),
    (66, 4),
    (4, 118),
    (4, 147),
    // World 2: Space Invader (4 panels)
    (4, 4),
    (4, 97),
    (53, 97),
    (153, 97),
    // World 3: Prince Shutter (4 panels)
    (4, 4),
    (4, 71),
    (56, 71),
    (138, 24),
];

/// Exact Grand Ending 15-line scrolling credits (`RO_0x1cb40`).
const CREDITS_LINES: [&str; 15] = [
    "PROGRAMMER",
    "MINGYU KIM",
    "",
    "DESIGNER",
    "JIYOUNG SHIN",
    "",
    "SOUND",
    "HYUNGUN CHO",
    "",
    "Q.A",
    "SARAH CHOI",
    "",
    "",
    "THANK YOU",
    "FOR PLAYING",
];

/// Exact Game Over title bounce table (`RO_0x1070b0 = [40, 10, -5, 6]`).
const GAMEOVER_BOUNCE: [i32; 4] = [40, 10, -5, 6];

/// Tuney standing positions on the 4 World Map islands (`RO_0x107084` anchored relative to bottom-right).
const WORLD_TUNEY_POS: [(i32, i32); 4] = [
    (162, 325), // World 0: Flower Garden
    (68, 255),  // World 1: Jungle
    (148, 165), // World 2: Future City
    (56, 84),   // World 3: Dark Moon
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchAction {
    Down,
    Move,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    Splash,
    Title,
    MainMenu,
    StoryContinue,
    GameMode,
    Difficulty,
    Instructions,
    IntroCutscene,
    WorldMap,
    BossIntro,
    SongSelect,
    JukeBox,
    Settings,
    HighScoreMode,
    HighScoreDiff,
    HighScore,
    Gameplay,
    Result,
    WorldUnlockCutscene,
}

pub struct MusicWorldGame {
    pub assets: AssetBank,
    pub songs: [SongMeta; 10],
    pub state: GameState,
    pub save: SaveData,
    pub save_path: Option<PathBuf>,
    pub volume: u8, // 0..=7
    pub exit_requested: bool,

    // Exact 20 Hz frame & menu animation state
    state_time_ms: f64,
    tick_accum_ms: f64,
    pub state_frame: i32,
    anim_step: i32, // 0..4 intro, 4 idle
    slide_timer: i32,
    prev_state: GameState,

    // Selection state
    pub play_mode: PlayMode,
    pub selected_song: usize,
    pub selected_diff: Difficulty,

    // Instructions
    inst_page: usize,
    inst_from_story: bool,
    inst_from_pause: bool,

    // Settings
    settings_from_pause: bool,
    settings_sel_row: usize, // 1=Vibration, 2=NoteSync, 3=SoundSync

    // HighScore 3-step viewer
    hs_mode: PlayMode,
    hs_diff: Difficulty,
    hs_song: usize,

    // Cutscene / JukeBox / Gameplay
    unlock_cutscene_world: usize,
    jukebox_idx: usize,
    jukebox_playing: bool,
    jukebox_elapsed_ms: f64,
    session: Option<GameplaySession>,
    last_result: Option<StageResult>,
    result_rank_sfx_played: bool,
    audio_queue: Vec<AudioCommand>,
}

impl MusicWorldGame {
    pub fn new(pxo: PxoFile) -> Result<Self> {
        Self::with_save_path(pxo, None)
    }

    pub fn with_save_path(pxo: PxoFile, save_path: Option<PathBuf>) -> Result<Self> {
        let songs = load_song_table(&pxo)?;
        let assets = AssetBank::new(pxo);
        let save = save_path
            .as_ref()
            .map(|p| SaveData::load_file(p))
            .unwrap_or_default();
        let vol = ((save.volume * 7) / 5).min(7) as u8;
        Ok(Self {
            assets,
            songs,
            state: GameState::Splash,
            volume: vol.max(4),
            save,
            save_path,
            exit_requested: false,
            state_time_ms: 0.0,
            tick_accum_ms: 0.0,
            state_frame: 0,
            anim_step: 0,
            slide_timer: 0,
            prev_state: GameState::MainMenu,
            play_mode: PlayMode::Story,
            selected_song: 0,
            selected_diff: Difficulty::Easy,
            inst_page: 0,
            inst_from_story: false,
            inst_from_pause: false,
            settings_from_pause: false,
            settings_sel_row: 1,
            hs_mode: PlayMode::FreePlay,
            hs_diff: Difficulty::Easy,
            hs_song: 0,
            unlock_cutscene_world: 0,
            jukebox_idx: 0,
            jukebox_playing: false,
            jukebox_elapsed_ms: 0.0,
            session: None,
            last_result: None,
            result_rank_sfx_played: false,
            audio_queue: Vec::new(),
        })
    }

    /// Enable or disable the optional `--unlock-all` override.
    pub fn set_unlock_all(&mut self, unlock: bool) {
        self.save.unlock_all = unlock;
    }

    fn persist_save(&self) {
        if let Some(p) = &self.save_path {
            self.save.save_file(p);
        }
    }

    pub fn sync_offset_ms(&self) -> i32 {
        USER_SYNC_CS[self.save.note_sync_idx.min(4)] * 10
    }

    pub fn session(&self) -> Option<&GameplaySession> {
        self.session.as_ref()
    }

    pub fn session_mut(&mut self) -> Option<&mut GameplaySession> {
        self.session.as_mut()
    }

    pub fn last_result(&self) -> Option<StageResult> {
        self.last_result
    }

    pub fn drain_audio_commands(&mut self) -> Vec<AudioCommand> {
        std::mem::take(&mut self.audio_queue)
    }

    pub fn set_volume(&mut self, vol: u8) {
        self.volume = vol.min(7);
        self.save.volume = ((self.volume as usize) * 5 + 3) / 7;
        self.audio_queue.push(AudioCommand::SetVolume(self.volume));
        self.persist_save();
    }

    pub fn toggle_pause(&mut self) {
        if self.state == GameState::Gameplay {
            if let Some(sess) = &mut self.session {
                sess.paused = !sess.paused;
                self.audio_queue.push(if sess.paused {
                    AudioCommand::PauseBgm
                } else {
                    AudioCommand::ResumeBgm
                });
            }
        }
    }

    pub fn on_dj_lane_key(&mut self, lane: usize) {
        if self.state == GameState::Gameplay && lane < 5 {
            if let Some(sess) = &mut self.session {
                let lx = 31 + (lane as i32) * 44;
                let ly = 148;
                sess.on_pointer_down(lx, ly);
                sess.on_pointer_up();
            }
        }
    }

    /// Jump directly into a state (useful for deterministic visual parity testing).
    pub fn enter_state(&mut self, next: GameState) {
        self.prev_state = self.state;
        self.state = next;
        self.state_time_ms = 0.0;
        self.tick_accum_ms = 0.0;
        self.state_frame = 0;
        self.anim_step = 0;
        self.slide_timer = 0;
        match next {
            GameState::Title => {
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: MidiTrack::TitleScreen,
                    looping: true,
                });
            }
            GameState::MainMenu => {
                self.jukebox_playing = false;
                self.audio_queue.push(AudioCommand::StopBgm);
            }
            GameState::IntroCutscene => {
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: MidiTrack::IntroFanfare,
                    looping: false,
                });
            }
            GameState::BossIntro => {
                self.audio_queue.push(AudioCommand::StopBgm);
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::BossWarning));
            }
            GameState::SongSelect => {
                if self.play_mode == PlayMode::DjMode && !DJ_SONGS.contains(&self.selected_song) {
                    self.selected_song = 0;
                }
            }
            GameState::HighScore => {
                if self.hs_mode == PlayMode::DjMode && !DJ_SONGS.contains(&self.hs_song) {
                    self.hs_song = 0;
                }
            }
            _ => {}
        }
    }

    /// Start gameplay directly for `(mode, song_idx, diff)` (`0x178a6`).
    pub fn start_song(&mut self, mode: PlayMode, song_idx: usize, diff: Difficulty) {
        let meta = self.songs[song_idx.min(9)];
        let chart = match load_chart_with_sync_idx(
            self.assets.pxo(),
            meta,
            diff,
            self.save.note_sync_idx,
        ) {
            Ok(c) => c,
            Err(_) => return,
        };
        let (sess, mut cmds) = GameplaySession::new_with_options(
            mode,
            chart,
            self.save.sound_sync_idx,
            self.save.vibration,
        );
        self.audio_queue.append(&mut cmds);
        self.session = Some(sess);
        self.last_result = None;
        self.play_mode = mode;
        self.selected_song = song_idx;
        self.selected_diff = diff;
        self.state = GameState::Gameplay;
        self.state_time_ms = 0.0;
        self.tick_accum_ms = 0.0;
        self.state_frame = 0;
    }

    /// Advance by `dt_ms` (real-time from `mw-app`), stepping 10 ms menu logic ticks.
    pub fn update(&mut self, dt_ms: f64, _audio_clock_ms: Option<f64>) {
        self.state_time_ms += dt_ms;
        self.tick_accum_ms += dt_ms.min(200.0);
        while self.tick_accum_ms >= MENU_TICK_MS {
            self.tick_accum_ms -= MENU_TICK_MS;
            self.step_logic_tick();
        }
    }

    /// Advance EXACTLY ONE 10 ms menu frame (100 Hz, matching the oracle's timer).
    pub fn step_logic_tick(&mut self) {
        self.state_frame = (self.state_frame + 1) % 65_500;
        if self.slide_timer > 0 {
            self.slide_timer -= 1;
        }
        // Exact button entry anim (`0x19da6`: increments every even frame `0 -> 4` over 8 frames)
        if self.anim_step < 4 && (self.state_frame & 1) == 0 {
            self.anim_step += 1;
        }

        match self.state {
            GameState::Splash => {
                // Exact 0x189f6: frame > 45 -> Title
                if self.state_frame > 45 {
                    self.enter_state(GameState::Title);
                }
            }
            GameState::IntroCutscene => {
                let phase = self.state_frame / 3;
                if phase >= 65 && phase < 90 && (self.state_frame % 12) == 10 {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::CutsceneBang));
                }
                if phase == 45 {
                    self.audio_queue.push(AudioCommand::PlayMidi {
                        track: MidiTrack::IntroAttack,
                        looping: false,
                    });
                }
                if phase >= 130 {
                    self.enter_state(GameState::WorldMap);
                }
            }
            GameState::BossIntro => {
                if self.state_frame == 5 {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::CutsceneBang));
                }
            }
            GameState::JukeBox => {
                if self.jukebox_playing {
                    self.jukebox_elapsed_ms += MENU_TICK_MS;
                    if self.jukebox_idx < 10 {
                        let dur = self.songs[self.jukebox_idx].duration_ms as f64;
                        if self.jukebox_elapsed_ms >= dur {
                            self.jukebox_playing = false;
                            self.jukebox_elapsed_ms = 0.0;
                            self.audio_queue.push(AudioCommand::StopBgm);
                        }
                    }
                }
            }
            GameState::Gameplay => {
                let mut cmds = Vec::new();
                let mut done: Option<bool> = None;
                if let Some(sess) = &mut self.session {
                    if !sess.paused {
                        // Session self-regulates to its own 50 ms cadence.
                        cmds = sess.update(MENU_TICK_MS / 1000.0, Some(&self.assets));
                        if sess.failed {
                            done = Some(false);
                        } else if sess.finished {
                            done = Some(true);
                        }
                    }
                }
                self.audio_queue.append(&mut cmds);
                if let Some(cleared) = done {
                    self.finish_stage(cleared);
                }
            }
            GameState::Result => {
                if let Some(res) = self.last_result {
                    if res.cleared {
                        let sub = self.state_frame - 24;
                        if sub == 7 && res.accuracy_pct > 0 {
                            self.audio_queue.push(AudioCommand::PlayMidi {
                                track: MidiTrack::ScoreCounting,
                                looping: false,
                            });
                        }
                        if sub == 16 && !self.result_rank_sfx_played {
                            self.result_rank_sfx_played = true;
                            self.audio_queue
                                .push(AudioCommand::PlayWav(WavSfx::LevelGrade));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn finish_stage(&mut self, cleared: bool) {
        let mut unlock_world_id = 0usize;
        if let Some(sess) = &self.session {
            let res = sess.build_result();
            self.last_result = Some(res);
            let si = sess.chart.song.index;
            let di = sess.chart.difficulty as usize;

            if cleared {
                let rec = HighScoreRecord {
                    stat0: res.great_good,
                    stat1: res.perfect,
                    stat2: res.total_hit_combo_pts,
                    stat3: res.max_combo,
                    high_score: res.score,
                    rank: res.rank as u32,
                };
                self.save.submit_record(sess.mode, di, si, rec);

                if sess.mode == PlayMode::Story {
                    self.save.save_story_progress(di, si);
                    if si == 2 || si == 5 || si == 8 {
                        unlock_world_id = self.songs[si].world + 1;
                    } else if si == 9 {
                        unlock_world_id = 4; // Grand Ending!
                    }
                }
                self.persist_save();
            }
        }
        self.unlock_cutscene_world = unlock_world_id;
        self.result_rank_sfx_played = false;
        self.enter_state(GameState::Result);
        if !cleared {
            self.audio_queue.push(AudioCommand::PlayMidi {
                track: MidiTrack::GameOver,
                looping: false,
            });
        }
    }

    // -------------------------------------------------------------------------
    // Touch Dispatchers
    // -------------------------------------------------------------------------
    pub fn on_touch(&mut self, action: TouchAction, x: i32, y: i32) {
        match self.state {
            GameState::Splash => {
                if action == TouchAction::Down {
                    self.enter_state(GameState::Title);
                }
            }
            GameState::Title => {
                if action == TouchAction::Up {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                    self.enter_state(GameState::MainMenu);
                }
            }
            GameState::MainMenu => self.touch_main_menu(action, x, y),
            GameState::StoryContinue => self.touch_story_continue(action, x, y),
            GameState::GameMode => self.touch_game_mode(action, x, y),
            GameState::Difficulty => self.touch_difficulty(action, x, y),
            GameState::Instructions => self.touch_instructions(action, x, y),
            GameState::IntroCutscene => {
                if action == TouchAction::Up {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                    self.audio_queue.push(AudioCommand::StopBgm);
                    self.enter_state(GameState::WorldMap);
                }
            }
            GameState::WorldMap => self.touch_world_map(action, x, y),
            GameState::BossIntro => {
                if action == TouchAction::Up {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                    self.start_song(PlayMode::Story, self.selected_song, self.selected_diff);
                }
            }
            GameState::SongSelect => self.touch_song_select(action, x, y),
            GameState::JukeBox => self.touch_jukebox(action, x, y),
            GameState::Settings => self.touch_settings(action, x, y),
            GameState::HighScoreMode => self.touch_hs_mode(action, x, y),
            GameState::HighScoreDiff => self.touch_hs_diff(action, x, y),
            GameState::HighScore => self.touch_hs_view(action, x, y),
            GameState::Gameplay => self.touch_gameplay(action, x, y),
            GameState::Result => self.touch_result(action, x, y),
            GameState::WorldUnlockCutscene => {
                if action == TouchAction::Up {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                    self.audio_queue.push(AudioCommand::StopBgm);
                    let was_ending = self.unlock_cutscene_world == 4;
                    self.unlock_cutscene_world = 0;
                    self.enter_state(if was_ending {
                        GameState::MainMenu
                    } else {
                        GameState::WorldMap
                    });
                }
            }
        }
    }

    fn hit_back_btn(x: i32, y: i32) -> bool {
        (x - 17).abs() <= 23 && (y - 383).abs() <= 23
    }

    fn touch_main_menu(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        for i in 0..6 {
            let cy = 105 + (i as i32) * 40;
            if (x - 120).abs() <= 90 && (y - cy).abs() <= 18 {
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                match i {
                    0 => self.enter_state(GameState::GameMode),
                    1 => self.enter_state(GameState::JukeBox),
                    2 => {
                        self.inst_page = 0;
                        self.inst_from_story = false;
                        self.inst_from_pause = false;
                        self.enter_state(GameState::Instructions);
                    }
                    3 => {
                        self.settings_from_pause = false;
                        self.settings_sel_row = 1;
                        self.enter_state(GameState::Settings);
                    }
                    4 => self.enter_state(GameState::HighScoreMode),
                    5 => self.exit_requested = true,
                    _ => {}
                }
                return;
            }
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::Title);
        }
    }

    fn touch_story_continue(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::GameMode);
            return;
        }
        // Continue (120, 120)
        if (x - 120).abs() <= 90 && (y - 120).abs() <= 20 {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.selected_diff = Difficulty::from_index(self.save.story_continue_diff);
            self.selected_song = self.save.story_continue_stage.min(9);
            self.enter_state(GameState::WorldMap);
            return;
        }
        // New Game (120, 160)
        if (x - 120).abs() <= 90 && (y - 160).abs() <= 20 {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.save.reset_story_progress();
            self.persist_save();
            self.selected_song = 0;
            self.enter_state(GameState::Difficulty);
        }
    }

    fn touch_game_mode(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::MainMenu);
            return;
        }
        let hit = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2) <= 50 * 50;
        if hit(60, 137) {
            self.play_mode = PlayMode::Story;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            if self.save.has_story_continue() {
                self.enter_state(GameState::StoryContinue);
            } else {
                self.enter_state(GameState::Difficulty);
            }
        } else if hit(180, 137) && !self.save.is_freeplay_locked() {
            self.play_mode = PlayMode::FreePlay;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::Difficulty);
        } else if hit(60, 260) {
            self.play_mode = PlayMode::DjMode;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::Difficulty);
        } else if hit(180, 260) && !self.save.is_crazy_locked() {
            self.play_mode = PlayMode::Crazy;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::Difficulty);
        }
    }

    fn touch_difficulty(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::GameMode);
            return;
        }
        let hit = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2) <= 50 * 50;
        let chosen = if hit(60, 140) && !self.save.is_diff_locked(self.play_mode, 0) {
            Some(Difficulty::Easy)
        } else if hit(180, 140) && !self.save.is_diff_locked(self.play_mode, 1) {
            Some(Difficulty::Normal)
        } else if hit(120, 260) && !self.save.is_diff_locked(self.play_mode, 2) {
            Some(Difficulty::Hard)
        } else {
            None
        };
        if let Some(diff) = chosen {
            self.selected_diff = diff;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            if self.play_mode == PlayMode::Story {
                if !self.save.tutorial_seen {
                    self.inst_page = 0;
                    self.inst_from_story = true;
                    self.inst_from_pause = false;
                    self.enter_state(GameState::Instructions);
                } else {
                    self.enter_state(GameState::IntroCutscene);
                }
            } else {
                self.enter_state(GameState::SongSelect);
            }
        }
    }

    fn touch_instructions(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        let total_pages = if self.inst_from_story { 5 } else { 6 };
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            if self.inst_from_pause {
                self.inst_from_pause = false;
                self.state = GameState::Gameplay;
            } else if self.inst_from_story {
                self.enter_state(GameState::Difficulty);
            } else {
                self.enter_state(GameState::MainMenu);
            }
            return;
        }
        if self.inst_page > 0 && (x - 20).abs() <= 24 && (y - 54).abs() <= 24 {
            self.inst_page -= 1;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        if self.inst_page + 1 < total_pages && (x - 222).abs() <= 24 && (y - 54).abs() <= 24 {
            self.inst_page += 1;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        if self.inst_page + 1 == total_pages && (x - 120).abs() <= 68 && (y - 378).abs() <= 22 {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.save.tutorial_seen = true;
            self.persist_save();
            if self.inst_from_pause {
                self.inst_from_pause = false;
                self.state = GameState::Gameplay;
            } else if self.inst_from_story {
                self.enter_state(GameState::IntroCutscene);
            } else {
                self.enter_state(GameState::MainMenu);
            }
        }
    }

    fn touch_world_map(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::Difficulty);
            return;
        }
        // Checkmark START button (223, 383)
        if (x - 223).abs() <= 24 && (y - 383).abs() <= 24 {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            if is_boss_song(self.selected_song) {
                self.enter_state(GameState::BossIntro);
            } else {
                self.start_song(PlayMode::Story, self.selected_song, self.selected_diff);
            }
            return;
        }
        // Stage prev/next on top bar
        if (42..=84).contains(&y) {
            if x < 64 {
                self.selected_song = (self.selected_song + 9) % 10;
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
                return;
            }
            if x > 176 {
                self.selected_song = (self.selected_song + 1) % 10;
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
                return;
            }
        }
        for (w, &(wx, wy)) in WORLD_TUNEY_POS.iter().enumerate() {
            if (x - wx).pow(2) + (y - wy).pow(2) <= 52 * 52 {
                self.selected_song = match w {
                    0 => 0,
                    1 => 3,
                    2 => 6,
                    _ => 9,
                };
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
                return;
            }
        }
    }

    fn step_song_carousel(mode: PlayMode, cur: usize, dir: i32) -> usize {
        if mode == PlayMode::DjMode {
            let pos = DJ_SONGS.iter().position(|&s| s == cur).unwrap_or(0);
            let next = if dir < 0 {
                (pos + DJ_SONGS.len() - 1) % DJ_SONGS.len()
            } else {
                (pos + 1) % DJ_SONGS.len()
            };
            DJ_SONGS[next]
        } else if dir < 0 {
            (cur + 9) % 10
        } else {
            (cur + 1) % 10
        }
    }

    fn touch_song_select(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::Difficulty);
            return;
        }
        if (y - 182).abs() <= 34 && x < 56 {
            self.selected_song = Self::step_song_carousel(self.play_mode, self.selected_song, -1);
            self.slide_timer = 2;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        if (y - 182).abs() <= 34 && x > 184 {
            self.selected_song = Self::step_song_carousel(self.play_mode, self.selected_song, 1);
            self.slide_timer = 2;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        let locked = self
            .save
            .is_song_locked(self.play_mode, self.selected_diff as usize, self.selected_song);
        let hit_start = (x - 120).abs() <= 90 && (y - 343).abs() <= 26;
        let hit_card = (x - 120).abs() <= 45 && (y - 122).abs() <= 45;
        if !locked && (hit_start || hit_card) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.start_song(self.play_mode, self.selected_song, self.selected_diff);
        }
    }

    fn touch_jukebox(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.jukebox_playing = false;
            self.audio_queue.push(AudioCommand::StopBgm);
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::MainMenu);
            return;
        }
        if (x - 63).abs() <= 26 && (y - 306).abs() <= 26 {
            self.jukebox_idx = (self.jukebox_idx + 9) % 10;
            self.slide_timer = 2;
            self.jukebox_elapsed_ms = 0.0;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            if self.jukebox_playing {
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: self.songs[self.jukebox_idx].track,
                    looping: false,
                });
            }
            return;
        }
        if (x - 177).abs() <= 26 && (y - 306).abs() <= 26 {
            self.jukebox_idx = (self.jukebox_idx + 1) % 10;
            self.slide_timer = 2;
            self.jukebox_elapsed_ms = 0.0;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            if self.jukebox_playing {
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: self.songs[self.jukebox_idx].track,
                    looping: false,
                });
            }
            return;
        }
        if (x - 120).pow(2) + (y - 322).pow(2) <= 38 * 38 {
            self.jukebox_playing = !self.jukebox_playing;
            self.jukebox_elapsed_ms = 0.0;
            if self.jukebox_playing {
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: self.songs[self.jukebox_idx].track,
                    looping: false,
                });
            } else {
                self.audio_queue.push(AudioCommand::StopBgm);
            }
        }
    }

    fn touch_settings(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.persist_save();
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            if self.settings_from_pause {
                self.settings_from_pause = false;
                self.state = GameState::Gameplay;
            } else {
                self.enter_state(GameState::MainMenu);
            }
            return;
        }
        // Row 1: Vibration (`y = 74..150`)
        let r1_end = if self.settings_sel_row == 1 { 150 } else { 140 };
        let r2_start = r1_end + 2;
        let r2_end = r2_start + if self.settings_sel_row == 2 { 112 } else { 66 };
        let r3_start = r2_end + 2;
        let r3_end = r3_start + if self.settings_sel_row == 3 { 112 } else { 66 };
        if (74..=r1_end).contains(&y) {
            self.settings_sel_row = 1;
            self.save.vibration = x < 120;
            self.persist_save();
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            return;
        }
        if (r2_start..=r2_end).contains(&y) {
            self.settings_sel_row = 2;
            let idx = (((x - 21).max(0) + 24) / 49).clamp(0, 4) as usize;
            self.save.note_sync_idx = idx;
            self.persist_save();
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        if (r3_start..=r3_end).contains(&y) {
            self.settings_sel_row = 3;
            let idx = (((x - 21).max(0) + 24) / 49).clamp(0, 4) as usize;
            self.save.sound_sync_idx = idx;
            self.persist_save();
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
        }
    }

    fn touch_hs_mode(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::MainMenu);
            return;
        }
        let hit = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2) <= 50 * 50;
        if hit(60, 140) {
            self.hs_mode = PlayMode::FreePlay;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::HighScoreDiff);
        } else if hit(180, 140) {
            self.hs_mode = PlayMode::DjMode;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::HighScoreDiff);
        } else if hit(120, 260) {
            self.hs_mode = PlayMode::Crazy;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::HighScoreDiff);
        }
    }

    fn touch_hs_diff(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::HighScoreMode);
            return;
        }
        let hit = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2) <= 50 * 50;
        let chosen = if hit(60, 140) {
            Some(Difficulty::Easy)
        } else if hit(180, 140) {
            Some(Difficulty::Normal)
        } else if hit(120, 260) {
            Some(Difficulty::Hard)
        } else {
            None
        };
        if let Some(d) = chosen {
            self.hs_diff = d;
            self.hs_song = 0;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::HighScore);
        }
    }

    fn touch_hs_view(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::HighScoreDiff);
            return;
        }
        if (y - 182).abs() <= 40 && x < 56 {
            self.hs_song = Self::step_song_carousel(self.hs_mode, self.hs_song, -1);
            self.slide_timer = 2;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
        } else if (y - 182).abs() <= 40 && x > 184 {
            self.hs_song = Self::step_song_carousel(self.hs_mode, self.hs_song, 1);
            self.slide_timer = 2;
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
        }
    }

    fn touch_gameplay(&mut self, action: TouchAction, x: i32, y: i32) {
        let paused = self.session.as_ref().map(|s| s.paused).unwrap_or(false);
        if paused {
            if action != TouchAction::Up {
                return;
            }
            // Exact 4-button Pause overlay (`0x17a48`, y = 170, 210, 250, 290)
            if (x - 120).abs() <= 90 && (y - 170).abs() <= 18 {
                self.toggle_pause();
            } else if (x - 120).abs() <= 90 && (y - 210).abs() <= 18 {
                self.inst_page = 0;
                self.inst_from_story = false;
                self.inst_from_pause = true;
                self.enter_state(GameState::Instructions);
            } else if (x - 120).abs() <= 90 && (y - 250).abs() <= 18 {
                self.settings_from_pause = true;
                self.settings_sel_row = 1;
                self.enter_state(GameState::Settings);
            } else if (x - 120).abs() <= 90 && (y - 290).abs() <= 18 {
                self.audio_queue.push(AudioCommand::StopBgm);
                self.enter_state(GameState::MainMenu);
            } else if Self::hit_back_btn(x, y) {
                self.toggle_pause();
            }
            return;
        }

        // Bottom-left Pause icon hitbox (`(17, 383)` matching Oracle!)
        if action == TouchAction::Down && Self::hit_back_btn(x, y) {
            self.toggle_pause();
            return;
        }

        if let Some(sess) = &mut self.session {
            match action {
                TouchAction::Down => sess.on_pointer_down(x, y),
                TouchAction::Move => sess.on_pointer_move(x, y),
                TouchAction::Up => sess.on_pointer_up(),
            }
        }
    }

    fn touch_result(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        let cleared = self.last_result.map(|r| r.cleared).unwrap_or(false);
        if !cleared {
            // Game Over (`0x18e48`): left Retry, right Main Menu
            if x < 120 && y >= 290 {
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                self.start_song(self.play_mode, self.selected_song, self.selected_diff);
            } else if x >= 120 && y >= 290 {
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::MenuBack));
                self.audio_queue.push(AudioCommand::StopBgm);
                self.enter_state(GameState::MainMenu);
            }
            return;
        }

        // Stage Clear bottom buttons: left = Continue (Next/Song Select), right = Restart (Retry)
        if y >= 350 {
            if x >= 120 {
                // Restart (right)
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                self.start_song(self.play_mode, self.selected_song, self.selected_diff);
                return;
            }
            // Continue / Exit / Next (left)
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.audio_queue.push(AudioCommand::StopBgm);
            if self.play_mode == PlayMode::Story {
                if self.selected_song < 9 {
                    self.selected_song += 1;
                }
                if self.unlock_cutscene_world > 0 {
                    self.enter_state(GameState::WorldUnlockCutscene);
                    if self.unlock_cutscene_world == 4 {
                        self.audio_queue.push(AudioCommand::PlayMidi {
                            track: MidiTrack::IntroFanfare,
                            looping: true,
                        });
                    } else {
                        self.audio_queue
                            .push(AudioCommand::PlayWav(WavSfx::WorldUnlock));
                    }
                } else {
                    self.enter_state(GameState::WorldMap);
                }
            } else {
                self.enter_state(GameState::SongSelect);
            }
        }
    }

    // -------------------------------------------------------------------------
    // Exact 1:1 Renderers
    // -------------------------------------------------------------------------
    pub fn render(&mut self, r: &mut Renderer) {
        r.reset_clip();
        r.set_brightness(3);

        match self.state {
            GameState::Splash => self.render_splash(r),
            GameState::Title => self.render_title(r),
            GameState::MainMenu => self.render_main_menu(r),
            GameState::StoryContinue => self.render_story_continue(r),
            GameState::GameMode => self.render_game_mode(r),
            GameState::Difficulty => self.render_difficulty(r),
            GameState::Instructions => self.render_instructions(r),
            GameState::IntroCutscene => self.render_intro_cutscene(r),
            GameState::WorldMap => self.render_world_map(r),
            GameState::BossIntro => self.render_boss_intro(r),
            GameState::SongSelect => self.render_song_select(r),
            GameState::JukeBox => self.render_jukebox(r),
            GameState::Settings => self.render_settings(r),
            GameState::HighScoreMode => self.render_hs_mode(r),
            GameState::HighScoreDiff => self.render_hs_diff(r),
            GameState::HighScore => self.render_high_score(r),
            GameState::Gameplay => self.render_gameplay_and_pause(r),
            GameState::Result => self.render_result(r),
            GameState::WorldUnlockCutscene => self.render_world_unlock_cutscene(r),
        }
    }

    fn draw_vaddr(&mut self, r: &mut Renderer, vaddr: u32, x: i32, y: i32) {
        if let Some(spr) = self.assets.sprite(vaddr) {
            r.draw_sprite(spr, x, y);
        }
    }

    fn draw_vaddr_flip(&mut self, r: &mut Renderer, vaddr: u32, x: i32, y: i32, flip: u32) {
        if let Some(spr) = self.assets.sprite(vaddr) {
            r.draw_sprite_flip(spr, x, y, flip);
        }
    }

    /// Exact glossy purple card box (`0xabc8`): 3px white + 3px dark borders, `(148,82,255)` body,
    /// 8-row light gloss `(198,165,255)` at `y+9..y+17`, plus 22x22 corner sprites (`0x0164029c`).
    fn draw_gloss_card(&mut self, r: &mut Renderer, x0: i32, y0: i32, w: i32, h: i32) {
        let white = r.pack_rgb(255, 255, 255);
        let dark = r.pack_rgb(99, 41, 206);
        let body = r.pack_rgb(148, 82, 255);
        let gloss = r.pack_rgb(198, 165, 255);
        let c = 22;
        // Full body fill inside the dark border
        r.fill_rect(x0 + 6, y0 + 6, w - 12, h - 12, body);
        // Left / right side borders between corners
        r.fill_rect(x0, y0 + c, 3, h - 2 * c, white);
        r.fill_rect(x0 + w - 3, y0 + c, 3, h - 2 * c, white);
        r.fill_rect(x0 + 3, y0 + c, 3, h - 2 * c, dark);
        r.fill_rect(x0 + w - 6, y0 + c, 3, h - 2 * c, dark);
        // Top bands between corners
        r.fill_rect(x0 + c, y0, w - 2 * c, 3, white);
        r.fill_rect(x0 + c, y0 + 3, w - 2 * c, 3, dark);
        r.fill_rect(x0 + c, y0 + 9, w - 2 * c, 8, gloss);
        // Bottom bands between corners
        r.fill_rect(x0 + c, y0 + h - 17, w - 2 * c, 8, dark);
        r.fill_rect(x0 + c, y0 + h - 6, w - 2 * c, 3, dark);
        r.fill_rect(x0 + c, y0 + h - 3, w - 2 * c, 3, white);
        if let Some(spr) = self.assets.sprite(addr::CARD_CORNER_TOP) {
            r.draw_sprite_flip(spr, x0, y0, 0);
            r.draw_sprite_flip(spr, x0 + w, y0, 1);
        }
        if let Some(spr) = self.assets.sprite(addr::CARD_CORNER_BOT) {
            r.draw_sprite_flip(spr, x0, y0 + h - c, 0);
            r.draw_sprite_flip(spr, x0 + w, y0 + h - c, 1);
        }
    }

    /// Exact Settings selected-row glossy box (`0x14616`): 5px white border, `(156,48,255)` body,
    /// 14x14 corner sprites (`0x01679a48` top / `0x01679a8d` bottom). No gloss band.
    fn draw_settings_row_sel(&mut self, r: &mut Renderer, x0: i32, y0: i32, w: i32, h: i32) {
        let white = r.pack_rgb(255, 255, 255);
        let body = r.pack_rgb(156, 48, 255);
        let c = 14;
        r.fill_rect(x0 + 5, y0 + 5, w - 10, h - 10, body);
        r.fill_rect(x0 + c, y0, w - 2 * c, 5, white);
        r.fill_rect(x0 + c, y0 + h - 5, w - 2 * c, 5, white);
        r.fill_rect(x0, y0 + c, 5, h - 2 * c, white);
        r.fill_rect(x0 + w - 5, y0 + c, 5, h - 2 * c, white);
        if let Some(spr) = self.assets.sprite(addr::SET_ROW_SEL_CORNER_TOP) {
            r.draw_sprite_flip(spr, x0, y0, 0);
            r.draw_sprite_flip(spr, x0 + w - 1, y0, 1);
        }
        if let Some(spr) = self.assets.sprite(addr::SET_ROW_SEL_CORNER_BOT) {
            r.draw_sprite_flip(spr, x0, y0 + h - c, 0);
            r.draw_sprite_flip(spr, x0 + w - 1, y0 + h - c, 1);
        }
    }

    /// Exact Settings unselected-row box (`0x13df8`): `(90,40,189)` body, 3px dark bevel
    /// (`(66,24,140)` + `(49,16,107)`), 10x10 corners (`0x016799c0` top / `0x016799de` bottom).
    /// Top corner sprite sits at `y0-2`, bottom at `y0+54`; bands fill between the 10px corners.
    fn draw_settings_row_unsel(&mut self, r: &mut Renderer, x0: i32, y0: i32, w: i32) {
        let body = r.pack_rgb(90, 40, 189);
        let bevel1 = r.pack_rgb(66, 24, 140);
        let bevel2 = r.pack_rgb(49, 16, 107);
        let c = 10;
        r.fill_rect(x0, y0 + 5, w, 56, body);
        r.fill_rect(x0 + c, y0, w - 2 * c, 5, body);
        r.fill_rect(x0 + c, y0 + 61, w - 2 * c, 1, bevel1);
        r.fill_rect(x0 + c, y0 + 62, w - 2 * c, 2, bevel2);
        if let Some(spr) = self.assets.sprite(addr::SET_ROW_UNSEL_CORNER_TOP) {
            r.draw_sprite_flip(spr, x0, y0 - 2, 0);
            r.draw_sprite_flip(spr, x0 + w - 1, y0 - 2, 1);
        }
        if let Some(spr) = self.assets.sprite(addr::SET_ROW_UNSEL_CORNER_BOT) {
            r.draw_sprite_flip(spr, x0, y0 + 54, 0);
            r.draw_sprite_flip(spr, x0 + w - 1, y0 + 54, 1);
        }
    }

    /// Exact `0x12260`: white clear (`255,255,255`), frames 0..14 LG logo, frames 15..45 Com2uS logo.
    fn render_splash(&mut self, r: &mut Renderer) {
        r.clear_rgb(255, 255, 255);
        let ptr_va = if self.state_frame < 15 {
            addr::SPLASH_LOGO_1_PTR
        } else {
            addr::SPLASH_LOGO_2_PTR
        };
        let spr_va = self
            .assets
            .pxo()
            .read_u32(ptr_va)
            .unwrap_or(addr::SPLASH_COM2US);
        self.draw_vaddr(r, spr_va, HALF_W, HALF_H);
    }

    fn render_disco_dots(&mut self, r: &mut Renderer) {
        r.clear_rgb(0, 0, 24);
        let phase = ((self.state_frame / 3) as usize) % 3;
        for col in 0..6 {
            let tile = addr::TITLE_DOT_TILES[(col + phase) % 3];
            if let Some(spr) = self.assets.sprite(tile) {
                let x = (col as i32) * 44;
                for row in 0..10 {
                    r.draw_sprite(spr, x, (row as i32) * 44);
                }
            }
        }
    }

    fn render_title(&mut self, r: &mut Renderer) {
        self.render_disco_dots(r);
        self.draw_vaddr(r, addr::TITLE_LOGO, HALF_W, HALF_H);
        self.draw_vaddr(
            r,
            addr::TITLE_TOUCH_TO_PLAY,
            HALF_W,
            (SCREEN_HEIGHT as i32 * 10) / 11,
        );
    }

    fn render_pink_stage_bg(&mut self, r: &mut Renderer) {
        r.clear_rgb(255, 68, 128);
        if let Some(spr) = self.assets.sprite(addr::MENU_STAGE_BG_HALF) {
            r.draw_sprite_flip(spr, 120, 400, 0);
            r.draw_sprite_flip(spr, 119, 400, 1);
        }
    }

    fn render_menu_bg_and_back(&mut self, r: &mut Renderer) {
        self.render_pink_stage_bg(r);
        self.draw_vaddr(r, addr::MENU_BG, HALF_W, 0);
        let anim_idx = (self.anim_step.saturating_sub(1)).clamp(0, 3) as usize;
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[anim_idx], 17, 383);
        if self.anim_step >= 4 {
            self.draw_vaddr(r, addr::BACK_ARROW, 17, 383);
        }
    }

    fn render_main_menu(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_MAIN, 3, 3);
        let anim_idx = (self.anim_step.saturating_sub(1)).clamp(0, 3) as usize;
        let pill = addr::MENU_PILL_ANIM[anim_idx];
        for i in 0..6 {
            let cy = 105 + (i as i32) * 40;
            self.draw_vaddr(r, pill, HALF_W, cy);
            if self.anim_step >= 4 {
                self.draw_vaddr(r, addr::MENU_MAIN_LABELS[i], HALF_W, cy);
            }
        }
    }

    fn render_story_continue(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_MAIN, 3, 3);
        let anim_idx = (self.anim_step.saturating_sub(1)).clamp(0, 3) as usize;
        let pill = addr::MENU_PILL_ANIM[anim_idx];
        self.draw_vaddr(r, pill, HALF_W, 120);
        self.draw_vaddr(r, pill, HALF_W, 160);
        if self.anim_step >= 4 {
            self.draw_vaddr(r, addr::LABEL_CONTINUE, HALF_W, 120);
            self.draw_vaddr(r, addr::LABEL_NEW_GAME, HALF_W, 160);
        }
    }

    /// Exact Game Mode (`0x0d`, `0x16ff8`) with authentic FreePlay & Crazy lock padlocks + labels!
    fn render_game_mode(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_GAMEMODE, 3, 3);

        let icon_y_off = match self.anim_step {
            0..=2 => 20,
            3 => -20,
            _ => 0,
        };
        let items = [
            (60, 137, addr::ICON_STORY, addr::LABEL_STORY, false),
            (
                180,
                137,
                addr::ICON_FREEPLAY,
                addr::LABEL_FREEPLAY,
                self.save.is_freeplay_locked(),
            ),
            (60, 260, addr::ICON_DJ, addr::LABEL_DJ, false),
            (
                180,
                260,
                addr::ICON_CRAZY,
                addr::LABEL_CRAZY,
                self.save.is_crazy_locked(),
            ),
        ];
        for (cx, cy, icon, label, locked) in items {
            self.draw_vaddr(r, addr::CIRCLE_BTN, cx, cy);
            if locked {
                self.draw_vaddr(r, addr::PADLOCK, cx, cy);
            } else {
                self.draw_vaddr(r, icon, cx, cy + icon_y_off);
            }
            if self.anim_step >= 4 {
                self.draw_vaddr(r, label, cx, cy + 43);
            }
        }
    }

    /// Exact Difficulty (`0x0e`, `0x16856`) with authentic Sunglasses+Guitar Hard icon & lock padlocks!
    fn render_difficulty(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let header = match self.play_mode {
            PlayMode::Story => addr::MENU_HEADER_STORY,
            PlayMode::FreePlay => addr::MENU_HEADER_FREEPLAY,
            PlayMode::DjMode => addr::MENU_HEADER_DJ,
            PlayMode::Crazy => addr::MENU_HEADER_CRAZY,
        };
        self.draw_vaddr(r, header, 3, 3);

        let icon_y_off = match self.anim_step {
            0..=2 => 20,
            3 => -20,
            _ => 0,
        };
        let items = [
            (60, 140, addr::ICON_EASY, addr::LABEL_EASY, 0usize),
            (180, 140, addr::ICON_NORMAL, addr::LABEL_NORMAL, 1usize),
            (120, 260, addr::ICON_HARD, addr::LABEL_HARD, 2usize),
        ];
        for (cx, cy, icon, label, d) in items {
            self.draw_vaddr(r, addr::CIRCLE_BTN, cx, cy);
            if self.save.is_diff_locked(self.play_mode, d) {
                self.draw_vaddr(r, addr::PADLOCK, cx, cy);
            } else {
                self.draw_vaddr(r, icon, cx, cy + icon_y_off);
            }
            if self.anim_step >= 4 {
                self.draw_vaddr(r, label, cx, cy + 43);
            }
        }
    }

    /// Exact Instructions (`0x05`, `0x13fbc`) — 5 animated demo pages + 6th "About" page!
    fn render_instructions(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let total_pages = if self.inst_from_story { 5 } else { 6 };
        let white = r.pack_rgb(255, 255, 255);
        let navy = r.pack_rgb(24, 10, 80);
        let cyan = r.pack_rgb(2, 174, 255);
        let bcyan = r.pack_rgb(8, 255, 255);

        self.draw_vaddr(r, addr::MENU_HEADER_INSTRUCTION, 3, 3);
        let card_purple = r.pack_rgb(90, 40, 189);
        let card_shadow = r.pack_rgb(65, 26, 139);
        r.fill_round_rect(4, 43, 232, 314, 10, card_purple);
        r.fill_rect(10, 354, 220, 3, card_shadow);
        self.draw_vaddr(r, addr::INST_TITLE_BAR, HALF_W, 55);

        let titles = [
            "TAP",
            "CONSECUTIVE TAPS",
            "DRAG",
            "BONUS SCRATCH",
            "HP GAUGE",
            "ABOUT",
        ];
        r.draw_text_centered(HALF_W, 52, titles[self.inst_page.min(5)], navy, 1);

        if self.inst_page > 0 {
            self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 16, 54);
            self.draw_vaddr(r, addr::LEFT_ARROW, 16, 54);
        }
        if self.inst_page + 1 < total_pages {
            self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 224, 54);
            self.draw_vaddr(r, addr::RIGHT_ARROW, 224, 54);
        }

        match self.inst_page {
            0 => {
                // Page 0: Tap (`0x134f0`, `step = (frame / 5) % 5`)
                let step = (self.state_frame / 5) % 5;
                match step {
                    0 => {
                        let va = self.assets.tuney_flight_frames.get(18).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H + 89);
                        r.draw_circle(HALF_W, HALF_H + 89, 37, cyan);
                    }
                    1 | 2 => {
                        let va = self.assets.tuney_flight_frames.get(22).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H);
                        r.draw_circle(HALF_W, HALF_H, 36, bcyan);
                        r.draw_circle(HALF_W, HALF_H, 34, cyan);
                    }
                    _ => {
                        r.fill_circle(HALF_W, HALF_H - 89, 30, white);
                        let va = self.assets.tuney_flight_frames.get(26).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 89);
                        if step == 4 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W + 10, HALF_H - 89);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H - 119);
                        }
                    }
                }
            }
            1 => {
                // Page 1: Consecutive Taps (`0x136fe`, `step = (frame / 5) % 7`)
                let step = (self.state_frame / 5) % 7;
                match step {
                    0 => {
                        let va = self.assets.big_tuney_frames.get(2).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H + 89);
                        r.draw_circle(HALF_W, HALF_H + 89, 55, cyan);
                    }
                    1 | 2 => {
                        r.fill_circle(HALF_W, HALF_H + 30, 48, white);
                        let va = self.assets.big_tuney_frames.get(8).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H + 30);
                        if step == 2 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W + 12, HALF_H + 30);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H);
                        }
                    }
                    3 | 4 => {
                        r.fill_circle(HALF_W, HALF_H - 29, 40, white);
                        let va = self.assets.big_tuney_frames.get(17).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 29);
                        if step == 4 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W + 12, HALF_H - 29);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H - 59);
                        }
                    }
                    _ => {
                        r.fill_circle(HALF_W, HALF_H - 88, 30, white);
                        let va = self.assets.big_tuney_frames.get(26).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 88);
                        if step == 6 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W + 12, HALF_H - 88);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H - 118);
                        }
                    }
                }
            }
            2 => {
                // Page 2: Drag (`0x13874`, `step = (frame / 5) % 6`)
                let x0 = SCREEN_WIDTH as i32 / 4; // 60
                let y_top = HALF_H - 89; // 111
                if let Some(&va0) = self.assets.drag_staff_frames.first() {
                    self.draw_vaddr_flip(r, va0, x0 + 60, y_top + 60, 1);
                }
                if let Some(&va1) = self.assets.drag_staff_frames.get(1) {
                    self.draw_vaddr(r, va1, x0 + 60, y_top + 61);
                }
                if let Some(&ar) = self.assets.drag_arrow_frames.first() {
                    self.draw_vaddr(r, ar, x0 - 15, y_top);
                }
                let step = (self.state_frame / 5) % 6;
                match step {
                    0 => {
                        let va = self.assets.tuney_flight_frames.get(18).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, x0, HALF_H + 89);
                        r.draw_circle(x0, HALF_H + 89, 37, cyan);
                    }
                    1 => {
                        let va = self.assets.tuney_flight_frames.get(22).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, x0, HALF_H);
                        r.draw_circle(x0, HALF_H, 36, bcyan);
                    }
                    2 | 3 | 4 => {
                        if step >= 3 {
                            r.fill_circle(x0, y_top, 30, white);
                        }
                        let va = self.assets.tuney_flight_frames.get(26).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, x0, y_top);
                        if step == 4 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, x0 + 12, y_top);
                            self.draw_vaddr(r, addr::TAG_TAP, x0 - 20, y_top - 30);
                        }
                    }
                    _ => {
                        let dx = x0 + 60;
                        let dy = y_top + 60;
                        let blue = r.pack_rgb(0, 153, 255);
                        for rad in 43..=46 {
                            r.draw_circle(dx, dy, rad, blue);
                        }
                        self.draw_vaddr(r, addr::DRAG_SPIKY_TUNEY[1], dx, dy);
                        self.draw_vaddr(r, addr::STYLUS_ICON, dx + 14, dy);
                        self.draw_vaddr(r, addr::TAG_DRAG, dx - 16, dy - 30);
                    }
                }
            }
            3 => {
                // Page 3: Bonus Scratch (`0x13c1c`, `step = (frame / 5) % 5`)
                let step = (self.state_frame / 5) % 5;
                match step {
                    0 => {
                        let va = self.assets.scratch_pop_frames.first().copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H + 57);
                        r.draw_circle(HALF_W, HALF_H + 57, 37, cyan);
                    }
                    1 | 2 => {
                        r.fill_circle(HALF_W, HALF_H - 47, 30, white);
                        let va = self.assets.scratch_inflate_frames.get(7).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 47);
                        if step == 2 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W + 14, HALF_H - 47);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H - 77);
                        }
                    }
                    _ => {
                        r.fill_circle(HALF_W, HALF_H - 47, 30, white);
                        let fidx = (4 + (step as usize) * 3)
                            .min(self.assets.scratch_inflate_frames.len().saturating_sub(1));
                        let va = self.assets.scratch_inflate_frames.get(fidx).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 47);
                        self.draw_vaddr(r, addr::DRAG_ARROW_RED, HALF_W - 60, HALF_H - 47);
                        self.draw_vaddr_flip(r, addr::DRAG_ARROW_RED, HALF_W + 60, HALF_H - 47, 1);
                    }
                }
            }
            4 => {
                // Page 4: HP Gauge (`0x1348c -> 0x131ba`)
                let step = ((self.state_frame / 5) % 15).min(10);
                let hp = (400 - step * 40).max(0);
                let bars = ((hp * 25 / 400) * 2) / 3;
                self.draw_vaddr(r, addr::HP_DEMO_FRAME, HALF_W, 160);
                for i in 0..bars {
                    let bidx = ((i as usize) * self.assets.hp_bars_9.len() / 17)
                        .min(self.assets.hp_bars_9.len().saturating_sub(1));
                    let va = self.assets.hp_bars_9.get(bidx).copied().unwrap_or(addr::HP_BAR_SEGMENTS[0]);
                    self.draw_vaddr(r, va, 53 + i * 8, 166);
                }
                let mood_idx = if bars == 0 {
                    1
                } else if bars < 7 {
                    2
                } else {
                    3
                };
                if let Some(&mva) = self.assets.hp_demo_bars.get(mood_idx) {
                    self.draw_vaddr(r, mva, 152, 194);
                }
            }
            _ => {
                // Page 5: About (`0x13468`, draws all 6 stacked sprites `ABOUT_6[0..5]` at `(cx, cy)`)
                let about = self.assets.about_sprites.clone();
                for va in about {
                    self.draw_vaddr(r, va, HALF_W, HALF_H);
                }
            }
        }

        if self.inst_from_story && self.inst_page + 1 == total_pages {
            self.draw_vaddr(r, addr::MENU_PILL_ANIM[3], HALF_W, 378);
            r.draw_text_outlined(HALF_W, 371, "START", white, navy, 2);
        }
        r.draw_text_outlined(
            HALF_W,
            332,
            &format!("{}/{}", self.inst_page + 1, total_pages),
            white,
            navy,
            1,
        );
    }

    /// Exact Intro Orchestra + 9-Panel Comic (`0x12aea`).
    fn render_intro_cutscene(&mut self, r: &mut Renderer) {
        let phase = self.state_frame / 3;
        if phase < 65 {
            r.clear_rgb(0, 0, 24);
            self.draw_vaddr(r, addr::CUTSCENE_SKY, HALF_W, 0);
            self.draw_vaddr(r, addr::CUTSCENE_STAGE, HALF_W, 0);
            let orch = if ((self.state_frame / 4) & 1) == 0 {
                addr::CUTSCENE_ORCH_1
            } else {
                addr::CUTSCENE_ORCH_2
            };
            self.draw_vaddr(r, orch, 83, 174);
            self.draw_vaddr(r, addr::CUTSCENE_CONDUCTOR, HALF_W, 336);
            if phase >= 45 {
                let c_beam = r.pack_rgb(0, 255, 204);
                let c_core = r.pack_rgb(146, 240, 255);
                r.fill_rect(HALF_W - 6, 0, 12, 316, c_beam);
                r.fill_rect(HALF_W - 2, 0, 4, 316, c_core);
                let elec = addr::ELECTROCUTE_DEATH[(self.state_frame as usize) & 1];
                self.draw_vaddr(r, elec, HALF_W, 316);
            }
        } else if phase < 90 {
            // Comic Page 1: panels 0..=3 (`0x13000`)
            r.clear_rgb(0, 0, 0);
            let shown = (((phase - 65) / 4) + 1).clamp(1, 4) as usize;
            let panels = self.assets.intro_comic.clone();
            for i in 0..shown.min(panels.len()) {
                let (px, py) = INTRO_COMIC_POS[i];
                self.draw_vaddr(r, panels[i], px, py);
            }
        } else {
            // Comic Page 2: panels 4..=8 (`0x13096`)
            r.clear_rgb(0, 0, 0);
            let sub = phase - 90;
            let shown = ((sub / 4) + 1).clamp(1, 5) as usize;
            let panels = self.assets.intro_comic.clone();
            for k in 0..shown {
                let idx = 4 + k;
                if idx >= panels.len() {
                    break;
                }
                let (px, mut py) = INTRO_COMIC_POS[idx];
                if sub >= 16 {
                    let shift = ((sub - 16) * 3).min(15);
                    if idx == 7 {
                        py += shift;
                    } else if idx == 8 {
                        py -= shift;
                    }
                }
                self.draw_vaddr(r, panels[idx], px, py);
            }
        }
        self.draw_vaddr(r, addr::SKIP_LABEL, HALF_W, 383);
    }

    /// Exact Boss Warning Rotating Siren (`0x112f2`) + Boss Pre-Battle Comic (`0x0fec4`)!
    fn render_boss_intro(&mut self, r: &mut Renderer) {
        r.clear_rgb(0, 0, 0);
        if self.state_frame < 5 {
            // Exact 5-frame Boss Warning Rotating Siren at (120, 200) + WARNING at (120, 116)
            let s_idx = ((self.state_frame + 1) as usize) % 2;
            self.draw_vaddr(r, addr::BOSS_SIREN_FRAMES[s_idx], HALF_W, HALF_H);
            self.draw_vaddr(r, addr::BOSS_WARNING_TEXT, HALF_W, 116);
        } else {
            // Exact Comic-Panel Boss Reveal (`[5, 4, 4, 4]` panels, 1 per 7 frames)
            let world = self.songs[self.selected_song].world.min(3);
            let count = BOSS_COMIC_COUNTS[world];
            let start = BOSS_COMIC_STARTS[world];
            let shown = (((self.state_frame - 5) / 7) as usize).min(count);
            let panels = self.assets.boss_comic_all.clone();
            for k in 0..shown {
                let idx = start + k;
                if let Some(&va) = panels.get(idx) {
                    let (px, py) = BOSS_COMIC_POS[idx];
                    self.draw_vaddr(r, va, px, py);
                }
            }
            if ((self.state_frame - 5) / 7) as usize > count {
                self.draw_vaddr(r, addr::START_PILL_BG, HALF_W, 368);
                self.draw_vaddr(r, addr::START_PILL_LABEL, HALF_W, 368);
            } else {
                self.draw_vaddr(r, addr::SKIP_LABEL, HALF_W, 383);
            }
        }
    }

    /// Grand Ending Orchestra + 15-Line Credits (`0x11d66`) & World Unlock Cutscenes.
    fn render_world_unlock_cutscene(&mut self, r: &mut Renderer) {
        let yellow = r.pack_rgb(255, 235, 60);
        let white = r.pack_rgb(255, 255, 255);
        let navy = r.pack_rgb(24, 10, 75);
        let pulse = ((self.state_frame / 4) as usize) & 1;

        if self.unlock_cutscene_world == 4 {
            r.clear_rgb(0, 0, 24);
            self.draw_vaddr(r, addr::CUTSCENE_SKY, HALF_W, 0);
            self.draw_vaddr(r, addr::CUTSCENE_STAGE, HALF_W, 0);
            let orch = if pulse == 0 {
                addr::CUTSCENE_ORCH_1
            } else {
                addr::CUTSCENE_ORCH_2
            };
            self.draw_vaddr(r, orch, 83, 174);
            self.draw_vaddr(r, addr::CUTSCENE_CONDUCTOR, HALF_W, 336);
            // Scrolling 15-line credits (`RO_0x1cb40`)
            let scroll = self.state_frame * 2;
            for (i, line) in CREDITS_LINES.iter().enumerate() {
                if line.is_empty() {
                    continue;
                }
                let cy = 360 + (i as i32) * 18 - scroll;
                if (-12..=380).contains(&cy) {
                    let col = if i % 3 == 0 || i >= 13 { yellow } else { white };
                    r.draw_text_outlined(HALF_W, cy, line, col, navy, 1);
                }
            }
            self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], SCREEN_WIDTH as i32 - 17, 383);
            self.draw_vaddr(r, addr::BACK_ARROW, SCREEN_WIDTH as i32 - 17, 383);
        } else {
            self.render_pink_stage_bg(r);
            self.draw_vaddr(r, addr::MENU_BG, HALF_W, 0);
            let shake = if pulse == 0 { -3 } else { 3 };
            match self.unlock_cutscene_world {
                1 => self.draw_vaddr(r, addr::FLOWERCULA_CRY, 120 + shake, 390),
                2 => self.draw_vaddr(r, addr::KONGGA_HURT, 12 + shake, 60),
                _ => self.draw_vaddr(r, addr::INVADER_HEAD_WRECKED, 120 + shake, 610),
            }
            self.draw_vaddr(r, addr::LABEL_WORLD_OPENED, HALF_W, 245);
            let world_name = match self.unlock_cutscene_world {
                1 => "WORLD 2: JUNGLE",
                2 => "WORLD 3: FUTURE CITY",
                _ => "FINAL WORLD: DARK MOON",
            };
            r.draw_text_outlined(HALF_W, 276, world_name, yellow, navy, 1);
            self.draw_vaddr(r, addr::RESULT_HAPPY_TUNEY[pulse], HALF_W, 326);
            self.draw_vaddr(r, addr::SKIP_LABEL, HALF_W, 383);
        }
    }

    fn render_world_map(&mut self, r: &mut Renderer) {
        self.render_pink_stage_bg(r);
        self.draw_vaddr(r, addr::MENU_BG, HALF_W, 0);
        self.draw_vaddr(r, addr::MENU_HEADER_STORY, 3, 3);

        self.draw_vaddr(r, addr::WORLD_MAP_OCEAN, HALF_W, 400);
        for &island in &addr::WORLD_MAP_ISLANDS {
            self.draw_vaddr(r, island, HALF_W, 400);
        }

        let song = self.songs[self.selected_song];
        let (tx, ty) = WORLD_TUNEY_POS[song.world.min(3)];
        let bob = if ((self.state_frame / 4) & 1) == 0 { 0 } else { -4 };
        self.draw_vaddr(r, addr::CROWD_TUNEY_BACK, tx, ty + bob);

        // Exact Story World Map Checkmark START button at bottom-right (`(223, 383)`)
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 223, 383);
        self.draw_vaddr(r, addr::CHECK_ICON, 223, 383);
    }

    /// Draw exact `76x76` clipped thumbnail (`0x12802`, `RO_0x1ce28`) at `(cx-38..cx+38, thumb_y..thumb_y+76)`.
    fn render_song_thumbnail(&mut self, r: &mut Renderer, song_idx: usize, locked: bool) {
        let frame_purple = r.pack_rgb(117, 58, 222);
        r.fill_round_rect(HALF_W - 45, 77, 90, 90, 5, frame_purple);
        r.clip = ClipRect {
            x0: HALF_W - 38,
            y0: 84,
            x1: HALF_W + 38,
            y1: 160,
        };
        if locked {
            r.reset_clip();
            self.draw_vaddr(r, addr::PADLOCK, HALF_W, 122);
            return;
        }
        let va = if song_idx == 9 {
            self.assets.tunnel_bgs.first().copied().unwrap_or(0)
        } else {
            let bg_idx = (song_idx - song_idx / 3 - usize::from(song_idx % 3 == 2)) % 6;
            self.assets.level_bgs.get(bg_idx).copied().unwrap_or(0)
        };
        let (dx, dy) = addr::THUMB_CROP_OFFSETS[song_idx.min(9)];
        self.draw_vaddr(r, va, 22 + dx, 84 + dy);
        r.reset_clip();
    }

    /// Exact Song Select (`0x0f`, `0x125e6`): slide anim, 76x76 RO_0x1ce28 thumbnail, FreePlay locks!
    fn render_song_select(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);
        let navy = r.pack_rgb(30, 15, 90);
        let name_fg = r.pack_rgb(255, 227, 0);
        let name_sh = r.pack_rgb(132, 65, 0);

        let header = match self.play_mode {
            PlayMode::DjMode => addr::MENU_HEADER_DJ,
            PlayMode::Crazy => addr::MENU_HEADER_CRAZY,
            PlayMode::FreePlay => addr::MENU_HEADER_FREEPLAY,
            PlayMode::Story => addr::MENU_HEADER_STORY,
        };
        self.draw_vaddr(r, header, 3, 3);

        // Slide animation (`0x126b8`: 2 transitioning 156x156 cards)
        if self.slide_timer > 0 {
            self.draw_gloss_card(r, -54, HALF_H - 93, 156, 156);
            self.draw_gloss_card(r, 138, HALF_H - 93, 156, 156);
            return;
        }

        // Side peek cards + main 196x228 card (`0x12732`)
        self.draw_gloss_card(r, -76, 131, 104, 104);
        self.draw_gloss_card(r, 212, 131, 104, 104);
        self.draw_gloss_card(r, 22, 56, 196, 228);

        let song_idx = self.selected_song.min(9);
        let locked = self
            .save
            .is_song_locked(self.play_mode, self.selected_diff as usize, song_idx);
        self.render_song_thumbnail(r, song_idx, locked);

        let (disp_idx, disp_total) = if self.play_mode == PlayMode::DjMode {
            let pos = DJ_SONGS.iter().position(|&s| s == song_idx).unwrap_or(0);
            (pos + 1, 6)
        } else {
            (song_idx + 1, 10)
        };
        r.draw_text_outlined(144, 152, &format!("{}/{}", disp_idx, disp_total), white, navy, 1);

        // Song name with exact shadow (`RGB(0,51,0)`) + foreground (`RGB(0,129,0)`)
        let title = SONG_TITLES[song_idx];
        r.draw_text_centered(HALF_W - 1, 171, title, name_sh, 1);
        r.draw_text_centered(HALF_W + 1, 173, title, name_sh, 1);
        r.draw_text_centered(HALF_W, 172, title, name_fg, 1);

        let rec = self
            .save
            .record(self.play_mode, self.selected_diff as usize, song_idx);
        let rank_idx = if rec.high_score == 0 {
            6
        } else {
            (rec.rank as usize).min(6)
        };
        self.draw_vaddr(r, addr::LABEL_RANK, 41, 191);
        if let Some(&rspr) = self.assets.rank_mini.get(rank_idx) {
            self.draw_vaddr(r, rspr, 180, 190);
        }
        self.draw_vaddr(r, addr::LABEL_SCORE, 41, 218);
        self.draw_right_aligned_digits(r, rec.high_score, 199, 220);

        // Left / Right arrows
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 22, 182);
        self.draw_vaddr(r, addr::LEFT_ARROW, 22, 182);
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 218, 182);
        self.draw_vaddr(r, addr::RIGHT_ARROW, 218, 182);

        if !locked {
            self.draw_vaddr(r, addr::START_PILL_BG, HALF_W, 343);
            self.draw_vaddr(r, addr::START_PILL_LABEL, HALF_W, 343);
        }
    }

    /// Exact menu number renderer (`0x826a`): italic 16x18 white digit font (`SCORE_FONT_30[20..30]`), 12px advance,
    /// right-aligned. `y` is the top of the 13-row digit band.
    fn draw_right_aligned_digits(&mut self, r: &mut Renderer, value: u32, right: i32, y: i32) {
        let s = value.to_string();
        let mut x = right - 4;
        for b in s.bytes().rev() {
            let d = (b - b'0') as usize;
            let va = self.assets.score_font_30.get(20 + d).copied().unwrap_or(0);
            if let Some(spr) = self.assets.sprite(va) {
                r.draw_sprite(spr, x, y - 3);
            }
            x -= 12;
        }
    }

    /// Exact JukeBox (`0x11`, `0x14202`) with thumbnail + progress bar + equalizer!
    fn render_jukebox(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);
        let yellow = r.pack_rgb(255, 220, 40);
        let eq_purple = r.pack_rgb(99, 40, 206);
        let navy = r.pack_rgb(30, 15, 90);

        self.draw_vaddr(r, addr::MENU_HEADER_JUKEBOX, 3, 3);
        if self.slide_timer > 0 {
            self.draw_gloss_card(r, -54, HALF_H - 93, 156, 156);
            self.draw_gloss_card(r, 138, HALF_H - 93, 156, 156);
            return;
        }
        self.draw_gloss_card(r, 22, 56, 196, 228);

        let idx = self.jukebox_idx.min(9);
        self.render_song_thumbnail(r, idx, false);
        r.draw_text_outlined(144, 152, &format!("{}/10", idx + 1), white, navy, 1);
        r.draw_text_centered(HALF_W, 172, SONG_TITLES[idx], yellow, 1);

        // Equalizer panel (`0x14500..0x147d0`): rounded `(99,40,206)` box at y191..254.
        r.fill_round_rect(38, 191, 164, 64, 6, eq_purple);
        for col in 0..10i32 {
            let phase = (self.state_frame as f64) * 0.45 + (col as f64) * 0.7;
            let bar_h = if self.jukebox_playing {
                1 + ((phase.sin().abs() * 7.0) as i32)
            } else {
                1
            };
            let x = 51 + col * 14;
            for b in 0..bar_h {
                let y = 247 - b * 5;
                let spr = if b == bar_h - 1 {
                    addr::EQ_BAR_WHITE
                } else {
                    addr::EQ_BAR_YELLOW
                };
                self.draw_vaddr(r, spr, x, y);
            }
        }

        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 63, 306);
        self.draw_vaddr(r, addr::PREV_TRACK_ICON, 63, 306);
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 177, 306);
        self.draw_vaddr(r, addr::NEXT_TRACK_ICON, 177, 306);
        self.draw_vaddr(r, addr::BIG_CIRCLE_BTN, HALF_W, 322);
        self.draw_vaddr(
            r,
            if self.jukebox_playing {
                addr::PAUSE_BARS_ICON
            } else {
                addr::PLAY_TRIANGLE_ICON
            },
            HALF_W,
            322,
        );
    }

    /// Exact Settings (`0x04`, `0x15150`) using authentic Com2uS ON/OFF sprites, slider track & orb knob!
    fn render_settings(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let gloss = r.pack_rgb(206, 174, 255);
        let navy = r.pack_rgb(36, 12, 96);

        self.draw_vaddr(r, addr::MENU_HEADER_SETTINGS, 3, 3);
        let bars = self.assets.settings_bars.clone();
        let knob_va = self.assets.btn_bg_40.get(23).copied().unwrap_or(0);

        // Rows stack from y=74: a selected row is 76px tall (236 wide, x=2), an unselected
        // row advances 67px (226 wide, x=7). Matches oracle sel=1 tops (74, 150, 217).
        let sel = self.settings_sel_row;
        let mut top = 74;
        let mut y1 = 74;
        let mut y2 = 150;
        let mut y3 = 217;
        for i in 1..=3 {
            let t = top;
            if i == sel {
                self.draw_settings_row_sel(r, 2, t, 236, 76);
                top += 76;
            } else {
                self.draw_settings_row_unsel(r, 7, t, 226);
                top += 67;
            }
            match i {
                1 => y1 = t,
                2 => y2 = t,
                _ => y3 = t,
            }
        }

        // Row 1: Vibration
        let vib_label = if sel == 1 { addr::LABEL_VIBRATION_SEL } else { addr::LABEL_VIBRATION };
        self.draw_vaddr(r, vib_label, 12, y1 + 9);
        let on_spr = bars.get(if self.save.vibration { 3 } else { 4 }).copied().unwrap_or(0);
        let off_spr = bars.get(if !self.save.vibration { 5 } else { 6 }).copied().unwrap_or(0);
        self.draw_vaddr(r, on_spr, 38, y1 + 33);
        self.draw_vaddr(r, off_spr, 142, y1 + 33);

        // Row 2: Note Sync
        let note_label = if sel == 2 { addr::LABEL_NOTE_SYNC_SEL } else { addr::LABEL_NOTE_SYNC };
        self.draw_vaddr(r, note_label, 12, y2 + 2);
        if let Some(&bar_va) = bars.first() {
            self.draw_vaddr(r, bar_va, 12, y2 + 25);
        }
        let kx2 = 21 + (self.save.note_sync_idx.min(4) as i32) * 49;
        self.draw_vaddr(r, knob_va, kx2, y2 + 35);
        for (i, lbl) in ["-2", "-1", "0", "+1", "+2"].iter().enumerate() {
            r.draw_text_outlined(21 + (i as i32) * 49, y2 + 53, lbl, gloss, navy, 1);
        }

        // Row 3: Sound Sync
        let sound_label = if sel == 3 { addr::LABEL_SOUND_SYNC_SEL } else { addr::LABEL_SOUND_SYNC };
        self.draw_vaddr(r, sound_label, 12, y3 + 4);
        if let Some(&bar_va) = bars.first() {
            self.draw_vaddr(r, bar_va, 12, y3 + 27);
        }
        let kx3 = 21 + (self.save.sound_sync_idx.min(4) as i32) * 49;
        self.draw_vaddr(r, knob_va, kx3, y3 + 37);
        for (i, lbl) in ["-400", "-200", "0", "+200", "+400"].iter().enumerate() {
            r.draw_text_outlined(21 + (i as i32) * 49, y3 + 53, lbl, gloss, navy, 1);
        }
    }

    /// High Scores Step 1: Mode Select (`0x07`).
    fn render_hs_mode(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_HIGHSCORE, 3, 3);
        let items = [
            (60, 140, addr::ICON_FREEPLAY, addr::LABEL_FREEPLAY),
            (180, 140, addr::ICON_DJ, addr::LABEL_DJ),
            (120, 260, addr::ICON_CRAZY, addr::LABEL_CRAZY),
        ];
        for (cx, cy, icon, label) in items {
            self.draw_vaddr(r, addr::CIRCLE_BTN, cx, cy);
            self.draw_vaddr(r, icon, cx, cy);
            self.draw_vaddr(r, label, cx, cy + 43);
        }
    }

    /// High Scores Step 2: Difficulty Select (`0x08`).
    fn render_hs_diff(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_HIGHSCORE, 3, 3);
        let items = [
            (60, 140, addr::ICON_EASY, addr::LABEL_EASY),
            (180, 140, addr::ICON_NORMAL, addr::LABEL_NORMAL),
            (120, 260, addr::ICON_CRAZY, addr::LABEL_HARD),
        ];
        for (cx, cy, icon, label) in items {
            self.draw_vaddr(r, addr::CIRCLE_BTN, cx, cy);
            self.draw_vaddr(r, icon, cx, cy);
            self.draw_vaddr(r, label, cx, cy + 43);
        }
    }

    /// High Scores Step 3: Carousel Card with Full Breakdown (`0x06`, `0x1559c`).
    fn render_high_score(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);
        let yellow = r.pack_rgb(255, 235, 60);
        let navy = r.pack_rgb(30, 15, 90);

        self.draw_vaddr(r, addr::MENU_HEADER_HIGHSCORE, 3, 3);
        if self.slide_timer > 0 {
            self.draw_gloss_card(r, -54, HALF_H - 93, 156, 156);
            self.draw_gloss_card(r, 138, HALF_H - 93, 156, 156);
            return;
        }
        self.draw_gloss_card(r, -76, 131, 104, 104);
        self.draw_gloss_card(r, 212, 131, 104, 104);
        self.draw_gloss_card(r, 23, 45, 195, 310);

        let song_idx = self.hs_song.min(9);
        self.render_song_thumbnail(r, song_idx, false);
        r.draw_text_outlined(HALF_W, 170, SONG_TITLES[song_idx], yellow, navy, 1);

        let rec = self
            .save
            .record(self.hs_mode, self.hs_diff as usize, song_idx);
        let rank_idx = if rec.high_score == 0 {
            6
        } else {
            (rec.rank as usize).min(6)
        };
        self.draw_vaddr(r, addr::LABEL_RANK, 41, 192);
        if let Some(&rspr) = self.assets.rank_mini.get(rank_idx) {
            self.draw_vaddr(r, rspr, 180, 191);
        }
        self.draw_vaddr(r, addr::LABEL_SCORE, 41, 216);
        self.draw_right_aligned_digits(r, rec.high_score, 199, 218);

        self.draw_vaddr(r, addr::LABEL_PERFECT, 41, 246);
        self.draw_right_aligned_digits(r, rec.stat1, 199, 248);

        self.draw_vaddr(r, addr::LABEL_GOOD, 41, 272);
        self.draw_right_aligned_digits(r, rec.stat0, 199, 274);

        self.draw_vaddr(r, addr::LABEL_COMBO, 41, 298);
        self.draw_right_aligned_digits(r, rec.stat2, 199, 300);

        self.draw_vaddr(r, addr::LABEL_MAX_COMBO, 41, 324);
        self.draw_right_aligned_digits(r, rec.stat3, 199, 326);

        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 22, 182);
        self.draw_vaddr(r, addr::LEFT_ARROW, 22, 182);
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 218, 182);
        self.draw_vaddr(r, addr::RIGHT_ARROW, 218, 182);
        let _ = white;
    }

    fn render_gameplay_and_pause(&mut self, r: &mut Renderer) {
        if let Some(sess) = &self.session {
            sess.render(r, &mut self.assets);
            if sess.paused {
                // Exact Pause Overlay (`0x0b`, `0x17a48`: PAUSE header + 4 buttons)
                let white = r.pack_rgb(255, 255, 255);
                let navy = r.pack_rgb(24, 10, 80);
                self.draw_vaddr(r, addr::PAUSE_HEADER, HALF_W, 106);
                let labels = ["RESUME", "INSTRUCTION", "SETTINGS", "MAIN MENU"];
                for (i, lbl) in labels.iter().enumerate() {
                    let cy = 150 + (i as i32) * 40;
                    self.draw_vaddr(r, addr::MENU_PILL_ANIM[3], HALF_W, cy);
                    r.draw_text_outlined(HALF_W, cy - 4, lbl, white, navy, 1);
                }
            }
        }
    }

    /// Exact Result (`0x0a/2`, `0xed32`) & Game Over (`0x0a/3`, `0xa6e2`)!
    fn render_result(&mut self, r: &mut Renderer) {
        let Some(res) = self.last_result else {
            return;
        };
        let white = r.pack_rgb(255, 255, 255);
        let navy = r.pack_rgb(24, 10, 80);

        if !res.cleared {
            // Exact Game Over (`0xa6e2..0xab60`)
            if self.state_frame < 4 {
                if let Some(sess) = &self.session {
                    sess.render(r, &mut self.assets);
                }
                let k = (4 - self.state_frame).max(1);
                let bar_h = (SCREEN_HEIGHT as i32) / (k * k);
                let black = r.pack_rgb(0, 0, 0);
                r.fill_rect(0, 0, SCREEN_WIDTH as i32, bar_h, black);
                r.fill_rect(
                    0,
                    SCREEN_HEIGHT as i32 - bar_h,
                    SCREEN_WIDTH as i32,
                    bar_h,
                    black,
                );
                return;
            }
            r.clear_rgb(0, 0, 0);
            let go = self.assets.gameover_sprites.clone();
            let spot_idx = if self.state_frame == 6 { 2 } else { 3 };
            if let Some(&sp) = go.get(spot_idx) {
                self.draw_vaddr_flip(r, sp, HALF_W, 230, 0);
                self.draw_vaddr_flip(r, sp, HALF_W, 230, 1);
            }
            if let Some(&cont) = go.get(9) {
                self.draw_vaddr(r, cont, HALF_W, 310);
            }
            let cry_idx = 5 + ((self.state_frame as usize) & 1);
            if let Some(&cry) = go.get(cry_idx) {
                self.draw_vaddr(r, cry, HALF_W, 220);
            }
            let off = if self.state_frame < 8 {
                GAMEOVER_BOUNCE[(self.state_frame - 4).clamp(0, 3) as usize]
            } else {
                (self.state_frame & 1) * 4
            };
            self.draw_vaddr(r, addr::GAME_OVER_LEFT, HALF_W, 100 - off);
            self.draw_vaddr(r, addr::GAME_OVER_RIGHT, HALF_W, 100 + off);

            // Flanking purple music notes (`#8` left, `#7` right).
            if let Some(&note) = go.get(8) {
                self.draw_vaddr(r, note, 78, 212);
            }
            if let Some(&note) = go.get(7) {
                self.draw_vaddr(r, note, 162, 212);
            }

            // YES (left) & NO (right) on narrow glossy pills (`0x18e48`).
            self.draw_vaddr(r, addr::GAMEOVER_PILL, 43, 333);
            self.draw_vaddr(r, addr::UI_TEXT_YES, 43, 333);
            self.draw_vaddr(r, addr::GAMEOVER_PILL, 197, 333);
            self.draw_vaddr(r, addr::UI_TEXT_NO, 197, 333);
            return;
        }

        // Stage Clear (`0xed32`): 24-frame happy celebration, then Result Card + animated Accuracy!
        self.render_pink_stage_bg(r);
        self.draw_vaddr(r, addr::MENU_BG, HALF_W, 0);
        let pulse = ((self.state_frame / 4) as usize) & 1;

        if self.state_frame < 24 {
            self.draw_vaddr(r, addr::RESULT_HAPPY_TUNEY[pulse], HALF_W, 240);
            return;
        }

        let sub = self.state_frame - 24;
        let bounce_y = match sub {
            17 => 5,
            18 => -10,
            _ => 0,
        };
        let box_y = 56 + bounce_y;
        self.draw_gloss_card(r, 12, box_y, 216, 266);
        if let Some(&hdr) = self.assets.pause_hdrs.first() {
            self.draw_vaddr(r, hdr, HALF_W, box_y + 3);
        }

        // Rows 0..3 (`Perfect`, `Good`, `Combo`, `Max Combo`)
        self.draw_vaddr(r, addr::LABEL_GOOD, 26, box_y + 40);
        self.draw_right_aligned_digits(r, res.great_good, 214, box_y + 42);

        self.draw_vaddr(r, addr::LABEL_PERFECT, 26, box_y + 66);
        self.draw_right_aligned_digits(r, res.perfect, 214, box_y + 68);

        self.draw_vaddr(r, addr::LABEL_COMBO, 26, box_y + 92);
        self.draw_right_aligned_digits(r, res.total_hit_combo_pts, 214, box_y + 94);

        self.draw_vaddr(r, addr::LABEL_MAX_COMBO, 26, box_y + 118);
        self.draw_right_aligned_digits(r, res.max_combo, 214, box_y + 120);

        // White divider (`209x3`)
        r.fill_rect(16, box_y + 144, 209, 3, white);

        // Score
        self.draw_vaddr(r, addr::LABEL_SCORE, 26, box_y + 158);
        self.draw_right_aligned_digits(r, res.score, 214, box_y + 160);

        // Animated Accuracy % count-up (`sub = 6..15`)
        let shown_acc = if sub < 6 {
            0
        } else {
            (res.accuracy_pct * ((sub.min(15) - 5) as u32)) / 10
        };
        r.draw_text(26, box_y + 190, "ACCURACY", white, 1);
        r.draw_text_outlined(
            188,
            box_y + 188,
            &format!("{}%", shown_acc),
            r.pack_rgb(255, 235, 60),
            navy,
            2,
        );

        // Big Rank Stamp at `sub >= 15`
        if sub >= 15 {
            self.draw_vaddr(r, addr::LABEL_RANK, 72, box_y + 236);
            if let Some(&rspr) = self.assets.rank_big.get((res.rank as usize).min(6)) {
                let blend = if sub == 15 {
                    BlendMode::Src50Dst50
                } else {
                    BlendMode::Opaque
                };
                if let Some(spr) = self.assets.sprite(rspr) {
                    r.draw_image_ex(spr, 168, box_y + 236, 0, blend, false);
                }
            }
            // Bottom buttons: left = Continue / Song Select, right = Restart.
            // Narrow glossy pills (as Game Over / START) so the two never overlap.
            self.draw_vaddr(r, addr::GAMEOVER_PILL, 60, 368);
            self.draw_vaddr(r, addr::LABEL_CONTINUE, 60, 368);
            self.draw_vaddr(r, addr::GAMEOVER_PILL, 180, 368);
            self.draw_vaddr(r, addr::LABEL_RESTART, 180, 368);
        }
    }
}
