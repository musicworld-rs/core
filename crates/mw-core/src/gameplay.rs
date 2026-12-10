//! Exact 1:1 decompilation of the Music World gameplay engine (`0x07d0a..0x0fdff`, `0x178d6..0x1b44e`).
//!
//! Matches the original ARM Thumb-1 binary across all 65 object slots, all 14 `(event_type, subtype)`
//! beatmap pairs, parabolic flight & wall-bounce physics (`T=43`, `t_hit=21`), exact timing windows,
//! Big Tuney 3-bounce shrinking with `BLUE_BIG_8` splash, Bonus Scratch (`type=3`) inflation & pop,
//! Drag (`type=4`) `SinDeg100` arch & `80px` hold tracking, Boss Attack Trigger (`type=5`),
//! HP/Combo/Fever/Score formulas, 7x10 falling puzzle reveal, DJ Mode 5-lane beams, and all 4 bosses.

use crate::assets::{addr, AssetBank};
use crate::audio::AudioCommand;
use crate::boss::{is_boss_song, BossActions, BossController, KONGGA_PAT0_ADDR, KONGGA_PAT1_ADDR};
use crate::renderer::{BlendMode, Renderer};
use mw_pxo::songs::{SongChart, USER_DRIFT_CS};
use mw_pxo::{SCREEN_HEIGHT, SCREEN_WIDTH};

/// Exact logic tick period (`50 ms` = `20 Hz`), verified from `0x079fc` (`+50ms/frame`)
/// and Big Tuney bounce delta `param = 2 * ((t1_cs - t0_cs) / 10)`.
pub const LOGIC_TICK_MS: f64 = 50.0;
pub const LOGIC_TICK_SECS: f64 = 0.05;

/// Total parabolic flight duration in ticks (`0x2b = 43`) for ALL difficulties & modes.
pub const FLIGHT_DURATION_TICKS: i32 = 43;
/// Ideal apex hit tick (`0x15 = 21`) for ALL difficulties & modes.
pub const HIT_TARGET_TICK: i32 = 21;

/// Slot partitioning (`0x0d7b8`, `0x0da12`, `0x0e3fa`).
pub const MAX_SLOTS: usize = 65;
const LOW_FX_START: usize = 0;
const LOW_FX_END: usize = 10;
const NOTE_START: usize = 10;
const NOTE_END: usize = 55;
const HIGH_FX_START: usize = 55;
const HIGH_FX_END: usize = 65;

const HALF_W: i32 = (SCREEN_WIDTH / 2) as i32; // 120
const HALF_H: i32 = (SCREEN_HEIGHT / 2) as i32; // 200

/// Game mode (`GAME_CTX + 0x5c`: `0`=Story, `1`=FreePlay, `2`=DJ, `3`=Crazy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PlayMode {
    Story = 0,
    FreePlay = 1,
    DjMode = 2,
    Crazy = 3,
}

impl PlayMode {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Story => "Story",
            Self::FreePlay => "Free Play",
            Self::DjMode => "DJ Mode",
            Self::Crazy => "Crazy",
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Story,
            1 => Self::FreePlay,
            2 => Self::DjMode,
            _ => Self::Crazy,
        }
    }
}

/// Exact rank indices (`0x0ab62`: `0=S .. 6=F`), determined purely by `accuracy_pct`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SongGrade {
    S = 0,
    A = 1,
    B = 2,
    C = 3,
    D = 4,
    E = 5,
    F = 6,
}

impl SongGrade {
    /// Exact `CalcRank` (`0x0ab62`): purely `accuracy_pct = hits * 100 / total_notes`.
    pub const fn from_accuracy(accuracy_pct: u32) -> Self {
        if accuracy_pct >= 95 {
            Self::S
        } else if accuracy_pct >= 85 {
            Self::A
        } else if accuracy_pct >= 75 {
            Self::B
        } else if accuracy_pct >= 65 {
            Self::C
        } else if accuracy_pct >= 55 {
            Self::D
        } else if accuracy_pct >= 45 {
            Self::E
        } else {
            Self::F
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::S,
            1 => Self::A,
            2 => Self::B,
            3 => Self::C,
            4 => Self::D,
            5 => Self::E,
            _ => Self::F,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::S => "S",
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
        }
    }
}

/// Exact `Judgment` enum for scoring helper & tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judgment {
    Good,
    Great,
    Perfect,
    Miss,
}

/// Exact scoring formula (`0x0d7e8`).
/// - `tier = 0` (Great/Good): `B + c/2`
/// - `tier = 1` (Perfect): `2*B + c/2`
/// - `tier = 2` (Fever, `display_combo >= 10` before inc): `(2*B + c/2) * ((c - 10)/20 + 2)`
///
/// where `B` is `10` (Tap), `15` (Big Tuney), `20` (Drag), and `c = display_combo` after increment.
pub fn calc_original_score_tier(tier: u8, note_type: i32, display_combo_after: u32) -> u32 {
    let base: u32 = match note_type {
        1 => 10,
        2 | 14 => 15,
        4 => 20,
        _ => 0,
    };
    let c = display_combo_after;
    match tier {
        0 => base + c / 2,
        1 => 2 * base + c / 2,
        _ => {
            let mult = if c >= 10 { (c - 10) / 20 + 2 } else { 2 };
            (2 * base + c / 2) * mult
        }
    }
}

/// Exact `0x0d82a..0x0d85a` per-hit HP gain formula.
#[inline]
pub fn calc_hp_gain(combo: u32) -> i32 {
    let c = combo.max(2) as i32;
    (((c - 2) * 5) / 3 + 5) / 10
}

/// Exact `0x06f6c` `SinDeg100(deg)` -> `round(100 * sin(deg°))` in `-100..=100`.
#[inline]
pub fn sin_deg_100(deg: i32) -> i32 {
    let rad = (deg as f64) * std::f64::consts::PI / 180.0;
    (rad.sin() * 100.0).round() as i32
}

/// Exact `0x07d0a` rounded integer Euclidean distance.
#[inline]
pub fn euclid_dist(x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
    let dx = (x1 - x0) as f64;
    let dy = (y1 - y0) as f64;
    (dx * dx + dy * dy).sqrt().round() as i32
}

/// Exact 68-byte object slot (`0x01739728`, 65 slots).
#[derive(Debug, Clone, Copy, Default)]
pub struct ObjSlot {
    /// `0`=empty, `1`=Tap, `2`=Big, `3`=Scratch, `4`=Drag, `5`=BossTrigger,
    /// `6`=KonggaProj, `7`=KonggaHit, `8`=InvaderMissile, `9`=NoOp,
    /// `10`=InvaderReflect, `11`=InvaderExplode, `12`=ShutterLaser, `13`=ShutterGas,
    /// `15 (0x0f)`=GoodBurst, `16 (0x10)`=BigSplash(BLUE_BIG_8), `17 (0x11)`=DragGreatBurst,
    /// `18 (0x12)`=TapGreatBurst, `20 (0x14)`=PerfectBurst, `21 (0x15)`=BonusBurst,
    /// `22 (0x16)`=PerfectPopup, `23 (0x17)`=GreatGoodPopup, `24 (0x18)`=BonusPopup,
    /// `25 (0x19)`=EarlyElectrocute, `26 (0x1a)`=UntappedMiss, `27 (0x1b)`=ComboPopup,
    /// `28 (0x1c)`=FeverBanner, `29 (0x1d)`=DragGoldSparkle, `30 (0x1e)`=BossHitExplosion.
    pub obj_type: i32,
    pub x: f32,
    pub start_y: f32,
    pub color: i32,
    pub duration: i32,
    pub age: i32,
    pub t_hit: i32,
    pub param: i32,
    pub sfx_id: i32,
    pub hit_count: i32,
    pub required_hits: i32,
    pub target_x: f32,
    pub target_y: f32,
    pub dir_or_timer: i32,
    pub gravity: f32,
    pub vx: f32,
}

impl ObjSlot {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Exact `GetNoteY` (`0x0b4f6`): `start_y - (gravity / 20.0) * t * (T - t)`.
    #[inline]
    pub fn note_y_at(&self, t: i32) -> f32 {
        let tf = t as f32;
        let dur_f = self.duration as f32;
        let v0 = 0.5 * (dur_f * self.gravity);
        let half_gt2 = 0.5 * (self.gravity * tf) * tf;
        let dy = (tf * v0 - half_gt2) / 10.0;
        self.start_y - dy
    }

    #[inline]
    pub fn cur_y(&self) -> f32 {
        self.note_y_at(self.age)
    }

    /// Exact `PredictApexY` (`0x0d934`).
    #[inline]
    pub fn predict_apex_y(&self) -> f32 {
        self.note_y_at(self.duration / 2)
    }

    /// Exact `PredictApexX` (`0x0d996`): simulates wall bounces `t_hit - age + 1` steps.
    pub fn predict_apex_x(&self) -> f32 {
        let mut sim_x = self.x;
        let mut sim_vx = self.vx;
        let steps = (self.t_hit - self.age + 1).max(0);
        let sw = SCREEN_WIDTH as f32;
        for _ in 0..steps {
            if (sim_vx < 0.0 && sim_x - 5.0 < 0.0) || (sim_vx > 0.0 && sim_x + 5.0 >= sw) {
                sim_vx = -sim_vx;
            }
            sim_x += sim_vx;
        }
        sim_x
    }

    /// Exact `DragX` (`0x0c380`).
    pub fn drag_x(&self, is_dj: bool) -> f32 {
        if is_dj || self.required_hits <= 0 {
            return self.target_x;
        }
        let u = (self.dir_or_timer * self.hit_count * 60) / self.required_hits;
        self.target_x + (u as f32)
    }

    /// Exact `DragY` (`0x0c2ee`).
    pub fn drag_y(&self, is_dj: bool) -> f32 {
        if is_dj || self.required_hits <= 0 {
            return self.target_y;
        }
        let u = (self.dir_or_timer * self.hit_count * 60) / self.required_hits;
        let u_signed = if self.param < 8 { u } else { -u };
        let (off_y, phase) = match self.param {
            0 | 4 | 8 | 12 => (0, 0),
            1 | 6 | 9 | 14 => (60, 90),
            2 | 5 | 10 | 13 => (0, 180),
            _ => (-60, 270),
        };
        let angle = phase + (u_signed * 90) / 60;
        let sin_term = (60 * sin_deg_100(angle)) / 100;
        (self.target_y + (sin_term as f32)) - (off_y as f32)
    }

    /// Exact `0x0b416` (`ShutterBeamY`).
    pub fn shutter_beam_y(&self) -> f32 {
        let dur = self.duration.max(1);
        let deg = (180 * self.age) / dur;
        self.start_y - (2 * sin_deg_100(deg)) as f32
    }

    /// Exact `0x0b43e` (`ShutterBeamX`).
    pub fn shutter_beam_x(&self) -> f32 {
        let dur = self.duration.max(1);
        let deg = (360 * self.age) / dur;
        self.x + ((70 * sin_deg_100(deg)) / 100) as f32
    }

    /// Exact `0x0b470` (`InvaderMissileY`).
    pub fn invader_missile_y(&self) -> f32 {
        let dur = self.duration.max(1);
        let deg = (120 * self.age) / dur;
        143.0 + (self.start_y * (sin_deg_100(deg) as f32)) / 100.0
    }

    /// Exact `0x0b4a2` (`InvaderMissileX`).
    pub fn invader_missile_x(&self) -> f32 {
        let dur = self.duration.max(1);
        let deg = (120 * self.age) / dur;
        (HALF_W as f32) + (self.x * (sin_deg_100(deg) as f32)) / 100.0
    }

    /// Exact Big Tuney stage (`0`=Big, `1`=Med, `2`=Small) from `0x0cad6`.
    pub fn big_stage(&self) -> i32 {
        let req = self.required_hits.max(1);
        let pct = (self.hit_count * 100) / req;
        if pct <= 33 {
            0
        } else if pct <= 66 {
            1
        } else {
            2
        }
    }
}

/// Complete stage result summary passed to Result Screen (`0x0a/2`) and Save Data.
#[derive(Debug, Clone, Copy, Default)]
pub struct StageResult {
    pub cleared: bool,
    pub score: u32,
    pub perfect: u32,
    pub great_good: u32,
    pub total_hit_combo_pts: u32,
    pub max_combo: u32,
    pub miss: u32,
    pub total_notes_hit: u32,
    pub total_notes_denom: u32,
    pub accuracy_pct: u32,
    pub rank: u8,
}

impl StageResult {
    pub fn grade(&self) -> SongGrade {
        SongGrade::from_u8(self.rank)
    }
}

/// Live 1:1 gameplay session matching `GAME_CTX @ 0x0173a8cc` + `stBoss @ 0x0173a86c` + 65 slots.
pub struct GameplaySession {
    pub mode: PlayMode,
    pub chart: SongChart,
    pub slots: [ObjSlot; MAX_SLOTS],
    pub boss: BossController,

    // Clock & Beatmap Spawning
    pub elapsed_ms: f64,
    pub elapsed_cs: i32,
    pub duration_cs: i32,
    pub tick_accum_secs: f64,
    pub global_frame: i32,
    pub beatmap_cursor: usize,
    pub user_drift_idx: usize,
    pub drag_active_flag: bool,
    pub scratch_active_flag: bool,

    // GAME_CTX stats (`0x0173a8cc`)
    pub cnt_great_good: u32,
    pub cnt_perfect: u32,
    pub total_hit_combo_pts: u32,
    pub max_combo: u32,
    pub miss_count: u32,
    pub score: u32,
    pub combo: u32,
    pub total_notes_hit: u32,
    pub puzzle_revealed_cnt: i32,
    pub score_pop_timer: i32,

