//! Pure-Rust 1:1 clean-room Music World engine & software renderer.

pub mod assets;
pub mod audio;
pub mod boss;
pub mod boss_demo;
pub mod game;
pub mod gameplay;
pub mod renderer;
pub mod save;

pub use audio::AudioCommand;
pub use boss::{is_boss_song, BossController};
pub use game::{GameState, MusicWorldGame, TouchAction};
pub use gameplay::{GameplaySession, PlayMode, SongGrade, StageResult};
pub use mw_pxo::{SCREEN_HEIGHT, SCREEN_WIDTH};
pub use renderer::{BlendMode, Renderer};
pub use save::{HighScoreRecord, SaveData};
