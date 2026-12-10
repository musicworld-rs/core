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
use crate::boss::{is_boss_song, BossController};
use crate::boss_demo::BOSS_DEMOS;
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

/// Native game & menu logic tick (`50 ms` = `20 Hz`).
/// On the original LG GS290 phone, the OS timer requests `10 ms` as an "as fast as
/// possible" wake-up, while the ARM9 software renderer + LCD naturally pace every
/// state (gameplay, menus, comics, cutscenes, instructions) at `~20 Hz` (`50 ms/tick`).
const MENU_TICK_MS: f64 = 50.0;
/// `[menu+0x2c]` value for the back button (always the screen's last button in the real game).
const MENU_BACK: i32 = 99;
/// Label-only menu button (`0xa524`/`0xa606`: 60 x 30), e.g. the cutscenes' `skip` and `START`.
const BTN_LABEL_ONLY: u32 = 8;
/// Cutscene `skip`/`START` button centre: `400 - 30 / 2 - 2` (`0x16436`).
const INTRO_BTN_Y: i32 = 383;
/// `START`, set up in place of `skip`, sits one pixel higher: its y uses the short-pill height
/// (`400 - 33 / 2 - 2`, `0x18ae6` / `0x18d16`).
const START_BTN_Y: i32 = 382;
/// Menu button types (`[button+0x00]`, rows of `BTN_BG_TABLE`).
const BTN_LONG_PILL: u32 = 1;
const BTN_MEDIUM_PILL: u32 = 2;
const BTN_BUBBLE: u32 = 4;
const BTN_BACK: u32 = 5;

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

#[derive(Debug, Clone, Copy)]
struct BossDefeatExplosion {
    x: i32,
    y: i32,
    age: i32,
}

/// Exact `0x17962..0x17a26` + `0x0ed5a..0x0ee9e` Boss Defeat spectacle state:
/// defeated boss sinking on the animated Hyperspace Tunnel with 7 looping staggered
/// fireballs (`obj_type = 0x1e`), billowing bottom smoke (`0x013c6578`), sliding HUD,
/// and springy Result Card zoom-in.
#[derive(Debug, Clone)]
struct BossDefeatAnim {
    song_idx: usize,
    boss: BossController,
    explosions: [BossDefeatExplosion; 7],
    rng_state: u32,
}

impl BossDefeatAnim {
    fn next_rand(rng: &mut u32, lo: i32, hi: i32) -> i32 {
        *rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let span = (hi - lo + 1).max(1) as u32;
        lo + (((*rng >> 16) % span) as i32)
    }

    /// Exact `0x17980..0x179ea` & `0x0ea26..0x0ea88` explosion coordinate generator.
    fn spawn_pos(song_idx: usize, boss: &BossController, rng: &mut u32) -> (i32, i32) {
        if song_idx == 5 {
            // Kongga: x = boss.x + Rand(20, 180), y = boss.y + Rand(0, 200)
            let x = boss.x + Self::next_rand(rng, 20, 180);
            let y = boss.y + Self::next_rand(rng, 0, 200);
            (x, y)
        } else {
            // Flowercula (2), Space Invader (8), Prince Shutter (9):
            // x = boss.x + Rand(10 - 120, 120 - 10)
            // y = boss.y - (400 * 2) / 3 + Rand(0, 200)  (Invader: -= 200)
            let x = boss.x + Self::next_rand(rng, 10 - HALF_W, HALF_W - 10);
            let mut y = boss.y - ((SCREEN_HEIGHT as i32) * 2) / 3 + Self::next_rand(rng, 0, HALF_H);
            if song_idx == 8 {
                y -= 200;
            }
            (x, y)
        }
    }

    fn new(song_idx: usize, mut boss: BossController) -> Self {
        // Exact `0x0ed5e`: SetBossState(0) so defeated boss renders Phase 3 idle sprites.
        boss.n_state = 0;
        boss.frame_cnt = 0;
        boss.sub_var2 = 0;
        let mut rng_state = 0x9E37_79B9u32 ^ ((song_idx as u32).wrapping_mul(0x85EB_CA6B));
        let mut explosions = [BossDefeatExplosion { x: 0, y: 0, age: 0 }; 7];
        for (i, slot) in explosions.iter_mut().enumerate() {
            let (x, y) = Self::spawn_pos(song_idx, &boss, &mut rng_state);
            // Exact `0x17a00..0x17a1a`: initial staggered age = min(4, i) -> 0, 1, 2, 3, 4, 4, 4.
            *slot = BossDefeatExplosion {
                x,
                y,
                age: (i as i32).min(4),
            };
        }
        Self {
            song_idx,
            boss,
            explosions,
            rng_state,
        }
    }

    /// Exact `0x0ed5e..0x0edba` + `0x0ea18..0x0ea9c` per-tick update (20 Hz).
    fn step(&mut self, state_frame: i32) {
        self.boss.n_state = 0;
        self.boss.frame_cnt = (self.boss.frame_cnt + 1) % 65_500;
        // Exact `0x0ed64..0x0ed74`: boss sinks downward by `state_frame / 5` every frame.
        if self.boss.y < 900 {
            self.boss.y += state_frame / 5;
        }
        // Exact `0x0ea18..0x0ea9c`: explosions loop with duration = 10 (`0x0de40 -> 0x0e354`)
        // during frames 0..21.
        if state_frame < 22 {
            for slot in &mut self.explosions {
                if slot.age > 10 {
                    let (x, y) = Self::spawn_pos(self.song_idx, &self.boss, &mut self.rng_state);
                    slot.x = x;
                    slot.y = y;
                    slot.age = 0;
                } else {
                    slot.age += 1;
                }
            }
        }
    }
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
    anim_step: i32, // 0..4 intro, 4 idle, 5..8 exit (`0x19da6`)
    /// Button pressed to start the exit animation (`[menu+0x2c]`); `MENU_BACK` for the back button.
    menu_pressed: Option<i32>,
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
    /// True when `WorldMap` was just entered after clearing a world boss (`2->3`, `5->6`, `8->9`, `9->10`)
    /// so `0x112f2` plays the full dark-overlay fade-out + sparkle burst + Tuney march animation.
    world_map_play_unlock_anim: bool,
    jukebox_idx: usize,
    jukebox_playing: bool,
    jukebox_elapsed_ms: f64,
    session: Option<GameplaySession>,
    last_result: Option<StageResult>,
    boss_defeat: Option<BossDefeatAnim>,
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
            .map(SaveData::load_file)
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
            menu_pressed: None,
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
            world_map_play_unlock_anim: false,
            jukebox_idx: 0,
            jukebox_playing: false,
            jukebox_elapsed_ms: 0.0,
            session: None,
            last_result: None,
            boss_defeat: None,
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

    /// Back to the pause menu from Instructions or Settings: like entering the Pause state
    /// (`0x0b`, `0x17a42`), its buttons are set up again and grow in.
    fn reopen_pause_menu(&mut self) {
        self.state = GameState::Gameplay;
        self.anim_step = 0;
        self.menu_pressed = None;
    }