    // HP (`max=400`, `start=200`, interpolates `±2/tick`)
    pub max_hp: i32,
    pub target_hp: i32,
    pub display_hp: i32,
    pub god_mode: bool,

    // Stage & Character Audience State
    /// `0`=Intro, `1`=Normal, `2`=Fever, `3`=Combo flash, `4`=Scratch BG
    pub stage_state: i32,
    pub stage_state_timer: i32,
    pub stage_state_max: i32,
    /// `0/1`=Idle, `2`=Intro(9t), `3`=Good(15t), `4`=Perfect(23t), `5`=Miss(15t), `7`=BossWarn(69t)
    pub char_anim: i32,
    pub char_anim_timer: i32,
    pub char_anim_max: i32,

    // Puzzle 7x10 grid (`0x01706260` + `0x01706378`)
    pub tile_state: [u8; 70],
    pub tile_fall_timer: [u8; 70],

    // Touch / Hold state
    pub touch_down: bool,
    pub touch_x: i32,
    pub touch_y: i32,
    pub active_hold_slot: Option<usize>,
    pub dj_flash_timer: i32,

    // Lifecycle
    pub paused: bool,
    pub finished: bool,
    pub failed: bool,
    pub vibration_enabled: bool,
    rng_state: u32,
}

impl GameplaySession {
    /// Create a new 1:1 session (`0x0fd1e`, `0x0fcc0`, `0x0fc0e`).
    pub fn new(mode: PlayMode, chart: SongChart) -> (Self, Vec<AudioCommand>) {
        Self::new_with_options(mode, chart, 2, true)
    }

    pub fn new_with_options(
        mode: PlayMode,
        chart: SongChart,
        user_drift_idx: usize,
        vibration_enabled: bool,
    ) -> (Self, Vec<AudioCommand>) {
        let song_idx = chart.song.index;
        let duration_cs = (chart.song.duration_ms / 10).max(1) as i32;
        let boss = BossController::new(song_idx);
        let sess = Self {
            mode,
            chart,
            slots: [ObjSlot::default(); MAX_SLOTS],
            boss,
            elapsed_ms: 0.0,
            elapsed_cs: 1, // 0x0fc5a initializes elapsed_cs = 1
            duration_cs,
            tick_accum_secs: 0.0,
            global_frame: 0,
            beatmap_cursor: 0,
            user_drift_idx: user_drift_idx.min(4),
            drag_active_flag: false,
            scratch_active_flag: false,
            cnt_great_good: 0,
            cnt_perfect: 0,
            total_hit_combo_pts: 0,
            max_combo: 0,
            miss_count: 0,
            score: 100, // Exact 0x0fd20: starting score = 100!
            combo: 0,
            total_notes_hit: 0,
            puzzle_revealed_cnt: 0,
            score_pop_timer: 0,
            max_hp: 400,
            target_hp: 200,
            display_hp: 200,
            god_mode: false,
            stage_state: 0,
            stage_state_timer: 0,
            stage_state_max: 6,
            char_anim: 2,
            char_anim_timer: 0,
            char_anim_max: 9,
            tile_state: [1u8; 70],
            tile_fall_timer: [8u8; 70],
            touch_down: false,
            touch_x: -200,
            touch_y: -200,
            active_hold_slot: None,
            dj_flash_timer: 0,
            paused: false,
            finished: false,
            failed: false,
            vibration_enabled,
            rng_state: 0x1234_5678u32 ^ (song_idx as u32 + 1).wrapping_mul(0x9E37_79B9),
        };
        let cmds = vec![AudioCommand::PlayMidi {
            track: sess.chart.song.track,
            looping: false,
        }];
        (sess, cmds)
    }

    /// Deterministic PRNG matching `Rand(min, max)` (`0x06f16`, range `[min, max)`).
    fn rand_range(&mut self, min: i32, max: i32) -> i32 {
        if max <= min {
            return min;
        }
        self.rng_state = self
            .rng_state
            .wrapping_mul(1_103_515_245)
            .wrapping_add(12_345);
        let span = (max - min) as u32;
        min + (((self.rng_state >> 16) % span) as i32)
    }

    #[inline]
    pub fn is_boss_stage(&self) -> bool {
        self.mode != PlayMode::DjMode && is_boss_song(self.chart.song.index)
    }

    #[inline]
    pub fn is_fever(&self) -> bool {
        self.stage_state == 2
    }

    /// Exact `GetDisplayCombo` (`0x0d75c`): `Max(combo - 1, 0)`.
    #[inline]
    pub fn display_combo(&self) -> u32 {
        self.combo.saturating_sub(1)
    }

    /// Exact accuracy denominator (`0x178dc..0x17904`).
    pub fn accuracy_denominator(&self) -> u32 {
        let base = self.chart.total_notes.max(1) as u32;
        if self.mode == PlayMode::DjMode {
            base + (self.chart.dj_extra_notes.max(0) as u32)
        } else {
            base
        }
    }

    /// Exact `StageResult` (`0x178d6..0x1793c` + `0x0ab62`).
    pub fn build_result(&self) -> StageResult {
        let denom = self.accuracy_denominator().max(1);
        let acc = ((self.total_notes_hit * 100) / denom).min(100);
        let rank = SongGrade::from_accuracy(acc) as u8;
        StageResult {
            cleared: !self.failed,
            score: self.score,
            perfect: self.cnt_perfect,
            great_good: self.cnt_great_good,
            total_hit_combo_pts: self.total_hit_combo_pts,
            max_combo: self.max_combo,
            miss: self.miss_count,
            total_notes_hit: self.total_notes_hit,
            total_notes_denom: denom,
            accuracy_pct: acc,
            rank,
        }
    }

    /// Real-time update driven by `mw-app` frame `dt_secs` (accumulates exact 50 ms logic ticks).
    pub fn update(&mut self, dt_secs: f64, pxo_opt: Option<&AssetBank>) -> Vec<AudioCommand> {
        let mut cmds = Vec::new();
        if self.paused || self.finished || self.failed {
            return cmds;
        }
        self.tick_accum_secs += dt_secs.min(0.2);
        while self.tick_accum_secs >= LOGIC_TICK_SECS && !self.finished && !self.failed {
            self.tick_accum_secs -= LOGIC_TICK_SECS;
            self.step_logic_tick(pxo_opt, &mut cmds);
        }
        cmds
    }

    /// Advance EXACTLY ONE 50 ms game logic tick (`0x190f2` + `0x19238`).
    /// Used both by real-time `update()` and deterministic frame-by-frame parity testing!
    pub fn step_logic_tick(&mut self, assets: Option<&AssetBank>, cmds: &mut Vec<AudioCommand>) {
        if self.paused || self.finished || self.failed {
            return;
        }

        self.elapsed_ms += LOGIC_TICK_MS;
        self.elapsed_cs = (self.elapsed_ms / 10.0) as i32;
        self.global_frame = (self.global_frame + 1) % 65_500;

        // 1. Beatmap Spawner (`0x190fa..0x19236`)
        self.spawn_due_events();

        // 2. Boss Update (`0x18004`)
        if self.is_boss_stage() {
            let actions = self
                .boss
                .update(self.chart.song.index, self.chart.difficulty as usize);
            self.apply_boss_actions(actions, assets);
        }

        // 3. Update all 65 slots (`0x0e652`)
        self.update_all_slots();

        // 4. Update Stage State, Character Audience, Puzzle Fall, HP Interpolation (`0x17db0..0x17e05`)
        self.update_stage_and_hud();

        // 5. Check Game Over (`display_hp <= 0` @ `0x17de2`)
        if self.display_hp <= 0 {
            self.failed = true;
            cmds.push(AudioCommand::StopBgm);
            return;
        }

        // 6. Check Song End (`elapsed_ms >= duration_ms` and no active playable notes)
        let dur_ms = self.chart.song.duration_ms as f64;
        if self.elapsed_ms >= dur_ms + 400.0 {
            self.finished = true;
            cmds.push(AudioCommand::StopBgm);
        }
    }

    fn set_stage_state(&mut self, new_state: i32) {
        self.stage_state = new_state;
        self.stage_state_timer = 0;
        self.stage_state_max = match new_state {
            0 => 6,
            3 => 10,
            _ => 0,
        };
    }

    fn set_char_anim(&mut self, anim: i32) {
        self.char_anim = anim;
        self.char_anim_timer = 0;
        self.char_anim_max = match anim {
            2 => 9,
            3 => 15,
            4 => 23,
            5 => 15,
            7 => 69,
            _ => 0,
        };
    }

    fn apply_boss_actions(&mut self, actions: BossActions, assets: Option<&AssetBank>) {
        if actions.damage_player > 0 {
            self.apply_hp_damage(actions.damage_player, actions.break_combo);
        }
        if let Some(anim) = actions.set_char_anim {
            self.set_char_anim(anim);
        }
        if let Some(pat) = actions.spawn_kongga_wave {
            self.spawn_kongga_wave(pat, assets);
        }
        if let Some((idx, pat)) = actions.spawn_invader_missile {
            self.spawn_invader_missile(idx, pat);
        }
        if let Some(_pat) = actions.spawn_shutter_gas {
            self.spawn_shutter_gas_wave();
        }
        if let Some(_pat) = actions.spawn_shutter_laser {
            self.spawn_shutter_laser();
        }
    }

    /// Exact `ApplyMiss` (`0x0d582`).
    fn apply_hp_damage(&mut self, amount: i32, break_combo: bool) {
        if break_combo {
            self.combo = 0;
            if self.stage_state == 2 {
                self.set_stage_state(1);
            }
        }
        if !self.god_mode {
            self.target_hp = (self.target_hp - amount).max(0);
        }
    }

    /// Exact `RevealPuzzle` (`0x07e16(steps)`): advances `total_notes_hit` and uncovers `7x10` tiles.
    fn reveal_puzzle(&mut self, weight: i32) {
        self.total_notes_hit += 1;
        if self.is_boss_stage() || self.mode == PlayMode::DjMode {
            return;
        }
        let denom = self.chart.total_notes.max(1);
        let target_steps = ((self.total_notes_hit as i32) * 210) / denom;
        let to_advance = (target_steps - self.puzzle_revealed_cnt).max(weight);
        self.puzzle_revealed_cnt = (self.puzzle_revealed_cnt + to_advance).min(210);

        for _ in 0..to_advance {
            // Find any un-cleared tile (< 4) preferring lowest stage
            let mut candidates: Vec<usize> = (0..70).filter(|&i| self.tile_state[i] < 4).collect();
            if candidates.is_empty() {
                break;
            }
            let pick = self.rand_range(0, candidates.len() as i32) as usize;
            let idx = candidates.swap_remove(pick);
            self.tile_state[idx] += 1;
            if self.tile_state[idx] == 4 {
                self.tile_fall_timer[idx] = 0;
            }
        }
    }

    // -------------------------------------------------------------------------
    // Slot Allocation (`0x0d7ac`, `0x0da0c`, `0x0e3c8`) & Despawn (`0x0d76c`)
    // -------------------------------------------------------------------------
    fn alloc_slot(&mut self, start: usize, end: usize) -> usize {
        for (i, slot) in self.slots.iter_mut().enumerate().take(end).skip(start) {
            if slot.obj_type == 0 {
                slot.clear();
                return i;
            }
        }
        self.slots[start].clear();
        start
    }

    fn despawn_slot(&mut self, slot_idx: usize) {
        let ot = self.slots[slot_idx].obj_type;
        if ot == 3 {
            self.scratch_active_flag = false;
            if self.stage_state == 4 {
                let next_st = if self.display_combo() >= 10 { 2 } else { 1 };
                self.set_stage_state(next_st);
            }
        } else if ot == 4 {
            self.drag_active_flag = false;
        }
        if self.active_hold_slot == Some(slot_idx) {
            self.active_hold_slot = None;
        }
        self.slots[slot_idx].clear();
    }

    fn spawn_fx_low(&mut self, obj_type: i32, x: f32, y: f32, color: i32) -> usize {
        let idx = self.alloc_slot(LOW_FX_START, LOW_FX_END);
        let duration = match obj_type {
            0x0f => 10, // Good burst (5 frames * 2)
            0x10 => 6,  // Big Tuney BLUE_BIG_8 splash
            0x11 => 12, // Drag Great burst
            0x12 => 12, // Tap Great burst
            0x14 => 12, // Perfect burst
            0x15 => 10, // Bonus burst (4 frames * 2)
            0x1c => 16, // Fever banner
            0x1d => 10, // Drag gold sparkle
            _ => 8,
        };
        if obj_type == 0x1c {
            self.set_stage_state(2);
        }
        self.slots[idx] = ObjSlot {
            obj_type,
            x,
            start_y: y,
            color,
            duration,
            age: 0,
            ..ObjSlot::default()
        };
        idx
    }

