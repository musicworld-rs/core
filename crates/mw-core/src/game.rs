//! Clean-room 1:1 Music World state machine (`mw-core`).
//!
//! Covers Splash, Title, MainMenu, GameMode (Story / Free Play / DJ / Crazy),
//! Difficulty, 5-page animated Instructions, Intro Cutscene, Story World Map,
//! Song Select, JukeBox, Settings, High Scores, Rhythm Gameplay, and Results.

use crate::assets::{addr, AssetBank};
use crate::audio::AudioCommand;
use crate::gameplay::{GameplaySession, PlayMode};
use crate::renderer::Renderer;
use crate::save::SaveData;
use mw_pxo::audio::{MidiTrack, WavSfx};
use mw_pxo::songs::{load_chart, load_song_table, Difficulty, SongMeta};
use mw_pxo::{PxoFile, Result};
use std::path::PathBuf;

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
    GameMode,
    Difficulty,
    Instructions,
    IntroCutscene,
    WorldMap,
    SongSelect,
    JukeBox,
    Settings,
    HighScore,
    Gameplay,
    Result,
    WorldUnlockCutscene,
}

const SYNC_STEPS_MS: [i32; 5] = [-100, -50, 0, 50, 100];

/// Tuney standing positions on each of the 4 World Map islands.
const WORLD_TUNEY_POS: [(i32, i32); 4] = [
    (162, 325), // World 1: Flower Garden
    (68, 255),  // World 2: Jungle
    (148, 165), // World 3: Future City
    (56, 84),   // Final: Dark Moon
];

pub struct MusicWorldGame {
    pub assets: AssetBank,
    pub songs: [SongMeta; 10],
    pub state: GameState,
    pub save: SaveData,
    pub save_path: Option<PathBuf>,
    pub volume: u8, // 0..=7
    pub exit_requested: bool,