    pub fn toggle_pause(&mut self) {
        if self.state == GameState::Gameplay {
            if let Some(sess) = &mut self.session {
                sess.paused = !sess.paused;
                if sess.paused {
                    // Entering Pause sets up its four buttons (`0x17a42`): they grow in.
                    self.anim_step = 0;
                    self.menu_pressed = None;
                }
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
        self.menu_pressed = None;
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
            GameState::HighScore
                if self.hs_mode == PlayMode::DjMode && !DJ_SONGS.contains(&self.hs_song) =>
            {
                self.hs_song = 0;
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
        self.boss_defeat = None;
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
        // Exact menu button animation (`0x19da6`): every even frame the step counts 0 -> 4 on entry
        // (4 = idle). A tap sets 5 and it keeps counting: the select/back sound plays at 6, and once
        // it passes 8 the screen's exit handler runs (`0x19e1a`).
        if (self.state_frame & 1) == 0 {
            if self.anim_step < 4 {
                self.anim_step += 1;
            } else if self.anim_step > 4 && self.menu_pressed.is_some() {
                self.anim_step += 1;
                if self.anim_step == 6 {
                    // The result screen keeps its own sounds: Story EXIT backs out, the rest select.
                    let back = if self.state == GameState::Gameplay {
                        false // Pause (`0x19e4e`): every button selects
                    } else if self.state == GameState::Result {
                        self.play_mode == PlayMode::Story && self.menu_pressed == Some(0)
                    } else {
                        self.menu_pressed == Some(MENU_BACK)
                    };
                    let sfx = if back {
                        WavSfx::MenuBack
                    } else {
                        WavSfx::MenuSelect
                    };
                    self.audio_queue.push(AudioCommand::PlayWav(sfx));
                }
                if self.anim_step > 8 {
                    self.finish_menu_exit();
                    return;
                }
            }
        }

        match self.state {
            GameState::Splash => {
                // Exact 0x189f6: frame > 45 -> Title
                if self.state_frame > 45 {
                    self.enter_state(GameState::Title);
                }
            }
            GameState::IntroCutscene => {
                // `0x12aea`: the fanfare starts with the orchestra (p == 21), the attack music with
                // the beam (first frame of p 52), and each comic panel lands with a bang.
                let f = self.state_frame;
                let phase = f / 3;
                if phase == 25 && f % 3 == 0 {
                    self.audio_queue.push(AudioCommand::PlayMidi {
                        track: MidiTrack::IntroFanfare,
                        looping: false,
                    });
                }
                if f == 56 * 3 {
                    self.audio_queue.push(AudioCommand::PlayMidi {
                        track: MidiTrack::IntroAttack,
                        looping: false,
                    });
                }
                let panel_beat = (65..81).contains(&phase) || (90..106).contains(&phase);
                if panel_beat && f % 12 == 10 {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::CutsceneBang));
                }
            }
            GameState::BossIntro => {
                // `0x0fec4`: while panels are still coming out, a bang every 20 frames from 16
                // (`(frame - 36) % 20 == 0`, signed), i.e. frames 16 and 36.
                let f = self.state_frame;
                let world = self.songs[self.selected_song].world.min(3);
                let shown = (f - 5) / 7;
                if f >= 5
                    && (1..=BOSS_COMIC_COUNTS[world] as i32).contains(&shown)
                    && (f - 36) % 20 == 0
                {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::CutsceneBang));
                }
            }
            GameState::WorldMap => {
                // Exact `0x18c94..0x18cf8` & `0x11814`:
                // - Stage transition scroll (`song = 1, 4, 7`): auto-starts song at frame 45.
                // - World clear unlock animation (`song = 3, 6, 9, 10` when `world_map_play_unlock_anim`):
                //   plays WorldUnlock SFX (`0x000aa693`) at `frame == 7` (`sub == 2`).
                if self.selected_song < 9 && self.selected_song % 3 == 1 {
                    if self.state_frame >= 45 {
                        self.start_song(PlayMode::Story, self.selected_song, self.selected_diff);
                    }
                } else if self.world_map_play_unlock_anim
                    && self.selected_song > 0
                    && self.state_frame == 7
                {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::WorldUnlock));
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
                        if let Some(defeat) = &mut self.boss_defeat {
                            // Exact `0x192be -> 0x0f64e -> 0x0a6ae`: reset button & card zoom timer
                            // when the 22-frame boss explosion sequence hands off to the Result Card.
                            if self.state_frame == 22 {
                                self.anim_step = 0;
                                self.menu_pressed = None;
                            }
                            defeat.step(self.state_frame);
                        } else if self.play_mode != PlayMode::DjMode {
                            // Exact non-boss clear (`0x192c4`): 20 frames of the puzzle finishing,
                            // then (frame 20) every tile revealed and the buttons set up (`0x0f64e`).
                            if let Some(sess) = &mut self.session {
                                if self.state_frame < 20 {
                                    sess.stage_clear_tick(self.state_frame);
                                } else if self.state_frame == 20 {
                                    sess.stage_clear_reveal_all();
                                }
                            }
                            if self.state_frame == 20 {
                                self.anim_step = 0;
                                self.menu_pressed = None;
                            }
                        }
                        // Card timeline: `f - 24` after a boss (`0x0ee78`), `f - 28` otherwise (`0x0afe6`).
                        let sub = self.state_frame - self.result_card_start();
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
        let mut boss_defeat = None;
        if let Some(sess) = &self.session {
            let res = sess.build_result();
            self.last_result = Some(res);
            let si = sess.chart.song.index;
            let di = sess.chart.difficulty as usize;

            if cleared {
                if is_boss_song(si) {
                    boss_defeat = Some(BossDefeatAnim::new(si, sess.boss.clone()));
                }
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
        self.boss_defeat = boss_defeat;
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
            GameState::IntroCutscene | GameState::BossIntro => {
                // The `skip` / `START` button (`0x19996` hit box, 60 x 30).
                let btn_y = if self.cutscene_start_shown() {
                    START_BTN_Y
                } else {
                    INTRO_BTN_Y
                };
                if action == TouchAction::Up
                    && self.menu_idle()
                    && (x - HALF_W).abs() <= 30
                    && (y - btn_y).abs() <= 15
                {
                    self.begin_menu_exit(0);
                }
            }
            GameState::WorldMap => self.touch_world_map(action, x, y),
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

    /// Start the exit animation for button `idx` (`[menu+0x2c] = idx`, step = 5).
    /// Touches are only taken while the menu is idle (step 4).
    fn begin_menu_exit(&mut self, idx: i32) {
        self.menu_pressed = Some(idx);
        self.anim_step = 5;
    }

    /// Whether a menu tap can start an exit now (idle at step 4, nothing pressed yet).
    fn menu_idle(&self) -> bool {
        self.anim_step == 4 && self.menu_pressed.is_none()
    }

    /// The exit animation finished: do what the pressed button does (`0x19e1a` per-screen handlers).
    fn finish_menu_exit(&mut self) {
        let Some(idx) = self.menu_pressed.take() else {
            return;
        };
        match self.state {
            GameState::MainMenu => self.activate_main_menu(idx),
            GameState::StoryContinue => self.activate_story_continue(idx),
            GameState::GameMode => self.activate_game_mode(idx),
            GameState::Difficulty => self.activate_difficulty(idx),
            GameState::Result => self.activate_result(idx),
            GameState::Gameplay => self.activate_pause(idx),
            GameState::IntroCutscene => {
                self.audio_queue.push(AudioCommand::StopBgm);
                self.selected_song = 0;
                self.world_map_play_unlock_anim = false;
                self.enter_state(GameState::WorldMap);
            }
            GameState::BossIntro => {
                self.start_song(PlayMode::Story, self.selected_song, self.selected_diff);
            }
            _ => {}
        }
    }

    /// Pause buttons after their exit animation.
    fn activate_pause(&mut self, idx: i32) {
        match idx {
            // Restart re-enters the song-start state (0x0a, 0), exactly like ReTRY on the results
            // screen (`0x197fe`): the song starts over. Verified on the real game in a full-system emulator.
            0 => {
                self.audio_queue.push(AudioCommand::StopBgm);
                self.start_song(self.play_mode, self.selected_song, self.selected_diff);
            }
            1 => {
                self.inst_page = 0;
                self.inst_from_story = false;
                self.inst_from_pause = true;
                self.enter_state(GameState::Instructions);
            }
            2 => {
                self.settings_from_pause = true;
                self.settings_sel_row = 1;
                self.enter_state(GameState::Settings);
            }
            3 => {
                self.audio_queue.push(AudioCommand::StopBgm);
                self.enter_state(GameState::MainMenu);
            }
            _ => {}
        }
    }

    /// First frame of the result card's timeline (`[0x017064fc + 0x4c] = f - start`).
    fn result_card_start(&self) -> i32 {
        if self.boss_defeat.is_some() {
            24
        } else {
            28
        }
    }

    /// Frame the result buttons are set up (`0x0f64e`): 22 after a boss, 20 after a normal
    /// stage. DJ mode keeps them from the start.
    fn result_buttons_from(&self) -> i32 {
        if self.play_mode == PlayMode::DjMode {
            0
        } else if self.boss_defeat.is_some() {
            22
        } else {
            20
        }
    }

    fn touch_main_menu(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up || !self.menu_idle() {
            return;
        }
        for i in 0..6 {
            let cy = 105 + i * 40;
            if (x - 120).abs() <= 90 && (y - cy).abs() <= 18 {
                self.begin_menu_exit(i);
                return;
            }
        }
        if Self::hit_back_btn(x, y) {
            self.begin_menu_exit(MENU_BACK);
        }
    }

    fn activate_main_menu(&mut self, idx: i32) {
        match idx {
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
            MENU_BACK => self.enter_state(GameState::Title),
            _ => {}
        }
    }

    fn touch_story_continue(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up || !self.menu_idle() {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.begin_menu_exit(MENU_BACK);
        } else if (x - 120).abs() <= 90 && (y - 120).abs() <= 20 {
            self.begin_menu_exit(0); // Continue
        } else if (x - 120).abs() <= 90 && (y - 160).abs() <= 20 {
            self.begin_menu_exit(1); // New Game
        }
    }

    fn activate_story_continue(&mut self, idx: i32) {
        match idx {
            MENU_BACK => self.enter_state(GameState::GameMode),
            // Continue (`0x195a4`: restores saved diff + stage)
            0 => {
                self.selected_diff = Difficulty::from_index(self.save.story_continue_diff);
                self.selected_song = self.save.story_continue_stage.min(9);
                self.world_map_play_unlock_anim = false;
                if self.selected_song.is_multiple_of(3) {
                    // Show World Map with all cleared worlds brightly unlocked, already settled.
                    self.enter_state(GameState::WorldMap);
                    self.state_frame = 21;
                } else if self.selected_song % 3 == 2 {
                    self.enter_state(GameState::BossIntro);
                } else {
                    self.start_song(PlayMode::Story, self.selected_song, self.selected_diff);
                }
            }
            // New Game
            1 => {
                self.save.reset_story_progress();
                self.persist_save();
                self.selected_song = 0;
                self.enter_state(GameState::Difficulty);
            }
            _ => {}
        }
    }

    fn touch_game_mode(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up || !self.menu_idle() {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.begin_menu_exit(MENU_BACK);
            return;
        }
        let hit = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2) <= 50 * 50;
        if hit(60, 137) {
            self.begin_menu_exit(0);
        } else if hit(180, 137) && !self.save.is_freeplay_locked() {
            self.begin_menu_exit(1);
        } else if hit(60, 260) {
            self.begin_menu_exit(2);
        } else if hit(180, 260) && !self.save.is_crazy_locked() {
            self.begin_menu_exit(3);
        }
    }

    fn activate_game_mode(&mut self, idx: i32) {
        match idx {
            MENU_BACK => self.enter_state(GameState::MainMenu),
            0 => {
                self.play_mode = PlayMode::Story;
                if self.save.has_story_continue() {
                    self.enter_state(GameState::StoryContinue);
                } else {
                    self.enter_state(GameState::Difficulty);
                }
            }
            1..=3 => {
                self.play_mode = match idx {
                    1 => PlayMode::FreePlay,
                    2 => PlayMode::DjMode,
                    _ => PlayMode::Crazy,
                };
                self.enter_state(GameState::Difficulty);
            }
            _ => {}
        }
    }

    fn touch_difficulty(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up || !self.menu_idle() {
            return;
        }
        if Self::hit_back_btn(x, y) {
            self.begin_menu_exit(MENU_BACK);
            return;
        }
        let hit = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2) <= 50 * 50;
        let chosen = if hit(60, 140) {
            Some(0)
        } else if hit(180, 140) {
            Some(1)
        } else if hit(120, 260) {
            Some(2)
        } else {
            None
        };
        if let Some(d) = chosen {
            if !self.save.is_diff_locked(self.play_mode, d as usize) {
                self.begin_menu_exit(d);
            }
        }
    }

    fn activate_difficulty(&mut self, idx: i32) {
        if idx == MENU_BACK {
            self.enter_state(GameState::GameMode);
            return;
        }
        self.selected_diff = Difficulty::from_index(idx as usize);
        if self.play_mode == PlayMode::Story {
            self.selected_song = 0;
            self.world_map_play_unlock_anim = false;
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
                self.reopen_pause_menu();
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
                self.reopen_pause_menu();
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
        // During inter-stage background scroll (`song = 1, 4, 7`), allow tapping to skip straight into the song.
        if self.selected_song < 9 && self.selected_song % 3 == 1 {
            self.start_song(PlayMode::Story, self.selected_song, self.selected_diff);
            return;
        }
        // Bottom-right Checkmark START button (`(223, 383)`, `0x19650`)
        if (x - 223).abs() <= 28 && (y - 383).abs() <= 28 {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.world_map_play_unlock_anim = false;
            if self.selected_song >= 10 {
                // Final World restored -> Grand Ending Orchestra + 15-Line Credits (`0x0a/5`, `0x19664`)
                self.unlock_cutscene_world = 4;
                self.enter_state(GameState::WorldUnlockCutscene);
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: MidiTrack::IntroFanfare,
                    looping: true,
                });
            } else if self.selected_song == 9 || is_boss_song(self.selected_song) {
                self.enter_state(GameState::BossIntro);
            } else {
                self.start_song(PlayMode::Story, self.selected_song, self.selected_diff);
            }
            return;
        }
        // Bottom-left Back area -> return to Difficulty select
        if Self::hit_back_btn(x, y) {
            self.audio_queue
                .push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.world_map_play_unlock_anim = false;
            self.enter_state(GameState::Difficulty);
        }
        // Matches `0x1785a` + `0x19650`: Story Mode World Map is strictly linear —
        // tapping islands never skips ahead to locked/other worlds.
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
        let locked = self.save.is_song_locked(
            self.play_mode,
            self.selected_diff as usize,
            self.selected_song,
        );
        let start_y = if self.play_mode == PlayMode::DjMode {
            343
        } else {
            313
        };
        let hit_start = (x - 120).abs() <= 90 && (y - start_y).abs() <= 26;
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
                self.reopen_pause_menu();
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
            // Exact 4-button Pause overlay (`0x17a48`, y = 170, 210, 250, 290): menu buttons,
            // so a tap counts only while idle and runs the exit animation first (`0x19da6`).
            if Self::hit_back_btn(x, y) {
                if self.anim_step <= 4 && self.menu_pressed.is_none() {
                    self.audio_queue
                        .push(AudioCommand::PlayWav(WavSfx::MenuBack));
                    self.toggle_pause();
                }
                return;
            }
            if !self.menu_idle() {
                return;
            }
            for i in 0..4 {
                if (x - 120).abs() <= 90 && (y - (170 + i * 40)).abs() <= 18 {
                    self.begin_menu_exit(i);
                    return;
                }
            }
            return;
        }

        // Bottom-left Pause icon hitbox (`(17, 383)` matching Oracle!).
        // Trigger on TouchAction::Up (and swallow TouchAction::Down/Move on the button)
        // so releasing the same click doesn't immediately fall through into the paused
        // state's hit_back_btn handler and unpause on the next event.
        if Self::hit_back_btn(x, y) {
            if action == TouchAction::Up {
                self.audio_queue
                    .push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                self.toggle_pause();
            }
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

        // The buttons only exist once the clear animation hands over (`0x0f64e`), and take a tap
        // only while idle (`0x19da6`); the tap runs the menu exit animation before acting.
        if self.state_frame < self.result_buttons_from() || !self.menu_idle() {
            return;
        }
        if y >= 350 {
            self.begin_menu_exit(if x < 120 { 0 } else { 1 });
        }
    }