    /// Exact `SpawnFxHigh` (`0x0e3c8`) + `InitSlot` side-effects (`0x0e216..0x0e342`).
    fn spawn_fx_high(
        &mut self,
        obj_type: i32,
        x: f32,
        y: f32,
        src_note_type: i32,
        payload: i32,
    ) -> usize {
        let idx = self.alloc_slot(HIGH_FX_START, HIGH_FX_END);
        let mut s = ObjSlot {
            obj_type,
            x,
            start_y: y,
            duration: 12,
            age: 0,
            required_hits: payload,
            ..ObjSlot::default()
        };

        match obj_type {
            0x16 | 0x17 => {
                // Perfect (0x16) or Great/Good (0x17) Score Popup
                if obj_type == 0x16 {
                    self.cnt_perfect += 1;
                    self.set_char_anim(4);
                } else {
                    self.cnt_great_good += 1;
                    self.set_char_anim(3);
                }
                if self.mode == PlayMode::DjMode {
                    self.dj_flash_timer = 8;
                }
                let was_fever = self.display_combo() >= 10 || self.stage_state == 2;
                let inc = if self.stage_state == 2 { 2 } else { 1 };
                self.combo += inc;
                self.total_hit_combo_pts += inc;
                if self.combo > self.max_combo {
                    self.max_combo = self.combo;
                }
                let disp_c = self.display_combo();
                // Trigger Fever banner on exact transition to display_combo == 10 (`0x0e276`)
                if disp_c == 10 && self.stage_state != 2 {
                    self.spawn_fx_low(0x1c, HALF_W as f32, HALF_H as f32, 0);
                }
                let tier = if was_fever {
                    2
                } else if obj_type == 0x16 {
                    1
                } else {
                    0
                };
                let pts = calc_original_score_tier(tier, src_note_type, disp_c);
                self.score += pts;
                self.score_pop_timer = 6;
                let hp_gain = calc_hp_gain(self.combo);
                self.target_hp = (self.target_hp + hp_gain).min(self.max_hp);
                s.required_hits = pts as i32;
                s.start_y -= 10.0;
                s.duration = 12;

                // Spawn floating Combo popup (`0x1b`) if display_combo > 0
                if disp_c > 0 {
                    let cidx = self.alloc_slot(HIGH_FX_START, HIGH_FX_END);
                    if cidx != idx {
                        self.slots[cidx] = ObjSlot {
                            obj_type: 0x1b,
                            x: HALF_W as f32,
                            start_y: 100.0,
                            duration: 14,
                            required_hits: disp_c as i32,
                            ..ObjSlot::default()
                        };
                    }
                }
                // Flinch boss (`SetBossState(1)` @ `0x0e220`/`0x0e2b6`)
                if self.is_boss_stage() {
                    let mut ba = BossActions::default();
                    self.boss.set_state(
                        1,
                        self.chart.song.index,
                        self.chart.difficulty as usize,
                        &mut ba,
                    );
                }
            }
            0x18 => {
                // Bonus Scratch score popup (`100 * scratch_timer + 100`, does NOT change combo)
                let pts = (100 * payload.max(0) + 100) as u32;
                self.score += pts;
                self.score_pop_timer = 6;
                s.required_hits = pts as i32;
                s.duration = 14;
                if self.is_boss_stage() {
                    let mut ba = BossActions::default();
                    self.boss.set_state(
                        1,
                        self.chart.song.index,
                        self.chart.difficulty as usize,
                        &mut ba,
                    );
                }
            }
            0x19 => {
                // Early Electrocute / Drag Break Miss (`0x01485d30`, 6 ticks, -25 HP)
                self.miss_count += 1;
                self.apply_hp_damage(25, true);
                self.set_char_anim(5);
                s.duration = 6;
            }
            0x1a => {
                // Untapped Late Miss (-25 HP)
                self.miss_count += 1;
                self.apply_hp_damage(25, true);
                self.set_char_anim(5);
                s.duration = 8;
            }
            0x1e => {
                // Boss Hit Explosion (`0x013c0784`, 8 frames)
                s.duration = 8;
            }
            _ => {}
        }

        self.slots[idx] = s;
        idx
    }

    // -------------------------------------------------------------------------
    // Exact Beatmap Spawner (`0x190fa..0x19236` + `0x0da0c`)
    // -------------------------------------------------------------------------
    fn spawn_due_events(&mut self) {
        let drift_cs = ((self.elapsed_ms as i64 * USER_DRIFT_CS[self.user_drift_idx] as i64)
            / (self.chart.song.duration_ms.max(1) as i64)) as i32;
        let lead_cs = 10 * self.chart.song.lead_100ms;
        let cursor_cs = self.elapsed_cs + lead_cs + 291 + drift_cs;

        while self.beatmap_cursor < self.chart.events.len() {
            let ev = self.chart.events[self.beatmap_cursor];
            if ev.time_cs > cursor_cs {
                break;
            }
            let cur = self.beatmap_cursor;
            self.beatmap_cursor += 1;

            // Exact 0x1915a..0x191ce: pause beatmap spawning while Drag or Scratch is active!
            if self.drag_active_flag || self.scratch_active_flag {
                continue;
            }

            let obj_type = match ev.event_type {
                1..=4 => ev.event_type,
                5 if self.is_boss_stage() => 5,
                _ => 9,
            };
            self.spawn_note(obj_type, cur);
        }
    }

    /// Exact `SpawnNote` (`0x0da0c..0x0e176`).
    fn spawn_note(&mut self, mut obj_type: i32, chart_idx: usize) {
        let ev = self.chart.events[chart_idx];
        let slot_idx = self.alloc_slot(NOTE_START, NOTE_END);

        // Type 5 (Boss Attack Trigger) & Type 9 (No-op spacer) (`0x0dfcc..0x0e00a`)
        if obj_type == 5 || obj_type == 9 {
            self.slots[slot_idx] = ObjSlot {
                obj_type,
                x: -200.0,
                start_y: -200.0,
                duration: 18 + self.chart.song.boss_delay_ticks,
                age: 0,
                t_hit: HIT_TARGET_TICK,
                sfx_id: ev.subtype,
                target_x: -200.0,
                target_y: -200.0,
                ..ObjSlot::default()
            };
            return;
        }

        // DJ Mode converts Big Tuney (`type=2`) -> Tap (`type=1`) (`0x0dbca`)
        if self.mode == PlayMode::DjMode && obj_type == 2 {
            // Still consume paired 2/7 & 2/8 markers if present so they don't spawn as extra taps
            while self.beatmap_cursor < self.chart.events.len()
                && self.chart.events[self.beatmap_cursor].event_type == 2
                && self.chart.events[self.beatmap_cursor].subtype > 6
            {
                self.beatmap_cursor += 1;
            }
            obj_type = 1;
        }

        let sw = SCREEN_WIDTH as i32;
        let sh = SCREEN_HEIGHT as i32;
        let mut x0 = ((ev.start_x_pct * sw) / 100) as f32;
        let y0 = sh as f32;
        let mut gravity = (((ev.target_y_pct * (20_000 * sh)) / 21 / 21) as f32) / 100_000.0;
        let mut vx = ((((ev.target_x_pct - ev.start_x_pct) * sw * 1000) / 21) as f32) / 100_000.0;

        if self.mode == PlayMode::DjMode {
            // Exact 0x0db4a..0x0dbd6: 5 lanes (31, 75, 119, 163, 207), 66% height
            let lane_w = 44;
            let base_x = HALF_W - (lane_w * 5) / 2; // 10
            let lane = self.rand_range(0, 5);
            x0 = (base_x + lane * lane_w + 21) as f32;
            vx = 0.0;
            gravity = (((((sh * 66) / 100) * 200_000) / 21 / 21) / 10_000) as f32;
        } else if self.mode == PlayMode::Crazy && (obj_type == 1 || obj_type == 2) {
            vx = self.rand_range(-7, 7) as f32;
        }

        let mut slot = ObjSlot {
            obj_type,
            x: x0,
            start_y: y0,
            duration: FLIGHT_DURATION_TICKS,
            age: 0,
            t_hit: HIT_TARGET_TICK,
            param: ev.param6,
            sfx_id: ev.subtype - 2,
            gravity,
            vx,
            ..ObjSlot::default()
        };

        match obj_type {
            1 => {
                // Exact trajectory color group (`0x0dbf2..0x0dc64`)
                let dx_pct = (ev.target_x_pct - ev.start_x_pct).abs();
                let dir = if slot.vx > 0.0 { 1 } else { 0 };
                slot.color = if self.mode == PlayMode::DjMode || dx_pct < 3 {
                    2
                } else if ev.target_y_pct / dx_pct > 1 {
                    3 * dir + 1
                } else {
                    4 * dir
                };
            }
            2 => {
                // Exact Big Tuney inline consumer (`0x0dc9a..0x0de1a`): consumes 2/7 & 2/8!
                let t0_cs = ev.time_cs;
                let mut dt_ticks = 8; // fallback
                let mut consumed = 0;
                while self.beatmap_cursor < self.chart.events.len() && consumed < 2 {
                    let next = self.chart.events[self.beatmap_cursor];
                    if next.event_type == 2 && next.subtype > 6 {
                        if consumed == 0 {
                            dt_ticks = (2 * ((next.time_cs - t0_cs).max(10) / 10)).clamp(4, 20);
                        }
                        self.beatmap_cursor += 1;
                        consumed += 1;
                    } else {
                        break;
                    }
                }
                slot.param = dt_ticks;
                slot.required_hits = 2; // 3 total taps (hits 0, 1 bounce+shrink; hit 2 pops!)
                slot.color = 0;
            }
            3 => {
                // Exact Bonus Scratch paired start/end consumer (`0x0de4a..0x0dfca`)
                let t0_cs = ev.time_cs;
                let mut t_end_cs = t0_cs + 300;
                while self.beatmap_cursor < self.chart.events.len() {
                    let next = self.chart.events[self.beatmap_cursor];
                    self.beatmap_cursor += 1;
                    if next.event_type == 3 {
                        t_end_cs = next.time_cs;
                        break;
                    }
                }
                slot.x = HALF_W as f32;
                slot.vx = 0.0;
                slot.gravity = (((((sh * 65) / 100) * 200_000) / 21 / 21) / 10_000) as f32;
                slot.param = 0;
                slot.required_hits = 6; // 6 * 4 = 24 rubs
                slot.dir_or_timer = ((t_end_cs - t0_cs).max(40) / 10).max(12);
                self.set_stage_state(4);
                self.scratch_active_flag = true;
            }
            4 => {
                // Exact Drag paired start/end consumer (`0x0e00c..0x0e176`)
                let t0_cs = ev.time_cs;
                let mut t_end_cs = t0_cs + 120;
                while self.beatmap_cursor < self.chart.events.len() {
                    let next = self.chart.events[self.beatmap_cursor];
                    self.beatmap_cursor += 1;
                    if next.event_type == 4 {
                        t_end_cs = next.time_cs;
                        break;
                    }
                }
                let diff_div = (self.chart.difficulty as i32) + 1;
                slot.required_hits = (((t_end_cs - t0_cs).max(20) / 10) / diff_div).max(4);
                let p6 = ev.param6.clamp(0, 15);
                slot.param = p6;
                let mag = if matches!(p6, 4..=7 | 12..=15) { 2 } else { 1 };
                slot.dir_or_timer = if p6 <= 7 { mag } else { -mag };
                self.drag_active_flag = true;
            }
            _ => {}
        }

        slot.target_x = slot.predict_apex_x();
        slot.target_y = slot.predict_apex_y();
        self.slots[slot_idx] = slot;
    }

    // -------------------------------------------------------------------------
    // Boss Attack Entity Spawners (`0x17e4e`)
    // -------------------------------------------------------------------------
    fn spawn_kongga_wave(&mut self, pattern: i32, assets: Option<&AssetBank>) {
        for k in 0..40i32 {
            let (px, py) = if pattern == 0 || pattern == 1 {
                let base = if pattern == 0 {
                    KONGGA_PAT0_ADDR
                } else {
                    KONGGA_PAT1_ADDR
                };
                if let Some(ab) = assets {
                    let rx = ab.pxo().read_i32(base + (k as u32) * 8).unwrap_or(95);
                    let ry = ab.pxo().read_i32(base + (k as u32) * 8 + 4).unwrap_or(95);
                    (HALF_W - 95 + rx, HALF_H - 95 + ry)
                } else {
                    (25 + (k % 8) * 26, 80 + (k / 8) * 44)
                }
            } else {
                // Pattern 2: procedural 8x5 grid
                (24 + (k % 8) * 27, 72 + (k / 8) * 52)
            };
            let idx = self.alloc_slot(NOTE_START, NOTE_END);
            self.slots[idx] = ObjSlot {
                obj_type: 6,
                x: px as f32,
                start_y: py as f32,
                duration: 100,
                age: 0,
                param: k,
                ..ObjSlot::default()
            };
        }
    }

    fn spawn_invader_missile(&mut self, missile_idx: i32, _pattern: i32) {
        let tx = self.rand_range(50, SCREEN_WIDTH as i32 - 50) - HALF_W;
        let ty = self.rand_range(50, SCREEN_HEIGHT as i32 - 50) - 143;
        let idx = self.alloc_slot(NOTE_START, NOTE_END);
        self.slots[idx] = ObjSlot {
            obj_type: 8,
            x: tx as f32,
            start_y: ty as f32,
            duration: 70,
            age: 0,
            param: missile_idx,
            ..ObjSlot::default()
        };
    }

    fn spawn_shutter_gas_wave(&mut self) {
        for k in 0..30i32 {
            let gx = self.rand_range(20, SCREEN_WIDTH as i32 - 20);
            let gy = self.rand_range(40, SCREEN_HEIGHT as i32 - 40);
            let dur = 70 + (k % 10);
            let idx = self.alloc_slot(NOTE_START, NOTE_END);
            self.slots[idx] = ObjSlot {
                obj_type: 13,
                x: gx as f32,
                start_y: gy as f32,
                duration: dur,
                age: 0,
                param: k,
                ..ObjSlot::default()
            };
        }
    }