    state_time_ms: f64,
    menu_anim_ms: f64,
    play_mode: PlayMode,
    selected_song: usize,
    selected_diff: Difficulty,
    inst_page: usize,       // 0..=4 (1/5 .. 5/5)
    inst_from_story: bool,  // true when entered via Story Mode first-play
    cutscene_phase: u8,     // 0 = Orchestra, 1 = Invasion
    unlock_cutscene_world: usize, // 1=Jungle, 2=FutureCity, 3=DarkMoon, 4=GrandEnding
    jukebox_idx: usize,
    jukebox_playing: bool,
    session: Option<GameplaySession>,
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
        Ok(Self {
            assets,
            songs,
            state: GameState::Splash,
            volume: if save.sound_on { 6 } else { 0 },
            save,
            save_path,
            exit_requested: false,
            state_time_ms: 0.0,
            menu_anim_ms: 0.0,
            play_mode: PlayMode::Story,
            selected_song: 0,
            selected_diff: Difficulty::Easy,
            inst_page: 0,
            inst_from_story: false,
            cutscene_phase: 0,
            unlock_cutscene_world: 0,
            jukebox_idx: 0,
            jukebox_playing: false,
            session: None,
            audio_queue: Vec::new(),
        })
    }

    fn persist_save(&self) {
        if let Some(p) = &self.save_path {
            self.save.save_file(p);
        }
    }

    pub fn sync_offset_ms(&self) -> i32 {
        SYNC_STEPS_MS[self.save.sync_idx.min(4)]
    }

    pub fn session(&self) -> Option<&GameplaySession> {
        self.session.as_ref()
    }

    pub fn drain_audio_commands(&mut self) -> Vec<AudioCommand> {
        std::mem::take(&mut self.audio_queue)
    }

    pub fn set_volume(&mut self, vol: u8) {
        self.volume = vol.min(7);
        self.save.sound_on = self.volume > 0;
        self.audio_queue.push(AudioCommand::SetVolume(self.volume));
        self.persist_save();
    }

    pub fn toggle_pause(&mut self) {
        if let Some(sess) = &mut self.session {
            if self.state == GameState::Gameplay {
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
        if self.state == GameState::Gameplay {
            if let Some(sess) = &mut self.session {
                sess.on_lane_key(lane);
            }
        }
    }

    fn enter_state(&mut self, next: GameState) {
        self.state = next;
        self.state_time_ms = 0.0;
        self.menu_anim_ms = 0.0;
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
                self.cutscene_phase = 0;
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: MidiTrack::IntroFanfare,
                    looping: false,
                });
            }
            _ => {}
        }
    }

    fn start_song(&mut self, mode: PlayMode, song_idx: usize, diff: Difficulty) {
        let actual_diff = if mode == PlayMode::Crazy {
            Difficulty::Hard
        } else {
            diff
        };
        let meta = self.songs[song_idx];
        let chart = match load_chart(self.assets.pxo(), meta, actual_diff, self.sync_offset_ms()) {
            Ok(c) => c,
            Err(_) => return,
        };
        let (sess, mut cmds) = GameplaySession::new(mode, chart);
        self.audio_queue.append(&mut cmds);
        self.session = Some(sess);
        self.state = GameState::Gameplay;
        self.state_time_ms = 0.0;
        self.audio_queue.push(AudioCommand::PlayMidi {
            track: meta.track,
            looping: false,
        });
    }

    pub fn update(&mut self, dt_ms: f64, audio_clock_ms: Option<f64>) {
        self.state_time_ms += dt_ms;
        self.menu_anim_ms += dt_ms;

        match self.state {
            GameState::Splash => {
                if self.state_time_ms >= 2200.0 {
                    self.enter_state(GameState::Title);
                }
            }
            GameState::IntroCutscene => {
                if self.cutscene_phase == 0 && self.state_time_ms >= 4200.0 {
                    self.cutscene_phase = 1;
                    self.state_time_ms = 0.0;
                    self.audio_queue.push(AudioCommand::PlayWav(WavSfx::CutsceneBang));
                    self.audio_queue.push(AudioCommand::PlayMidi {
                        track: MidiTrack::IntroAttack,
                        looping: false,
                    });
                } else if self.cutscene_phase == 1 && self.state_time_ms >= 4500.0 {
                    self.enter_state(GameState::WorldMap);
                }
            }
            GameState::Gameplay => {
                let finished = self
                    .session
                    .as_mut()
                    .and_then(|s| s.update(dt_ms, audio_clock_ms));
                if let Some(cleared) = finished {
                    self.finish_stage(cleared);
                }
            }
            _ => {}
        }
    }

    fn finish_stage(&mut self, cleared: bool) {
        let mut world_unlocked = false;
        let mut unlock_world_id = 0usize;
        if let Some(sess) = &self.session {
            let si = sess.chart.song.index;
            let di = sess.chart.difficulty as usize;
            match sess.mode {
                PlayMode::DjMode => {
                    if sess.score > self.save.dj_scores[si][di] {
                        self.save.dj_scores[si][di] = sess.score;
                    }
                }
                PlayMode::Crazy => {
                    if sess.score > self.save.crazy_scores[si] {
                        self.save.crazy_scores[si] = sess.score;
                    }
                }
                PlayMode::Story | PlayMode::FreePlay => {
                    if sess.score > self.save.high_scores[si][di] {
                        self.save.high_scores[si][di] = sess.score;
                    }
                    if cleared && sess.mode == PlayMode::Story {
                        if si >= self.save.story_unlocked_stage && si < 9 {
                            let prev_world = self.songs[si].world;
                            self.save.story_unlocked_stage = si + 1;
                            if self.songs[si + 1].world > prev_world {
                                world_unlocked = true;
                                unlock_world_id = self.songs[si + 1].world;
                            }
                        } else if si == 2 || si == 5 || si == 8 {
                            // Replay Boss clear still triggers boss defeat celebration
                            unlock_world_id = self.songs[si].world + 1;
                        }
                        self.save.freeplay_unlocked = true;
                        if si == 9 {
                            self.save.hard_unlocked = true;
                            self.save.crazy_unlocked = true;
                            world_unlocked = true;
                            unlock_world_id = 4; // Grand Ending Orchestra Celebration!
                        }
                    }
                }
            }
        }
        self.persist_save();
        self.unlock_cutscene_world = unlock_world_id;

        self.state = GameState::Result;
        self.state_time_ms = 0.0;
        if cleared {
            self.audio_queue.push(AudioCommand::PlayWav(if world_unlocked {
                WavSfx::WorldUnlock
            } else {
                WavSfx::LevelGrade
            }));
            self.audio_queue.push(AudioCommand::PlayMidi {
                track: if unlock_world_id == 4 {
                    MidiTrack::IntroFanfare
                } else {
                    MidiTrack::ScoreCounting
                },
                looping: false,
            });
        } else {
            self.audio_queue.push(AudioCommand::PlayMidi {
                track: MidiTrack::GameOver,
                looping: false,
            });
        }
    }

    pub fn on_touch(&mut self, action: TouchAction, x: i32, y: i32) {
        match self.state {
            GameState::Splash => {
                if action == TouchAction::Down {
                    self.enter_state(GameState::Title);
                }
            }
            GameState::Title => {
                if action == TouchAction::Up {
                    self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                    self.enter_state(GameState::MainMenu);
                }
            }
            GameState::MainMenu => self.touch_main_menu(action, x, y),
            GameState::GameMode => self.touch_game_mode(action, x, y),
            GameState::Difficulty => self.touch_difficulty(action, x, y),
            GameState::Instructions => self.touch_instructions(action, x, y),
            GameState::IntroCutscene => {
                if action == TouchAction::Up {
                    self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                    self.audio_queue.push(AudioCommand::StopBgm);
                    self.enter_state(GameState::WorldMap);
                }
            }
            GameState::WorldMap => self.touch_world_map(action, x, y),
            GameState::SongSelect => self.touch_song_select(action, x, y),
            GameState::JukeBox => self.touch_jukebox(action, x, y),
            GameState::Settings => self.touch_settings(action, x, y),
            GameState::HighScore => {
                if action == TouchAction::Up && (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
                    self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
                    self.enter_state(GameState::MainMenu);
                }
            }
            GameState::Gameplay => self.touch_gameplay(action, x, y),
            GameState::Result => self.touch_result(action, x, y),
            GameState::WorldUnlockCutscene => {
                if action == TouchAction::Up {
                    self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                    self.audio_queue.push(AudioCommand::StopBgm);
                    self.unlock_cutscene_world = 0;
                    self.enter_state(GameState::WorldMap);
                }
            }
        }
    }

    fn touch_main_menu(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        for i in 0..6 {
            let cy = 105 + (i as i32) * 40;
            if (x - 120).abs() <= 90 && (y - cy).abs() <= 17 {
                self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
                match i {
                    0 => self.enter_state(GameState::GameMode),
                    1 => self.enter_state(GameState::JukeBox),
                    2 => {
                        self.inst_page = 0;
                        self.inst_from_story = false;
                        self.enter_state(GameState::Instructions);
                    }
                    3 => self.enter_state(GameState::Settings),
                    4 => self.enter_state(GameState::HighScore),
                    5 => self.exit_requested = true,
                    _ => {}
                }
                return;
            }
        }
        if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::Title);
        }
    }

    fn touch_game_mode(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::MainMenu);
            return;
        }
        // 4 circle buttons: Story(60,137), FreePlay(180,137), DJ(60,260), Crazy(180,260)
        let hit = |cx: i32, cy: i32| (x - cx).pow(2) + (y - cy).pow(2) <= 50 * 50;
        if hit(60, 137) {
            self.play_mode = PlayMode::Story;
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::Difficulty);
        } else if hit(180, 137) {
            self.play_mode = PlayMode::FreePlay;
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::Difficulty);
        } else if hit(60, 260) {
            self.play_mode = PlayMode::DjMode;
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::Difficulty);
        } else if hit(180, 260) {
            self.play_mode = PlayMode::Crazy;
            self.selected_diff = Difficulty::Hard;
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.enter_state(GameState::SongSelect);
        }
    }

    fn touch_difficulty(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::GameMode);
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
        if let Some(diff) = chosen {
            self.selected_diff = diff;
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            if self.play_mode == PlayMode::Story {
                if !self.save.tutorial_seen {
                    self.inst_page = 0;
                    self.inst_from_story = true;
                    self.enter_state(GameState::Instructions);
                } else {
                    self.enter_state(GameState::WorldMap);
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
        // Back button (17, 383)
        if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(if self.inst_from_story {
                GameState::Difficulty
            } else {
                GameState::MainMenu
            });
            return;
        }
        // Left arrow (20, 54)
        if self.inst_page > 0 && (x - 20).abs() <= 24 && (y - 54).abs() <= 24 {
            self.inst_page -= 1;
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        // Right arrow (222, 54)
        if self.inst_page < 4 && (x - 222).abs() <= 24 && (y - 54).abs() <= 24 {
            self.inst_page += 1;
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        // START button on page 5/5 (120, 378)
        if self.inst_page == 4 && (x - 120).abs() <= 68 && (y - 378).abs() <= 22 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.save.tutorial_seen = true;
            self.persist_save();
            if self.inst_from_story {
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
        // Back button (17, 383)
        if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::Difficulty);
            return;
        }
        // Checkmark START button (223, 383)
        if (x - 223).abs() <= 24 && (y - 383).abs() <= 24 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.start_song(PlayMode::Story, self.selected_song, self.selected_diff);
            return;
        }
        // Stage prev/next on top bar (y = 50..80)
        if y >= 42 && y <= 84 {
            if x < 64 {
                self.selected_song = (self.selected_song + 9) % 10;
                self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
                return;
            }
            if x > 176 {
                self.selected_song = (self.selected_song + 1) % 10;
                self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
                return;
            }
        }
        // Tap directly on one of the 4 World Islands
        for (w, &(wx, wy)) in WORLD_TUNEY_POS.iter().enumerate() {
            if (x - wx).pow(2) + (y - wy).pow(2) <= 52 * 52 {
                self.selected_song = match w {
                    0 => 0,
                    1 => 3,
                    2 => 6,
                    _ => 9,
                };
                self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
                return;
            }
        }
    }

    fn touch_song_select(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(if self.play_mode == PlayMode::Crazy {
                GameState::GameMode
            } else {
                GameState::Difficulty
            });
            return;
        }
        if (y - 182).abs() <= 34 && x < 56 {
            if self.play_mode == PlayMode::DjMode {
                const DJ_SONGS: [usize; 6] = [0, 1, 3, 4, 6, 7];
                let pos = DJ_SONGS.iter().position(|&s| s == self.selected_song).unwrap_or(0);
                self.selected_song = DJ_SONGS[(pos + DJ_SONGS.len() - 1) % DJ_SONGS.len()];
            } else {
                self.selected_song = (self.selected_song + 9) % 10;
            }
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        if (y - 182).abs() <= 34 && x > 184 {
            if self.play_mode == PlayMode::DjMode {
                const DJ_SONGS: [usize; 6] = [0, 1, 3, 4, 6, 7];
                let pos = DJ_SONGS.iter().position(|&s| s == self.selected_song).unwrap_or(0);
                self.selected_song = DJ_SONGS[(pos + 1) % DJ_SONGS.len()];
            } else {
                self.selected_song = (self.selected_song + 1) % 10;
            }
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            return;
        }
        if (x - 120).abs() <= 90 && (y - 343).abs() <= 26 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.start_song(self.play_mode, self.selected_song, self.selected_diff);
        }
    }

    fn touch_jukebox(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::MainMenu);
            return;
        }
        if (x - 63).abs() <= 26 && (y - 306).abs() <= 26 {
            self.jukebox_idx = (self.jukebox_idx + MidiTrack::ALL.len() - 1) % MidiTrack::ALL.len();
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            if self.jukebox_playing {
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: MidiTrack::ALL[self.jukebox_idx],
                    looping: true,
                });
            }
            return;
        }
        if (x - 177).abs() <= 26 && (y - 306).abs() <= 26 {
            self.jukebox_idx = (self.jukebox_idx + 1) % MidiTrack::ALL.len();
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            if self.jukebox_playing {
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: MidiTrack::ALL[self.jukebox_idx],
                    looping: true,
                });
            }
            return;
        }
        if (x - 120).pow(2) + (y - 322).pow(2) <= 38 * 38 {
            self.jukebox_playing = !self.jukebox_playing;
            if self.jukebox_playing {
                self.audio_queue.push(AudioCommand::PlayMidi {
                    track: MidiTrack::ALL[self.jukebox_idx],
                    looping: true,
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
        if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.enter_state(GameState::MainMenu);
            return;
        }
        if (y - 140).abs() <= 22 {
            if x < 100 && self.volume > 0 {
                self.set_volume(self.volume - 1);
                self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            } else if x > 140 && self.volume < 7 {
                self.set_volume(self.volume + 1);
                self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            }
            return;
        }
        if (y - 230).abs() <= 22 {
            if x < 100 && self.save.sync_idx > 0 {
                self.save.sync_idx -= 1;
                self.persist_save();
                self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            } else if x > 140 && self.save.sync_idx + 1 < SYNC_STEPS_MS.len() {
                self.save.sync_idx += 1;
                self.persist_save();
                self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSwitch));
            }
        }
    }

    fn touch_gameplay(&mut self, action: TouchAction, x: i32, y: i32) {
        let paused = self.session.as_ref().map(|s| s.paused).unwrap_or(false);
        if paused {
            if action != TouchAction::Up {
                return;
            }
            if (x - 120).abs() <= 90 && (y - 170).abs() <= 18 {
                self.toggle_pause();
            } else if (x - 120).abs() <= 90 && (y - 210).abs() <= 18 {
                self.start_song(self.play_mode, self.selected_song, self.selected_diff);
            } else if (x - 120).abs() <= 90 && (y - 250).abs() <= 18 {
                self.audio_queue.push(AudioCommand::StopBgm);
                self.enter_state(if self.play_mode == PlayMode::Story {
                    GameState::WorldMap
                } else {
                    GameState::SongSelect
                });
            } else if (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
                self.toggle_pause();
            }
            return;
        }

        if action == TouchAction::Down && (x - 17).abs() <= 20 && (y - 383).abs() <= 20 {
            self.toggle_pause();
            return;
        }

        if let Some(sess) = &mut self.session {
            match action {
                TouchAction::Down => sess.on_touch_down(x, y),
                TouchAction::Move => sess.on_touch_move(x, y),
                TouchAction::Up => sess.on_touch_up(),
            }
        }
    }

    fn touch_result(&mut self, action: TouchAction, x: i32, y: i32) {
        if action != TouchAction::Up {
            return;
        }
        if (x - 120).abs() <= 90 && (y - 305).abs() <= 20 {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuSelect));
            self.start_song(self.play_mode, self.selected_song, self.selected_diff);
            return;
        }
        if ((x - 120).abs() <= 90 && (y - 350).abs() <= 20)
            || ((x - 17).abs() <= 20 && (y - 383).abs() <= 20)
        {
            self.audio_queue.push(AudioCommand::PlayWav(WavSfx::MenuBack));
            self.audio_queue.push(AudioCommand::StopBgm);
            if self.play_mode == PlayMode::Story {
                if self.session.as_ref().map(|s| s.cleared).unwrap_or(false) && self.selected_song < 9 {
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
                        self.audio_queue.push(AudioCommand::PlayWav(WavSfx::WorldUnlock));
                    }
                } else {
                    self.enter_state(GameState::WorldMap);
                }
            } else {
                self.enter_state(GameState::SongSelect);
            }
        }
    }

    pub fn render(&mut self, r: &mut Renderer) {
        r.reset_clip();
        r.set_brightness(3);

        match self.state {
            GameState::Splash => self.render_splash(r),
            GameState::Title => self.render_title(r),
            GameState::MainMenu => self.render_main_menu(r),
            GameState::GameMode => self.render_game_mode(r),
            GameState::Difficulty => self.render_difficulty(r),
            GameState::Instructions => self.render_instructions(r),
            GameState::IntroCutscene => self.render_intro_cutscene(r),
            GameState::WorldMap => self.render_world_map(r),
            GameState::SongSelect => self.render_song_select(r),
            GameState::JukeBox => self.render_jukebox(r),
            GameState::Settings => self.render_settings(r),
            GameState::HighScore => self.render_high_score(r),
            GameState::Gameplay => {
                if let Some(sess) = &self.session {
                    sess.render(&mut self.assets, r);
                }
            }
            GameState::Result => self.render_result(r),
            GameState::WorldUnlockCutscene => self.render_world_unlock_cutscene(r),
        }
    }

    fn draw_vaddr(&mut self, r: &mut Renderer, vaddr: u32, x: i32, y: i32) {
        if let Some(spr) = self.assets.sprite(vaddr) {
            r.draw_sprite(spr, x, y);
        }
    }

    fn render_splash(&mut self, r: &mut Renderer) {
        let t = self.state_time_ms;
        let br = if t < 450.0 {
            ((t / 150.0) as i32).clamp(0, 3)
        } else if t > 1750.0 {
            (((2200.0 - t) / 150.0) as i32).clamp(0, 3)
        } else {
            3
        };
        r.set_brightness(3);
        r.clear_rgb(255, 255, 255);
        r.set_brightness(br);
        self.draw_vaddr(r, addr::SPLASH_COM2US, 120, 200);
        r.set_brightness(3);
    }

    fn render_disco_dots(&mut self, r: &mut Renderer) {
        r.clear_rgb(0, 0, 24);
        let phase = ((self.state_time_ms / 180.0) as usize) % 3;
        for col in 0..6 {
            let tile = addr::TITLE_DOT_TILES[(col + phase) % 3];
            if let Some(spr) = self.assets.sprite(tile) {
                let x = 6 + (col as i32) * 44;
                for row in 0..10 {
                    r.draw_sprite(spr, x, 5 + (row as i32) * 44);
                }
            }
        }
    }

    fn render_title(&mut self, r: &mut Renderer) {
        self.render_disco_dots(r);
        self.draw_vaddr(r, addr::TITLE_LOGO, 120, 200);
        if ((self.state_time_ms / 450.0) as u32) % 2 == 0 {
            self.draw_vaddr(r, addr::TITLE_TOUCH_TO_PLAY, 120, 363);
        }
    }

    /// Authentic pink spotlight stage background using the exact mirrored Com2uS sprite
    /// `0x016A_36F0` (oracle-verified: `Flip(120, 400, 0)` + `Flip(119, 400, 1)`).
    fn render_pink_stage_bg(&mut self, r: &mut Renderer) {
        r.clear_rgb(255, 68, 128);
        if let Some(spr) = self.assets.sprite(addr::MENU_STAGE_BG_HALF) {
            r.draw_sprite_ex(spr, 120, 400, false);
            r.draw_sprite_ex(spr, 119, 400, true);
        }
    }

    fn render_menu_bg_and_back(&mut self, r: &mut Renderer) {
        self.render_pink_stage_bg(r);
        self.draw_vaddr(r, addr::MENU_BG, 120, 0);
        let anim_idx = ((self.menu_anim_ms / 50.0) as usize).min(3);
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[anim_idx], 17, 383);
        if anim_idx == 3 {
            self.draw_vaddr(r, addr::BACK_ARROW, 17, 383);
        }
    }

    fn render_main_menu(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_MAIN, 3, 3);
        let anim_idx = ((self.menu_anim_ms / 50.0) as usize).min(3);
        let pill = addr::MENU_PILL_ANIM[anim_idx];
        for i in 0..6 {
            let cy = 105 + (i as i32) * 40;
            self.draw_vaddr(r, pill, 120, cy);
            if anim_idx == 3 {
                self.draw_vaddr(r, addr::MENU_MAIN_LABELS[i], 120, cy);
            }
        }
    }

    fn render_game_mode(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        self.draw_vaddr(r, addr::MENU_HEADER_GAMEMODE, 3, 3);

        // Exact 4-circle layout verified from menu_gamemode.png oracle dump!
        self.draw_vaddr(r, addr::CIRCLE_BTN, 60, 137);
        self.draw_vaddr(r, addr::ICON_STORY, 60, 137);
        self.draw_vaddr(r, addr::LABEL_STORY, 60, 180);

        self.draw_vaddr(r, addr::CIRCLE_BTN, 180, 137);
        self.draw_vaddr(r, addr::ICON_FREEPLAY, 180, 137);
        self.draw_vaddr(r, addr::LABEL_FREEPLAY, 180, 180);

        self.draw_vaddr(r, addr::CIRCLE_BTN, 60, 260);
        self.draw_vaddr(r, addr::ICON_DJ, 60, 260);
        self.draw_vaddr(r, addr::LABEL_DJ, 60, 303);

        self.draw_vaddr(r, addr::CIRCLE_BTN, 180, 260);
        self.draw_vaddr(r, addr::ICON_CRAZY, 180, 260);
        self.draw_vaddr(r, addr::LABEL_CRAZY, 180, 303);
    }

    fn render_difficulty(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let header = match self.play_mode {
            PlayMode::Story => addr::MENU_HEADER_STORY,
            PlayMode::FreePlay => addr::MENU_HEADER_FREEPLAY,
            PlayMode::DjMode => addr::MENU_HEADER_DJ,
            PlayMode::Crazy => addr::MENU_HEADER_CRAZY,
        };
        self.draw_vaddr(r, header, 3, 3);

        // Exact 3-circle layout verified from menu_difficulty oracle dump!
        self.draw_vaddr(r, addr::CIRCLE_BTN, 60, 140);
        self.draw_vaddr(r, addr::ICON_EASY, 60, 140);
        self.draw_vaddr(r, addr::LABEL_EASY, 60, 183);

        self.draw_vaddr(r, addr::CIRCLE_BTN, 180, 140);
        self.draw_vaddr(r, addr::ICON_NORMAL, 180, 140);
        self.draw_vaddr(r, addr::LABEL_NORMAL, 180, 183);

        self.draw_vaddr(r, addr::CIRCLE_BTN, 120, 260);
        self.draw_vaddr(r, addr::ICON_CRAZY, 120, 260);
        self.draw_vaddr(r, addr::LABEL_HARD, 120, 303);
    }

    fn render_instructions(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);
        let yellow = r.pack_rgb(255, 235, 60);
        let purple = r.pack_rgb(92, 40, 188);
        let navy = r.pack_rgb(24, 10, 80);
        let cyan = r.pack_rgb(0, 220, 255);

        self.draw_vaddr(r, addr::MENU_HEADER_INSTRUCTION, 3, 3);

        // Purple instruction card + original orange title bar (`INST_TITLE_BAR`)!
        r.fill_rect(8, 43, 224, 305, purple);
        r.draw_rect(8, 43, 224, 305, navy);
        self.draw_vaddr(r, addr::INST_TITLE_BAR, 120, 55);

        let titles = ["TAP", "CONSECUTIVE TAPS", "DRAG", "BONUS SCRATCH", "HP GAUGE"];
        r.draw_text_centered(120, 52, titles[self.inst_page], navy, 1);

        // Original Prev / Next arrow circles
        if self.inst_page > 0 {
            self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 16, 54);
            self.draw_vaddr(r, addr::LEFT_ARROW, 16, 54);
        }
        if self.inst_page < 4 {
            self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 224, 54);
            self.draw_vaddr(r, addr::RIGHT_ARROW, 224, 54);
        }

        // Authentic animated demonstrations matching inst_p1..p5 oracle dumps!
        let cycle = ((self.state_time_ms % 1400.0) / 1400.0) as f32;
        match self.inst_page {
            0 => {
                // Page 1: Flying Tuney jumping up to cyan target sparkle -> white flash!
                let target_y = 128;
                let inv = (1.0 - cycle).max(0.0);
                let cur_y = target_y + (160.0 * inv * inv) as i32;
                if cycle < 0.82 {
                    let sp = self
                        .assets
                        .sparkle_frames
                        .get(((self.state_time_ms / 60.0) as usize) % self.assets.sparkle_frames.len().max(1))
                        .copied()
                        .unwrap_or(0);
                    self.draw_vaddr(r, sp, 120, target_y);
                    let rad = 28 + (inv * 28.0) as i32;
                    r.draw_circle(120, cur_y, rad, cyan);
                    r.draw_circle(120, cur_y, rad + 1, cyan);
                } else {
                    r.fill_circle(120, target_y, 28, white);
                }
                let fidx = if cycle < 0.45 {
                    8
                } else if cycle < 0.82 {
                    9 + (((cycle - 0.45) / 0.37) * 7.0) as usize
                } else {
                    16
                };
                let t_addr = self.assets.tuney_flight_frames.get(fidx).copied().unwrap_or(0);
                self.draw_vaddr(r, t_addr, 120, cur_y);
                if cycle >= 0.82 {
                    self.draw_vaddr(r, addr::STYLUS_ICON, 134, target_y - 10);
                    self.draw_vaddr(r, addr::TAG_TAP, 96, target_y - 28);
                }
                r.draw_text_centered(120, 260, "TAP WHEN TUNEY REACHES", white, 1);
                r.draw_text_centered(120, 276, "THE SPARKLING TARGET!", yellow, 1);
            }
            1 => {
                // Page 2: Consecutive Taps (Big -> Medium -> Small Yellow Tuney + Stylus + TAP!)
                let stage = ((self.state_time_ms / 420.0) as usize) % 3;
                let bank_idx = stage * 9 + 8;
                r.fill_circle(120, 165, 36 - (stage as i32) * 5, white);
                let t_addr = self.assets.big_tuney_frames.get(bank_idx).copied().unwrap_or(0);
                self.draw_vaddr(r, t_addr, 120, 165);
                self.draw_vaddr(r, addr::TAG_TAP, 98, 136);
                self.draw_vaddr(r, addr::STYLUS_ICON, 136, 156);
                r.draw_text_centered(120, 250, "TAP BIG TUNEY 3 TIMES", white, 1);
                r.draw_text_centered(120, 266, "IN RAPID RHYTHM!", yellow, 1);
            }
            2 => {
                // Page 3: Drag along 3-line dotted musical staff + Spiky Electric Star-Tuney!
                for s in 0..=26 {
                    let t = s as f32 / 26.0;
                    let px = 56 + (t * 128.0) as i32;
                    let py = 120 + (t * 110.0) as i32;
                    for &off in &[-7, 0, 7] {
                        if (s & 1) == 0 {
                            r.fill_rect(px, py + off, 2, 2, white);
                        }
                    }
                }
                self.draw_vaddr(r, addr::DRAG_TREBLE_CLEF, 48, 120);
                let cx = 56 + (cycle * 128.0) as i32;
                let cy = 120 + (cycle * 110.0) as i32;
                r.draw_circle(cx, cy, 32, cyan);
                r.draw_circle(cx, cy, 33, cyan);
                let spiky = addr::DRAG_SPIKY_TUNEY[((self.state_time_ms / 90.0) as usize) % 2];
                self.draw_vaddr(r, spiky, cx, cy);
                self.draw_vaddr(r, addr::TAG_DRAG, cx - 10, cy - 30);
                self.draw_vaddr(r, addr::STYLUS_ICON, cx + 14, cy - 8);
                r.draw_text_centered(120, 264, "HOLD AND DRAG ALONG", white, 1);
                r.draw_text_centered(120, 280, "THE MUSICAL STAFF!", yellow, 1);
            }
            3 => {
                // Page 4: Bonus Scratch (Giant Inflating Light-Blue Balloon Tuney + Red Arrows!)
                let inflate = ((self.state_time_ms / 320.0) as usize) % 5;
                let spin = ((self.state_time_ms / 90.0) as usize) % 5;
                let sf = self
                    .assets
                    .scratch_inflate_frames
                    .get(inflate * 5 + spin)
                    .copied()
                    .unwrap_or(0);
                let swing = (((self.state_time_ms / 180.0).sin()) * 36.0) as i32;
                self.draw_vaddr(r, addr::DRAG_ARROW_RED, 58, 165);
                self.draw_vaddr(r, addr::DRAG_ARROW_RED, 182, 165);
                self.draw_vaddr(r, sf, 120, 165);
                self.draw_vaddr(r, addr::TAG_DRAG, 76, 112);
                self.draw_vaddr(r, addr::STYLUS_ICON, 120 + swing, 160);
                r.draw_text_centered(120, 256, "RUB THE BLUE BALLOON", white, 1);
                r.draw_text_centered(120, 272, "LEFT AND RIGHT!", yellow, 1);
            }
            _ => {
                // Page 5: HP Gauge (`HP_DEMO_FRAME` + `HP_TAG_OK`)
                self.draw_vaddr(r, addr::HP_DEMO_FRAME, 120, 160);
                let bars = 4 + (((self.state_time_ms / 180.0) as i32) % 16);
                for i in 0..bars {
                    let seg = addr::HP_BAR_SEGMENTS[(i / 5).min(3) as usize];
                    self.draw_vaddr(r, seg, 53 + i * 8, 157);
                }
                self.draw_vaddr(r, addr::HP_TAG_OK, 138, 194);
                r.draw_text_centered(120, 240, "KEEP YOUR HP ABOVE 0", white, 1);
                r.draw_text_centered(120, 256, "TO CLEAR THE STAGE!", yellow, 1);

                // START button at bottom
                self.draw_vaddr(r, addr::MENU_PILL_ANIM[3], 120, 378);
                r.draw_text_outlined(120, 371, "START", white, navy, 2);
            }
        }

        // Page indicator 1/5..5/5
        r.draw_text_outlined(120, 332, &format!("{}/5", self.inst_page + 1), white, navy, 1);
    }

    fn render_intro_cutscene(&mut self, r: &mut Renderer) {
        if self.cutscene_phase == 0 {
            r.clear_rgb(0, 0, 24);
            self.draw_vaddr(r, addr::CUTSCENE_SKY, 120, 0);
            self.draw_vaddr(r, addr::CUTSCENE_STAGE, 120, 0);
            let orch = if ((self.state_time_ms / 240.0) as u32) % 2 == 0 {
                addr::CUTSCENE_ORCH_1
            } else {
                addr::CUTSCENE_ORCH_2
            };
            self.draw_vaddr(r, orch, 83, 174);
            self.draw_vaddr(r, addr::CUTSCENE_CONDUCTOR, 120, 336);
        } else {
            // Invasion dramatic flash scene (Prince Shutter emerging over Dark Moon!)
            let flash = if self.state_time_ms < 250.0 { 1 } else { 3 };
            r.set_brightness(flash);
            r.clear_rgb(20, 6, 12);
            let dark_moon = addr::WORLD_MAP_ISLANDS[3];
            self.draw_vaddr(r, dark_moon, 120, 380);
            self.draw_vaddr(r, addr::SHUTTER_DEFEAT, 120, 380);
            r.set_brightness(3);
            r.draw_text_outlined(
                120,
                320,
                "MUSIC WORLD IS UNDER ATTACK!",
                r.pack_rgb(255, 190, 60),
                r.pack_rgb(20, 0, 0),
                1,
            );
        }
        self.draw_vaddr(r, addr::SKIP_LABEL, 120, 383);
    }

    /// World Unlock & Grand Ending Orchestra Cutscenes (after defeating Boss stages 3, 6, 9, 10!).
    fn render_world_unlock_cutscene(&mut self, r: &mut Renderer) {
        let yellow = r.pack_rgb(255, 235, 60);
        let white = r.pack_rgb(255, 255, 255);
        let navy = r.pack_rgb(24, 10, 75);
        let pulse = ((self.state_time_ms / 220.0) as usize) % 2;

        if self.unlock_cutscene_world == 4 {
            // GRAND ENDING CELEBRATION after defeating Prince Shutter!
            r.clear_rgb(0, 0, 24);
            self.draw_vaddr(r, addr::CUTSCENE_SKY, 120, 0);
            self.draw_vaddr(r, addr::CUTSCENE_STAGE, 120, 0);
            if !self.assets.fever_fan_frames.is_empty() {
                let fi = ((self.state_time_ms / 110.0) as usize) % self.assets.fever_fan_frames.len();
                let fan = self.assets.fever_fan_frames[fi];
                self.draw_vaddr(r, fan, 120, 392);
            }
            let orch = if pulse == 0 { addr::CUTSCENE_ORCH_1 } else { addr::CUTSCENE_ORCH_2 };
            self.draw_vaddr(r, orch, 83, 174);
            self.draw_vaddr(r, addr::CUTSCENE_CONDUCTOR, 120, 336);
            if !self.assets.fever_banner_frames.is_empty() {
                let fi = ((self.state_time_ms / 160.0) as usize) % self.assets.fever_banner_frames.len();
                let fb = self.assets.fever_banner_frames[fi];
                self.draw_vaddr(r, fb, 120, 78);
            }
            r.draw_text_outlined(120, 260, "PEACE RESTORED TO", yellow, navy, 1);
            r.draw_text_outlined(120, 278, "MUSIC WORLD!", white, navy, 2);
            r.draw_text_outlined(120, 304, "CRAZY MODE UNLOCKED!", yellow, navy, 1);
        } else {
            // World 2 / 3 / Final World Unlocked + Crying Defeated Boss!
            self.render_pink_stage_bg(r);
            self.draw_vaddr(r, addr::MENU_BG, 120, 0);
            let shake = if pulse == 0 { -3 } else { 3 };
            match self.unlock_cutscene_world {
                1 => self.draw_vaddr(r, addr::FLOWERCULA_CRY, 120 + shake, 390),
                2 => self.draw_vaddr(r, addr::KONGGA_HURT, 12 + shake, 60),
                _ => self.draw_vaddr(r, addr::INVADER_HEAD_WRECKED, 120 + shake, 610),
            }
            self.draw_vaddr(r, addr::LABEL_WORLD_OPENED, 120, 245);
            let world_name = match self.unlock_cutscene_world {
                1 => "WORLD 2: JUNGLE",
                2 => "WORLD 3: FUTURE CITY",
                _ => "FINAL WORLD: DARK MOON",
            };
            r.draw_text_outlined(120, 276, world_name, yellow, navy, 1);
            self.draw_vaddr(r, addr::RESULT_HAPPY_TUNEY[pulse], 120, 326);
        }
        self.draw_vaddr(r, addr::SKIP_LABEL, 120, 383);
    }

    fn render_world_map(&mut self, r: &mut Renderer) {
        self.render_pink_stage_bg(r);
        self.draw_vaddr(r, addr::MENU_BG, 120, 0);
        self.draw_vaddr(r, addr::MENU_HEADER_STORY, 3, 3);

        // Exact ocean & 4 World islands from WORLD MAP oracle dump!
        self.draw_vaddr(r, addr::WORLD_MAP_OCEAN, 120, 400);
        for &island in &addr::WORLD_MAP_ISLANDS {
            self.draw_vaddr(r, island, 120, 400);
        }

        // Player Tuney bouncing on the currently selected World island
        let song = self.songs[self.selected_song];
        let (tx, ty) = WORLD_TUNEY_POS[song.world.min(3)];
        let bob = if ((self.state_time_ms / 240.0) as u32) % 2 == 0 { 0 } else { -4 };
        self.draw_vaddr(r, addr::CROWD_TUNEY_BACK, tx, ty + bob);

        // Stage selector banner at top
        let navy = r.pack_rgb(24, 10, 75);
        let white = r.pack_rgb(255, 255, 255);
        let yellow = r.pack_rgb(255, 235, 80);
        let cyan = r.pack_rgb(80, 235, 255);
        r.fill_rect(10, 46, 220, 34, navy);
        r.draw_rect(10, 46, 220, 34, white);
        r.draw_text_outlined(24, 56, "<", yellow, navy, 2);
        r.draw_text_outlined(216, 56, ">", yellow, navy, 2);
        r.draw_text_centered(
            120,
            51,
            &format!(
                "STAGE {:02}{}",
                song.index + 1,
                if song.is_boss { " [BOSS]" } else { "" }
            ),
            cyan,
            1,
        );
        r.draw_text_centered(120, 66, song.track.name(), white, 1);

        // Back (17, 383) & Checkmark START (223, 383)
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 17, 383);
        self.draw_vaddr(r, addr::BACK_ARROW, 17, 383);
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 223, 383);
        self.draw_vaddr(r, addr::CHECK_ICON, 223, 383);
    }

    fn render_song_select(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);
        let yellow = r.pack_rgb(255, 235, 60);
        let navy = r.pack_rgb(30, 15, 90);
        let purple = r.pack_rgb(138, 76, 240);
        let cyan = r.pack_rgb(90, 240, 255);

        let header = match self.play_mode {
            PlayMode::DjMode => addr::MENU_HEADER_DJ,
            PlayMode::Crazy => addr::MENU_HEADER_CRAZY,
            PlayMode::FreePlay => addr::MENU_HEADER_FREEPLAY,
            PlayMode::Story => addr::MENU_HEADER_STORY,
        };
        self.draw_vaddr(r, header, 3, 3);

        // Ensure DJ Mode stays on one of the 6 non-boss songs
        const DJ_SONGS: [usize; 6] = [0, 1, 3, 4, 6, 7];
        if self.play_mode == PlayMode::DjMode && !DJ_SONGS.contains(&self.selected_song) {
            self.selected_song = 0;
        }
        let song = self.songs[self.selected_song];

        // Peeking left & right glossy neighbor cards (oracle exact coords!)
        let card_border = r.pack_rgb(76, 30, 165);
        let card_gloss = r.pack_rgb(176, 134, 255);
        let draw_gloss_card = |assets: &mut AssetBank, r: &mut Renderer, x0: i32, y0: i32, w: i32, h: i32| {
            r.fill_rect(x0 + 2, y0 + 14, w - 4, h - 28, purple);
            r.fill_rect(x0 + 14, y0 + 2, w - 28, h - 4, purple);
            r.fill_rect(x0 + 14, y0 + 3, w - 28, 12, card_gloss);
            r.fill_rect(x0 + 14, y0 + h - 14, w - 28, 10, card_border);
            // Smooth white border edges (inset past rounded corners)
            r.fill_rect(x0 + 14, y0, w - 28, 2, white);
            r.fill_rect(x0 + 14, y0 + h - 2, w - 28, 2, white);
            r.fill_rect(x0, y0 + 14, 2, h - 28, white);
            r.fill_rect(x0 + w - 2, y0 + 14, 2, h - 28, white);
            if let Some(spr) = assets.sprite(addr::CARD_CORNER_TOP) {
                r.draw_sprite_ex(spr, x0, y0, false);
                r.draw_sprite_ex(spr, x0 + w - 1, y0, true);
            }
            if let Some(spr) = assets.sprite(addr::CARD_CORNER_BOT) {
                r.draw_sprite_ex(spr, x0, y0 + h - 22, false);
                r.draw_sprite_ex(spr, x0 + w - 1, y0 + h - 22, true);
            }
        };
        draw_gloss_card(&mut self.assets, r, -76, 131, 104, 104);
        draw_gloss_card(&mut self.assets, r, 212, 131, 104, 104);
        draw_gloss_card(&mut self.assets, r, 22, 56, 196, 228);

        // Exact oracle-verified 84x84 level art / boss silhouette thumbnail inside (78..162, 78..162)!
        r.fill_rect(74, 74, 92, 92, card_border);
        r.clip = crate::renderer::ClipRect { x0: 78, y0: 78, x1: 162, y1: 162 };
        let (thumb_vaddr, tx, ty) = addr::SONG_THUMBNAILS[song.index.min(9)];
        self.draw_vaddr(r, thumb_vaddr, tx, ty);
        r.reset_clip();

        // Song index badge ("1/6" in DJ Mode, "3/10" in FreePlay/Crazy) at bottom-right of thumbnail
        let (disp_idx, disp_total) = if self.play_mode == PlayMode::DjMode {
            let pos = DJ_SONGS.iter().position(|&s| s == song.index).unwrap_or(0);
            (pos + 1, 6)
        } else {
            (song.index + 1, 10)
        };
        r.draw_text_outlined(144, 152, &format!("{}/{}", disp_idx, disp_total), white, navy, 1);

        // Song name in yellow with dark outline
        r.draw_text_outlined(120, 172, song.track.name(), yellow, navy, 1);

        let best = match self.play_mode {
            PlayMode::DjMode => self.save.dj_scores[song.index][self.selected_diff as usize],
            PlayMode::Crazy => self.save.crazy_scores[song.index],
            _ => self.save.high_scores[song.index][self.selected_diff as usize],
        };
        let rank_idx = if best >= 50000 {
            0
        } else if best >= 35000 {
            1
        } else if best >= 22000 {
            2
        } else if best >= 12000 {
            3
        } else if best >= 6000 {
            4
        } else if best > 0 {
            5
        } else {
            6 // F
        };
        // Exact oracle Rank & Score layout!
        self.draw_vaddr(r, addr::LABEL_RANK, 41, 191);
        if let Some(&rspr) = self.assets.rank_mini.get(rank_idx) {
            self.draw_vaddr(r, rspr, 180, 190);
        }
        self.draw_vaddr(r, addr::LABEL_SCORE, 41, 218);
        let score_str = best.to_string();
        let mut sx = 199;
        for b in score_str.bytes().rev() {
            let d = (b - b'0') as usize;
            let ds = self.assets.score_digits[d];
            self.draw_vaddr(r, ds, sx, 220);
            sx -= 13;
        }
        let _ = cyan;

        // Original Left / Right arrow buttons
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 22, 182);
        self.draw_vaddr(r, addr::LEFT_ARROW, 22, 182);
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 218, 182);
        self.draw_vaddr(r, addr::RIGHT_ARROW, 218, 182);

        // Original glossy START button at (120, 343)
        self.draw_vaddr(r, addr::START_PILL_BG, 120, 343);
        self.draw_vaddr(r, addr::START_PILL_LABEL, 120, 343);
    }

    fn render_jukebox(&mut self, r: &mut Renderer) {
        // Exact 1:1 layout matching `10_stage1_start.png` JukeBox oracle dump!
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);
        let yellow = r.pack_rgb(255, 220, 40);
        let card_purple = r.pack_rgb(138, 76, 240);
        let eq_purple = r.pack_rgb(92, 34, 198);
        let navy = r.pack_rgb(30, 15, 90);

        self.draw_vaddr(r, addr::MENU_HEADER_JUKEBOX, 3, 3);

        // Main rounded purple JukeBox card
        r.fill_rect(22, 56, 196, 224, card_purple);
        r.draw_rect(22, 56, 196, 224, white);

        // Album art preview thumbnail (real level BG clipped inside 80x80)
        r.fill_rect(80, 82, 80, 80, navy);
        if !self.assets.level_bgs.is_empty() {
            r.clip = crate::renderer::ClipRect { x0: 82, y0: 84, x1: 158, y1: 160 };
            let bg = self.assets.level_bgs[self.jukebox_idx % self.assets.level_bgs.len()];
            self.draw_vaddr(r, bg, 0, -40);
            r.reset_clip();
        }
        r.draw_rect(80, 82, 80, 80, white);
        r.draw_text_outlined(
            142,
            150,
            &format!("{}/{}", self.jukebox_idx + 1, MidiTrack::ALL.len()),
            white,
            navy,
            1,
        );

        let track = MidiTrack::ALL[self.jukebox_idx];
        r.draw_text_centered(120, 174, track.name(), yellow, 1);

        // 10-bar Equalizer panel (`EQ_BAR_WHITE` / `EQ_BAR_YELLOW`)
        r.fill_rect(38, 192, 164, 66, eq_purple);
        for col in 0..10i32 {
            let phase = (self.state_time_ms / 110.0) + (col as f64) * 0.7;
            let bar_h = if self.jukebox_playing {
                1 + ((phase.sin().abs() * 7.0) as i32)
            } else {
                1
            };
            let x = 51 + col * 14;
            for b in 0..bar_h {
                let y = 248 - b * 6;
                let spr = if b == bar_h - 1 { addr::EQ_BAR_WHITE } else { addr::EQ_BAR_YELLOW };
                self.draw_vaddr(r, spr, x, y);
            }
        }

        // Original Prev (63, 306), Big Play/Pause (120, 322), Next (177, 306) controls!
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 63, 306);
        self.draw_vaddr(r, addr::PREV_TRACK_ICON, 63, 306);
        self.draw_vaddr(r, addr::BACK_BTN_ANIM[3], 177, 306);
        self.draw_vaddr(r, addr::NEXT_TRACK_ICON, 177, 306);
        self.draw_vaddr(r, addr::BIG_CIRCLE_BTN, 120, 322);
        self.draw_vaddr(
            r,
            if self.jukebox_playing {
                addr::PAUSE_BARS_ICON
            } else {
                addr::PLAY_TRIANGLE_ICON
            },
            120,
            322,
        );
    }

    fn render_settings(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);
        let orange = r.pack_rgb(255, 180, 40);
        let card_purple = r.pack_rgb(106, 48, 212);
        let track_navy = r.pack_rgb(36, 12, 96);

        self.draw_vaddr(r, addr::MENU_HEADER_SETTINGS, 3, 3);

        // Volume card with original LABEL_VOLUME sprite + orange knob slider
        r.fill_rect(10, 96, 220, 74, card_purple);
        r.draw_rect(10, 96, 220, 74, white);
        self.draw_vaddr(r, addr::LABEL_VOLUME, 60, 114);
        r.fill_rect(26, 138, 188, 6, track_navy);
        let vol_x = 26 + ((self.volume as i32) * 188) / 7;
        r.fill_circle(vol_x, 141, 9, white);
        r.fill_circle(vol_x, 141, 7, orange);
        r.draw_text_centered(120, 155, &format!("{} / 7", self.volume), white, 1);

        // Note Sync card with original LABEL_NOTE_SYNC sprite + 5-step orange knob slider
        r.fill_rect(10, 186, 220, 74, card_purple);
        r.draw_rect(10, 186, 220, 74, white);
        self.draw_vaddr(r, addr::LABEL_NOTE_SYNC, 72, 204);
        r.fill_rect(26, 228, 188, 6, track_navy);
        for s in 0..5i32 {
            let sx = 26 + (s * 188) / 4;
            r.fill_circle(sx, 231, 4, track_navy);
        }
        let sync_x = 26 + ((self.save.sync_idx.min(4) as i32) * 188) / 4;
        r.fill_circle(sync_x, 231, 9, white);
        r.fill_circle(sync_x, 231, 7, orange);
        let ms = self.sync_offset_ms();
        let sign = if ms > 0 { "+" } else { "" };
        r.draw_text_centered(120, 245, &format!("{}{} MS", sign, ms), white, 1);
    }

    fn render_high_score(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let white = r.pack_rgb(255, 255, 255);
        let navy = r.pack_rgb(48, 22, 128);
        let cyan = r.pack_rgb(90, 240, 255);

        self.draw_vaddr(r, addr::MENU_HEADER_HIGHSCORE, 3, 3);
        r.fill_rect(12, 56, 216, 298, navy);
        r.draw_rect(12, 56, 216, 298, white);
        for (i, song) in self.songs.iter().enumerate() {
            let y = 64 + (i as i32) * 28;
            let best = *self.save.high_scores[i].iter().max().unwrap_or(&0);
            let dj_best = *self.save.dj_scores[i].iter().max().unwrap_or(&0);
            r.draw_text(20, y, &format!("{:02}. {}", i + 1, song.track.name()), cyan, 1);
            r.draw_text(20, y + 10, &format!("STD:{}  DJ:{}", best, dj_best), white, 1);
        }
    }

    fn render_result(&mut self, r: &mut Renderer) {
        self.render_menu_bg_and_back(r);
        let Some(sess) = self.session.as_ref() else {
            return;
        };
        let cleared = sess.cleared;
        let score = sess.score;
        let max_combo = sess.max_combo;
        let perfect = sess.perfect;
        let great = sess.great;
        let good = sess.good;
        let miss = sess.miss;
        let song_name = sess.chart.song.track.name();

        let white = r.pack_rgb(255, 255, 255);
        let yellow = r.pack_rgb(255, 235, 60);
        let navy = r.pack_rgb(48, 22, 128);
        let cyan = r.pack_rgb(90, 240, 255);
        let pulse = ((self.state_time_ms / 240.0) as usize) % 2;

        if !cleared {
            // Original GAME OVER screen with giant glowing blue GAME + OVER & crying Tuney!
            self.draw_vaddr(r, addr::GAME_OVER_LEFT, 120, 74);
            self.draw_vaddr(r, addr::GAME_OVER_RIGHT, 120, 124);
            self.draw_vaddr(r, addr::RESULT_CRY_TUNEY[pulse], 120, 200);
            self.draw_vaddr(r, addr::RETRY_LABEL, 120, 258);
        } else {
            // Stage Clear card with original Score / Max Combo / Perfect / Good / Rank labels + Stamp Badge!
            r.fill_rect(14, 52, 212, 220, navy);
            r.draw_rect(14, 52, 212, 220, white);
            r.draw_text_centered(120, 62, song_name, cyan, 1);

            self.draw_vaddr(r, addr::LABEL_SCORE, 62, 92);
            r.draw_text(112, 88, &score.to_string(), yellow, 2);

            self.draw_vaddr(r, addr::LABEL_MAX_COMBO, 64, 122);
            r.draw_text(132, 118, &max_combo.to_string(), white, 1);

            self.draw_vaddr(r, addr::LABEL_PERFECT, 56, 146);
            r.draw_text(110, 142, &perfect.to_string(), cyan, 1);

            self.draw_vaddr(r, addr::LABEL_GOOD, 52, 170);
            r.draw_text(110, 166, &(great + good).to_string(), yellow, 1);

            r.draw_text(28, 190, &format!("MISS: {}", miss), r.pack_rgb(255, 100, 110), 1);

            // Original Stamp Rank Badge (S=0, A=1, B=2, C=3, D=4, E=5, F=6)
            let total = (perfect + great + good + miss).max(1);
            let acc = (perfect * 100 + great * 75 + good * 40) / total;
            let rank_idx = if acc >= 92 {
                0
            } else if acc >= 82 {
                1
            } else if acc >= 70 {
                2
            } else if acc >= 55 {
                3
            } else if acc >= 40 {
                4
            } else {
                5
            };
            self.draw_vaddr(r, addr::LABEL_RANK, 174, 142);
            if let Some(&rspr) = self.assets.rank_big.get(rank_idx) {
                self.draw_vaddr(r, rspr, 178, 186);
            }
            self.draw_vaddr(r, addr::RESULT_HAPPY_TUNEY[pulse], 72, 236);
        }

        self.draw_vaddr(r, addr::MENU_PILL_ANIM[3], 120, 305);
        self.draw_vaddr(r, addr::LABEL_RESTART, 120, 305);

        self.draw_vaddr(r, addr::MENU_PILL_ANIM[3], 120, 350);
        self.draw_vaddr(r, addr::LABEL_CONTINUE, 120, 350);
    }
}