    /// Result buttons after their exit animation (`0x197c0`):
    /// - Story Mode: left = EXIT (`MainMenu`), right = NEXT (`State 0x0a/4` WorldMap/BossIntro/Scroll)
    /// - FreePlay / DJ / Crazy: left = ReTRY (`start_song`), right = EXIT (`SongSelect`)
    fn activate_result(&mut self, idx: i32) {
        if idx == 0 {
            if self.play_mode == PlayMode::Story {
                // Story Mode Left = EXIT -> Main Menu (`0x197e4`)
                self.audio_queue.push(AudioCommand::StopBgm);
                self.enter_state(GameState::MainMenu);
            } else {
                // Non-Story Left = ReTRY (`0x197fe`)
                self.start_song(self.play_mode, self.selected_song, self.selected_diff);
            }
            return;
        }
        // Right button (`0x197d6` / `0x197f4`)
        self.audio_queue.push(AudioCommand::StopBgm);
        if self.play_mode == PlayMode::Story {
            let next_song = (self.selected_song + 1).min(10);
            self.selected_song = next_song;
            if next_song < 9 && next_song % 3 == 2 {
                // Stage 2 -> Boss 1 (2), Stage 5 -> Boss 2 (5), Stage 8 -> Boss 3 (8):
                // Enter Boss Warning Siren + Pre-Battle Comic (`0x11322` + `0x0fec4`).
                self.world_map_play_unlock_anim = false;
                self.enter_state(GameState::BossIntro);
            } else {
                // `next_song == 1, 4, 7`: Stage Transition Scroll (`0x119b8`).
                // `next_song == 3, 6, 9, 10`: World Map World-Clear / Unlock animation (`0x112f2`)!
                self.world_map_play_unlock_anim =
                    next_song == 3 || next_song == 6 || next_song == 9 || next_song == 10;
                self.enter_state(GameState::WorldMap);
            }
        } else {
            self.enter_state(GameState::SongSelect);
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

    fn draw_vaddr_ex(
        &mut self,
        r: &mut Renderer,
        vaddr: u32,
        x: i32,
        y: i32,
        flip: u32,
        blend: BlendMode,
    ) {
        if let Some(spr) = self.assets.sprite(vaddr) {
            r.draw_image_ex(spr, x, y, flip, blend, false);
        }
    }

    /// Exact `0x0170_611C` World Map sprite table lookup:
    /// `[0]` = bright restored map, `[1..=4]` = dark overlays for Worlds `3, 2, 1, 0`.
    fn world_map_spr(&self, idx: usize) -> u32 {
        self.assets
            .world_map_5
            .get(idx)
            .copied()
            .unwrap_or(match idx {
                0 => addr::WORLD_MAP_OCEAN,
                1..=4 => addr::WORLD_MAP_ISLANDS[idx - 1],
                _ => 0,
            })
    }

    /// Exact `0x0fdfe(y_base, cleared_worlds)`:
    /// Draws `TBL_MAP[0 .. (5 - cleared_worlds)]` at `(120, y_base)`, leaving worlds `0..cleared_worlds`
    /// bright & restored and worlds `cleared_worlds..4` covered by their dark overlays,
    /// then fills grass `RGB(1, 150, 0)` below `y_base` during slide-up (`frames 0..4`).
    fn draw_world_map_base(&mut self, r: &mut Renderer, y_base: i32, cleared_worlds: usize) {
        let count = 5usize.saturating_sub(cleared_worlds);
        for i in 0..count {
            let va = self.world_map_spr(i);
            self.draw_vaddr(r, va, HALF_W, y_base);
        }
        if y_base < SCREEN_HEIGHT as i32 {
            let grass = r.pack_rgb(1, 150, 0);
            r.fill_rect(
                0,
                y_base,
                SCREEN_WIDTH as i32,
                SCREEN_HEIGHT as i32 - y_base,
                grass,
            );
        }
    }

    /// Exact `0x116e2..0x11752` / `0x11760..0x117be` Tuney world anchor position:
    /// `tx = 120 + spr(TBL_MAP[4 - w]).w / 2 + RO_0x107084[w].dx`
    /// `ty = 400 + spr(TBL_MAP[4 - w]).h / 2 + RO_0x107084[w].dy + bob`
    fn world_map_tuney_pos(&mut self, w: usize, bob: i32) -> (i32, i32) {
        let w = w.min(3);
        let va = self.world_map_spr(4 - w);
        let (sw, sh) = self
            .assets
            .sprite(va)
            .map(|s| (s.width as i32, s.height as i32))
            .unwrap_or((0, 0));
        let (dx, dy) = addr::WORLD_MAP_TUNEY_OFFSETS[w];
        (
            HALF_W + sw / 2 + dx,
            SCREEN_HEIGHT as i32 + sh / 2 + dy + bob,
        )
    }

    /// Exact `0x1173e..0x11752` standing Tuney (`crowd_26[0]` + blink `[1]` on even frames).
    fn draw_world_map_standing_tuney(&mut self, r: &mut Renderer, tx: i32, ty: i32, frame: i32) {
        if let Some(&body) = self.assets.crowd_26.first() {
            self.draw_vaddr(r, body, tx, ty);
        }
        if (frame & 1) == 0 {
            if let Some(&eye) = self.assets.crowd_26.get(1) {
                self.draw_vaddr(r, eye, tx, ty);
            }
        }
    }

    /// Exact glossy purple card box (`0xabc8`): 3px white + 3px dark borders, `(148,82,255)` body,
    /// 8-row light gloss `(198,165,255)` at `y+9..y+17`, plus 22x22 corner sprites (`0x0164029c`).
    /// Oracle's `FillRect(x0,y0,x1,y1)` is inclusive, so right edge spans `x0..=x0+w`.
    fn draw_gloss_card(&mut self, r: &mut Renderer, x0: i32, y0: i32, w: i32, h: i32) {
        let white = r.pack_rgb(255, 255, 255);
        let dark = r.pack_rgb(99, 41, 206);
        let body = r.pack_rgb(148, 82, 255);
        let gloss = r.pack_rgb(198, 165, 255);
        let c = 22;
        let mid_w = w - 2 * c + 1;
        // Full body fill inside the dark border
        r.fill_rect(x0 + 6, y0 + 6, w - 11, h - 12, body);
        // Left / right side borders between corners
        r.fill_rect(x0, y0 + c, 3, h - 2 * c, white);
        r.fill_rect(x0 + w - 2, y0 + c, 3, h - 2 * c, white);
        r.fill_rect(x0 + 3, y0 + c, 3, h - 2 * c, dark);
        r.fill_rect(x0 + w - 5, y0 + c, 3, h - 2 * c, dark);
        // Top bands between corners
        r.fill_rect(x0 + c, y0, mid_w, 3, white);
        r.fill_rect(x0 + c, y0 + 3, mid_w, 3, dark);
        r.fill_rect(x0 + c, y0 + 9, mid_w, 9, gloss);
        // Bottom bands between corners
        r.fill_rect(x0 + c, y0 + h - 17, mid_w, 8, dark);
        r.fill_rect(x0 + c, y0 + h - 6, mid_w, 3, dark);
        r.fill_rect(x0 + c, y0 + h - 3, mid_w, 3, white);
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
            .read_ptr(ptr_va)
            .unwrap_or(addr::SPLASH_COM2US);
        self.draw_vaddr(r, spr_va, HALF_W, HALF_H);
    }

    fn render_disco_dots(&mut self, r: &mut Renderer) {
        r.clear_rgb(0, 0, 24);
        let phase = (self.state_frame.saturating_sub(1) as usize) % 3;
        for col in 0..6 {
            let tile = addr::TITLE_DOT_TILES[(col + phase) % 3];
            if let Some(spr) = self.assets.sprite(tile) {
                let x = 6 + (col as i32) * 44;
                for row in 0..10 {
                    r.draw_sprite(spr, x, 5 + row * 44);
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

    /// Sprite for a menu button of type `ty` at the current animation step (`0x19a22`), or `None`
    /// when nothing is drawn (step 0 before the entry starts, step 8 at the end of the exit).
    fn menu_btn_frame(&self, ty: u32, idx: i32) -> Option<u32> {
        if !(1..=5).contains(&ty) {
            return None;
        }
        let pressed = self.menu_pressed == Some(idx);
        let frame = match self.anim_step {
            s @ 1..=4 => s - 1,
            // Exit: the pressed button uses frames 5..=7 (orange); the others use the
            // `0x1ce08` step table: full, shrink, dot.
            s @ 5..=7 if pressed => s,
            5 => 3,
            6 => 4,
            7 => 0,
            _ => return None,
        };
        let slot = (ty - 1) * 8 + frame as u32;
        self.assets
            .pxo()
            .read_ptr(addr::BTN_BG_TABLE + slot * 4)
            .ok()
    }

    /// Generic menu button (types 1, 2, 3, 5): frame, then its label at steps 4 and 5, using the
    /// pressed label variant for the pressed button.
    fn draw_menu_button(
        &mut self,
        r: &mut Renderer,
        ty: u32,
        idx: i32,
        x: i32,
        y: i32,
        label: (u32, u32),
    ) {
        if let Some(va) = self.menu_btn_frame(ty, idx) {
            self.draw_vaddr(r, va, x, y);
        }
        if matches!(self.anim_step, 4 | 5) {
            let lbl = if self.menu_pressed == Some(idx) {
                label.1
            } else {
                label.0
            };
            self.draw_vaddr(r, lbl, x, y);
        }
    }

    /// Bubble button (type 4, `0x19a56`): frame; the icon rides the bubble (+20 at steps 1-2,
    /// -20 at step 3, centred at 4-5, hidden while shrinking); the label (y + 43) and, for a locked
    /// button, the padlock at steps 2-5.
    #[allow(clippy::too_many_arguments)]
    fn draw_menu_bubble(
        &mut self,
        r: &mut Renderer,
        idx: i32,
        x: i32,
        y: i32,
        icon: u32,
        label: (u32, u32),
        locked: bool,
    ) {
        let step = self.anim_step;
        if step == 0 {
            return;
        }
        if let Some(va) = self.menu_btn_frame(BTN_BUBBLE, idx) {
            self.draw_vaddr(r, va, x, y);
        }
        if !locked {
            let dy = match step {
                1 | 2 => Some(20),
                3 => Some(-20),
                4 | 5 => Some(0),
                _ => None,
            };
            if let Some(dy) = dy {
                self.draw_vaddr(r, icon, x, y + dy);
            }
        }
        if (2..=5).contains(&step) {
            let lbl = if self.menu_pressed == Some(idx) {
                label.1
            } else {
                label.0
            };
            self.draw_vaddr(r, lbl, x, y + 43);
            if locked {
                self.draw_vaddr(r, addr::PADLOCK, x, y);
            }
        }
    }

    fn render_menu_bg_and_back(&mut self, r: &mut Renderer) {
        self.render_pink_stage_bg(r);
        self.draw_vaddr(r, addr::MENU_BG, HALF_W, 0);
        self.draw_menu_button(
            r,
            BTN_BACK,
            MENU_BACK,
            17,
            383,
            (addr::BACK_ARROW, addr::BACK_ARROW_PRESSED),
        );
    }

    fn render_main_menu(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_MAIN, 3, 3);
        for i in 0..6 {
            let cy = 105 + (i as i32) * 40;
            let label = (addr::MENU_MAIN_LABELS[i], addr::MENU_MAIN_LABELS_PRESSED[i]);
            self.draw_menu_button(r, BTN_LONG_PILL, i as i32, HALF_W, cy, label);
        }
    }

    fn render_story_continue(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_MAIN, 3, 3);
        let continue_lbl = (addr::LABEL_CONTINUE, addr::LABEL_CONTINUE_PRESSED);
        let new_game_lbl = (addr::LABEL_NEW_GAME, addr::LABEL_NEW_GAME_PRESSED);
        self.draw_menu_button(r, BTN_LONG_PILL, 0, HALF_W, 120, continue_lbl);
        self.draw_menu_button(r, BTN_LONG_PILL, 1, HALF_W, 160, new_game_lbl);
    }

    /// Exact Game Mode (`0x0d`, `0x16ff8`) with authentic FreePlay & Crazy lock padlocks + labels!
    fn render_game_mode(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_GAMEMODE, 3, 3);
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
        for (i, (cx, cy, icon, label, locked)) in items.into_iter().enumerate() {
            let labels = (label, addr::MODE_LABELS_PRESSED[i]);
            self.draw_menu_bubble(r, i as i32, cx, cy, icon, labels, locked);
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

        let items = [
            (60, 140, addr::ICON_EASY, addr::LABEL_EASY),
            (180, 140, addr::ICON_NORMAL, addr::LABEL_NORMAL),
            (120, 260, addr::ICON_HARD, addr::LABEL_HARD),
        ];
        for (d, (cx, cy, icon, label)) in items.into_iter().enumerate() {
            let locked = self.save.is_diff_locked(self.play_mode, d);
            let labels = (label, addr::DIFF_LABELS_PRESSED[d]);
            self.draw_menu_bubble(r, d as i32, cx, cy, icon, labels, locked);
        }
    }

    /// Exact Instructions (`0x05`, `0x13fbc`) — 5 animated demo pages + 6th "About" page!
    fn render_instructions(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let total_pages = if self.inst_from_story { 5 } else { 6 };
        let white = r.pack_rgb(255, 255, 255);
        let black = r.pack_rgb(0, 0, 0);
        let navy = r.pack_rgb(24, 10, 80);
        let cyan = r.pack_rgb(2, 174, 255);
        let bcyan = r.pack_rgb(8, 255, 255);
        let dcyan = r.pack_rgb(0, 206, 206);

        self.draw_vaddr(r, addr::MENU_HEADER_INSTRUCTION, 3, 3);
        // Exact `0x13df8`-style instruction panel (`x=7..233, y=43..357`)
        let body = r.pack_rgb(90, 40, 189);
        let bevel1 = r.pack_rgb(66, 24, 140);
        let bevel2 = r.pack_rgb(49, 16, 107);
        r.fill_rect(7, 53, 226, 294, body);
        r.fill_rect(17, 43, 206, 10, body);
        r.fill_rect(17, 347, 206, 7, body);
        r.fill_rect(17, 354, 206, 1, bevel1);
        r.fill_rect(17, 355, 206, 2, bevel2);
        self.draw_vaddr_flip(r, addr::SET_ROW_UNSEL_CORNER_TOP, 7, 43, 0);
        self.draw_vaddr_flip(r, addr::SET_ROW_UNSEL_CORNER_TOP, 232, 43, 1);
        self.draw_vaddr_flip(r, addr::SET_ROW_UNSEL_CORNER_BOT, 7, 347, 0);
        self.draw_vaddr_flip(r, addr::SET_ROW_UNSEL_CORNER_BOT, 232, 347, 1);
        self.draw_vaddr(r, addr::INST_TITLE_BAR, HALF_W, 55);

        let titles = [
            "Tap",
            "Consecutive Taps",
            "Drag",
            "Bonus Scratch",
            "Hp Guage",
            "About",
        ];
        let title = titles[self.inst_page.min(5)];
        r.draw_text_centered(HALF_W, 51, title, black, 1);
        r.draw_text_centered(HALF_W + 1, 51, title, black, 1);

        let draw_ripple_ring = |r: &mut Renderer, cx: i32, cy: i32| {
            r.draw_ellipse(cx, cy, 30, 31, bcyan);
            r.draw_ellipse(cx, cy, 29, 30, white);
            r.draw_ellipse(cx, cy + 1, 30, 29, white);
            r.draw_ellipse(cx, cy - 1, 30, 29, white);
            r.draw_ellipse(cx + 1, cy, 28, 29, white);
            r.draw_ellipse(cx - 1, cy, 28, 29, white);
            r.draw_ellipse(cx, cy, 28, 29, white);
            r.draw_ellipse(cx, cy, 27, 28, bcyan);
            r.draw_ellipse(cx + 1, cy, 26, 27, bcyan);
            r.draw_ellipse(cx - 1, cy, 26, 27, bcyan);
            r.draw_ellipse(cx, cy, 26, 27, dcyan);
            r.draw_ellipse(cx, cy, 25, 26, bcyan);
        };

        match self.inst_page {
            0 => {
                // Page 0: Tap (`0x134f0`, `step = (frame / 5) % 5`)
                let step = (self.state_frame / 5) % 5;
                match step {
                    0 => {
                        let va = self
                            .assets
                            .tuney_flight_frames
                            .get(18)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H + 89);
                        r.draw_circle(HALF_W, HALF_H + 89, 37, cyan);
                    }
                    1 => {
                        let va = self
                            .assets
                            .tuney_flight_frames
                            .get(22)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H);
                        r.draw_circle(HALF_W, HALF_H, 36, bcyan);
                        r.draw_circle(HALF_W, HALF_H, 34, cyan);
                    }
                    2 => {
                        let va = self
                            .assets
                            .tuney_flight_frames
                            .get(26)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 89);
                        draw_ripple_ring(r, HALF_W, HALF_H - 89);
                    }
                    _ => {
                        r.fill_circle(HALF_W, HALF_H - 89, 30, white);
                        let va = self
                            .assets
                            .tuney_flight_frames
                            .get(26)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 89);
                        if step == 4 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W, HALF_H - 89);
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
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W, HALF_H + 30);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H);
                        }
                    }
                    3 | 4 => {
                        r.fill_circle(HALF_W, HALF_H - 29, 40, white);
                        let va = self.assets.big_tuney_frames.get(17).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 29);
                        if step == 4 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W, HALF_H - 29);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H - 59);
                        }
                    }
                    _ => {
                        r.fill_circle(HALF_W, HALF_H - 88, 30, white);
                        let va = self.assets.big_tuney_frames.get(26).copied().unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 88);
                        if step == 6 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W, HALF_H - 88);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H - 118);
                        }
                    }
                }
            }
            2 => {
                // Page 2: Drag (`0x13874`, `step = (frame / 5) % 6`)
                let x0 = SCREEN_WIDTH as i32 / 4; // 60
                let y_top = HALF_H - 89; // 111
                for k in 0..5 {
                    self.draw_vaddr(r, addr::DRAG_STAFF_SEG, 180 + k * 4, 231);
                }
                if let Some(&va0) = self.assets.drag_staff_frames.first() {
                    self.draw_vaddr_flip(r, va0, x0 + 60, y_top + 60, 1);
                }
                for k in 0..5 {
                    self.draw_vaddr(r, addr::DRAG_STAFF_SEG, 57 - k * 4, y_top);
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
                        let va = self
                            .assets
                            .tuney_flight_frames
                            .get(18)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, x0, HALF_H + 89);
                        r.draw_circle(x0, HALF_H + 89, 37, cyan);
                    }
                    1 => {
                        let va = self
                            .assets
                            .tuney_flight_frames
                            .get(22)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, x0, HALF_H);
                        r.draw_circle(x0, HALF_H, 36, bcyan);
                    }
                    2 => {
                        let va = self
                            .assets
                            .tuney_flight_frames
                            .get(26)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, x0, y_top);
                        draw_ripple_ring(r, x0, y_top);
                    }
                    3 | 4 => {
                        r.fill_circle(x0, y_top, 30, white);
                        let va = self
                            .assets
                            .tuney_flight_frames
                            .get(26)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, x0, y_top);
                        if step == 4 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, x0, y_top);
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
                        self.draw_vaddr(r, addr::STYLUS_ICON, dx, dy);
                        self.draw_vaddr(r, addr::TAG_DRAG, dx - 20, dy - 30);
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
                        let va = self
                            .assets
                            .scratch_inflate_frames
                            .get(7)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 47);
                        if step == 2 {
                            self.draw_vaddr(r, addr::STYLUS_ICON, HALF_W, HALF_H - 47);
                            self.draw_vaddr(r, addr::TAG_TAP, HALF_W - 20, HALF_H - 77);
                        }
                    }
                    _ => {
                        r.fill_circle(HALF_W, HALF_H - 47, 30, white);
                        let fidx = (4 + (step as usize) * 3)
                            .min(self.assets.scratch_inflate_frames.len().saturating_sub(1));
                        let va = self
                            .assets
                            .scratch_inflate_frames
                            .get(fidx)
                            .copied()
                            .unwrap_or(0);
                        self.draw_vaddr(r, va, HALF_W, HALF_H - 47);
                        self.draw_vaddr(r, addr::DRAG_ARROW_RED, HALF_W - 60, HALF_H - 47);
                        self.draw_vaddr_flip(r, addr::DRAG_ARROW_RED, HALF_W + 60, HALF_H - 47, 1);
                    }
                }
            }
            4 => {
                // Page 4: HP Gauge (`0x1348c -> 0x131ba`): single blinking top bar + tracking mood tag!
                let step = ((self.state_frame / 5) % 15).min(10);
                self.draw_vaddr(r, addr::HP_DEMO_FRAME, HALF_W, 160);
                let bar_x = (183 - step * 12).max(62);
                if step < 10 && (self.state_frame & 1) == 0 {
                    let bidx = ((8 - step).clamp(0, 8)) as usize;
                    if let Some(&va) = self.assets.hp_bars_9.get(bidx) {
                        self.draw_vaddr(r, va, bar_x, 167);
                    }
                }
                let mood_idx = if step >= 9 {
                    1
                } else if step >= 6 {
                    2
                } else {
                    3
                };
                if let Some(&mva) = self.assets.hp_demo_bars.get(mood_idx) {
                    self.draw_vaddr(r, mva, bar_x + 4, 194);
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

        // Exact sprite page indicator `1/6..6/6` at bottom of card
        let slash_x = if self.inst_page == 0 { 116 } else { 118 };
        self.draw_fraction_sprites(r, self.inst_page + 1, total_pages, slash_x, 339);

        // Left / Right navigation arrows (with subtle 2-frame wobble matching Oracle!)
        let wob = if ((self.state_frame & 2) >> 1) != 0 {
            -3
        } else {
            0
        };
        if self.inst_page > 0 {
            self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 16 - wob, 54);
            self.draw_vaddr(r, addr::LEFT_ARROW, 16 - wob, 54);
        }
        if self.inst_page + 1 < total_pages {
            self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 224 + wob, 54);
            self.draw_vaddr(r, addr::RIGHT_ARROW, 224 + wob, 54);
        }

        if self.inst_from_story && self.inst_page + 1 == total_pages {
            self.draw_vaddr(r, addr::MENU_PILL_ANIM[3], HALF_W, 378);
            r.draw_text_outlined(HALF_W, 371, "START", white, navy, 2);
        }
    }

    /// Exact Intro Orchestra + 9-Panel Comic (`0x12aea`).
    fn spr_h(&mut self, va: u32) -> i32 {
        self.assets.sprite(va).map(|s| s.height as i32).unwrap_or(0)
    }

    /// `0x19fc`: fill the rectangle `(x1, y1)..=(x2, y2)`.
    fn fill_rect_incl(r: &mut Renderer, x1: i32, y1: i32, x2: i32, y2: i32, c: u16) {
        r.fill_rect(x1, y1, x2 - x1 + 1, y2 - y1 + 1, c);
    }

    /// Story intro (`0x12aea`), drawn per phase (`phase = frame / 3`):
    /// - 0..=3: fade in from black (grey `39 * phase`).
    /// - 4..=64 (`p = phase - 4`): the stage drops in over 6 phases (bouncing at `p == 7`), the
    ///   conductor raises the baton (`p` 11..=15), the orchestra plays (`p` 21..=51); from `p` 41 the
    ///   sky turns purple with lightning and Prince Shutter's face fades in (`p` 46..=49); from
    ///   `p` 52 his beam strikes the conductor, an electric burst hides it, and the band is shocked.
    /// - 65..=89: comic page 1, one panel per 4 phases after a blank beat; 90..: page 2.
    fn render_intro_cutscene(&mut self, r: &mut Renderer) {
        let frame = self.state_frame;
        let phase = frame / 3;
        if phase < 4 {
            let g = (39 * phase) as u8;
            r.clear_rgb(g, g, g);
        } else if phase < 65 {
            self.render_intro_stage(r, phase - 4);
        } else {
            r.clear_rgb(0, 0, 0);
            let panels = self.assets.intro_comic.clone();
            let draw = |g: &mut Self, r: &mut Renderer, i: usize, x: i32, y: i32| {
                if let Some(&va) = panels.get(i) {
                    g.draw_vaddr(r, va, x, y);
                }
            };
            if phase < 90 {
                // Page 1 (`0x13026`): panels 0..min(4, q).
                let q = (phase - 65) / 4;
                for (i, &(x, y)) in INTRO_COMIC_POS
                    .iter()
                    .enumerate()
                    .take(q.clamp(0, 4) as usize)
                {
                    draw(self, r, i, x, y);
                }
            } else {
                // Page 2 (`0x13096`): panels 4..min(7, q + 4), then 7 and 8 slide in together.
                let sub = phase - 90;
                let end = (sub / 4 + 4).min(7) as usize;
                for (i, &(x, y)) in INTRO_COMIC_POS.iter().enumerate().take(end).skip(4) {
                    draw(self, r, i, x, y);
                }
                if sub >= 16 {
                    let d = (3 * (sub - 16)).min(15);
                    draw(self, r, 7, 4, 177 + d);
                    draw(self, r, 8, 27, 340 - d);
                }
            }
        }
        // `skip` (`0x16436`), replaced by `START` at phase 112 (`0x18ae6`): label-only buttons.
        let (label, y) = if phase >= 112 {
            (
                (addr::START_PILL_LABEL, addr::START_LABEL_PRESSED),
                START_BTN_Y,
            )
        } else {
            ((addr::SKIP_LABEL, addr::SKIP_LABEL_PRESSED), INTRO_BTN_Y)
        };
        self.draw_menu_button(r, BTN_LABEL_ONLY, 0, HALF_W, y, label);
    }

    fn render_intro_stage(&mut self, r: &mut Renderer, p: i32) {
        let t = self.assets.intro_scene.clone();
        if t.len() < 18 {
            return;
        }
        let blend = |a: i32| BlendMode::from_u32(a.max(0) as u32);
        let y0 = if p < 6 { p * 400 / 6 - 400 } else { 0 };
        self.draw_vaddr(r, t[0], HALF_W, y0);
        if p & 1 == 1 {
            self.draw_vaddr(r, t[1], HALF_W, y0);
        }
        if p & 3 == 0 {
            self.draw_vaddr(r, t[2], HALF_W, y0);
        }
        let h0 = self.spr_h(t[0]);
        let c = r.pack_rgb(221, 238, 51);
        Self::fill_rect_incl(r, 0, y0 + h0, 239, y0 + h0 + 70, c);
        if p > 40 {
            // Purple sky (`0x12b9c`): clouds + a 187-line gradient, mirrored, fading in.
            let a = blend(44 - p);
            let h13 = self.spr_h(t[13]);
            self.draw_vaddr_ex(r, t[13], HALF_W, y0, 0, a);
            self.draw_vaddr_ex(r, t[13], HALF_W - 1, y0, 1, a);
            for i in 0..187 {
                self.draw_vaddr_ex(r, t[17], HALF_W, y0 + h13 + i, 0, a);
                self.draw_vaddr_ex(r, t[17], HALF_W - 1, y0 + h13 + i, 1, a);
            }
            if p % 3 == 1 {
                self.draw_vaddr_ex(r, t[14], HALF_W, y0, 0, a);
                self.draw_vaddr_ex(r, t[14], HALF_W - 1, y0, 1, a);
            }
        }
        if p > 45 {
            let y = (5 * (p - 20)).min(20) + y0 + 80;
            self.draw_vaddr_ex(r, t[15], HALF_W, y, 0, blend(49 - p));
        }
        // Stage, fountain and orchestra (`0x12cde`).
        let sy = y0 + if p == 7 { 100 } else { 120 };
        self.draw_vaddr_flip(r, t[3], HALF_W, sy, 0);
        self.draw_vaddr_flip(r, t[3], HALF_W - 1, sy, 1);
        self.draw_vaddr(r, t[4], HALF_W - 37, sy + 74);
        if p % 3 < 2 {
            self.draw_vaddr(r, t[5 + (p % 3) as usize], HALF_W - 37, sy + 74);
        }
        let bf = if (21..=51).contains(&p) {
            (p % 4) as usize
        } else if p > 51 {
            8
        } else {
            0
        };
        // (dx, dy, instrument type, flip)
        const BAND: [(i32, i32, usize, u32); 14] = [
            (-25, 109, 4, 0),
            (-69, 127, 3, 0),
            (-96, 133, 1, 0),
            (-120, 147, 1, 0),
            (-51, 152, 2, 0),
            (-78, 158, 2, 0),
            (-102, 172, 2, 0),
            (69, 127, 3, 1),
            (96, 133, 1, 1),
            (120, 147, 1, 1),
            (51, 152, 2, 1),
            (78, 158, 2, 1),
            (102, 172, 2, 1),
            (0, 0, 0, 0),
        ];
        for &(dx, dy, ty, flip) in BAND.iter().take(13) {
            let tbl = self.assets.intro_band[ty - 1].clone();
            let (x, y) = (HALF_W + dx, sy + dy);
            let under = match bf {
                8 => tbl.first().copied(),
                4..=7 => tbl.get(bf - 4).copied(),
                _ => None,
            };
            if let Some(va) = under {
                self.draw_vaddr_flip(r, va, x, y, flip);
            }
            if let Some(&va) = tbl.get(bf) {
                self.draw_vaddr_flip(r, va, x, y, flip);
            }
        }
        let fy = sy + self.spr_h(t[3]);
        let grey = r.pack_rgb(156, 156, 156);
        Self::fill_rect_incl(r, 0, fy, 239, 400, grey);
        // Conductor (`0x12eaa`).
        let cy = fy + 25;
        let cond = if (11..=15).contains(&p) {
            t[9]
        } else if (21..=51).contains(&p) {
            t[9 + (p % 4) as usize]
        } else {
            t[12]
        };
        self.draw_vaddr(r, cond, HALF_W, cy);
        if p > 51 {
            // The beam (`0x12f5e`): three nested columns, then the burst and the skull.
            for (w, rgb) in [(5, (0, 170, 204)), (4, (0, 255, 204)), (3, (146, 240, 255))] {
                let c = r.pack_rgb(rgb.0, rgb.1, rgb.2);
                Self::fill_rect_incl(r, HALF_W - w, 126, HALF_W + w, 324, c);
            }
            let k = (p % 2) as usize;
            if let Some(&va) = self.assets.electric_burst.get(3 + k) {
                self.draw_vaddr(r, va, HALF_W, cy - 20);
            }
            let skull = addr::ELECTROCUTE_DEATH[k];
            self.draw_vaddr(r, skull, HALF_W, cy - 20);
        }
    }

    /// Exact Boss Warning Rotating Siren (`0x112f2`) + Boss Pre-Battle Comic (`0x0fec4`)!
    fn render_boss_intro(&mut self, r: &mut Renderer) {
        r.clear_rgb(0, 0, 0);
        if self.state_frame < 5 {
            // Exact 5-frame Boss Warning Rotating Siren at (120, 200) + WARNING at (120, 116)
            let s_idx = (self.state_frame as usize) % 2;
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
                    if world == 1 && k >= 2 {
                        // Kongga's last two panels are full-width mirrored pairs (`0x0fec4`).
                        self.draw_vaddr_flip(r, va, HALF_W, py, 0);
                        self.draw_vaddr_flip(r, va, HALF_W - 1, py, 1);
                    } else {
                        self.draw_vaddr(r, va, px, py);
                    }
                }
            }
            // The world's weakness demo, recorded from the original (`0x100b2`).
            if let Some(draws) = BOSS_DEMOS[world].draws(self.state_frame) {
                for dd in draws {
                    let (x, y) = (dd.x as i32, dd.y as i32);
                    if dd.spr == 0 {
                        // The "weakness" label (`[0x013A844C + 0x44]`).
                        if let Some(&label) = panels.get(17) {
                            self.draw_vaddr(r, label, x, y);
                        }
                        continue;
                    }
                    match dd.mode {
                        0 => self.draw_vaddr(r, dd.spr, x, y),
                        1 => self.draw_vaddr_flip(r, dd.spr, x, y, 1),
                        m => {
                            let m = (m - 2) as u32;
                            self.draw_vaddr_ex(r, dd.spr, x, y, m & 1, BlendMode::from_u32(m >> 1));
                        }
                    }
                }
            }
        }
        // `skip` (`0x16436`), replaced by a label-only `START` (`0x18d16`) once the demo is up.
        let (label, y) = if self.cutscene_start_shown() {
            (
                (addr::START_PILL_LABEL, addr::START_LABEL_PRESSED),
                START_BTN_Y,
            )
        } else {
            ((addr::SKIP_LABEL, addr::SKIP_LABEL_PRESSED), INTRO_BTN_Y)
        };
        self.draw_menu_button(r, BTN_LABEL_ONLY, 0, HALF_W, y, label);
    }

    /// Whether the intro or boss comic has swapped its `skip` button for `START`.
    fn cutscene_start_shown(&self) -> bool {
        match self.state {
            GameState::IntroCutscene => self.state_frame / 3 >= 112,
            GameState::BossIntro => {
                let world = self.songs[self.selected_song].world.min(3);
                self.state_frame >= 5
                    && (self.state_frame - 5) / 7 > BOSS_COMIC_COUNTS[world] as i32
            }
            _ => false,
        }
    }

    /// Grand Ending Orchestra + 15-Line Credits (`0x0a/5`, `0x11d66`).
    fn render_world_unlock_cutscene(&mut self, r: &mut Renderer) {
        let yellow = r.pack_rgb(255, 235, 60);
        let white = r.pack_rgb(255, 255, 255);
        let navy = r.pack_rgb(24, 10, 75);
        let sky_blue = r.pack_rgb(36, 222, 249);
        let grass = r.pack_rgb(221, 238, 51);
        let floor_gray = r.pack_rgb(156, 156, 156);

        let phase = self.state_frame / 3;
        // Exact `0x11d84..0x11e24` camera pan from orchestra stage up into the sky as credits roll
        let sky_y = if phase > 20 {
            ((phase - 20) * 10).min(65)
        } else {
            0
        };
        let stage_y = if phase > 20 {
            (sky_y + 120 + (phase - 20) * 40).min(SCREEN_HEIGHT as i32 + 5)
        } else {
            sky_y + 120
        };

        r.clear_rgb(36, 222, 249);
        if sky_y > 0 {
            r.fill_rect(0, 0, SCREEN_WIDTH as i32, sky_y, sky_blue);
        }
        let sky_h = self
            .assets
            .sprite(addr::CUTSCENE_SKY)
            .map(|s| s.height as i32)
            .unwrap_or(229);
        if sky_y + sky_h < SCREEN_HEIGHT as i32 {
            r.fill_rect(
                0,
                sky_y + sky_h,
                SCREEN_WIDTH as i32,
                SCREEN_HEIGHT as i32 - (sky_y + sky_h),
                grass,
            );
        }
        self.draw_vaddr(r, addr::CUTSCENE_SKY, HALF_W, sky_y);
        if (phase & 1) == 1 {
            self.draw_vaddr(r, addr::CUTSCENE_STAGE, HALF_W, sky_y);
        }
        if (phase & 3) == 0 {
            self.draw_vaddr(r, addr::CUTSCENE_SPARKLES, HALF_W, sky_y);
        }

        // Mirrored concert stage floor + 13-musician orchestra (`0x11e26..0x11fe0`)
        self.draw_vaddr_flip(r, addr::CUTSCENE_FLOOR_HALF, HALF_W, stage_y, 0);
        self.draw_vaddr_flip(r, addr::CUTSCENE_FLOOR_HALF, HALF_W - 1, stage_y, 1);
        self.draw_vaddr(r, addr::CUTSCENE_ORCH_1, HALF_W - 37, stage_y + 74);
        match phase % 3 {
            0 => self.draw_vaddr(r, addr::CUTSCENE_ORCH_TOP_1, HALF_W - 37, stage_y + 74),
            1 => self.draw_vaddr(r, addr::CUTSCENE_ORCH_2, HALF_W - 37, stage_y + 74),
            _ => {}
        }
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_CELLO, HALF_W - 25, stage_y + 109, 0);
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_HORN, HALF_W - 69, stage_y + 127, 0);
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_VIOLIN, HALF_W - 96, stage_y + 133, 0);
        self.draw_vaddr_flip(
            r,
            addr::CUTSCENE_BAND_VIOLIN,
            HALF_W - 120,
            stage_y + 147,
            0,
        );
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_FLUTE, HALF_W - 51, stage_y + 152, 0);
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_FLUTE, HALF_W - 78, stage_y + 158, 0);
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_FLUTE, HALF_W - 102, stage_y + 172, 0);
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_HORN, HALF_W + 69, stage_y + 127, 1);
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_VIOLIN, HALF_W + 96, stage_y + 133, 1);
        self.draw_vaddr_flip(
            r,
            addr::CUTSCENE_BAND_VIOLIN,
            HALF_W + 120,
            stage_y + 147,
            1,
        );
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_FLUTE, HALF_W + 51, stage_y + 152, 1);
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_FLUTE, HALF_W + 78, stage_y + 158, 1);
        self.draw_vaddr_flip(r, addr::CUTSCENE_BAND_FLUTE, HALF_W + 102, stage_y + 172, 1);
        let floor_h = self
            .assets
            .sprite(addr::CUTSCENE_FLOOR_HALF)
            .map(|s| s.height as i32)
            .unwrap_or(211);
        if stage_y + floor_h < SCREEN_HEIGHT as i32 {
            r.fill_rect(
                0,
                stage_y + floor_h,
                SCREEN_WIDTH as i32,
                SCREEN_HEIGHT as i32 - (stage_y + floor_h),
                floor_gray,
            );
        }
        if stage_y + 236 < SCREEN_HEIGHT as i32 + 60 {
            self.draw_vaddr(r, addr::CUTSCENE_CONDUCTOR, HALF_W, stage_y + 236);
        }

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
    }

    /// Exact Story Mode Cutscene Hub & World Map (`0x0a/4`, `0x112f2` + `0x0fdfe` + `0x119b8`):
    /// - `song = 1, 4, 7` (`song % 3 == 1`): 45-frame stage background scroll + 8 marching Tuneys.
    /// - `song = 0, 3, 6, 9` (`song % 3 == 0`): World Map with exact `5 - cleared_worlds` dark overlays;
    ///   when `world_map_play_unlock_anim` is active (`song = 3, 6, 9`), plays the full 1:1 World Clear
    ///   sequence (slide-up -> `BLUE_BIG_8` sparkle burst + Tuney hop -> `DrawImageEx` dark overlay fade ->
    ///   7-step inter-world march to the newly unlocked island!).
    /// - `song = 10` (after clearing Prince Shutter): Final World (Dark Moon) fade-out revealing all 4
    ///   brightly restored islands -> Checkmark enters Grand Ending (`0x0a/5`).
    fn render_world_map(&mut self, r: &mut Renderer) {
        let frame = self.state_frame;

        // 1. Inter-Stage Background Scroll (`0x119b8..0x11baa`, `song = 1, 4, 7`)
        if self.selected_song < 9 && self.selected_song % 3 == 1 {
            self.render_stage_transition_scroll(r, frame);
            return;
        }

        // 2. Story World Map Backdrop (`0x0fe46(0)` + `MENU_HEADER_STORY`)
        self.render_pink_stage_bg(r);
        self.draw_vaddr(r, addr::MENU_BG, HALF_W, 0);
        self.draw_vaddr(r, addr::MENU_HEADER_STORY, 3, 3);

        let base_map_h = self
            .assets
            .sprite(self.world_map_spr(0))
            .map(|s| s.height as i32)
            .unwrap_or(352);
        let slide_step = base_map_h / 5; // 352 / 5 = 70

        // 3. Final World (World 4 / Dark Moon) Restored Cutscene (`0x113f6..0x115af`, `song == 10`)
        if self.selected_song >= 10 {
            if frame < 5 {
                let y_base = SCREEN_HEIGHT as i32 + 4 * slide_step - frame * (slide_step + 2);
                self.draw_world_map_base(r, y_base, 3);
            } else {
                self.draw_world_map_base(r, SCREEN_HEIGHT as i32, 4);
                let sub = frame - 5;
                let bob = (frame / 3) & 1;
                let (tx, mut ty) = self.world_map_tuney_pos(3, bob);
                if sub < 9 {
                    // Draw Dark Moon overlay (`TBL_MAP[1]`) opaque for `sub 0..4`, then fade `sub 5..8`
                    let overlay = self.world_map_spr(1);
                    if sub < 5 {
                        self.draw_vaddr(r, overlay, HALF_W, SCREEN_HEIGHT as i32);
                    } else {
                        let blend = BlendMode::from_u32((sub - 5) as u32);
                        self.draw_vaddr_ex(r, overlay, HALF_W, SCREEN_HEIGHT as i32, 0, blend);
                    }
                    if (2..=4).contains(&sub) {
                        let bi = (sub - 2) as usize;
                        if let Some(&spark) = self.assets.blue_big_frames.get(bi) {
                            self.draw_vaddr(r, spark, tx, ty);
                        }
                        ty -= addr::WORLD_MAP_CHEER_JUMP[bi];
                    }
                }
                self.draw_world_map_standing_tuney(r, tx, ty, frame);
            }
            self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 223, 383);
            self.draw_vaddr(r, addr::CHECK_ICON, 223, 383);
            return;
        }

        // 4. World Map & World Clear / Unlock Animation (`0x115b8..0x119b6`, `song = 0, 3, 6, 9`)
        let w = (self.selected_song / 3).min(3);
        let play_unlock = self.world_map_play_unlock_anim && w > 0;

        // Exact `0x116b8` (`DrawWorldMap(400, SONG_IDX / 3)`): worlds `0..settled_cleared` are
        // brightly restored and worlds `settled_cleared..4` remain covered by dark overlays.
        let settled_cleared = if play_unlock {
            w
        } else {
            w.max(self.save.story_continue_stage / 3).min(4)
        };

        if frame < 5 {
            // Exact `0x11674..0x116c6`: slide map up from bottom showing previous world still dark
            let y_base = SCREEN_HEIGHT as i32 + 4 * slide_step - frame * (slide_step + 2);
            let pre_cleared = if play_unlock {
                w.saturating_sub(1)
            } else {
                settled_cleared
            };
            self.draw_world_map_base(r, y_base, pre_cleared);
        } else {
            self.draw_world_map_base(r, SCREEN_HEIGHT as i32, settled_cleared);

            if play_unlock && frame < 14 {
                // Exact `0x11754..0x11812` + `0x11502..0x1153c`:
                // World `pw = w - 1` cleared! Sparkle burst (`sub=2..4`), then fade dark overlay (`sub=5..8`)!
                let pw = w - 1;
                let sub = frame - 5;
                let overlay = self.world_map_spr(4 - pw);
                if sub < 5 {
                    self.draw_vaddr(r, overlay, HALF_W, SCREEN_HEIGHT as i32);
                } else {
                    let blend = BlendMode::from_u32((sub - 5) as u32);
                    self.draw_vaddr_ex(r, overlay, HALF_W, SCREEN_HEIGHT as i32, 0, blend);
                }

                let bob = (frame / 3) & 1;
                let (tx, mut ty) = self.world_map_tuney_pos(pw, bob);
                if (2..=4).contains(&sub) {
                    let bi = (sub - 2) as usize;
                    if let Some(&spark) = self.assets.blue_big_frames.get(bi) {
                        self.draw_vaddr(r, spark, tx, ty);
                    }
                    ty -= addr::WORLD_MAP_CHEER_JUMP[bi];
                }
                self.draw_world_map_standing_tuney(r, tx, ty, frame);
            } else if play_unlock && frame < 21 {
                // Exact `0x1181e..0x119b6`: 7-step inter-world march from `pw` to `w`!
                let pw = w - 1;
                let bob = (frame / 3) & 1;
                let (x0, y0) = self.world_map_tuney_pos(pw, bob);
                let (x1, y1) = self.world_map_tuney_pos(w, bob);
                let t = frame - 14;
                let tx = x0 - (t * (x0 - x1)) / 7;
                let ty = y0 - (t * (y0 - y1)) / 7;
                let flip = ((w & 1) ^ 1) as u32;
                if let Some(&walk_va) = self.assets.world_map_walk.get((t.max(0) as usize) & 1) {
                    self.draw_vaddr_flip(r, walk_va, tx, ty, flip);
                }
            } else {
                // Exact `0x116e2..0x11752`: idle Tuney standing on current world `w`
                let (tx, ty) = self.world_map_tuney_pos(w, frame & 1);
                self.draw_world_map_standing_tuney(r, tx, ty, frame);
            }
        }

        // Exact Story World Map Checkmark START button at bottom-right (`(223, 383)`)
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 223, 383);
        self.draw_vaddr(r, addr::CHECK_ICON, 223, 383);
    }

    /// Exact `0x119b8..0x11baa` Stage Transition Scroll between Stage 1 and Stage 2 of the same world (`song = 1, 4, 7`).
    fn render_stage_transition_scroll(&mut self, r: &mut Renderer, frame: i32) {
        let next_idx = self.selected_song - self.selected_song / 3; // 1->1, 4->3, 7->5
        let prev_idx = next_idx.saturating_sub(1);
        let prev_bg = self.assets.level_bgs.get(prev_idx).copied().unwrap_or(0);
        let next_bg = self.assets.level_bgs.get(next_idx).copied().unwrap_or(0);
        let prev_h = self
            .assets
            .sprite(prev_bg)
            .map(|s| s.height as i32)
            .unwrap_or(SCREEN_HEIGHT as i32);

        let scroll_y = if frame < 40 {
            (frame * SCREEN_HEIGHT as i32) / 40 - SCREEN_HEIGHT as i32
        } else {
            0
        };
        if frame < 40 {
            self.draw_vaddr(r, prev_bg, 0, scroll_y + prev_h);
        }
        self.draw_vaddr(r, next_bg, 0, scroll_y);

        if frame < 40 {
            let seq_idx = addr::STAGE_SCROLL_SEQ[(frame.max(0) as usize) & 7];
            let tuney_h = self
                .assets
                .stage_scroll_tuneys
                .first()
                .copied()
                .and_then(|va| self.assets.sprite(va))
                .map(|s| s.height as i32)
                .unwrap_or(39);
            let ty = scroll_y - tuney_h + prev_h;
            if let Some(&va) = self.assets.stage_scroll_tuneys.get(seq_idx) {
                for i in 0..8i32 {
                    self.draw_vaddr_ex(r, va, 28 + i * 30, ty, 0, BlendMode::Src75Dst25);
                }
                for i in 0..8i32 {
                    self.draw_vaddr(r, va, 14 + i * 30, ty);
                }
            }
        } else {
            // Exact `0x11b22..0x11b9a`: 5-frame landing animation (`0x014A_6CAC`) + `RO_0x107070` shake
            const LAND_SHAKE: [i32; 5] = [-5, 5, -2, 0, 0];
            let land_i = ((frame - 40) as usize).min(4);
            let shake_y = LAND_SHAKE[land_i];
            if let Some(&va) = self.assets.stage_scroll_land.get(land_i) {
                let ty = SCREEN_HEIGHT as i32 - 5 + shake_y;
                for i in 0..8i32 {
                    self.draw_vaddr_ex(r, va, 28 + i * 30, ty, 0, BlendMode::Src75Dst25);
                }
                for i in 0..8i32 {
                    self.draw_vaddr(r, va, 14 + i * 30, ty);
                }
            }
        }
    }

    /// Draw exact `76x76` clipped thumbnail (`0x12802`, `RO_0x1ce28`) at `(cx-38..cx+38, thumb_y..thumb_y+76)`.
    /// `card_x` is `22` on SongSelect/JukeBox and `23` on HighScore; `frame_y` is `77` on SongSelect/JukeBox and `66` on HighScore.
    fn render_song_thumbnail_at(
        &mut self,
        r: &mut Renderer,
        song_idx: usize,
        locked: bool,
        card_x: i32,
        frame_y: i32,
    ) {
        let frame_purple = r.pack_rgb(117, 58, 222);
        r.fill_round_rect(HALF_W - 45, frame_y, 91, 91, 5, frame_purple);
        let clip_y0 = frame_y + 7;
        r.clip = ClipRect {
            x0: HALF_W - 38,
            y0: clip_y0,
            x1: HALF_W + 38,
            y1: clip_y0 + 76,
        };
        if locked {
            r.reset_clip();
            self.draw_vaddr(r, addr::PADLOCK, HALF_W, frame_y + 45);
            return;
        }
        let va = if song_idx == 9 {
            self.assets.tunnel_bgs.first().copied().unwrap_or(0)
        } else {
            let bg_idx = (song_idx - song_idx / 3 - usize::from(song_idx % 3 == 2)) % 6;
            self.assets.level_bgs.get(bg_idx).copied().unwrap_or(0)
        };
        let (dx, dy) = addr::THUMB_CROP_OFFSETS[song_idx.min(9)];
        self.draw_vaddr(r, va, card_x + dx, clip_y0 + dy);
        r.reset_clip();
    }

    fn render_song_thumbnail(&mut self, r: &mut Renderer, song_idx: usize, locked: bool) {
        self.render_song_thumbnail_at(r, song_idx, locked, 22, 77);
    }

    /// Exact Song Select (`0x0f`, `0x125e6`): slide anim, 76x76 RO_0x1ce28 thumbnail, FreePlay locks!
    fn render_song_select(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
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
        let locked =
            self.save
                .is_song_locked(self.play_mode, self.selected_diff as usize, song_idx);
        self.render_song_thumbnail(r, song_idx, locked);

        let (disp_idx, disp_total, slash_x) = if self.play_mode == PlayMode::DjMode {
            let pos = DJ_SONGS.iter().position(|&s| s == song_idx).unwrap_or(0);
            (pos + 1, 6, 143)
        } else {
            (song_idx + 1, 10, 135)
        };
        self.draw_fraction_sprites(r, disp_idx, disp_total, slash_x, 153);

        // Song name with exact shadow + foreground (`0x128a0`)
        let title = SONG_TITLES[song_idx];
        r.draw_text_centered(HALF_W - 1, 172, title, name_sh, 1);
        r.draw_text_centered(HALF_W + 1, 174, title, name_sh, 1);
        r.draw_text_centered(HALF_W, 173, title, name_fg, 1);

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
            let start_y = if self.play_mode == PlayMode::DjMode {
                343
            } else {
                313
            };
            self.draw_vaddr(r, addr::START_PILL_BG, HALF_W, start_y);
            self.draw_vaddr(r, addr::START_PILL_LABEL, HALF_W, start_y);
        }
    }

    /// Exact menu number renderer (`0x826a`): italic white digit font (`SCORE_FONT_30[20..30]`),
    /// right-aligned at `(right, y)` stepping `-14` px per digit.
    fn draw_right_aligned_digits(&mut self, r: &mut Renderer, value: u32, right: i32, y: i32) {
        let s = value.to_string();
        let mut x = right;
        for b in s.bytes().rev() {
            let d = (b - b'0') as usize;
            let va = self.assets.score_font_30.get(20 + d).copied().unwrap_or(0);
            if let Some(spr) = self.assets.sprite(va) {
                r.draw_sprite(spr, x, y);
            }
            x -= 14;
        }
    }

    /// Exact fraction sprite counter (`0x80de` / `0x8198`): draws `{cur}/{total}` with big italic
    /// `SCORE_FONT_30[20..30]` numerator and small gray `SMALL_DIGITS_13` denominator + `'/'`.
    /// `slash_x` is the exact X passed to `'/'` (and to the rightmost digit of `cur` at `y - 5`).
    fn draw_fraction_sprites(
        &mut self,
        r: &mut Renderer,
        cur: usize,
        total: usize,
        slash_x: i32,
        y: i32,
    ) {
        // Denominator right of slash (`total` = 6 or 10)
        if total >= 10 {
            let d1 = (total / 10) % 10;
            let d0 = total % 10;
            let va0 = self.assets.small_digits_13.get(d0).copied().unwrap_or(0);
            let va1 = self.assets.small_digits_13.get(d1).copied().unwrap_or(0);
            self.draw_vaddr(r, va0, slash_x + 17, y);
            self.draw_vaddr(r, va1, slash_x + 9, y);
        } else {
            let va = self.assets.small_digits_13.get(total).copied().unwrap_or(0);
            self.draw_vaddr(r, va, slash_x + 9, y);
        }
        // Slash `'/'` (`small_digits_13[10]`)
        let slash_va = self.assets.small_digits_13.get(10).copied().unwrap_or(0);
        self.draw_vaddr(r, slash_va, slash_x, y);
        // Numerator big italic digits right-aligned at `(slash_x, y - 5)`
        self.draw_right_aligned_digits(r, cur as u32, slash_x, y - 5);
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
        self.draw_fraction_sprites(r, idx + 1, 10, 135, 153);
        let name_fg = r.pack_rgb(255, 227, 0);
        let name_sh = r.pack_rgb(132, 65, 0);
        let title = SONG_TITLES[idx];
        r.draw_text_centered(HALF_W - 1, 172, title, name_sh, 1);
        r.draw_text_centered(HALF_W + 1, 174, title, name_sh, 1);
        r.draw_text_centered(HALF_W, 173, title, name_fg, 1);
        let _ = (white, yellow, navy);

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

    /// Exact Settings (`0x04`, `0x15150`) with authentic expanded rows 2/3, 2-line help text,
    /// blinking orange orb knob, and `SMALL_DIGITS_13` slider tick sprites!
    fn render_settings(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);

        self.draw_vaddr(r, addr::MENU_HEADER_SETTINGS, 3, 3);
        let bars = self.assets.settings_bars.clone();
        let knob_small = self.assets.btn_bg_40.get(23).copied().unwrap_or(0);
        let knob_big = self.assets.btn_bg_40.get(31).copied().unwrap_or(knob_small);
        let knob_sel = if (self.state_frame & 1) == 0 {
            knob_small
        } else {
            knob_big
        };

        let sel = self.settings_sel_row;

        // Helper closures for Note Sync & Sound Sync tick sprite rows (`0x8042`)
        let draw_note_ticks = |game: &mut Self, r: &mut Renderer, y: i32| {
            let d = game.assets.small_digits_13.clone();
            let put = |g: &mut Self, r: &mut Renderer, idx: usize, x: i32| {
                if let Some(&va) = d.get(idx) {
                    g.draw_vaddr(r, va, x, y);
                }
            };
            // -2, -1, 0, +1, +2
            put(game, r, 2, 16);
            put(game, r, 11, 8);
            put(game, r, 1, 68);
            put(game, r, 11, 58);
            put(game, r, 0, 114);
            put(game, r, 1, 166);
            put(game, r, 12, 153);
            put(game, r, 2, 212);
            put(game, r, 12, 201);
        };
        let draw_sound_ticks = |game: &mut Self, r: &mut Renderer, y: i32| {
            let d = game.assets.small_digits_13.clone();
            let put = |g: &mut Self, r: &mut Renderer, idx: usize, x: i32| {
                if let Some(&va) = d.get(idx) {
                    g.draw_vaddr(r, va, x, y);
                }
            };
            // -400
            put(game, r, 0, 35);
            put(game, r, 0, 25);
            put(game, r, 4, 15);
            put(game, r, 11, 7);
            // -200
            put(game, r, 0, 84);
            put(game, r, 0, 74);
            put(game, r, 2, 64);
            put(game, r, 11, 56);
            // 0
            put(game, r, 0, 114);
            // +200
            put(game, r, 0, 173);
            put(game, r, 0, 163);
            put(game, r, 2, 153);
            put(game, r, 12, 142);
            // +400
            put(game, r, 0, 222);
            put(game, r, 0, 212);
            put(game, r, 4, 202);
            put(game, r, 12, 191);
        };

        // Draw unselected rows first, then the selected expanded row on top (exact `0x15150` order!)
        let on_spr = bars
            .get(if self.save.vibration { 3 } else { 4 })
            .copied()
            .unwrap_or(0);
        let off_spr = bars
            .get(if !self.save.vibration { 5 } else { 6 })
            .copied()
            .unwrap_or(0);
        let bar_va = bars.first().copied().unwrap_or(0);
        let kx2 = 21 + (self.save.note_sync_idx.min(4) as i32) * 49;
        let kx3 = 21 + (self.save.sound_sync_idx.min(4) as i32) * 49;

        // 1. Unselected Row 1 (Vibration) when sel != 1
        if sel != 1 {
            self.draw_settings_row_unsel(r, 7, 81, 226);
            self.draw_vaddr(r, addr::LABEL_VIBRATION, 12, 83);
            self.draw_vaddr(r, on_spr, 38, 107);
            self.draw_vaddr(r, off_spr, 142, 107);
        }

        // 2. Unselected Row 2 (Note Sync) when sel != 2
        if sel != 2 {
            self.draw_settings_row_unsel(r, 7, 150, 226);
            self.draw_vaddr(r, addr::LABEL_NOTE_SYNC, 12, 152);
            self.draw_vaddr(r, bar_va, 12, 175);
            draw_note_ticks(self, r, 197);
            self.draw_vaddr(r, knob_small, kx2, 185);
        }

        // 3. Unselected Row 3 (Sound Sync) when sel != 3
        if sel != 3 {
            let y3 = if sel == 2 { 255 } else { 219 };
            self.draw_settings_row_unsel(r, 7, y3, 226);
            self.draw_vaddr(r, addr::LABEL_SOUND_SYNC, 12, y3 + 2);
            self.draw_vaddr(r, bar_va, 12, y3 + 25);
            draw_sound_ticks(self, r, y3 + 47);
            self.draw_vaddr(r, knob_small, kx3, y3 + 35);
        }

        // 4. Selected Row drawn last so its 5px white frame sits cleanly on top
        match sel {
            1 => {
                self.draw_settings_row_sel(r, 2, 74, 236, 76);
                self.draw_vaddr(r, addr::LABEL_VIBRATION_SEL, 12, 83);
                self.draw_vaddr(r, on_spr, 38, 107);
                self.draw_vaddr(r, off_spr, 142, 107);
            }
            2 => {
                self.draw_settings_row_sel(r, 2, 143, 236, 112);
                self.draw_vaddr(r, addr::LABEL_NOTE_SYNC_SEL, 12, 152);
                r.draw_text(17, 178, "Sync the notes with your music", white, 1);
                r.draw_text(17, 193, "Using ths controller.", white, 1);
                self.draw_vaddr(r, bar_va, 12, 212);
                draw_note_ticks(self, r, 233);
                self.draw_vaddr(r, knob_sel, kx2, 222);
            }
            _ => {
                self.draw_settings_row_sel(r, 2, 212, 236, 112);
                self.draw_vaddr(r, addr::LABEL_SOUND_SYNC_SEL, 12, 221);
                r.draw_text(17, 247, "It the music gets gradually slower,", white, 1);
                r.draw_text(17, 262, "use this controller to sync.", white, 1);
                self.draw_vaddr(r, bar_va, 12, 281);
                draw_sound_ticks(self, r, 302);
                self.draw_vaddr(r, knob_sel, kx3, 291);
            }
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

    /// High Scores Step 2: Difficulty Select (`0x08`, `0x15288`).
    fn render_hs_diff(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        // Top-left selected Mode badge + right-shifted HIGH SCORE header (`x=70`)
        let (mode_icon, mode_lbl) = match self.hs_mode {
            PlayMode::DjMode => (addr::ICON_DJ, addr::LABEL_DJ),
            PlayMode::Crazy => (addr::ICON_CRAZY, addr::LABEL_CRAZY),
            _ => (addr::ICON_FREEPLAY, addr::LABEL_FREEPLAY),
        };
        self.draw_vaddr(r, addr::CIRCLE_BTN, 31, 9);
        self.draw_vaddr(r, mode_icon, 31, 9);
        self.draw_vaddr(r, mode_lbl, 48, 52);
        self.draw_vaddr(r, addr::MENU_HEADER_HIGHSCORE, 70, 3);

        let items = [
            (60, 140, addr::ICON_EASY, addr::LABEL_EASY),
            (180, 140, addr::ICON_NORMAL, addr::LABEL_NORMAL),
            (120, 260, addr::ICON_HARD, addr::LABEL_HARD),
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
        let name_fg = r.pack_rgb(255, 227, 0);
        let name_sh = r.pack_rgb(132, 65, 0);

        if self.slide_timer > 0 {
            self.draw_gloss_card(r, -54, HALF_H - 93, 156, 156);
            self.draw_gloss_card(r, 138, HALF_H - 93, 156, 156);
            return;
        }
        self.draw_gloss_card(r, -76, 115, 104, 104);
        self.draw_gloss_card(r, 212, 115, 104, 104);
        self.draw_gloss_card(r, 23, 45, 195, 310);

        let song_idx = self.hs_song.min(9);
        self.render_song_thumbnail_at(r, song_idx, false, 23, 66);

        let (disp_idx, disp_total, slash_x) = if self.hs_mode == PlayMode::DjMode {
            let pos = DJ_SONGS.iter().position(|&s| s == song_idx).unwrap_or(0);
            (pos + 1, 6, 143)
        } else {
            (song_idx + 1, 10, 135)
        };
        self.draw_fraction_sprites(r, disp_idx, disp_total, slash_x, 142);

        let title = SONG_TITLES[song_idx];
        r.draw_text_centered(HALF_W - 1, 161, title, name_sh, 1);
        r.draw_text_centered(HALF_W + 1, 163, title, name_sh, 1);
        r.draw_text_centered(HALF_W, 162, title, name_fg, 1);

        let rec = self
            .save
            .record(self.hs_mode, self.hs_diff as usize, song_idx);
        let rank_idx = if rec.high_score == 0 {
            6
        } else {
            (rec.rank as usize).min(6)
        };
        self.draw_vaddr(r, addr::LABEL_RANK, 41, 180);
        if let Some(&rspr) = self.assets.rank_mini.get(rank_idx) {
            self.draw_vaddr(r, rspr, 182, 179);
        }
        self.draw_vaddr(r, addr::LABEL_SCORE, 41, 207);
        self.draw_right_aligned_digits(r, rec.high_score, 199, 209);

        // Exact Oracle row order: Good (`stat0`), Perfect (`stat1`), Combo (`stat2`), Max Combo (`stat3`)
        self.draw_vaddr(r, addr::LABEL_GOOD, 41, 234);
        self.draw_right_aligned_digits(r, rec.stat0, 199, 236);

        self.draw_vaddr(r, addr::LABEL_PERFECT, 41, 259);
        self.draw_right_aligned_digits(r, rec.stat1, 199, 261);

        self.draw_vaddr(r, addr::LABEL_COMBO, 41, 287);
        self.draw_right_aligned_digits(r, rec.stat2, 199, 289);

        self.draw_vaddr(r, addr::LABEL_MAX_COMBO, 41, 312);
        self.draw_right_aligned_digits(r, rec.stat3, 199, 314);

        // Top-left Difficulty badge + right-shifted HIGH SCORE header (drawn on top of card!)
        let (diff_icon, diff_lbl) = match self.hs_diff {
            Difficulty::Easy => (addr::ICON_EASY, addr::LABEL_EASY),
            Difficulty::Normal => (addr::ICON_NORMAL, addr::LABEL_NORMAL),
            Difficulty::Hard => (addr::ICON_HARD, addr::LABEL_HARD),
        };
        self.draw_vaddr(r, addr::CIRCLE_BTN, 31, 9);
        self.draw_vaddr(r, diff_icon, 31, 9);
        self.draw_vaddr(r, diff_lbl, 31, 52);
        self.draw_vaddr(r, addr::MENU_HEADER_HIGHSCORE, 70, 3);

        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 21, 167);
        self.draw_vaddr(r, addr::LEFT_ARROW, 21, 167);
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 219, 167);
        self.draw_vaddr(r, addr::RIGHT_ARROW, 219, 167);
    }

    fn render_gameplay_and_pause(&mut self, r: &mut Renderer) {
        if let Some(sess) = &self.session {
            sess.render(r, &mut self.assets);
            if sess.paused {
                // Exact Pause Overlay (`0x0b`, `0x17a48`): 4 long-pill menu buttons; the PAUSE
                // header is drawn only while they are idle at full size (`0xa554`: step 4).
                if self.anim_step == 4 {
                    self.draw_vaddr(r, addr::PAUSE_HEADER, HALF_W, 153);
                }
                let labels = [
                    (addr::LABEL_RESTART, addr::LABEL_RESTART_PRESSED),
                    (addr::MENU_MAIN_LABELS[2], addr::MENU_MAIN_LABELS_PRESSED[2]),
                    (addr::MENU_MAIN_LABELS[3], addr::MENU_MAIN_LABELS_PRESSED[3]),
                    (addr::LABEL_MAIN_MENU, addr::LABEL_MAIN_MENU_PRESSED),
                ];
                for (i, lbl) in labels.into_iter().enumerate() {
                    let cy = 170 + (i as i32) * 40;
                    self.draw_menu_button(r, BTN_LONG_PILL, i as i32, HALF_W, cy, lbl);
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
                self.draw_vaddr_flip(r, sp, HALF_W - 1, 230, 1);
            }
            if let Some(&cont) = go.get(9) {
                self.draw_vaddr(r, cont, HALF_W, 310);
            }
            let phase = (self.state_frame.saturating_sub(1) as usize) & 1;
            if let Some(&swirl) = go.get(7 + phase) {
                self.draw_vaddr_flip(r, swirl, 75, 220, 0);
                self.draw_vaddr_flip(r, swirl, 164, 220, 1);
            }
            if let Some(&cry) = go.get(5 + phase) {
                self.draw_vaddr(r, cry, HALF_W, 220);
            }
            let off = if self.state_frame < 8 {
                GAMEOVER_BOUNCE[(self.state_frame - 4).clamp(0, 3) as usize]
            } else {
                (phase as i32) * 4
            };
            self.draw_vaddr(r, addr::GAME_OVER_LEFT, HALF_W, 100 - off);
            self.draw_vaddr(r, addr::GAME_OVER_RIGHT, HALF_W, 100 + off);

            // YES (left) & NO (right) on narrow glossy pills (`0x18e48`).
            self.draw_vaddr(r, addr::GAMEOVER_PILL, 43, 333);
            self.draw_vaddr(r, addr::UI_TEXT_YES, 43, 333);
            self.draw_vaddr(r, addr::GAMEOVER_PILL, 197, 333);
            self.draw_vaddr(r, addr::UI_TEXT_NO, 197, 333);
            return;
        }

        // Stage Clear (`0xed32`):
        // - Boss stages (`2, 5, 8, 9`): animated Hyperspace Tunnel + sinking defeated Boss +
        //   sliding HP/Score HUD + 7 looping explosions + billowing bottom smoke (`frames 0..21`),
        //   then the Result Card zooms in (`frames 22..29`).
        // - Normal stages (`0x0f23a`): the puzzle finishes and a row of sparkling Tuneys rises
        //   (`frames 0..19`), then the finished picture with the Result Card zooming in (`0xaf52`).
        // - DJ mode (`0x0ed3e`): the DJ stage with the Result Card zooming in straight away.
        // The card zooms with the menu button step (`[0x0170647c + 0x28]`) and, after a button is
        // tapped, slides up 80 px a step (`(step - 4) * 400 / 5`) while the buttons shrink.
        if let Some(defeat) = self.boss_defeat.clone() {
            defeat
                .boss
                .render_bg(r, &mut self.assets, defeat.song_idx, 2, self.state_frame);
            defeat.boss.render(
                r,
                &mut self.assets,
                defeat.song_idx,
                2,
                100,
                100,
                self.state_frame,
            );
            // Exact `0x0ed7a..0x0ed8c`: slide HP gauge & score HUD upward by `-frame * 4`
            if self.state_frame < 12 {
                if let Some(sess) = &self.session {
                    sess.render_hp_bar_offset(r, &mut self.assets, -self.state_frame * 4);
                    sess.render_score_digits_at(r, &mut self.assets, 30 - self.state_frame * 4);
                }
            }
            if self.state_frame < 22 {
                // Exact `0x0d4b0..0x0d4d0`: 7 looping fiery explosions (`0x013c0784[age % 8]`)
                if !self.assets.boss_explosions.is_empty() {
                    let exp_len = self.assets.boss_explosions.len();
                    for slot in &defeat.explosions {
                        let idx = (slot.age.max(0) as usize) % exp_len;
                        let va = self.assets.boss_explosions[idx];
                        self.draw_vaddr(r, va, slot.x, slot.y);
                    }
                }
                // Exact `0x0edbe..0x0edd6`: billowing bottom smoke (`0x013c6578[frame % 4]`) at `(120, 400)`
                if !self.assets.boss_defeat_smoke.is_empty() {
                    let smk_idx =
                        (self.state_frame.max(0) as usize) % self.assets.boss_defeat_smoke.len();
                    let va = self.assets.boss_defeat_smoke[smk_idx];
                    self.draw_vaddr(r, va, HALF_W, SCREEN_HEIGHT as i32);
                }
                return;
            }
        } else if self.play_mode == PlayMode::DjMode {
            if let Some(sess) = &self.session {
                sess.render_dj_background(r, &mut self.assets);
            }
        } else if self.state_frame < 20 {
            if let Some(sess) = &self.session {
                sess.render_stage_clear(r, &mut self.assets, self.state_frame);
            }
            return;
        } else {
            // Exact `0x0f392`: the finished puzzle picture (`LEVEL_BG[song - song / 3]`).
            let song_idx = self.selected_song.min(9);
            let bg_idx = (song_idx - song_idx / 3) % self.assets.level_bgs.len().max(1);
            let bg_va = self.assets.level_bgs.get(bg_idx).copied().unwrap_or(0);
            self.draw_vaddr(r, bg_va, 0, 0);
        }

        // Result buttons (type 2 pills at `(43, 382)` / `(197, 382)`, `0x0f684`), drawn by the
        // menu button routine once set up (`0x19a22`).
        let (left_lbl, right_lbl) = if self.play_mode == PlayMode::Story {
            (
                (addr::UI_TEXT_EXIT, addr::UI_TEXT_EXIT_PRESSED),
                (addr::UI_TEXT_NEXT, addr::UI_TEXT_NEXT_PRESSED),
            )
        } else {
            (
                (addr::UI_TEXT_RETRY, addr::UI_TEXT_RETRY_PRESSED),
                (addr::UI_TEXT_EXIT, addr::UI_TEXT_EXIT_PRESSED),
            )
        };
        let buttons = self.state_frame >= self.result_buttons_from();

        let step = self.anim_step;
        if step < 4 {
            // Exact `0x0ede4` / `0xaf7e` zoom: `234 x 230` scaled by `(step + 1) / 3`.
            let w = (234 * (step + 1)) / 3;
            let h = (230 * (step + 1)) / 3;
            self.draw_gloss_card(r, HALF_W - w / 2 - 1, HALF_H - h / 2 - 1, w, h);
            if buttons {
                self.draw_menu_button(r, BTN_MEDIUM_PILL, 0, 43, 382, left_lbl);
                self.draw_menu_button(r, BTN_MEDIUM_PILL, 1, 197, 382, right_lbl);
            }
            return;
        }
        if step > 4 {
            // Exit: only the card, sliding up (`0x0ee46` returns before the contents).
            self.draw_gloss_card(r, 2, 84 - (step - 4) * 80, 234, 230);
            if buttons {
                self.draw_menu_button(r, BTN_MEDIUM_PILL, 0, 43, 382, left_lbl);
                self.draw_menu_button(r, BTN_MEDIUM_PILL, 1, 197, 382, right_lbl);
            }
            return;
        }

        let sub = self.state_frame - self.result_card_start();
        if buttons {
            self.draw_menu_button(r, BTN_MEDIUM_PILL, 0, 43, 382, left_lbl);
            self.draw_menu_button(r, BTN_MEDIUM_PILL, 1, 197, 382, right_lbl);
        }
        if sub <= 0 {
            // `0x0eee2`: the card's contents start one frame into its timeline.
            self.draw_gloss_card(r, 2, 84, 234, 230);
            return;
        }
        let bounce_y = match sub {
            17 => 5,
            18 => -10,
            _ => 0,
        };
        let box_y = 84 + bounce_y;
        self.draw_gloss_card(r, 2, box_y, 234, 230);
        if let Some(&hdr) = self.assets.pause_hdrs.first() {
            self.draw_vaddr(r, hdr, HALF_W, box_y + 3);
        }

        // Rows 0..3 (`Good`, `Perfect`, `Combo`, `Max Combo`)
        self.draw_vaddr(r, addr::LABEL_GOOD, 16, box_y + 22);
        self.draw_right_aligned_digits(r, res.great_good, 224, box_y + 24);

        self.draw_vaddr(r, addr::LABEL_PERFECT, 16, box_y + 45);
        self.draw_right_aligned_digits(r, res.perfect, 224, box_y + 47);

        self.draw_vaddr(r, addr::LABEL_COMBO, 16, box_y + 69);
        self.draw_right_aligned_digits(r, res.total_hit_combo_pts, 224, box_y + 71);

        self.draw_vaddr(r, addr::LABEL_MAX_COMBO, 16, box_y + 92);
        self.draw_right_aligned_digits(r, res.max_combo, 224, box_y + 94);

        // White divider (`FillRect(16, box_y+125, 225, box_y+128)` inclusive -> `210x4`)
        r.fill_rect(16, box_y + 125, 210, 4, white);

        // Score
        self.draw_vaddr(r, addr::LABEL_SCORE, 16, box_y + 140);
        self.draw_right_aligned_digits(r, res.score, 224, box_y + 142);

        // World Opened / Accuracy % (`LABEL_WORLD_OPENED` + large red `COMBO_DIGITS_11`)
        let shown_acc = if sub < 6 {
            0
        } else {
            (res.accuracy_pct * ((sub.min(15) - 5) as u32)) / 10
        };
        self.draw_vaddr(r, addr::LABEL_WORLD_OPENED, 16, box_y + 164);
        let pct_va = self.assets.combo_digits[10];
        self.draw_vaddr(r, pct_va, 194, box_y + 164);
        let acc_s = shown_acc.to_string();
        let mut ax = 174;
        for b in acc_s.bytes().rev() {
            let d = (b - b'0') as usize;
            let dva = self.assets.combo_digits[d.min(9)];
            self.draw_vaddr(r, dva, ax, box_y + 164);
            ax -= 25;
        }

        // Big 2x-scaled Rank Stamp + bottom buttons at `sub >= 15`
        if sub >= 15 {
            if let Some(&rspr) = self.assets.rank_big.get((res.rank as usize).min(6)) {
                let blend = if sub == 15 {
                    BlendMode::Src50Dst50
                } else {
                    BlendMode::Opaque
                };
                if let Some(spr) = self.assets.sprite(rspr) {
                    r.draw_image_ex(spr, 151, box_y + 155, 0, blend, true);
                }
            }
            // DJ mode never sets up menu buttons (`0x192a6` skips `0x0f64e`): plain pills.
            if !buttons {
                self.draw_vaddr(r, addr::START_PILL_BG, 43, 382);
                self.draw_vaddr(r, left_lbl.0, 43, 382);
                self.draw_vaddr(r, addr::START_PILL_BG, 197, 382);
                self.draw_vaddr(r, right_lbl.0, 197, 382);
            }
        }
    }
}