    fn spawn_shutter_laser(&mut self) {
        let idx = self.alloc_slot(NOTE_START, NOTE_END);
        self.slots[idx] = ObjSlot {
            obj_type: 12,
            x: self.boss.x as f32,
            start_y: ((3 * SCREEN_HEIGHT as i32) / 4) as f32, // 300.0
            duration: 30,
            age: 0,
            ..ObjSlot::default()
        };
    }

    // -------------------------------------------------------------------------
    // Per-Tick Slot Updates (`0x0e652..0x0e9a0`)
    // -------------------------------------------------------------------------
    fn update_all_slots(&mut self) {
        let is_dj = self.mode == PlayMode::DjMode;
        let sw = SCREEN_WIDTH as f32;

        for idx in 0..MAX_SLOTS {
            let ot = self.slots[idx].obj_type;
            if ot == 0 {
                continue;
            }

            match ot {
                1 | 2 => {
                    // Wall bounce + horizontal update (`0x0e5c4..0x0e62a`)
                    let s = &mut self.slots[idx];
                    if (s.vx < 0.0 && s.x - 5.0 < 0.0) || (s.vx > 0.0 && s.x + 5.0 >= sw) {
                        s.vx = -s.vx;
                    }
                    s.x += s.vx;
                    s.age += 1;
                    let age = s.age;
                    let t_hit = s.t_hit;
                    let dur = s.duration;
                    let sx = s.x;
                    let sy = s.cur_y();

                    // Untapped miss trigger at exact `age == t_hit + 4` (`25`, `0x0e84a`)
                    if age == t_hit + 4 {
                        self.spawn_fx_high(0x1a, sx, sy, ot, 0);
                    }
                    if age >= dur {
                        self.despawn_slot(idx);
                    }
                }
                3 => {
                    // Bonus Scratch (`0x0e7c6..0x0e804`)
                    if self.active_hold_slot == Some(idx) {
                        // Age frozen while grabbed; count down scratch_timer (`+0x38`)
                        self.slots[idx].dir_or_timer -= 1;
                        if self.slots[idx].dir_or_timer <= 0 {
                            self.active_hold_slot = None;
                        }
                    } else {
                        let s = &mut self.slots[idx];
                        s.age += 1;
                        let age = s.age;
                        let t_hit = s.t_hit;
                        let dur = s.duration;
                        let sx = s.x;
                        let sy = s.cur_y();
                        if age == t_hit + 4 {
                            self.spawn_fx_high(0x1a, sx, sy, 3, 0);
                            if self.stage_state == 4 {
                                self.set_stage_state(1);
                            }
                        }
                        if age >= dur {
                            self.despawn_slot(idx);
                        }
                    }
                }
                4 => {
                    // Drag Note (`0x0e69c..0x0e790`)
                    if self.active_hold_slot == Some(idx) {
                        let dx = self.slots[idx].drag_x(is_dj);
                        let dy = self.slots[idx].drag_y(is_dj);
                        let dist = euclid_dist(dx as i32, dy as i32, self.touch_x, self.touch_y);
                        if self.touch_down && dist <= 80 {
                            if self.global_frame % 4 == 0 {
                                self.spawn_fx_low(0x1d, dx, dy, 0);
                            }
                            if !is_dj {
                                self.slots[idx].x += self.slots[idx].dir_or_timer as f32;
                            }
                            self.slots[idx].hit_count += 1;
                            if self.slots[idx].hit_count >= self.slots[idx].required_hits {
                                let fx = self.slots[idx].drag_x(is_dj);
                                let fy = self.slots[idx].drag_y(is_dj);
                                self.spawn_fx_low(0x11, fx, fy, 0);
                                self.spawn_fx_high(0x16, fx, fy, 4, 0);
                                self.reveal_puzzle(5);
                                self.despawn_slot(idx);
                            }
                        } else {
                            // Drag Break!
                            self.spawn_fx_high(0x19, dx, dy, 4, 0);
                            self.despawn_slot(idx);
                        }
                    } else {
                        let s = &mut self.slots[idx];
                        if (s.vx < 0.0 && s.x - 5.0 < 0.0) || (s.vx > 0.0 && s.x + 5.0 >= sw) {
                            s.vx = -s.vx;
                        }
                        s.x += s.vx;
                        s.age += 1;
                        let age = s.age;
                        let t_hit = s.t_hit;
                        let dur = s.duration;
                        let sx = s.x;
                        let sy = s.cur_y();
                        if age == t_hit + 4 {
                            self.spawn_fx_high(0x1a, sx, sy, 4, 0);
                        }
                        if age >= dur {
                            self.despawn_slot(idx);
                        }
                    }
                }
                5 => {
                    // Boss Attack Trigger (`0x0e808..0x0e824`)
                    self.slots[idx].age += 1;
                    if self.slots[idx].age >= self.slots[idx].duration {
                        self.despawn_slot(idx);
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            2,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                        self.apply_boss_actions(ba, None);
                    }
                }
                6 => {
                    // Kongga attack projectile (`dur = 100`)
                    self.slots[idx].age += 1;
                    if self.slots[idx].age >= self.slots[idx].duration {
                        self.despawn_slot(idx);
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            3,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                        self.apply_boss_actions(ba, None);
                    }
                }
                7 => {
                    // Kongga cleared projectile
                    self.slots[idx].age += 1;
                    if self.slots[idx].age >= 12 {
                        self.despawn_slot(idx);
                    }
                }
                8 => {
                    // Invader incoming missile (`dur = 70`)
                    self.slots[idx].age += 1;
                    if self.slots[idx].age >= self.slots[idx].duration {
                        let mx = self.slots[idx].invader_missile_x();
                        let my = self.slots[idx].invader_missile_y();
                        // Convert to type=11 explosion, -10 HP, SetBossState(3)
                        self.slots[idx].obj_type = 11;
                        self.slots[idx].x = mx;
                        self.slots[idx].start_y = my;
                        self.slots[idx].age = 0;
                        self.slots[idx].duration = 8;
                        self.boss.sub_var0 += 1;
                        self.apply_hp_damage(10, false);
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            3,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                        self.apply_boss_actions(ba, None);
                    }
                }
                10 => {
                    // Invader reflected missile flying back to boss
                    self.slots[idx].age += 1;
                    if self.slots[idx].age >= 12 {
                        let mx = self.slots[idx].x;
                        let my = self.slots[idx].start_y;
                        self.spawn_fx_high(0x1e, mx, my, 0, 0);
                        self.despawn_slot(idx);
                    }
                }
                11 => {
                    // Invader explosion
                    self.slots[idx].age += 1;
                    if self.slots[idx].age >= self.slots[idx].duration {
                        self.despawn_slot(idx);
                    }
                }
                12 => {
                    // Shutter laser hold (`dur = 30` on `pat == 2`, `0x0e900..0x0e984`).
                    // The original only asks whether the current touch point is within 72 px of
                    // the beam (`0x0e42a`): it doesn't matter where the finger first landed, so
                    // sliding onto the beam counts. Survival is checked before the age increment.
                    let age = self.slots[idx].age;
                    let dur = self.slots[idx].duration;
                    let bx = self.slots[idx].shutter_beam_x();
                    let by = self.slots[idx].shutter_beam_y();
                    let holding = self.touch_down
                        && euclid_dist(bx as i32, by as i32, self.touch_x, self.touch_y) <= 72;
                    if age <= dur {
                        self.slots[idx].age += 1;
                    }
                    if age <= dur && !holding && age >= (2 * dur) / 3 {
                        // Released too early / missed beam -> -400 HP instant KO!
                        self.despawn_slot(idx);
                        self.apply_hp_damage(400, true);
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            3,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                        self.apply_boss_actions(ba, None);
                    } else if age > dur {
                        // Survived laser hold!
                        self.despawn_slot(idx);
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            1,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                        self.apply_boss_actions(ba, None);
                    }
                }
                13 => {
                    // Shutter poison gas cloud (`dur = 70..79`)
                    self.slots[idx].age += 1;
                    if self.slots[idx].age >= self.slots[idx].duration {
                        self.despawn_slot(idx);
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            3,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                        self.apply_boss_actions(ba, None);
                    }
                }
                9 | 0x0f..=0x1e => {
                    // No-op spacer & FX objects
                    self.slots[idx].age += 1;
                    if self.slots[idx].age >= self.slots[idx].duration {
                        self.despawn_slot(idx);
                    }
                }
                _ => {
                    self.despawn_slot(idx);
                }
            }
        }
    }

    fn update_stage_and_hud(&mut self) {
        // Stage state timer (`0x17db0..0x17dc2`)
        if self.stage_state == 2 {
            self.stage_state_timer = (self.stage_state_timer + 1) % 65_500;
        } else if self.stage_state == 0 || self.stage_state == 3 {
            self.stage_state_timer += 1;
            if self.stage_state_timer >= self.stage_state_max {
                self.set_stage_state(1);
            }
        }

        // Audience character anim timer
        if self.char_anim >= 2 {
            self.char_anim_timer += 1;
            if self.char_anim_timer >= self.char_anim_max {
                self.char_anim = 0;
                self.char_anim_timer = 0;
            }
        }

        // Falling puzzle pieces (`0x07f4a`)
        for t in &mut self.tile_fall_timer {
            if *t < 8 {
                *t += 1;
            }
        }

        // Score pop timer & DJ flash timer
        if self.score_pop_timer > 0 {
            self.score_pop_timer -= 1;
        }
        if self.dj_flash_timer > 0 {
            self.dj_flash_timer -= 1;
        }

        // Exact HP display interpolation (`±2/tick`, `0x17dc2..0x17e00`)
        if self.display_hp < self.target_hp {
            self.display_hp = (self.display_hp + 2).min(self.target_hp);
        } else if self.display_hp > self.target_hp {
            self.display_hp = (self.display_hp - 2).max(self.target_hp);
        }
    }

    // -------------------------------------------------------------------------
    // Exact Input Handling (`0x1a0ae`, `0x1b2d2`, `0x1a35e`, `0x0e42a`, `0x0e56e`)
    // -------------------------------------------------------------------------
    /// Exact `JudgeTiming` (`0x0e56e`): `0`=Perfect, `1`=Great/Good, `2`=Miss/Out of window.
    fn judge_timing(&self, slot_idx: usize) -> i32 {
        let s = &self.slots[slot_idx];
        let dt = (s.age - s.t_hit).abs();
        if dt == 0 {
            0
        } else if dt <= 3 {
            if self.stage_state == 2 {
                0 // Upgraded to Perfect in Fever (`0x0e598`)!
            } else {
                1
            }
        } else {
            2
        }
    }

    /// Exact `IsTouchHit` (`0x0e42a`).
    fn is_touch_hit(&self, slot_idx: usize, tx: i32, ty: i32) -> bool {
        let s = &self.slots[slot_idx];
        let is_dj = self.mode == PlayMode::DjMode;
        match s.obj_type {
            1 | 3 => euclid_dist(s.x as i32, s.cur_y() as i32, tx, ty) <= 30,
            2 => {
                let rad = match s.big_stage() {
                    0 => 45,
                    1 => 37,
                    _ => 30,
                };
                euclid_dist(s.x as i32, s.cur_y() as i32, tx, ty) <= rad
            }
            4 => {
                if self.active_hold_slot == Some(slot_idx) {
                    let dx = s.drag_x(is_dj) as i32;
                    let dy = s.drag_y(is_dj) as i32;
                    euclid_dist(dx, dy, tx, ty) <= 80
                } else {
                    euclid_dist(s.x as i32, s.cur_y() as i32, tx, ty) <= 30
                }
            }
            6 => euclid_dist(s.x as i32, s.start_y as i32, tx, ty) <= 33,
            8 => {
                let mx = s.invader_missile_x() as i32;
                let my = s.invader_missile_y() as i32;
                let rad = 3 * (s.age / 5 + 4);
                euclid_dist(mx, my, tx, ty) <= rad
            }
            12 => {
                let bx = s.shutter_beam_x() as i32;
                let by = s.shutter_beam_y() as i32;
                euclid_dist(bx, by, tx, ty) <= 72
            }
            13 => euclid_dist(s.x as i32, s.start_y as i32, tx, ty) <= 72,
            _ => false,
        }
    }

    /// Exact `TouchDown` (`0x1a0ae`).
    pub fn on_pointer_down(&mut self, x: i32, y: i32) {
        self.touch_down = true;
        self.touch_x = x;
        self.touch_y = y;

        // First matching slot wins (`0x1a114`)
        for idx in 0..MAX_SLOTS {
            let ot = self.slots[idx].obj_type;
            if ot == 0 {
                continue;
            }
            if !self.is_touch_hit(idx, x, y) {
                continue;
            }

            // Boss attack entities (no rhythm window check)
            match ot {
                6 => {
                    // Kongga projectile cleared -> type=7
                    self.slots[idx].obj_type = 7;
                    self.slots[idx].age = 0;
                    if self.boss.inc_attack_progress() {
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            1,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                    }
                    return;
                }
                8 => {
                    // Invader missile tapped -> reflected type=10!
                    let mx = self.slots[idx].invader_missile_x();
                    let my = self.slots[idx].invader_missile_y();
                    self.slots[idx].obj_type = 10;
                    self.slots[idx].x = mx;
                    self.slots[idx].start_y = my;
                    self.slots[idx].age = 0;
                    if self.boss.inc_attack_progress() {
                        self.boss.sub_var2 = 1; // counter-hit sprite P[32]
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            1,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                    }
                    return;
                }
                12 => {
                    // Shutter laser hold grab
                    self.active_hold_slot = Some(idx);
                    return;
                }
                13 => {
                    // Shutter gas cloud wiped
                    self.despawn_slot(idx);
                    if self.boss.inc_attack_progress() {
                        let mut ba = BossActions::default();
                        self.boss.set_state(
                            1,
                            self.chart.song.index,
                            self.chart.difficulty as usize,
                            &mut ba,
                        );
                    }
                    return;
                }
                _ => {}
            }

            // Gameplay Notes (`1, 2, 3, 4`)
            if !matches!(ot, 1..=4) {
                continue;
            }

            let judge = self.judge_timing(idx);
            let age = self.slots[idx].age;
            let t_hit = self.slots[idx].t_hit;

            if judge < 2 {
                let sx = self.slots[idx].x;
                let sy = self.slots[idx].cur_y();
                let col = self.slots[idx].color;
                match ot {
                    1 => {
                        let burst_type = if self.display_combo() >= 10 || self.stage_state == 2 {
                            0x14
                        } else if judge == 0 {
                            0x12
                        } else {
                            0x0f
                        };
                        let popup_type = if judge == 0 { 0x16 } else { 0x17 };
                        self.spawn_fx_low(burst_type, sx, sy, col);
                        self.spawn_fx_high(popup_type, sx, sy, 1, 0);
                        self.reveal_puzzle(1);
                        self.despawn_slot(idx);
                        return;
                    }
                    2 => {
                        // Exact Big Tuney 3-bounce shrinking (`0x1a154..0x1a1f4`)
                        let stage = self.slots[idx].big_stage();
                        self.slots[idx].color = stage;
                        self.slots[idx].vx = -self.slots[idx].vx;
                        if self.slots[idx].hit_count < self.slots[idx].required_hits {
                            // Mid-hit: spawn BLUE_BIG_8 (`0x10`), rescale gravity, rewind age!
                            self.spawn_fx_low(0x10, sx, sy, stage);
                            let param = self.slots[idx].param;
                            let half_t = (self.slots[idx].duration / 2) as f32;
                            self.slots[idx].gravity *= (half_t + param as f32) / half_t;
                            self.slots[idx].age -= param;
                            self.slots[idx].hit_count += 1;
                            self.slots[idx].target_x = self.slots[idx].predict_apex_x();
                            self.slots[idx].target_y = self.slots[idx].predict_apex_y();
                        } else {
                            // Final 3rd tap: pop with score, burst & 5 puzzle steps!
                            let burst_type = if self.display_combo() >= 10 || self.stage_state == 2
                            {
                                0x14
                            } else if judge == 0 {
                                0x12
                            } else {
                                0x0f
                            };
                            let popup_type = if judge == 0 { 0x16 } else { 0x17 };
                            self.spawn_fx_low(burst_type, sx, sy, stage);
                            self.spawn_fx_high(popup_type, sx, sy, 2, 0);
                            self.reveal_puzzle(5);
                            self.despawn_slot(idx);
                        }
                        return;
                    }
                    3 | 4 => {
                        self.active_hold_slot = Some(idx);
                        return;
                    }
                    _ => {}
                }
            } else if age < t_hit - 3 {
                // Exact `0x1a2fc..0x1a352`: Early-Electrocute Miss (`age < 18`)!
                let sx = self.slots[idx].x;
                let sy = self.slots[idx].cur_y();
                self.spawn_fx_high(0x19, sx, sy, ot, 0);
                self.despawn_slot(idx);
                return;
            }
        }
    }

    /// Exact `TouchMove` (`0x1b2d2..0x1b44e`).
    pub fn on_pointer_move(&mut self, x: i32, y: i32) {
        let prev_x = self.touch_x;
        self.touch_x = x;
        self.touch_y = y;
        if !self.touch_down {
            return;
        }

        // Flowercula Boss Swipe (`song==2 && boss.n_state==4`)
        if self.is_boss_stage() && self.chart.song.index == 2 && self.boss.n_state == 4 {
            let ba = self.boss.handle_flowercula_swipe(
                prev_x,
                x,
                self.chart.song.index,
                self.chart.difficulty as usize,
            );
            self.apply_boss_actions(ba, None);
        }

        // Shutter poison gas wipe (`type=13`) & Kongga swipe (`type=6`)
        if self.is_boss_stage() && self.boss.n_state == 4 {
            if self.chart.song.index == 9 && self.boss.attack_pattern < 2 {
                for idx in NOTE_START..NOTE_END {
                    if self.slots[idx].obj_type == 13 && self.is_touch_hit(idx, x, y) {
                        self.despawn_slot(idx);
                        if self.boss.inc_attack_progress() {
                            let mut ba = BossActions::default();
                            self.boss.set_state(
                                1,
                                self.chart.song.index,
                                self.chart.difficulty as usize,
                                &mut ba,
                            );
                        }
                    }
                }
            } else if self.chart.song.index == 5 {
                for idx in NOTE_START..NOTE_END {
                    if self.slots[idx].obj_type == 6 && self.is_touch_hit(idx, x, y) {
                        self.slots[idx].obj_type = 7;
                        self.slots[idx].age = 0;
                        if self.boss.inc_attack_progress() {
                            let mut ba = BossActions::default();
                            self.boss.set_state(
                                1,
                                self.chart.song.index,
                                self.chart.difficulty as usize,
                                &mut ba,
                            );
                        }
                    }
                }
            }
        }

        // Bonus Scratch (`obj_type == 3`) rub detection (`0x1b34a..0x1b44e`)
        if let Some(slot_idx) = self.active_hold_slot {
            if self.slots[slot_idx].obj_type == 3 {
                let w = SCREEN_WIDTH as i32;
                let left_th = (3 * w) / 7; // 102
                let right_th = (4 * w) / 7; // 137
                let moved = (x - prev_x).abs() >= 4;
                if moved {
                    let s = &mut self.slots[slot_idx];
                    if (x > left_th && s.param == 1) || (x < right_th && s.param == 0) {
                        s.hit_count += 1;
                        s.param = 1 - s.param;
                    }
                    let req_total = s.required_hits * 4; // 24 rubs
                    if s.hit_count >= req_total {
                        let tx = s.target_x;
                        let ty = s.target_y;
                        let rem_timer = s.dir_or_timer;
                        self.spawn_fx_low(0x15, tx, ty, 0);
                        self.spawn_fx_high(0x18, tx, ty, 3, rem_timer);
                        self.reveal_puzzle(5);
                        self.despawn_slot(slot_idx);
                    }
                }
            }
        }
    }

    /// Exact `TouchUp` (`0x1a35e`).
    pub fn on_pointer_up(&mut self) {
        self.touch_down = false;
        if let Some(slot_idx) = self.active_hold_slot.take() {
            let ot = self.slots[slot_idx].obj_type;
            if ot == 3 || ot == 4 {
                let sx = self.slots[slot_idx].x;
                let sy = self.slots[slot_idx].cur_y();
                self.spawn_fx_high(0x19, sx, sy, ot, 0);
                self.despawn_slot(slot_idx);
            }
        }
        self.touch_x = -200;
        self.touch_y = -200;
    }

    // -------------------------------------------------------------------------
    // Exact 1:1 Rendering (`0x0fb60`, `0x0a40a`, `0x0d4d2`, `0x083bc`, `0x0b3f6`)
    // -------------------------------------------------------------------------
    pub fn render(&self, r: &mut Renderer, assets: &mut AssetBank) {
        r.reset_clip();

        // 1. Background Layer (`0x0fb60..0x0fbec`)
        self.render_background(r, assets);

        // 2. Top HP Bar (`0x0a40a`)
        self.render_hp_bar(r, assets);

        // 3. All 65 Object Slots (`0x0d4d2`, reversed on Invader when boss_state > 0)
        let reverse = self.is_boss_stage() && self.chart.song.index == 8 && self.boss.n_state > 0;
        if reverse {
            for idx in (0..MAX_SLOTS).rev() {
                self.render_slot(r, assets, idx);
            }
        } else {
            for idx in 0..MAX_SLOTS {
                self.render_slot(r, assets, idx);
            }
        }

        // 4. Bottom 8 Dancing Tuneys Audience (`0x083bc`)
        self.render_audience(r, assets);

        // 5. Right-aligned Score Digits (`0x0b3f6`) + Top-Right Pause Icon
        self.render_score_hud(r, assets);
    }

    fn render_tiled_bg(&self, r: &mut Renderer, assets: &mut AssetBank, tile_idx: usize) {
        let va = assets
            .title_bg_tiles
            .get(tile_idx)
            .copied()
            .unwrap_or(addr::TITLE_DOT_TILES[tile_idx.min(2)]);
        if let Some(spr) = assets.sprite(va) {
            let tw = (spr.width as i32).max(16);
            let th = (spr.height as i32).max(16);
            let scroll = (self.global_frame * 2) % th;
            let mut y = -th + scroll;
            while y < SCREEN_HEIGHT as i32 {
                let mut x = 0;
                while x < SCREEN_WIDTH as i32 {
                    r.draw_sprite(spr, x + spr.anchor_x as i32, y + spr.anchor_y as i32);
                    x += tw;
                }
                y += th;
            }
        } else {
            r.clear_rgb(24, 16, 48);
        }
    }

    /// DJ-mode stage background alone (`0x0ebea`), used behind the DJ result card (`0x0ed3e`).
    pub fn render_dj_background(&self, r: &mut Renderer, assets: &mut AssetBank) {
        if self.mode == PlayMode::DjMode {
            self.render_background(r, assets);
        }
    }

    /// Non-boss stage clear, frames 0..19 (`0x0f23a..0x0f390`, run from the result frame): the
    /// tiles revealed during the previous frame start falling, then every falling piece
    /// advances (`0x07f4a`). Three tiles a frame, bottom rows first (`3 * (20 - f)..3 * (21 - f)`).
    pub fn stage_clear_tick(&mut self, f: i32) {
        if f >= 1 {
            let p = f - 1;
            for i in (3 * (20 - p)).max(0)..(3 * (21 - p)).max(0) {
                if let Some(t) = self.tile_state.get_mut(i as usize) {
                    *t = 4;
                    self.tile_fall_timer[i as usize] = 0;
                }
            }
        }
        for t in &mut self.tile_fall_timer {
            if *t < 8 {
                *t += 1;
            }
        }
    }

    /// Frame 20 of a non-boss clear (`0x192ca`): every tile is revealed.
    pub fn stage_clear_reveal_all(&mut self) {
        self.tile_state = [4; 70];
        self.tile_fall_timer = [0; 70];
    }

    /// Non-boss stage clear frame `f` (0..19, `0x0f23a`): the puzzle picture with its pieces
    /// falling away, the HP gauge and score sliding off the top, and a row of ten sparkling
    /// Tuneys (`CROWD_TABLE[16]`, sparkles `[17 + f % 5]`) rising 15 px a frame, each with a
    /// see-through copy 10 px right and 20 px lower.
    pub fn render_stage_clear(&self, r: &mut Renderer, assets: &mut AssetBank, f: i32) {
        let s = self.chart.song.index;
        let bg_idx = (s - s / 3) % assets.level_bgs.len().max(1);
        if let Some(&va) = assets.level_bgs.get(bg_idx) {
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite(spr, 0, 0);
            }
        }
        self.render_puzzle_overlay(r, assets);
        self.render_hp_bar_offset(r, assets, -4 * f);
        self.render_score_digits_at(r, assets, 30 - 4 * f);

        let tuney = assets.crowd_26.get(16).copied();
        let spark = assets.crowd_26.get(17 + (f.max(0) % 5) as usize).copied();
        let y = SCREEN_HEIGHT as i32 - 15 * f;
        for i in 0..10 {
            let x = 25 * i;
            for (va, blend) in [
                (spark, BlendMode::Src50Dst50),
                (tuney, BlendMode::Src75Dst25),
            ] {
                if let Some(spr) = va.and_then(|v| assets.sprite(v)) {
                    r.draw_image_ex(spr, x + 10, y + 10, 0, blend, false);
                }
            }
            for va in [spark, tuney] {
                if let Some(spr) = va.and_then(|v| assets.sprite(v)) {
                    r.draw_sprite(spr, x, y - 10);
                }
            }
        }
    }

    fn render_background(&self, r: &mut Renderer, assets: &mut AssetBank) {
        if self.mode == PlayMode::DjMode {
            // Exact DJ Mode background (`0x0ebea`). A Bonus Scratch (stage state 4) shows only the
            // tiled BG (`0x0ebf4`), and DJ mode never draws the stage fans (`0x0fb6a` skips `0x0fac6`).
            if self.stage_state == 4 {
                self.render_tiled_bg(r, assets, 1);
                return;
            }
            self.render_tiled_bg(r, assets, if self.stage_state == 2 { 2 } else { 0 });
            let line_col = r.pack_rgb(14, 143, 191);
            let judge_y = (37 * SCREEN_HEIGHT as i32) / 100; // 148
            let lane_w = 44;
            let base_x = HALF_W - (lane_w * 5) / 2; // 10
            for l in 0..=5 {
                let lx = base_x + l * lane_w;
                r.draw_vline(lx, judge_y, SCREEN_HEIGHT as i32, line_col);
            }
            // Judge bar at y = 148 (`0x0ec8a`: solid cyan bar normally; pink neon when flashing on hit!)
            if self.dj_flash_timer > 0 && (self.dj_flash_timer & 1) == 1 {
                if let Some(spr) = assets.sprite(addr::DJ_HIT_BAR_SEG) {
                    let sw = (spr.width as i32).max(8);
                    let mut x = 0;
                    while x < SCREEN_WIDTH as i32 {
                        r.draw_sprite(spr, x + spr.anchor_x as i32, judge_y);
                        x += sw;
                    }
                } else {
                    let bright = r.pack_rgb(255, 100, 255);
                    r.fill_rect(0, judge_y - 2, SCREEN_WIDTH as i32, 5, bright);
                }
            } else {
                r.fill_rect(0, judge_y - 2, SCREEN_WIDTH as i32, 5, line_col);
            }
            return;
        }

        if self.is_boss_stage() {
            // Boss Stage BG (`0x0fb80..0x0fbda`). During a Bonus Scratch (stage state 4) the
            // original takes the normal-stage path (`0x0fb8a`): tiled BG and the fans, no boss.
            if self.stage_state == 4 {
                self.render_tiled_bg(r, assets, 1);
                self.render_stage_fans(r, assets);
                return;
            }
            let flashed = if self.stage_state == 2 {
                // During Fever on boss stage, State 1 white flash still triggers!
                if self.boss.n_state == 1 && (self.boss.frame_cnt & 1) == 0 {
                    let white = r.pack_rgb(255, 255, 255);
                    r.fill_rect(0, 0, SCREEN_WIDTH as i32, SCREEN_HEIGHT as i32, white);
                    true
                } else {
                    self.render_tiled_bg(r, assets, 2);
                    false
                }
            } else {
                self.boss
                    .render_bg(r, assets, self.chart.song.index, 1, self.global_frame)
            };
            let _ = flashed;
            self.boss.render(
                r,
                assets,
                self.chart.song.index,
                1,
                self.elapsed_cs,
                self.duration_cs,
                self.global_frame,
            );
            return;
        }

        // Normal Song Stage (`0x0fbbe..0x0fbec`)
        if self.stage_state == 4 {
            self.render_tiled_bg(r, assets, 1);
        } else if self.stage_state == 2 {
            self.render_tiled_bg(r, assets, 2);
        } else {
            // Puzzle BG (`LEVEL_BG_6[song - song/3]`)
            let s = self.chart.song.index;
            let bg_idx = (s - s / 3) % assets.level_bgs.len().max(1);
            if let Some(&va) = assets.level_bgs.get(bg_idx) {
                if let Some(spr) = assets.sprite(va) {
                    r.draw_sprite(spr, 0, 0);
                }
            }
            self.render_puzzle_overlay(r, assets);
        }

        // Non-boss stage Fever / High-Combo fans (`0x0fac6`)
        self.render_stage_fans(r, assets);
    }

    /// Exact `0x07eb8..0x07f48` interlocking 7x10 puzzle grid (`x` alternates `+43 / +33`, row start `-20 / -25`, `y += 40`).
    fn render_puzzle_overlay(&self, r: &mut Renderer, assets: &mut AssetBank) {
        let mut py = -20i32;
        for row in 0..10i32 {
            let mut px = if (row & 1) == 1 { -25 } else { -20 };
            for col in 0..7i32 {
                let idx = (row * 7 + col) as usize;
                let parity = ((row + col + 1) & 1) as usize;
                if self.tile_state[idx] < 4 {
                    let fill_va = assets
                        .puzzle_fills
                        .get(parity)
                        .copied()
                        .unwrap_or(addr::PUZZLE_TILES[0]);
                    if let Some(spr) = assets.sprite(fill_va) {
                        r.draw_sprite(spr, px, py);
                    }
                }
                if let Some(&out_va) = assets.puzzle_outlines.get(parity) {
                    if let Some(spr) = assets.sprite(out_va) {
                        r.draw_sprite(spr, px, py);
                    }
                }
                px += if parity == 0 { 43 } else { 33 };
            }
            py += 40;
        }
        // Falling cleared puzzle pieces (`0x07f80`, `0x0129298c`)
        let mut fy_row = -20i32;
        for row in 0..10i32 {
            let mut fx = if (row & 1) == 1 { -25 } else { -20 };
            for col in 0..7i32 {
                let idx = (row * 7 + col) as usize;
                let parity = ((row + col + 1) & 1) as usize;
                let ft = self.tile_fall_timer[idx] as i32;
                if ft < 8 {
                    let fidx = ((row + col) as usize) % assets.puzzle_falls.len().max(1);
                    if let Some(&va) = assets.puzzle_falls.get(fidx) {
                        if let Some(spr) = assets.sprite(va) {
                            let blend = if ft >= 4 {
                                BlendMode::Src50Dst50
                            } else {
                                BlendMode::Opaque
                            };
                            r.draw_image_ex(spr, fx, fy_row + ft * 4 - 2, 0, blend, false);
                        }
                    }
                }
                fx += if parity == 0 { 43 } else { 33 };
            }
            fy_row += 40;
        }
    }

    /// Exact `0x0fac6`: Fever fan (`stage_state == 2`) and High-Combo spotlight bars (`stage_state == 3`).
    fn render_stage_fans(&self, r: &mut Renderer, assets: &mut AssetBank) {
        if self.stage_state == 2 && assets.stage_fx_9.len() >= 9 {
            let f = ((self.stage_state_timer / 3) % 3) as usize;
            let va = assets.stage_fx_9[6 + f];
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite(spr, HALF_W, SCREEN_HEIGHT as i32);
            }
        } else if self.stage_state == 3 && assets.stage_fx_9.len() >= 6 {
            let f = ((self.stage_state_timer / 3) & 3) as usize;
            let va = assets.stage_fx_9[2 + f];
            if let Some(spr) = assets.sprite(va) {
                for i in 0..=(SCREEN_WIDTH as i32 / 30) {
                    r.draw_sprite(spr, 30 * i, SCREEN_HEIGHT as i32);
                }
            }
        }
    }

    /// Exact `0x0a40a` Player HP Bar (`DrawImage(120, dy, HP_GAUGE_FRAME)`, 25 segments at `x = 31 + 8*i, y = 7 + dy`).
    fn render_hp_bar(&self, r: &mut Renderer, assets: &mut AssetBank) {
        self.render_hp_bar_offset(r, assets, 0);
    }

    /// Exact `0x0a40a(0, dy)` Player HP Bar with vertical slide offset (used during Boss Defeat `0x0ed7a`).
    pub fn render_hp_bar_offset(&self, r: &mut Renderer, assets: &mut AssetBank, dy: i32) {
        let mut bar_x0 = 31i32;
        if let Some(frame) = assets.sprite(addr::HP_GAUGE_FRAME) {
            bar_x0 = HALF_W - (frame.width as i32) / 2 + 29;
            r.draw_sprite(frame, HALF_W, dy);
        }
        // Shutter poison gas blink (`0x0a498..0x0a4b4`)
        let gas_blink_hide = dy == 0
            && self.is_boss_stage()
            && self.chart.song.index == 9
            && self.boss.n_state == 4
            && self.boss.attack_pattern < 2
            && (self.global_frame & 1) == 0;
        if gas_blink_hide {
            return;
        }
        // Exact `0x0a40a` 25-slot HP bar sprite index mapping into `HP_BAR_9_TABLE`:
        // 0..=13 tall (25px), 14 = step-down transition bar (`hp_bars_9[8]`, 20px), 15..=24 short (15px).
        const HP_BAR_LUT: [usize; 25] = [
            0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4, 8, 5, 5, 5, 6, 6, 6, 7, 7, 7, 7,
        ];
        let filled = ((self.display_hp.clamp(0, self.max_hp) * 25) / self.max_hp.max(1)) as usize;
        for (i, &bar_idx) in HP_BAR_LUT.iter().enumerate().take(filled.min(25)) {
            let va = assets
                .hp_bars_9
                .get(bar_idx)
                .copied()
                .unwrap_or(addr::HP_BAR_SEGMENTS[0]);
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite(spr, bar_x0 + (i as i32) * 8, 7 + dy);
            }
        }
    }

    /// Exact `0x0b552` 4-tier approach rings drawn ON TOP of flying notes while `age <= 18`.
    fn render_approach_rings(
        &self,
        r: &mut Renderer,
        cx: i32,
        cy: i32,
        age: i32,
        t_hit: i32,
        base_r: i32,
    ) {
        let limit = t_hit - 3; // 18
        if age > limit || limit <= 0 {
            return;
        }
        let pct = (age.max(0) * 100) / limit;
        let r0 = t_hit + base_r;
        if pct < 50 {
            let c1 = r.pack_rgb(2, 174, 255);
            r.draw_ellipse(cx, cy, r0, r0, c1);
            r.draw_ellipse(cx, cy, r0 - 1, r0 - 1, c1);
        } else if pct < 70 {
            let rad = (r0 - ((pct - 50) * 20) / 50 + 2).max(4);
            let c_in = r.pack_rgb(2, 174, 255);
            let c_out = r.pack_rgb(0, 102, 255);
            r.draw_ellipse(cx, cy, rad + 1, rad + 1, c_out);
            r.draw_ellipse(cx, cy, rad, rad, c_in);
            r.draw_ellipse(cx, cy, rad - 1, rad - 1, c_in);
        } else if pct < 80 {
            let rad = (r0 - ((pct - 50) * 20) / 50 + 3).max(4);
            let c_in = r.pack_rgb(8, 255, 255);
            let c_out = r.pack_rgb(0, 206, 206);
            r.draw_ellipse(cx, cy, rad + 1, rad + 1, c_out);
            r.draw_ellipse(cx, cy, rad, rad, c_in);
            r.draw_ellipse(cx, cy, rad - 1, rad - 1, c_in);
        } else {
            let rad = (r0 - ((pct - 50) * 20) / 50 + 3).max(4);
            let c_in = r.pack_rgb(255, 255, 255);
            let c_out = r.pack_rgb(8, 255, 255);
            r.draw_ellipse(cx, cy, rad + 1, rad + 1, c_out);
            r.draw_ellipse(cx, cy, rad, rad, c_in);
            r.draw_ellipse(cx, cy, rad - 1, rad - 1, c_in);
        }
    }

    /// Exact `0x0c444` drag staff: bar stubs (`0x0c3d0`), curve arch(es) and direction
    /// arrow, per-param geometry recovered from the three Thumb switch jump tables
    /// (`0x0c47a`, `0x0c4fa`, `0x0c650`). Offsets are relative to (target_x, target_y);
    /// `c2 < 0` marks single-arch params (no second S-curve segment).
    fn render_drag_staff(
        &self,
        r: &mut Renderer,
        assets: &mut AssetBank,
        s: &ObjSlot,
        blend: BlendMode,
    ) {
        if assets.drag_staff_frames.len() < 4 {
            return;
        }
        // `0x0c3d0`: stamp 5 bar sprites (table[2]=horiz, table[3]=vert) stepping ±4px.
        // kind 0: horiz at (x, y-3) stepping y-4; 1: vert at (x-3, y) stepping x-4;
        // 2: horiz at (x, y+1) stepping y+4; 3: vert at (x, y) stepping x+4. Flip 0.
        fn stamp_bars(
            r: &mut Renderer,
            assets: &mut AssetBank,
            x: i32,
            y: i32,
            kind: u32,
            blend: BlendMode,
        ) {
            let (mut bx, mut by) = match kind {
                0 => (x, y - 3),
                1 => (x - 3, y),
                2 => (x, y + 1),
                _ => (x, y),
            };
            let step = if kind >= 2 { 4 } else { -4 };
            let va = assets.drag_staff_frames[if kind & 1 != 0 { 3 } else { 2 }];
            if let Some(spr) = assets.sprite(va) {
                for _ in 0..5 {
                    r.draw_image_ex(spr, bx, by, 0, blend, false);
                    if kind & 1 != 0 {
                        bx += step;
                    } else {
                        by += step;
                    }
                }
            }
        }
        struct Geom {
            c1: usize,
            x1: i32,
            y1: i32,
            f1: u32,
            t1: u32,
            h1x: i32,
            h1y: i32,
            t2: u32,
            h2x: i32,
            h2y: i32,
            c2: i32,
            x2: i32,
            y2: i32,
            f2: u32,
            a: usize,
            ax: i32,
            ay: i32,
            af: u32,
        }
        const GEOM: [Geom; 16] = [
            Geom {
                c1: 1,
                x1: 0,
                y1: 0,
                f1: 0,
                t1: 0,
                h1x: 0,
                h1y: 0,
                t2: 3,
                h2x: 60,
                h2y: 60,
                c2: -1,
                x2: 0,
                y2: 0,
                f2: 0,
                a: 1,
                ax: 0,
                ay: -15,
                af: 1,
            },
            Geom {
                c1: 1,
                x1: 60,
                y1: -60,
                f1: 1,
                t1: 0,
                h1x: 60,
                h1y: -60,
                t2: 1,
                h2x: 0,
                h2y: 0,
                c2: -1,
                x2: 0,
                y2: 0,
                f2: 0,
                a: 0,
                ax: -15,
                ay: 0,
                af: 0,
            },
            Geom {
                c1: 0,
                x1: 0,
                y1: 0,
                f1: 0,
                t1: 2,
                h1x: 0,
                h1y: 0,
                t2: 3,
                h2x: 60,
                h2y: -60,
                c2: -1,
                x2: 0,
                y2: 0,
                f2: 0,
                a: 1,
                ax: 0,
                ay: 15,
                af: 0,
            },
            Geom {
                c1: 0,
                x1: 60,
                y1: 60,
                f1: 1,
                t1: 2,
                h1x: 60,
                h1y: 60,
                t2: 1,
                h2x: 0,
                h2y: 0,
                c2: -1,
                x2: 0,
                y2: 0,
                f2: 0,
                a: 0,
                ax: -15,
                ay: 0,
                af: 0,
            },
            Geom {
                c1: 1,
                x1: 0,
                y1: 0,
                f1: 0,
                t1: 0,
                h1x: 0,
                h1y: 0,
                t2: 0,
                h2x: 119,
                h2y: 0,
                c2: 1,
                x2: 119,
                y2: 0,
                f2: 1,
                a: 1,
                ax: -1,
                ay: -15,
                af: 1,
            },
            Geom {
                c1: 0,
                x1: 0,
                y1: 0,
                f1: 0,
                t1: 2,
                h1x: 0,
                h1y: 0,
                t2: 2,
                h2x: 119,
                h2y: 0,
                c2: 0,
                x2: 119,
                y2: 0,
                f2: 1,
                a: 1,
                ax: -1,
                ay: 15,
                af: 0,
            },
            Geom {
                c1: 1,
                x1: 60,
                y1: -60,
                f1: 1,
                t1: 3,
                h1x: 120,
                h1y: -120,
                t2: 1,
                h2x: 0,
                h2y: 0,
                c2: 0,
                x2: 60,
                y2: -61,
                f2: 0,
                a: 0,
                ax: -15,
                ay: 0,
                af: 0,
            },
            Geom {
                c1: 0,
                x1: 60,
                y1: 60,
                f1: 1,
                t1: 3,
                h1x: 120,
                h1y: 120,
                t2: 1,
                h2x: 0,
                h2y: 0,
                c2: 1,
                x2: 60,
                y2: 61,
                f2: 0,
                a: 0,
                ax: -15,
                ay: 0,
                af: 0,
            },
            Geom {
                c1: 1,
                x1: 0,
                y1: 0,
                f1: 1,
                t1: 0,
                h1x: 0,
                h1y: 0,
                t2: 1,
                h2x: -60,
                h2y: 60,
                c2: -1,
                x2: 0,
                y2: 0,
                f2: 0,
                a: 1,
                ax: 0,
                ay: -15,
                af: 1,
            },
            Geom {
                c1: 1,
                x1: -60,
                y1: -60,
                f1: 0,
                t1: 0,
                h1x: -60,
                h1y: -60,
                t2: 3,
                h2x: 0,
                h2y: 0,
                c2: -1,
                x2: 0,
                y2: 0,
                f2: 0,
                a: 0,
                ax: 15,
                ay: 0,
                af: 0,
            },
            Geom {
                c1: 0,
                x1: 0,
                y1: 0,
                f1: 1,
                t1: 2,
                h1x: 0,
                h1y: 0,
                t2: 1,
                h2x: -60,
                h2y: -60,
                c2: -1,
                x2: 0,
                y2: 0,
                f2: 0,
                a: 1,
                ax: 0,
                ay: 15,
                af: 1,
            },
            Geom {
                c1: 0,
                x1: -60,
                y1: 60,
                f1: 0,
                t1: 2,
                h1x: -60,
                h1y: 60,
                t2: 3,
                h2x: 0,
                h2y: 0,
                c2: -1,
                x2: 0,
                y2: 0,
                f2: 0,
                a: 0,
                ax: 15,
                ay: 0,
                af: 0,
            },
            Geom {
                c1: 1,
                x1: 0,
                y1: 0,
                f1: 1,
                t1: 0,
                h1x: 0,
                h1y: 0,
                t2: 0,
                h2x: -119,
                h2y: 0,
                c2: 1,
                x2: -119,
                y2: 0,
                f2: 0,
                a: 1,
                ax: 1,
                ay: -15,
                af: 1,
            },
            Geom {
                c1: 0,
                x1: 0,
                y1: 0,
                f1: 1,
                t1: 2,
                h1x: 0,
                h1y: 0,
                t2: 2,
                h2x: -119,
                h2y: 0,
                c2: 0,
                x2: -119,
                y2: 0,
                f2: 0,
                a: 1,
                ax: 1,
                ay: 15,
                af: 1,
            },
            Geom {
                c1: 1,
                x1: -60,
                y1: -60,
                f1: 0,
                t1: 3,
                h1x: 0,
                h1y: 0,
                t2: 1,
                h2x: -120,
                h2y: -120,
                c2: 0,
                x2: -60,
                y2: -61,
                f2: 1,
                a: 0,
                ax: 15,
                ay: 0,
                af: 0,
            },
            Geom {
                c1: 0,
                x1: -60,
                y1: 60,
                f1: 0,
                t1: 3,
                h1x: 0,
                h1y: 0,
                t2: 1,
                h2x: -120,
                h2y: 120,
                c2: 1,
                x2: -60,
                y2: 61,
                f2: 1,
                a: 0,
                ax: 15,
                ay: 0,
                af: 0,
            },
        ];
        let g = &GEOM[s.param.clamp(0, 15) as usize];
        let tx = s.target_x as i32;
        let ty = s.target_y as i32;
        // Draw order exactly as `0x0c4c0..0x0c6cc`: stub 1, arch 1, stub 2, arch 2, arrow.
        stamp_bars(r, assets, tx + g.h1x, ty + g.h1y, g.t1, blend);
        let va = assets.drag_staff_frames[g.c1];
        if let Some(spr) = assets.sprite(va) {
            r.draw_image_ex(spr, tx + g.x1, ty + g.y1, g.f1, blend, false);
        }
        stamp_bars(r, assets, tx + g.h2x, ty + g.h2y, g.t2, blend);
        if g.c2 >= 0 {
            let va2 = assets.drag_staff_frames[g.c2 as usize];
            if let Some(spr) = assets.sprite(va2) {
                r.draw_image_ex(spr, tx + g.x2, ty + g.y2, g.f2, blend, false);
            }
        }
        if let Some(&arrow_va) = assets.drag_arrow_frames.get(g.a) {
            if let Some(spr) = assets.sprite(arrow_va) {
                r.draw_image_ex(spr, tx + g.ax, ty + g.ay, g.af, blend, false);
            }
        }
    }

    fn render_slot(&self, r: &mut Renderer, assets: &mut AssetBank, idx: usize) {
        let s = &self.slots[idx];
        let ot = s.obj_type;
        if ot == 0 || ot == 5 || ot == 9 {
            return;
        }

        let is_dj = self.mode == PlayMode::DjMode;

        // 1. Target Sparkle — ONLY on Easy (`difficulty == 0`), non-DJ, `obj_type <= 4`, `age <= t_hit` (`0x0c834`)
        if matches!(ot, 1..=4)
            && self.chart.difficulty == mw_pxo::songs::Difficulty::Easy
            && !is_dj
            && s.age <= s.t_hit
            && self.active_hold_slot != Some(idx)
            && !assets.sparkle_frames.is_empty()
        {
            let sp_idx = (self.global_frame.max(0) as usize) % assets.sparkle_frames.len();
            let va = assets.sparkle_frames[sp_idx];
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite(spr, s.target_x as i32, s.target_y as i32);
            }
        }

        match ot {
            1 => {
                // Standard Tap Tuney (`0x0c082..0x0c2ec`)
                let cx = s.x as i32;
                let cy = s.cur_y() as i32;
                // White apex flash (`0x0bffa`: `t_hit - 3 < age < t_hit + 3`)
                if s.age > s.t_hit - 3 && s.age < s.t_hit + 3 {
                    let white = r.pack_rgb(255, 255, 255);
                    r.fill_circle(cx, cy, 30, white);
                }
                if s.age > s.t_hit + 3 && s.age <= s.t_hit + 7 {
                    // Late squish (`age 25..28`)
                    let f = (((s.age - s.t_hit - 4) / 2) % 2).max(0) as usize;
                    if let Some(&va) = assets.miss_tuney_frames.get(f) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                    if let Some(&sw_va) = assets.miss_tuney_frames.get(6) {
                        if let Some(spr) = assets.sprite(sw_va) {
                            r.draw_sprite(spr, cx, cy + 2 * (f as i32));
                        }
                    }
                } else if s.age > s.duration / 2 + 3 {
                    // Falling miss (`age 29..42`, `FALL_TUNEY_14`)
                    let f = (s.age - s.t_hit - 4).max(0) as usize;
                    if let Some(&va) = assets.fall_tuney_frames.get(f % 4) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                    if let Some(&tear_va) = assets.fall_tuney_frames.get(12 + (f % 2)) {
                        if let Some(spr) = assets.sprite(tear_va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                } else {
                    // Normal flight (`TUNEY_FLIGHT_45 = 5 x 9`)
                    let spin_start = s.duration / 2 - 11; // 10
                    let col = s.color.clamp(0, 4) as usize;
                    let frame = if (s.t_hit - s.age).abs() <= 3 {
                        col * 9 + 8
                    } else if s.age < spin_start {
                        col * 9
                    } else {
                        col * 9 + (((s.age - spin_start + 1) % 8).max(0) as usize)
                    };
                    if let Some(&va) = assets.tuney_flight_frames.get(frame) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                }
                self.render_approach_rings(r, cx, cy, s.age, s.t_hit, 30);
            }
            2 => {
                // Big Tuney (`0x0cad6..0x0cc84`)
                let cx = s.x as i32;
                let cy = s.cur_y() as i32;
                let stage = s.big_stage();
                let (base_frame, approach_r) = match stage {
                    0 => (0usize, 48),
                    1 => (9usize, 40),
                    _ => (18usize, 30),
                };
                if s.age > s.t_hit - 3 && s.age < s.t_hit + 3 {
                    let white = r.pack_rgb(255, 255, 255);
                    r.fill_circle(cx, cy, approach_r, white);
                }
                if s.age > s.t_hit + 3 && s.age <= s.t_hit + 7 {
                    let f = (((s.age - s.t_hit + 4) / 2) % 2).max(0) as usize;
                    let size_idx = (2 - stage).clamp(0, 2) as usize;
                    if let Some(&va) = assets.miss_tuney_frames.get(size_idx * 2 + f) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                    if let Some(&sw_va) = assets.miss_tuney_frames.get(6) {
                        if let Some(spr) = assets.sprite(sw_va) {
                            r.draw_sprite(spr, cx, cy + 2 * (f as i32));
                        }
                    }
                } else if s.age > s.duration / 2 + 3 {
                    let f = (s.age - s.t_hit - 4).max(0) as usize;
                    let size_idx = (2 - stage).clamp(0, 2) as usize;
                    if let Some(&va) = assets.fall_tuney_frames.get(size_idx * 4 + (f % 4)) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                    if let Some(&tear_va) = assets.fall_tuney_frames.get(12 + (f % 2)) {
                        if let Some(spr) = assets.sprite(tear_va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                } else {
                    let idx_f = if (s.t_hit - s.age).abs() <= 3 {
                        (base_frame + 8) % 27
                    } else {
                        let denom = (s.duration / 2 + 3).max(1);
                        let sub = (((s.age.max(0) * 9) / denom) % 9) as usize;
                        (base_frame + sub) % 27
                    };
                    let flip = if s.vx < 0.0 { 1 } else { 0 };
                    if let Some(&va) = assets.big_tuney_frames.get(idx_f) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite_flip(spr, cx, cy, flip);
                        }
                    }
                }
                self.render_approach_rings(r, cx, cy, s.age, s.t_hit, approach_r);
            }
            3 => {
                // Bonus Scratch (`0x0cc86..0x0cce2`)
                let cx = s.x as i32;
                let cy = s.cur_y() as i32;
                if self.active_hold_slot == Some(idx) {
                    let stage = ((s.hit_count / 4).min(4)) as usize;
                    let mut w = (self.global_frame.max(0) % 8) as usize;
                    if w > 4 {
                        w = 8 - w;
                    }
                    let fidx =
                        (stage * 5 + w).min(assets.scratch_inflate_frames.len().saturating_sub(1));
                    if let Some(&va) = assets.scratch_inflate_frames.get(fidx) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                } else {
                    if s.age > s.t_hit - 3 && s.age < s.t_hit + 3 {
                        let white = r.pack_rgb(255, 255, 255);
                        r.fill_circle(cx, cy, 30, white);
                    }
                    if let Some(&va) = assets.scratch_pop_frames.first() {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                    self.render_approach_rings(r, cx, cy, s.age, s.t_hit, 30);
                }
            }
            4 => {
                // Drag Note (`0x0c8ac..0x0caaa`)
                if self.active_hold_slot == Some(idx) {
                    let dx = s.drag_x(is_dj) as i32;
                    let dy = s.drag_y(is_dj) as i32;
                    if is_dj {
                        // Vertical DJ drag beam
                        let bidx = if (self.global_frame % 4) < 2 { 1 } else { 4 };
                        if let Some(&va) = assets.dj_lane_beams.get(bidx) {
                            if let Some(spr) = assets.sprite(va) {
                                r.draw_sprite(spr, dx, dy);
                            }
                        }
                    } else {
                        self.render_drag_staff(r, assets, s, BlendMode::Opaque);
                        let sp_idx = usize::from((self.global_frame % 4) >= 2);
                        if let Some(&va) = assets.drag_spiky_frames.get(sp_idx) {
                            if let Some(spr) = assets.sprite(va) {
                                r.draw_sprite(spr, dx, dy);
                            }
                        }
                        // 5 concentric pulsing cyan/white circles (`0x0c98e..0x0ca24`)
                        let base_r = 45 + 2 * (self.global_frame % 3);
                        let cols = [
                            r.pack_rgb(0, 153, 255),
                            r.pack_rgb(0, 255, 255),
                            r.pack_rgb(255, 255, 255),
                            r.pack_rgb(0, 255, 255),
                            r.pack_rgb(0, 153, 255),
                        ];
                        for (k, &c) in cols.iter().enumerate() {
                            let rad = base_r - (k as i32);
                            r.draw_ellipse(dx, dy, rad, rad, c);
                        }
                    }
                } else {
                    // Pre-grab fade-in staff + flying Tuney
                    if !is_dj && s.age > s.t_hit - 20 && s.age <= s.t_hit {
                        let a = (2 - (s.age - s.t_hit + 20) / 7).max(0) as u32;
                        self.render_drag_staff(r, assets, s, BlendMode::from_u32(a));
                    }
                    let cx = s.x as i32;
                    let cy = s.cur_y() as i32;
                    if s.age > s.t_hit - 3 && s.age < s.t_hit + 3 {
                        let white = r.pack_rgb(255, 255, 255);
                        r.fill_circle(cx, cy, 30, white);
                    }
                    let frame = if (s.t_hit - s.age).abs() <= 3 {
                        2 * 9 + 8
                    } else {
                        2 * 9 + ((s.age.max(0) % 8) as usize)
                    };
                    if let Some(&va) = assets.tuney_flight_frames.get(frame) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                    self.render_approach_rings(r, cx, cy, s.age, s.t_hit, 30);
                }
            }
            6 => {
                // Kongga attack projectile (`0x0d246..0x0d308`, `0x0154054c`)
                if s.age > (3 * s.duration) / 4 && (s.age & 1) != 0 {
                    return; // blink before expiry
                }
                let fidx = (self.global_frame.max(0) as usize) % assets.kongga_proj.len().max(1);
                if let Some(&va) = assets.kongga_proj.get(fidx) {
                    if let Some(spr) = assets.sprite(va) {
                        let blend = if s.age < 3 {
                            BlendMode::Src25Dst75
                        } else if s.age < 6 {
                            BlendMode::Src50Dst50
                        } else {
                            BlendMode::Opaque
                        };
                        r.draw_image_ex(spr, s.x as i32, s.start_y as i32, 0, blend, false);
                    }
                }
            }
            7 => {
                // Kongga cleared projectile (`0x0d30a`, `0x015407a4`)
                let fidx = ((s.age / 3) as usize) % assets.kongga_hit.len().max(1);
                if let Some(&va) = assets.kongga_hit.get(fidx) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            8 => {
                // Invader incoming missile (`0x0d140..0x0d236`, `0x015b9ac8` 21 ptrs)
                let mx = s.invader_missile_x() as i32;
                let my = s.invader_missile_y() as i32;
                let stage = ((s.age * 20) / s.duration.max(1)).clamp(0, 19) as usize;
                if let Some(&va) = assets.invader_missiles.get(stage) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, mx, my);
                    }
                }
                // Crosshair `[20]` blinks every 3 frames when `stage >= 10`
                if stage >= 10 && (s.age % 3) == 0 {
                    if let Some(&va) = assets.invader_missiles.get(20) {
                        if let Some(spr) = assets.sprite(va) {
                            r.draw_sprite(spr, mx, my);
                        }
                    }
                }
            }
            10 => {
                // Invader reflected missile (`0x015b9fcc`)
                let fidx = ((s.age / 3) as usize) % assets.invader_reflect.len().max(1);
                let t = (s.age as f32) / 12.0;
                let rx = (s.x + ((HALF_W as f32) - s.x) * t) as i32;
                let ry = (s.start_y + (143.0 - s.start_y) * t) as i32;
                if let Some(&va) = assets.invader_reflect.get(fidx) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, rx, ry);
                    }
                }
            }
            11 | 0x1e => {
                // Boss explosion (`0x013c0784`, 8 frames)
                let fidx = (s.age.max(0) as usize) % assets.boss_explosions.len().max(1);
                if let Some(&va) = assets.boss_explosions.get(fidx) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            12 => {
                // Shutter laser beam hold (`0x0d3a6..0x0d406`)
                let bx = s.shutter_beam_x() as i32;
                let by = s.shutter_beam_y() as i32;
                let step = s.age / 3;
                let lidx = (step as usize) % 4;
                if let Some(&va) = assets.shutter_lasers.get(lidx) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, bx, by);
                    }
                }
                BossController::draw_shutter_impact_rings(r, bx, by, step % 3);
            }
            13 => {
                // Shutter poison gas cloud (`0x0d408..0x0d470`, `DrawImageEx blend_mode = 2` 50% translucent!)
                if s.age > (3 * s.duration) / 4 && ((s.duration - s.age) & 1) == 0 {
                    return;
                }
                let fidx = ((s.age / 3) as usize) % assets.boss_shutter_gas.len().max(1);
                if let Some(&va) = assets.boss_shutter_gas.get(fidx) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_image_ex(
                            spr,
                            s.x as i32,
                            s.start_y as i32,
                            0,
                            BlendMode::Src50Dst50,
                            false,
                        );
                    }
                }
            }
            0x0f => {
                // Good Burst (`BURST_GOOD_5`) + DJ vertical beam
                self.render_dj_hit_beam(r, assets, s, 0);
                let f =
                    ((s.age / 2) as usize).min(assets.burst_good_frames.len().saturating_sub(1));
                if let Some(&va) = assets.burst_good_frames.get(f) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            0x10 => {
                // Big Tuney mid-hit `BLUE_BIG_8` splash (`0x0cec0..0x0cefa`)
                let f = if s.age < 2 {
                    ((s.color.clamp(0, 1)) * 4) as usize
                } else {
                    (1 + ((s.age - 2) / 2)).min(3) as usize
                };
                if let Some(&va) = assets.blue_big_frames.get(f) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            0x11 | 0x12 => {
                // Great Burst (`BURST_GREAT_6`) + DJ vertical beam
                self.render_dj_hit_beam(r, assets, s, 1);
                let f =
                    ((s.age / 2) as usize).min(assets.burst_great_frames.len().saturating_sub(1));
                if let Some(&va) = assets.burst_great_frames.get(f) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            0x14 => {
                // Perfect / Fever Burst (`BURST_PERFECT_6`) + DJ vertical beam
                self.render_dj_hit_beam(r, assets, s, 2);
                let f =
                    ((s.age / 2) as usize).min(assets.burst_perfect_frames.len().saturating_sub(1));
                if let Some(&va) = assets.burst_perfect_frames.get(f) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            0x15 => {
                // Bonus Scratch Burst (`BONUS_BURST_4`)
                let f =
                    ((s.age / 2) as usize).min(assets.bonus_burst_frames.len().saturating_sub(1));
                if let Some(&va) = assets.bonus_burst_frames.get(f) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            0x16..=0x18 => {
                // Floating Score Popup (`+points`)
                let py = (s.start_y as i32) - s.age * 2;
                let px = s.x as i32;
                if let Some(&glow_va) = assets.stage_fx_9.get(usize::from(ot == 0x16)) {
                    if let Some(spr) = assets.sprite(glow_va) {
                        r.draw_sprite(spr, px, py);
                    }
                }
                let text = format!("+{}", s.required_hits);
                let fg = match ot {
                    0x16 => r.pack_rgb(255, 240, 80),
                    0x18 => r.pack_rgb(120, 255, 255),
                    _ => r.pack_rgb(120, 255, 160),
                };
                let blk = r.pack_rgb(0, 0, 0);
                r.draw_text_outlined(px, py - 4, &text, fg, blk, 1);
            }
            0x19 => {
                // Early Electrocute Skull Death (`ELECTROCUTE_DEATH_2`, `0x01485d30`)
                let f = (s.age as usize) % assets.electrocute_frames.len().max(1);
                if let Some(&va) = assets.electrocute_frames.get(f) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            0x1b => {
                // Floating Combo Counter (`COMBO_LOGO` + `COMBO_DIGITS_11`)
                let cy = (s.start_y as i32) - (s.age / 3);
                let logo_va = if s.required_hits >= 10 {
                    addr::COMBO_LOGO_BIG
                } else {
                    addr::COMBO_LOGO_SMALL
                };
                if let Some(spr) = assets.sprite(logo_va) {
                    r.draw_sprite(spr, HALF_W, cy - 16);
                }
                let txt = s.required_hits.to_string();
                let mut total_w = 0i32;
                for b in txt.bytes() {
                    let d = (b - b'0') as usize;
                    if let Some(spr) = assets.sprite(assets.combo_digits[d]) {
                        total_w += spr.width as i32;
                    }
                }
                let mut cx = HALF_W - total_w / 2;
                for b in txt.bytes() {
                    let d = (b - b'0') as usize;
                    if let Some(spr) = assets.sprite(assets.combo_digits[d]) {
                        let w = spr.width as i32;
                        r.draw_sprite(spr, cx + spr.anchor_x as i32, cy + 8);
                        cx += w;
                    }
                }
            }
            0x1c => {
                // Fever Banner (`FEVER_BANNER_7`)
                let f =
                    ((s.age / 2) as usize).min(assets.fever_banner_frames.len().saturating_sub(1));
                if let Some(&va) = assets.fever_banner_frames.get(f) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, HALF_W, HALF_H - 20);
                    }
                }
            }
            0x1d => {
                // Drag Gold Sparkle (`GOLD_SPARKLE_5`)
                let f =
                    ((s.age / 2) as usize).min(assets.gold_sparkle_frames.len().saturating_sub(1));
                if let Some(&va) = assets.gold_sparkle_frames.get(f) {
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, s.x as i32, s.start_y as i32);
                    }
                }
            }
            _ => {}
        }
    }

    /// Exact DJ Mode shrinking vertical hit beam (`0x0cd00`, `0x0cd88`, `0x0ce3a`).
    fn render_dj_hit_beam(
        &self,
        r: &mut Renderer,
        assets: &mut AssetBank,
        s: &ObjSlot,
        beam_idx: usize,
    ) {
        if self.mode != PlayMode::DjMode {
            return;
        }
        if let Some(&va) = assets.dj_lane_beams.get(beam_idx) {
            if let Some(spr) = assets.sprite(va) {
                let half_w =
                    ((spr.width as i32) * (s.duration - s.age).max(0)) / (2 * s.duration.max(1));
                let cx = s.x as i32;
                if half_w > 0 {
                    r.set_clip(cx - half_w, 0, cx + half_w, SCREEN_HEIGHT as i32);
                    r.draw_sprite(spr, cx, s.start_y as i32);
                    r.reset_clip();
                }
            }
        }
    }

    /// Exact `0x083bc`: 2-row bottom crowd (8 back Tuneys at `30*i+28, 395` + 8 front Tuneys at `30*i+14, 400`).
    fn render_audience(&self, r: &mut Renderer, assets: &mut AssetBank) {
        let sh = SCREEN_HEIGHT as i32;
        // Back row (`0x083c4..0x083d8`): `CROWD_26[0]` at `(30*i + 28, 395)`
        if let Some(&back_va) = assets.crowd_26.first() {
            if let Some(spr) = assets.sprite(back_va) {
                for i in 0..8i32 {
                    r.draw_sprite(spr, 30 * i + 28, sh - 5);
                }
            }
        }
        // Front row (`0x08408..0x08430`): `CROWD_26[frame]` at `(30*i + 14, 400)`
        let phase = (self.global_frame / 3) & 1;
        let front_va = match self.char_anim {
            4 => addr::CROWD_TUNEY_CHEER[phase as usize],
            5 => addr::CROWD_TUNEY_CRY[phase as usize],
            3 => {
                if phase == 0 {
                    addr::CROWD_TUNEY_FRONT
                } else {
                    addr::CROWD_TUNEY_CHEER[0]
                }
            }
            _ => {
                if self.stage_state == 2 {
                    addr::CROWD_TUNEY_CHEER[phase as usize]
                } else {
                    assets
                        .crowd_26
                        .get(2 + (phase as usize))
                        .copied()
                        .unwrap_or(addr::CROWD_TUNEY_FRONT)
                }
            }
        };
        if let Some(spr) = assets.sprite(front_va) {
            for i in 0..8i32 {
                r.draw_sprite(spr, 30 * i + 14, sh);
            }
        }
    }

    /// Exact `0x0b3f6(y)` Right-aligned Score Digits (used at `y = 30` in gameplay and `30 - frame*4` in Boss Defeat).
    pub fn render_score_digits_at(&self, r: &mut Renderer, assets: &mut AssetBank, y: i32) {
        let txt = self.score.to_string();
        let mut rx = SCREEN_WIDTH as i32 - 4;
        let style_off = if self.score_pop_timer > 0 && (self.score_pop_timer & 1) == 1 {
            10
        } else {
            20
        };
        for b in txt.bytes().rev() {
            let d = (b - b'0') as usize;
            let va = assets
                .score_font_30
                .get(style_off + d)
                .copied()
                .unwrap_or(assets.score_digits[d]);
            if let Some(spr) = assets.sprite(va) {
                let w = spr.width as i32;
                rx -= w;
                r.draw_sprite(spr, rx + spr.anchor_x as i32, y + spr.anchor_y as i32);
            }
        }
    }

    /// Exact `0x0b3f6` Right-aligned Score Digits at `y = 30` + Bottom-Left Pause button (`(17, 383)`).
    fn render_score_hud(&self, r: &mut Renderer, assets: &mut AssetBank) {
        self.render_score_digits_at(r, assets, 30);
        // Exact bottom-left Pause button (`(17, 383)` matching Oracle!)
        if let Some(bg) = assets.sprite(addr::BACK_BTN_ANIM[3]) {
            r.draw_sprite(bg, 17, 383);
        }
        if let Some(spr) = assets.sprite(addr::PAUSE_ICON) {
            r.draw_sprite(spr, 17, 383);
        }
    }
}
