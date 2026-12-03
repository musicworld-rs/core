//! Complete 1:1 Rhythm Gameplay Engine:
//! - Tap (`event_type=1`), 3-hit Consecutive Taps (`event_type=2`),
//!   16-direction Drag sliders (`event_type=4`), Bonus Scratch vinyl disk (`event_type=5`)
//! - Exact disassembled scoring formula (`0x0d7e8`) + Fever mode
//! - All 4 Boss Battles (Flowercula, Kongga, Space Invader, Prince Shutter)
//! - Crazy Mode (high-speed challenge) & 5-Lane DJ Mode (`dj_real.png`)

use crate::assets::{addr, AssetBank};
use crate::audio::AudioCommand;
use crate::renderer::Renderer;
use mw_pxo::audio::WavSfx;
use mw_pxo::songs::{ChartEvent, Difficulty, SongChart};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayMode {
    Story,
    FreePlay,
    DjMode,
    Crazy,
}

impl PlayMode {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Story => "STORY",
            Self::FreePlay => "FREE PLAY",
            Self::DjMode => "DJ MODE",
            Self::Crazy => "CRAZY MODE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judgment {
    Perfect,
    Great,
    Good,
    Miss,
}

impl Judgment {
    pub fn label(self) -> &'static str {
        match self {
            Self::Perfect => "PERFECT!",
            Self::Great => "GREAT!",
            Self::Good => "GOOD",
            Self::Miss => "MISS",
        }
    }

    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Perfect => (80, 255, 255),
            Self::Great => (120, 255, 100),
            Self::Good => (255, 230, 80),
            Self::Miss => (255, 80, 90),
        }
    }
}

/// Exact scoring formula disassembled from `0x0d7e8(judgment_0_1_2, note_type_1_2_4)`.
pub fn calc_original_score(judgment: Judgment, note_type: i32, combo: u32, fever: bool, crazy: bool) -> u32 {
    let base: i32 = match note_type {
        1 => 10,
        2 => 15,
        4 | 5 => 20,
        _ => 10,
    };
    let combo_bonus = (combo as i32) / 2;
    let raw = match judgment {
        Judgment::Good => base + combo_bonus,
        Judgment::Great => base * 2 + combo_bonus,
        Judgment::Perfect => {
            let mult = (((combo as i32) - 10).max(0) / 20) + 2;
            (base * 2 + combo_bonus) * mult
        }
        Judgment::Miss => 0,
    };
    let scaled = raw.max(0) as u32 * 10; // Display scale
    let fever_mult = if fever { 2 } else { 1 };
    let crazy_mult = if crazy { 2 } else { 1 };
    scaled * fever_mult * crazy_mult
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Tap { variant: i32 },
    /// 3-hit rapid sequence (`subtype 6 -> 7 -> 8`)
    Consecutive { step: u8 },
    /// Hold & drag along a 16-direction vector (`p6 = 0..15`) until `end_time_ms`
    Drag {
        dir_idx: i32,
        end_time_ms: i64,
        end_x: i32,
        end_y: i32,
    },
    /// Bonus turntable scratch (`event_type=5` or `event_type=3, sub=12`)
    BonusScratch { duration_ms: i64 },
}

#[derive(Debug, Clone)]
pub struct GameplayNote {
    pub event: ChartEvent,
    pub kind: NoteKind,
    /// Lane index `0..5` used in DJ Mode
    pub lane: usize,
    pub x: i32,
    pub y: i32,
    pub hit: bool,
    pub holding: bool,
    pub missed: bool,
    pub hit_anim_ms: i32,
    pub scratch_accum: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissAnim {
    None,
    /// Tapped a flying Tuney too early: 2-frame X-ray electrocuted skull (`0x0148_5354` / `0x0148_5826`).
    Electrocuted,
    /// Tapped right after the late window: squished dizzy miss (`0x0148_6340` + `0x0148_A232`).
    LateSquish,
    /// Missed without tapping: parabolic fall to y=400 cycling shocked Miss Tuney + sweatdrops (`0x0149_0DE2`/`0x0149_0E18`).
    Falling,
}

#[derive(Debug, Clone)]
pub struct FloatingJudgment {
    pub kind: Judgment,
    pub miss_anim: MissAnim,
    pub x: i32,
    pub y: i32,
    pub age_ms: i32,
    pub is_blue: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BossState {
    Idle,
    Warning,
    /// Beatmap `type=8 sub=10`: attack telegraph (e.g. Flowercula glinting crosshair eyes!).
    Telegraph,
    /// Beatmap `type=8 sub=11` / `type=3`: full boss attack (e.g. Flowercula pollen bloom, Kongga fist slam!).
    Attacking,
    Damaged,
    Defeated,
}

#[derive(Debug, Clone)]
pub struct BossController {
    pub boss_idx: usize, // 0=Flowercula, 1=Kongga, 2=SpaceInvader, 3=PrinceShutter
    pub name: &'static str,
    pub hp: i32,
    pub max_hp: i32,
    pub state: BossState,
    pub state_timer_ms: i32,
    pub warning_banner_ms: i32,
    /// `(time_ms, subtype)` from beatmap `type=8` (`sub=10` telegraph, `sub=11` full attack) & `type=3`.
    pub attack_events: Vec<(i64, i32)>,
    pub next_attack_idx: usize,
}

impl BossController {
    pub fn for_song(song_idx: usize, chart: &SongChart) -> Option<Self> {
        let (boss_idx, name, max_hp) = match song_idx {
            2 => (0, "FLOWERCULA", 100),
            5 => (1, "KONGGA", 120),
            8 => (2, "SPACE INVADER", 140),
            9 => (3, "PRINCE SHUTTER", 160),
            _ => return None,
        };
        let attack_events: Vec<(i64, i32)> = chart
            .events
            .iter()
            .filter(|e| e.event_type == 8 || e.event_type == 3)
            .map(|e| (e.time_ms, if e.event_type == 3 { 11 } else { e.subtype }))
            .collect();
        Some(Self {
            boss_idx,
            name,
            hp: max_hp,
            max_hp,
            state: BossState::Warning,
            state_timer_ms: 0,
            // Brief 1.8s pre-note rotating siren warning (disappears before Note 1 spawns!)
            warning_banner_ms: 1800,
            attack_events,
            next_attack_idx: 0,
        })
    }
}

/// 16-direction drag path endpoints (matching `p6 = 0..15` in `event_type = 4`).
fn drag_endpoint(sx: i32, sy: i32, dir_idx: i32) -> (i32, i32) {
    let angle = ((dir_idx & 15) as f32) * (std::f32::consts::TAU / 16.0);
    let len = 84.0f32;
    let ex = (sx as f32 + angle.cos() * len).round() as i32;
    let ey = (sy as f32 + angle.sin() * len).round() as i32;
    (ex.clamp(28, 212), ey.clamp(70, 330))
}

pub struct GameplaySession {
    pub mode: PlayMode,
    pub chart: SongChart,
    pub notes: Vec<GameplayNote>,
    pub boss: Option<BossController>,
    pub puzzle_covered: [bool; 70],
    pub reveal_order: Vec<usize>,
    pub revealed_count: usize,
    pub song_time_ms: f64,
    pub paused: bool,
    pub hp: i32, // 0..=24
    pub score: u32,
    pub combo: u32,
    pub max_combo: u32,
    pub fever: bool,
    pub perfect: u32,
    pub great: u32,
    pub good: u32,
    pub miss: u32,
    pub cleared: bool,
    pub judgments: Vec<FloatingJudgment>,
    pub lane_flash_ms: [i32; 5],
    pub crowd_cheer_ms: i32,
    pub crowd_cry_ms: i32,
    pub fever_banner_ms: i32,
    last_touch_pos: Option<(i32, i32)>,
    scratch_angle_frame: usize,
}

pub const DJ_LANE_X: [i32; 5] = [34, 78, 122, 166, 210];
pub const DJ_JUDGE_Y: i32 = 148;

impl GameplaySession {
    pub fn new(mode: PlayMode, chart: SongChart) -> (Self, Vec<AudioCommand>) {
        let mut cmds = Vec::new();
        let boss = if mode != PlayMode::DjMode {
            BossController::for_song(chart.song.index, &chart)
        } else {
            None
        };
        if boss.is_some() {
            cmds.push(AudioCommand::PlayWav(WavSfx::BossWarning));
        }

        // Convert raw beatmap events into typed GameplayNotes (pairing Drag Start+End & Consecutive triples!)
        let mut notes = Vec::new();
        let mut last_consec_pos = (120, 180);
        let events = &chart.events;
        let mut i = 0;
        while i < events.len() {
            let ev = events[i];
            match ev.event_type {
                1 => {
                    let x = ev.screen_x().clamp(24, 216);
                    let y = ev.screen_y().clamp(64, 336);
                    let lane = (((ev.target_x_pct.clamp(0, 99)) * 5) / 100) as usize;
                    notes.push(GameplayNote {
                        event: ev,
                        kind: NoteKind::Tap { variant: ev.subtype },
                        lane: lane.min(4),
                        x,
                        y,
                        hit: false,
                        holding: false,
                        missed: false,
                        hit_anim_ms: 0,
                        scratch_accum: 0,
                    });
                }
                2 => {
                    // Consecutive 3-hit tap sequence: sub=6 sets (x,y), sub=7/8 reuse it!
                    let (x, y) = if ev.subtype == 6 || (ev.target_x_pct != 0 && ev.target_y_pct != 0) {
                        let p = (ev.screen_x().clamp(24, 216), ev.screen_y().clamp(64, 336));
                        last_consec_pos = p;
                        p
                    } else {
                        last_consec_pos
                    };
                    let step = match ev.subtype {
                        6 => 1,
                        7 => 2,
                        _ => 3,
                    };
                    let lane = (((x * 5) / 240).clamp(0, 4)) as usize;
                    notes.push(GameplayNote {
                        event: ev,
                        kind: NoteKind::Consecutive { step },
                        lane,
                        x,
                        y,
                        hit: false,
                        holding: false,
                        missed: false,
                        hit_anim_ms: 0,
                        scratch_accum: 0,
                    });
                }
                4 => {
                    // Drag Start (target_x != 0) paired with next event_type=4 End (target_x == 0)
                    if ev.target_x_pct != 0 || ev.target_y_pct != 0 {
                        let sx = ev.screen_x().clamp(28, 212);
                        let sy = ev.screen_y().clamp(70, 330);
                        let mut end_ms = ev.time_ms + 900;
                        // Look ahead for matching drag-end marker
                        for look in &events[i + 1..] {
                            if look.event_type == 4 && look.target_x_pct == 0 && look.target_y_pct == 0 {
                                end_ms = look.time_ms.max(ev.time_ms + 450);
                                break;
                            }
                            if look.event_type == 4 && look.target_x_pct != 0 {
                                break;
                            }
                        }
                        let (ex, ey) = drag_endpoint(sx, sy, ev.param6);
                        let lane = (((sx * 5) / 240).clamp(0, 4)) as usize;
                        notes.push(GameplayNote {
                            event: ev,
                            kind: NoteKind::Drag {
                                dir_idx: ev.param6,
                                end_time_ms: end_ms,
                                end_x: ex,
                                end_y: ey,
                            },
                            lane,
                            x: sx,
                            y: sy,
                            hit: false,
                            holding: false,
                            missed: false,
                            hit_anim_ms: 0,
                            scratch_accum: 0,
                        });
                    }
                }
                5 => {
                    // Bonus Scratch vinyl turntable!
                    notes.push(GameplayNote {
                        event: ev,
                        kind: NoteKind::BonusScratch { duration_ms: 1600 },
                        lane: 2,
                        x: 120,
                        y: 210,
                        hit: false,
                        holding: false,
                        missed: false,
                        hit_anim_ms: 0,
                        scratch_accum: 0,
                    });
                }
                _ => {}
            }
            i += 1;
        }

        // Deterministic puzzle tile reveal order (7 cols x 10 rows = 70 interlocking jigsaw tiles)
        let mut reveal_order: Vec<usize> = (0..70).collect();
        let mut seed = (chart.song.index as u32 + 1).wrapping_mul(2654435761);
        for k in (1..reveal_order.len()).rev() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let j = (seed as usize) % (k + 1);
            reveal_order.swap(k, j);
        }

        let session = Self {
            mode,
            chart,
            notes,
            boss,
            puzzle_covered: [true; 70],
            reveal_order,
            revealed_count: 0,
            song_time_ms: 0.0,
            paused: false,
            hp: 12,
            score: 100,
            combo: 0,
            max_combo: 0,
            fever: false,
            perfect: 0,
            great: 0,
            good: 0,
            miss: 0,
            cleared: false,
            judgments: Vec::new(),
            lane_flash_ms: [0; 5],
            crowd_cheer_ms: 0,
            crowd_cry_ms: 0,
            fever_banner_ms: 0,
            last_touch_pos: None,
            scratch_angle_frame: 0,
        };
        (session, cmds)
    }

    fn approach_ms(&self) -> i64 {
        match self.mode {
            PlayMode::Crazy => 760,
            PlayMode::DjMode => match self.chart.difficulty {
                Difficulty::Easy => 1300,
                Difficulty::Normal => 1050,
                Difficulty::Hard => 850,
            },
            // Verified from oracle Note 1 lifecycle: 22 frames * 50ms = 1100ms on Easy!
            _ => match self.chart.difficulty {
                Difficulty::Easy => 1100,
                Difficulty::Normal => 950,
                Difficulty::Hard => 820,
            },
        }
    }

    /// Exact tight judgment windows `(perfect_ms, great_ms, good_ms)` verified via oracle sweep!
    /// (Oracle Easy: ±1 frame = Perfect <= 55ms, ±2 frames = Great <= 115ms, ±3 frames = Good <= 180ms;
    /// anything > good_ms early triggers the electrocuted skull death!)
    fn windows_ms(&self) -> (i64, i64, i64) {
        if self.mode == PlayMode::Crazy {
            (40, 85, 135)
        } else {
            match self.chart.difficulty {
                Difficulty::Easy => (55, 115, 180),
                Difficulty::Normal => (48, 100, 155),
                Difficulty::Hard => (40, 85, 135),
            }
        }
    }

    /// For a 3-tap Consecutive Big->Med->Small Yellow triplet, step `k > 1` ONLY unlocks
    /// when step `k - 1` was actually HIT (never on miss, preventing duplicate spawns!).
    fn consecutive_step_unlocked(&self, idx: usize) -> bool {
        match self.notes[idx].kind {
            NoteKind::Consecutive { step } if step > 1 => {
                idx > 0 && self.notes[idx - 1].hit
            }
            _ => true,
        }
    }

    /// Cancel any remaining steps of a Consecutive triplet when an earlier step is missed.
    fn cancel_remaining_consecutive(&mut self, idx: usize) {
        if let NoteKind::Consecutive { step } = self.notes[idx].kind {
            let mut next = idx + 1;
            let mut expected = step + 1;
            while next < self.notes.len() {
                if let NoteKind::Consecutive { step: s } = self.notes[next].kind {
                    if s == expected {
                        self.notes[next].missed = true;
                        next += 1;
                        expected += 1;
                        continue;
                    }
                }
                break;
            }
        }
    }

    /// Curved musical-staff arch position for `NoteKind::Drag` (`frac` in `0.0..=1.0`).
    fn drag_arch_pos(sx: i32, sy: i32, ex: i32, ey: i32, frac: f32) -> (i32, i32) {
        let f = frac.clamp(0.0, 1.0);
        let lx = sx as f32 + (ex - sx) as f32 * f;
        let ly = sy as f32 + (ey - sy) as f32 * f;
        // Subtle upward rainbow arch (matching song1_drag_t3460.png!)
        let arch = (std::f32::consts::PI * f).sin() * 28.0;
        (lx.round() as i32, (ly - arch).round() as i32)
    }

    /// Returns `Some(cleared: bool)` when the stage finishes (clear or game over).
    pub fn update(&mut self, dt_ms: f64, audio_clock_ms: Option<f64>) -> Option<bool> {
        if self.paused {
            return None;
        }
        if let Some(ac) = audio_clock_ms {
            if ac > 0.0 {
                self.song_time_ms = ac;
            } else {
                self.song_time_ms += dt_ms;
            }
        } else {
            self.song_time_ms += dt_ms;
        }
        let now_ms = self.song_time_ms as i64;
        let dt_i = dt_ms as i32;

        // Decay DJ lane flashes, crowd cheer/cry timers, and Fever banner timer
        for f in &mut self.lane_flash_ms {
            *f = (*f - dt_i).max(0);
        }
        self.crowd_cheer_ms = (self.crowd_cheer_ms - dt_i).max(0);
        self.crowd_cry_ms = (self.crowd_cry_ms - dt_i).max(0);
        self.fever_banner_ms = (self.fever_banner_ms - dt_i).max(0);

        // Update 1:1 Boss state machine (type=8 sub=10 Telegraph -> sub=11 Attacking!)
        if let Some(boss) = &mut self.boss {
            boss.warning_banner_ms = (boss.warning_banner_ms - dt_i).max(0);
            boss.state_timer_ms += dt_i;
            if boss.state != BossState::Defeated {
                while boss.next_attack_idx < boss.attack_events.len()
                    && now_ms >= boss.attack_events[boss.next_attack_idx].0
                {
                    let (_, sub) = boss.attack_events[boss.next_attack_idx];
                    boss.state = if sub == 10 {
                        BossState::Telegraph
                    } else {
                        BossState::Attacking
                    };
                    boss.state_timer_ms = 0;
                    boss.next_attack_idx += 1;
                }
                let state_dur = match boss.state {
                    BossState::Warning => 1800,
                    BossState::Telegraph => 900,
                    BossState::Attacking => 1400,
                    BossState::Damaged => 450,
                    _ => i32::MAX,
                };
                if boss.state != BossState::Idle && boss.state_timer_ms > state_dur {
                    boss.state = BossState::Idle;
                    boss.state_timer_ms = 0;
                }
            }
        }

        let (_, _, good_win) = self.windows_ms();
        let miss_after = good_win;
        let is_crazy = self.mode == PlayMode::Crazy;

        // Check missed notes, active drag completions, and bonus scratch completions
        let mut cancel_consec_idxs: Vec<usize> = Vec::new();
        for (idx, note) in self.notes.iter_mut().enumerate() {
            if note.hit {
                note.hit_anim_ms += dt_i;
                continue;
            }
            if note.missed {
                continue;
            }
            match note.kind {
                NoteKind::Drag { end_time_ms, end_x, end_y, .. } => {
                    if note.holding && now_ms >= end_time_ms {
                        note.hit = true;
                        note.holding = false;
                        self.perfect += 1;
                        self.combo += 1;
                        self.max_combo = self.max_combo.max(self.combo);
                        let was_fever = self.fever;
                        self.fever = self.combo >= 15;
                        if self.fever && !was_fever {
                            self.fever_banner_ms = 1100;
                        }
                        self.score += calc_original_score(Judgment::Perfect, 4, self.combo, self.fever, is_crazy);
                        self.hp = (self.hp + 2).min(24);
                        self.judgments.push(FloatingJudgment {
                            kind: Judgment::Perfect,
                            miss_anim: MissAnim::None,
                            x: end_x,
                            y: end_y,
                            age_ms: 0,
                            is_blue: true,
                        });
                    } else if !note.holding && now_ms > note.event.time_ms + miss_after {
                        note.missed = true;
                        self.miss += 1;
                        self.combo = 0;
                        self.fever = false;
                        self.crowd_cry_ms = 650;
                        self.hp = (self.hp - 2).max(0);
                        self.judgments.push(FloatingJudgment {
                            kind: Judgment::Miss,
                            miss_anim: MissAnim::Falling,
                            x: note.x,
                            y: note.y,
                            age_ms: 0,
                            is_blue: true,
                        });
                    }
                }
                NoteKind::BonusScratch { duration_ms } => {
                    if now_ms > note.event.time_ms + duration_ms {
                        note.hit = true;
                    }
                }
                _ => {
                    if now_ms > note.event.time_ms + miss_after {
                        note.missed = true;
                        if matches!(note.kind, NoteKind::Consecutive { .. }) {
                            cancel_consec_idxs.push(idx);
                        }
                        self.miss += 1;
                        self.combo = 0;
                        self.fever = false;
                        self.crowd_cry_ms = 650;
                        let dmg = if self.boss.as_ref().map(|b| b.state == BossState::Attacking).unwrap_or(false) {
                            3
                        } else {
                            2
                        };
                        self.hp = (self.hp - dmg).max(0);
                        let jx = if self.mode == PlayMode::DjMode { DJ_LANE_X[note.lane] } else { note.x };
                        let jy = if self.mode == PlayMode::DjMode { DJ_JUDGE_Y } else { note.y };
                        self.judgments.push(FloatingJudgment {
                            kind: Judgment::Miss,
                            miss_anim: MissAnim::Falling,
                            x: jx,
                            y: jy,
                            age_ms: 0,
                            is_blue: false,
                        });
                    }
                }
            }
        }
        for ci in cancel_consec_idxs {
            self.cancel_remaining_consecutive(ci);
        }

        for j in &mut self.judgments {
            j.age_ms += dt_i;
        }
        self.judgments.retain(|j| match j.miss_anim {
            MissAnim::Falling => j.age_ms < 760,
            MissAnim::Electrocuted | MissAnim::LateSquish => j.age_ms < 360,
            MissAnim::None => j.age_ms < 550,
        });

        if self.hp <= 0 {
            self.cleared = false;
            return Some(false);
        }
        let dur = self.chart.song.duration_ms as i64;
        let all_done = self.notes.iter().all(|n| n.hit || n.missed);
        if now_ms >= dur + 800
            || (all_done
                && !self.notes.is_empty()
                && now_ms >= self.notes.last().unwrap().event.time_ms + 1300)
        {
            self.cleared = true;
            return Some(true);
        }
        None
    }

    pub fn on_lane_key(&mut self, lane: usize) {
        if self.mode == PlayMode::DjMode && lane < 5 && !self.paused {
            self.on_touch_down(DJ_LANE_X[lane], DJ_JUDGE_Y);
        }
    }

    pub fn on_touch_down(&mut self, x: i32, y: i32) {
        self.last_touch_pos = Some((x, y));
        let now_ms = self.song_time_ms as i64;
        let (perf_win, great_win, good_win) = self.windows_ms();

        if self.mode == PlayMode::DjMode {
            let lane = (((x - 12).max(0)) / 44).clamp(0, 4) as usize;
            self.lane_flash_ms[lane] = 140;
            let mut best: Option<(usize, i64)> = None;
            for (idx, n) in self.notes.iter().enumerate() {
                if n.hit || n.missed || n.lane != lane {
                    continue;
                }
                let err = (now_ms - n.event.time_ms).abs();
                if err <= good_win && best.map(|(_, e)| err < e).unwrap_or(true) {
                    best = Some((idx, err));
                }
            }
            if let Some((idx, err)) = best {
                self.register_hit(idx, err, perf_win, great_win, DJ_LANE_X[lane], DJ_JUDGE_Y);
            }
            return;
        }

        // Standard / Boss / Crazy touchscreen note hit detection (matches original oracle 1:1):
        // Hitbox tracks the flying Tuney's current position `(cur_x, cur_y)`!
        // Tapping a flying Tuney inside `good_win` scores Good/Great/Perfect;
        // tapping a visible flying Tuney TOO EARLY (`good_win < dt <= approach`) triggers an immediate early MISS!
        let approach = self.approach_ms();
        let mut best_hit: Option<(usize, i64, i32, i32)> = None;
        let mut best_early_miss: Option<(usize, i64, i32, i32)> = None;

        for (idx, n) in self.notes.iter().enumerate() {
            if n.hit || n.missed || !self.consecutive_step_unlocked(idx) {
                continue;
            }
            if let NoteKind::BonusScratch { duration_ms } = n.kind {
                if now_ms >= n.event.time_ms - 150 && now_ms <= n.event.time_ms + duration_ms {
                    let dx = x - n.x;
                    let dy = y - n.y;
                    if dx * dx + dy * dy <= 76 * 76 {
                        self.notes[idx].holding = true;
                        return;
                    }
                }
                continue;
            }
            if n.holding {
                continue;
            }
            let dt = n.event.time_ms - now_ms;
            if dt > approach || dt < -good_win {
                continue;
            }
            let p = 1.0 - (dt as f32 / approach as f32).clamp(0.0, 1.0);
            let (cur_x, cur_y) = match n.kind {
                NoteKind::Consecutive { step } if step > 1 => (n.x, n.y),
                _ => Self::flight_pos(n, p),
            };

            let dx_cur = x - cur_x;
            let dy_cur = y - cur_y;
            let hit_r = match n.kind {
                NoteKind::Consecutive { .. } | NoteKind::Tap { variant: 5 } => 56,
                NoteKind::Tap { variant: 4 } => 52,
                _ => 46,
            };
            let hit_cur = dx_cur * dx_cur + dy_cur * dy_cur <= hit_r * hit_r;
            let err = dt.abs();
            if err <= good_win {
                let dx_t = x - n.x;
                let dy_t = y - n.y;
                let hit_target = dx_t * dx_t + dy_t * dy_t <= hit_r * hit_r;
                if (hit_cur || hit_target) && best_hit.map(|(_, e, _, _)| err < e).unwrap_or(true) {
                    best_hit = Some((idx, err, n.x, n.y));
                }
            } else if hit_cur && dt > good_win {
                // Tapped the flying Tuney too early -> Electrocuted Skull Death!
                if best_early_miss.map(|(_, d, _, _)| dt < d).unwrap_or(true) {
                    best_early_miss = Some((idx, dt, cur_x, cur_y));
                }
            }
        }

        if let Some((idx, err, nx, ny)) = best_hit {
            if matches!(self.notes[idx].kind, NoteKind::Drag { .. }) {
                self.notes[idx].holding = true;
                self.combo += 1;
                self.max_combo = self.max_combo.max(self.combo);
                self.crowd_cheer_ms = 420;
                self.crowd_cry_ms = 0;
                self.score += 100;
                self.judgments.push(FloatingJudgment {
                    kind: Judgment::Great,
                    miss_anim: MissAnim::None,
                    x: nx,
                    y: ny,
                    age_ms: 0,
                    is_blue: false,
                });
            } else {
                self.register_hit(idx, err, perf_win, great_win, nx, ny);
            }
        } else if let Some((idx, _, mx, my)) = best_early_miss {
            // Immediate early-tap Electrocuted Skull Death (oracle-verified: 0x0148_5354 / 0x0148_5826!)
            self.notes[idx].missed = true;
            self.cancel_remaining_consecutive(idx);
            self.miss += 1;
            self.combo = 0;
            self.fever = false;
            self.crowd_cry_ms = 650;
            self.crowd_cheer_ms = 0;
            self.hp = (self.hp - 2).max(0);
            self.judgments.push(FloatingJudgment {
                kind: Judgment::Miss,
                miss_anim: MissAnim::Electrocuted,
                x: mx,
                y: my,
                age_ms: 0,
                is_blue: false,
            });
        }
    }

    pub fn on_touch_move(&mut self, x: i32, y: i32) {
        let prev = self.last_touch_pos.replace((x, y));
        let now_ms = self.song_time_ms as i64;
        let (perf_win, great_win, good_win) = self.windows_ms();
        let approach = self.approach_ms();
        let is_crazy = self.mode == PlayMode::Crazy;
        let move_dist = prev
            .map(|(px, py)| (x - px).abs() + (y - py).abs())
            .unwrap_or(0);

        let mut swipe_hit: Option<(usize, i64, i32, i32)> = None;
        let mut swipe_early_miss: Option<(usize, i32, i32)> = None;

        for (idx, note) in self.notes.iter_mut().enumerate() {
            if note.hit || note.missed {
                continue;
            }
            match note.kind {
                NoteKind::BonusScratch { duration_ms } => {
                    if now_ms >= note.event.time_ms - 150 && now_ms <= note.event.time_ms + duration_ms {
                        let dx = x - note.x;
                        let dy = y - note.y;
                        if dx * dx + dy * dy <= 76 * 76 && move_dist >= 4 {
                            note.scratch_accum += move_dist;
                            self.scratch_angle_frame = (self.scratch_angle_frame + 1) % 3;
                            if note.scratch_accum >= 22 {
                                note.scratch_accum = 0;
                                self.scratch_angle_frame = self.scratch_angle_frame.saturating_add(1);
                                self.combo += 1;
                                self.max_combo = self.max_combo.max(self.combo);
                                self.fever = self.combo >= 15;
                                self.score += 150;
                                self.hp = (self.hp + 1).min(24);
                                self.judgments.push(FloatingJudgment {
                                    kind: Judgment::Perfect,
                                    miss_anim: MissAnim::None,
                                    x: note.x,
                                    y: note.y - 45,
                                    age_ms: 0,
                                    is_blue: false,
                                });
                            }
                        }
                    }
                }
                NoteKind::Tap { variant } if variant >= 4 && move_dist >= 3 => {
                    // Blue & Big Blue Tuneys: swipe gesture directly through their hitbox!
                    let dt = note.event.time_ms - now_ms;
                    if dt <= approach && dt >= -good_win {
                        let p = 1.0 - (dt as f32 / approach as f32).clamp(0.0, 1.0);
                        let (cur_x, cur_y) = Self::flight_pos(note, p);
                        let hit_r = if variant == 5 { 58 } else { 54 };
                        let hit_cur = (x - cur_x).pow(2) + (y - cur_y).pow(2) <= hit_r * hit_r;
                        let hit_tgt = (x - note.x).pow(2) + (y - note.y).pow(2) <= hit_r * hit_r;
                        if dt.abs() <= good_win && (hit_cur || hit_tgt) {
                            if swipe_hit.map(|(_, e, _, _)| dt.abs() < e).unwrap_or(true) {
                                swipe_hit = Some((idx, dt.abs(), note.x, note.y));
                            }
                        } else if dt > good_win && hit_cur && swipe_early_miss.is_none() {
                            swipe_early_miss = Some((idx, cur_x, cur_y));
                        }
                    }
                }
                NoteKind::Drag { end_time_ms, end_x, end_y, .. } => {
                    if !note.holding {
                        // Allow sliding onto the Drag start point within the hit window!
                        let dt = note.event.time_ms - now_ms;
                        if dt.abs() <= good_win
                            && (x - note.x).pow(2) + (y - note.y).pow(2) <= 56 * 56
                        {
                            note.holding = true;
                            self.combo += 1;
                            self.max_combo = self.max_combo.max(self.combo);
                            self.crowd_cheer_ms = 420;
                            self.crowd_cry_ms = 0;
                            self.score += 100;
                        }
                    } else {
                        let dur = (end_time_ms - note.event.time_ms).max(1);
                        let frac = ((now_ms - note.event.time_ms) as f32 / dur as f32).clamp(0.0, 1.0);
                        let (cx, cy) = Self::drag_arch_pos(note.x, note.y, end_x, end_y, frac);
                        // Auto-complete drag if finger reaches the endpoint near the end beat!
                        let dist_end2 = (x - end_x).pow(2) + (y - end_y).pow(2);
                        if dist_end2 <= 42 * 42 && frac >= 0.65 {
                            note.holding = false;
                            note.hit = true;
                            self.perfect += 1;
                            self.combo += 1;
                            self.max_combo = self.max_combo.max(self.combo);
                            self.fever = self.combo >= 15;
                            self.score += calc_original_score(Judgment::Perfect, 4, self.combo, self.fever, is_crazy);
                            self.hp = (self.hp + 2).min(24);
                            self.judgments.push(FloatingJudgment {
                                kind: Judgment::Perfect,
                                miss_anim: MissAnim::None,
                                x: end_x,
                                y: end_y,
                                age_ms: 0,
                                is_blue: true,
                            });
                        } else if (x - cx).pow(2) + (y - cy).pow(2) > 105 * 105 {
                            // Slid far off the curved arch -> break hold
                            note.holding = false;
                            note.missed = true;
                            self.miss += 1;
                            self.combo = 0;
                            self.fever = false;
                            self.crowd_cry_ms = 650;
                            self.judgments.push(FloatingJudgment {
                                kind: Judgment::Miss,
                                miss_anim: MissAnim::Electrocuted,
                                x: cx,
                                y: cy,
                                age_ms: 0,
                                is_blue: true,
                            });
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some((idx, err, nx, ny)) = swipe_hit {
            self.register_hit(idx, err, perf_win, great_win, nx, ny);
        } else if let Some((idx, mx, my)) = swipe_early_miss {
            self.notes[idx].missed = true;
            self.miss += 1;
            self.combo = 0;
            self.fever = false;
            self.crowd_cry_ms = 650;
            self.hp = (self.hp - 2).max(0);
            self.judgments.push(FloatingJudgment {
                kind: Judgment::Miss,
                miss_anim: MissAnim::Electrocuted,
                x: mx,
                y: my,
                age_ms: 0,
                is_blue: true,
            });
        }
    }

    pub fn on_touch_up(&mut self) {
        self.last_touch_pos = None;
        let now_ms = self.song_time_ms as i64;
        let is_crazy = self.mode == PlayMode::Crazy;
        for note in &mut self.notes {
            if !note.holding {
                continue;
            }
            if let NoteKind::Drag { end_time_ms, end_x, end_y, .. } = note.kind {
                note.holding = false;
                let rem = (end_time_ms - now_ms).abs();
                if rem <= 240 {
                    note.hit = true;
                    let j = if rem <= 100 { Judgment::Perfect } else { Judgment::Good };
                    if j == Judgment::Perfect {
                        self.perfect += 1;
                    } else {
                        self.good += 1;
                    }
                    self.score += calc_original_score(j, 4, self.combo, self.fever, is_crazy);
                    self.hp = (self.hp + 2).min(24);
                    self.judgments.push(FloatingJudgment {
                        kind: j,
                        miss_anim: MissAnim::None,
                        x: end_x,
                        y: end_y,
                        age_ms: 0,
                        is_blue: true,
                    });
                } else {
                    note.missed = true;
                    self.miss += 1;
                    self.combo = 0;
                    self.fever = false;
                    self.crowd_cry_ms = 650;
                    self.judgments.push(FloatingJudgment {
                        kind: Judgment::Miss,
                        miss_anim: MissAnim::LateSquish,
                        x: note.x,
                        y: note.y,
                        age_ms: 0,
                        is_blue: true,
                    });
                }
            } else {
                note.holding = false;
            }
        }
    }

    fn register_hit(&mut self, idx: usize, err: i64, perf_win: i64, great_win: i64, jx: i32, jy: i32) {
        let kind = if err <= perf_win {
            Judgment::Perfect
        } else if err <= great_win {
            Judgment::Great
        } else {
            Judgment::Good
        };
        let ev_type = self.notes[idx].event.event_type;
        let is_blue = matches!(self.notes[idx].kind, NoteKind::Tap { variant } if variant >= 4);
        self.notes[idx].hit = true;
        self.combo += 1;
        self.max_combo = self.max_combo.max(self.combo);
        self.crowd_cheer_ms = 420;
        self.crowd_cry_ms = 0;
        let was_fever = self.fever;
        self.fever = self.combo >= 15;
        if self.fever && !was_fever {
            self.fever_banner_ms = 1100;
        }
        let is_crazy = self.mode == PlayMode::Crazy;
        self.score += calc_original_score(kind, ev_type, self.combo, self.fever, is_crazy);

        match kind {
            Judgment::Perfect => {
                self.perfect += 1;
                self.hp = (self.hp + 2).min(24);
            }
            Judgment::Great => {
                self.great += 1;
                self.hp = (self.hp + 1).min(24);
            }
            Judgment::Good => {
                self.good += 1;
            }
            Judgment::Miss => {}
        }

        // Damage Boss on note hits!
        if let Some(boss) = &mut self.boss {
            if boss.state != BossState::Defeated {
                let dmg = match kind {
                    Judgment::Perfect => 4,
                    Judgment::Great => 3,
                    _ => 2,
                };
                boss.hp = (boss.hp - dmg).max(0);
                boss.state = if boss.hp == 0 {
                    BossState::Defeated
                } else {
                    BossState::Damaged
                };
                boss.state_timer_ms = 0;
            }
        }

        // Uncover interlocking jigsaw tiles in Story / Free Play / Crazy non-boss stages
        if self.mode != PlayMode::DjMode && self.boss.is_none() {
            let total = self.notes.len().max(1);
            let hits = (self.perfect + self.great + self.good) as usize;
            let target = ((hits * 70) / total).min(70);
            while self.revealed_count < target {
                let tile = self.reveal_order[self.revealed_count];
                self.puzzle_covered[tile] = false;
                self.revealed_count += 1;
            }
        }

        self.judgments.push(FloatingJudgment {
            kind,
            miss_anim: MissAnim::None,
            x: jx,
            y: jy,
            age_ms: 0,
            is_blue,
        });
    }

    pub fn render(&self, assets: &mut AssetBank, r: &mut Renderer) {
        if self.mode == PlayMode::DjMode {
            self.render_dj_mode(assets, r);
        } else {
            self.render_standard_mode(assets, r);
        }
        self.render_shared_hud(assets, r);
    }

    fn render_dj_mode(&self, assets: &mut AssetBank, r: &mut Renderer) {
        let now_ms = self.song_time_ms as i64;
        let approach = self.approach_ms();

        // 1. Pulsing Disco Dot Grid (exact staggered diagonal wave from dj_gameplay_live.png!)
        r.clear_rgb(0, 0, 24);
        let phase = ((now_ms.max(0) / 180) as usize) % 3;
        for col in 0..6 {
            let x = 6 + (col as i32) * 44;
            for row in 0..10 {
                let tile = addr::TITLE_DOT_TILES[(col + row + phase) % 3];
                if let Some(spr) = assets.sprite(tile) {
                    r.draw_sprite(spr, x, 5 + (row as i32) * 44);
                }
            }
        }

        // 2. Fever bottom starburst fan
        if self.fever && !assets.fever_fan_frames.is_empty() {
            let fi = ((now_ms.max(0) / 110) as usize) % assets.fever_fan_frames.len();
            if let Some(spr) = assets.sprite(assets.fever_fan_frames[fi]) {
                r.draw_sprite(spr, 120, 392);
            }
        }

        // 3. Lane hit light beams (original DJ_BEAM_TABLE sprites!)
        for lane in 0..5 {
            if self.lane_flash_ms[lane] > 0 {
                let lx = DJ_LANE_X[lane];
                if !assets.dj_beam_frames.is_empty() {
                    let frac = 1.0 - (self.lane_flash_ms[lane] as f32 / 140.0).clamp(0.0, 1.0);
                    let bi = ((frac * assets.dj_beam_frames.len() as f32) as usize)
                        .min(assets.dj_beam_frames.len() - 1);
                    if let Some(spr) = assets.sprite(assets.dj_beam_frames[bi]) {
                        r.draw_sprite(spr, lx, DJ_JUDGE_Y + 70);
                    }
                } else {
                    r.fill_rect(13 + (lane as i32) * 44, DJ_JUDGE_Y + 3, 42, 230, r.pack_rgb(40, 20, 90));
                }
            }
        }

        // 4. Cyan vertical lane dividers (x = 12, 56, 100, 144, 188, 232) & horizontal hit bar at y = 148
        let cyan = r.pack_rgb(0, 175, 225);
        for i in 0..=5 {
            let lx = 12 + i * 44;
            r.fill_rect(lx, DJ_JUDGE_Y + 2, 2, 240, cyan);
        }
        // Beat-synced horizontal bar: neon pink pulse on beat, original cyan DJ_HIT_BAR_SEG between beats!
        let beat_ms = (60_000 / self.chart.song.bpm.max(60) as i64).max(250);
        let on_beat = (now_ms.max(0) % beat_ms) < 110;
        if on_beat {
            let pink = r.pack_rgb(255, 20, 220);
            let pink_glow = r.pack_rgb(255, 190, 250);
            r.fill_rect(0, DJ_JUDGE_Y - 2, 240, 6, pink);
            r.fill_rect(0, DJ_JUDGE_Y, 240, 2, pink_glow);
        } else if let Some(spr) = assets.sprite(addr::DJ_HIT_BAR_SEG) {
            for bx in (0..=240).step_by(16) {
                r.draw_sprite(spr, bx, DJ_JUDGE_Y);
            }
        } else {
            r.fill_rect(0, DJ_JUDGE_Y - 2, 240, 5, cyan);
        }

        // 5. Rising Tuney notes from bottom (y = 368) up to DJ_JUDGE_Y (y = 148)
        let spin_idx = ((now_ms.max(0) / 110) as usize) % 7;
        for note in &self.notes {
            if note.hit || note.missed {
                continue;
            }
            let dt = note.event.time_ms - now_ms;
            if dt > approach || dt < -250 {
                continue;
            }
            let frac = (dt as f32) / (approach as f32);
            let ny = DJ_JUDGE_Y + (frac * 220.0) as i32;
            let nx = DJ_LANE_X[note.lane];
            let spr_addr = match note.kind {
                NoteKind::Consecutive { step } => {
                    let base = match step {
                        1 => 0,
                        2 => 9,
                        _ => 18,
                    };
                    assets.big_tuney_frames.get(base + (spin_idx % 8)).copied().unwrap_or(0)
                }
                NoteKind::Tap { variant } if variant >= 4 => {
                    assets.blue_spin_frames.get(spin_idx % assets.blue_spin_frames.len().max(1)).copied().unwrap_or(0)
                }
                NoteKind::Drag { .. } => addr::DRAG_SPIKY_TUNEY[spin_idx % 2],
                _ => assets.tuney_flight_frames.get(8 + (spin_idx % 8)).copied().unwrap_or(0),
            };
            if let Some(spr) = assets.sprite(spr_addr) {
                r.draw_sprite(spr, nx, ny);
            }
        }
    }

    /// Compute the exact 1:1 parabolic flight position `(cur_x, cur_y)` for an approaching note.
    /// Verified from the 18-tick oracle capture of Song 1 Note 1 (`y = target_y + (start_y - target_y) * (1 - p)^2`).
    fn flight_pos(note: &GameplayNote, p: f32) -> (i32, i32) {
        let p = p.clamp(0.0, 1.0);
        let inv = 1.0 - p;
        let sx = if note.event.start_x_pct > 0 {
            note.event.start_screen_x().clamp(16, 224)
        } else {
            note.x
        };
        let sy = match note.kind {
            NoteKind::Tap { variant: 3 } if (sx - note.x).abs() >= 36 => (note.y + 130).min(400),
            _ => 400,
        };
        let cx = note.x + ((sx - note.x) as f32 * inv) as i32;
        let cy = note.y + ((sy - note.y) as f32 * inv * inv) as i32;
        (cx, cy)
    }

    fn render_standard_mode(&self, assets: &mut AssetBank, r: &mut Renderer) {
        let now_ms = self.song_time_ms as i64;
        let approach = self.approach_ms();

        // 1. Level Background: Boss stages use the animated 7-frame cyan Hyperspace Tunnel
        //    (`0x0137_38A0`) with NO puzzle tiles; non-boss stages (Story, FreePlay, AND Crazy!)
        //    map 1-to-1 to `level_bgs[0..6]` (`0->0, 1->1, 3->2, 4->3, 6->4, 7->5`).
        r.clear_rgb(0, 0, 0);
        if self.boss.is_some() && !assets.tunnel_bgs.is_empty() {
            let ti = ((now_ms.max(0) / 85) as usize) % assets.tunnel_bgs.len();
            if let Some(spr) = assets.sprite(assets.tunnel_bgs[ti]) {
                r.draw_sprite(spr, 0, 0);
            }
        } else if !assets.level_bgs.is_empty() {
            let bg_idx = match self.chart.song.index {
                0 => 0,
                1 => 1,
                3 => 2,
                4 => 3,
                6 => 4,
                7 => 5,
                other => other % assets.level_bgs.len(),
            };
            let bg = assets.level_bgs[bg_idx.min(assets.level_bgs.len() - 1)];
            if let Some(spr) = assets.sprite(bg) {
                r.draw_sprite(spr, 0, 0);
            }
        }

        // 2. Exact 7x10 seamless interlocking jigsaw puzzle cover (oracle-verified from
        //    story_stage1_live.png & crazy_gameplay_live.png: 2-layer outline+fill per tile!)
        if self.boss.is_none() {
            const EVEN_X: [i32; 7] = [-20, 13, 56, 89, 132, 165, 208];
            const ODD_X: [i32; 7] = [-25, 18, 51, 94, 127, 170, 203];
            for row in 0..10 {
                let py = -20 + (row as i32) * 40;
                let xs = if (row & 1) == 0 { &EVEN_X } else { &ODD_X };
                for col in 0..7 {
                    if self.puzzle_covered[row * 7 + col] {
                        let px = xs[col];
                        let is_type_a = ((row + col) & 1) == 0;
                        let (spr_a, spr_b) = if is_type_a {
                            (addr::PUZZLE_TILES[0], addr::PUZZLE_TILES[1])
                        } else {
                            (addr::PUZZLE_TILES[2], addr::PUZZLE_TILES[3])
                        };
                        if let Some(spr) = assets.sprite(spr_a) {
                            r.draw_sprite(spr, px, py);
                        }
                        if let Some(spr) = assets.sprite(spr_b) {
                            r.draw_sprite(spr, px, py);
                        }
                    }
                }
            }
        }

        // 2b. Fever pulsing starburst stage fan at bottom!
        if self.fever && !assets.fever_fan_frames.is_empty() {
            let fi = ((now_ms.max(0) / 100) as usize) % assets.fever_fan_frames.len();
            if let Some(spr) = assets.sprite(assets.fever_fan_frames[fi]) {
                r.draw_sprite(spr, 120, 392);
            }
        }

        // 3. Authentic 1:1 Multi-Part Boss Character & Original Boss WARNING Siren Banner!
        if let Some(boss) = &self.boss {
            Self::render_boss(boss, now_ms, assets, r);

            if boss.warning_banner_ms > 0 {
                let siren = addr::BOSS_SIREN_FRAMES[((boss.warning_banner_ms / 140) as usize) % 2];
                if let Some(spr) = assets.sprite(siren) {
                    r.draw_sprite(spr, 120, 165);
                }
                if (boss.warning_banner_ms / 180) % 2 == 0 {
                    if let Some(spr) = assets.sprite(addr::BOSS_WARNING_TEXT) {
                        r.draw_sprite(spr, 120, 215);
                    }
                }
            }
        }

        // 4. Spinning 8-frame cyan target sparkle markers for all approaching & next-up notes!
        let sparkle_idx = ((now_ms.max(0) / 55) as usize) % assets.sparkle_frames.len().max(1);
        let sparkle_addr = assets.sparkle_frames.get(sparkle_idx).copied().unwrap_or(0);
        let gold_idx = ((now_ms.max(0) / 70) as usize) % assets.gold_sparkle_frames.len().max(1);
        let gold_addr = assets.gold_sparkle_frames.get(gold_idx).copied().unwrap_or(0);

        let ring_cyan = r.pack_rgb(0, 205, 255);
        let ring_bright_cyan = r.pack_rgb(100, 245, 255);
        let ring_gold = r.pack_rgb(255, 225, 60);
        let ring_pink = r.pack_rgb(255, 80, 210);
        let ring_white = r.pack_rgb(255, 255, 255);
        let staff_white = r.pack_rgb(235, 235, 255);

        // 5. Render all active notes in REVERSE order (soonest notes ALWAYS draw in front!)
        //    and hide locked Consecutive steps until the previous step is hit!
        let (_, _, good_win) = self.windows_ms();
        for (idx, note) in self.notes.iter().enumerate().rev() {
            if note.missed || note.hit || !self.consecutive_step_unlocked(idx) {
                continue;
            }
            let dt = note.event.time_ms - now_ms;

            // Preview target sparkle slightly before launch too
            if !matches!(note.kind, NoteKind::BonusScratch { .. }) && dt > approach && dt <= approach + 650 {
                if let Some(spr) = assets.sprite(sparkle_addr) {
                    r.draw_sprite(spr, note.x, note.y);
                }
                continue;
            }

            match note.kind {
                NoteKind::BonusScratch { duration_ms } => {
                    if dt <= 400 && now_ms <= note.event.time_ms + duration_ms {
                        // Original Giant Inflating Light-Blue Balloon Tuney (5 sizes x 5 spin angles!)
                        let inflate_stage = (self.scratch_angle_frame / 2).min(4);
                        let spin = ((now_ms.max(0) / 90) as usize) % 5;
                        let frame_idx = inflate_stage * 5 + spin;
                        let sf = assets
                            .scratch_inflate_frames
                            .get(frame_idx)
                            .copied()
                            .unwrap_or(0);
                        // Pulsing red left/right scratch arrows!
                        let arrow_off = 68 + (((now_ms.max(0) / 140) % 2) as i32) * 8;
                        if let Some(spr) = assets.sprite(addr::DRAG_ARROW_RED) {
                            r.draw_sprite(spr, note.x - arrow_off, note.y);
                            r.draw_sprite(spr, note.x + arrow_off, note.y);
                        }
                        if let Some(spr) = assets.sprite(sf) {
                            r.draw_sprite(spr, note.x, note.y);
                        }
                        if let Some(spr) = assets.sprite(addr::TAG_DRAG) {
                            r.draw_sprite(spr, note.x, note.y - 68);
                        }
                    }
                }
                NoteKind::Drag { end_time_ms, end_x, end_y, .. } => {
                    if dt <= approach && now_ms <= end_time_ms + 200 {
                        // Draw curved 3-line musical staff arch (matching song1_drag_t3460.png!)
                        let steps = 28i32;
                        for s in 0..=steps {
                            let t = s as f32 / steps as f32;
                            let (bx, by) = Self::drag_arch_pos(note.x, note.y, end_x, end_y, t);
                            for &off in &[-6, 0, 6] {
                                if (s & 1) == 0 {
                                    r.fill_rect(bx, by + off, 2, 2, staff_white);
                                }
                            }
                            if s > 0 && s < steps && s % 7 == 0 {
                                r.draw_circle(bx, by, 3, ring_white);
                            }
                        }
                        // Purple Treble Clef at start (0x0145_8E14) & golden sparkle at end!
                        if let Some(spr) = assets.sprite(addr::DRAG_PURPLE_CLEF) {
                            r.draw_sprite(spr, note.x, note.y + 15);
                        }
                        if let Some(spr) = assets.sprite(gold_addr) {
                            r.draw_sprite(spr, end_x, end_y);
                        }

                        if note.holding {
                            // Gliding Spiky Electric Star-Tuney (0x0145_7F94 / 0x0145_853C) along curved arch!
                            let dur = (end_time_ms - note.event.time_ms).max(1);
                            let frac = ((now_ms - note.event.time_ms) as f32 / dur as f32).clamp(0.0, 1.0);
                            let (cx, cy) = Self::drag_arch_pos(note.x, note.y, end_x, end_y, frac);
                            r.draw_circle(cx, cy, 34, ring_bright_cyan);
                            r.draw_circle(cx, cy, 35, ring_cyan);
                            let spiky = addr::DRAG_SPIKY_TUNEY[((now_ms.max(0) / 80) as usize) % 2];
                            if let Some(spr) = assets.sprite(spiky) {
                                r.draw_sprite(spr, cx, cy);
                            }
                            if let Some(spr) = assets.sprite(addr::TAG_DRAG) {
                                r.draw_sprite(spr, cx, cy - 30);
                            }
                        } else {
                            // Flying approach toward drag start point!
                            let p = 1.0 - (dt as f32 / approach as f32).clamp(0.0, 1.0);
                            if p < 0.88 {
                                if let Some(spr) = assets.sprite(sparkle_addr) {
                                    r.draw_sprite(spr, note.x, note.y);
                                }
                            }
                            let (cx, cy) = Self::flight_pos(note, p);
                            if p >= 0.88 {
                                r.fill_circle(note.x, note.y, 28, ring_white);
                            } else {
                                let ring_r = 28 + ((1.0 - p) * 30.0) as i32;
                                r.draw_circle(cx, cy, ring_r, ring_gold);
                                r.draw_circle(cx, cy, ring_r + 1, ring_white);
                            }
                            let spr_addr = self.pick_yellow_flight_sprite(assets, note, p);
                            if let Some(spr) = assets.sprite(spr_addr) {
                                r.draw_sprite(spr, cx, cy);
                            }
                        }
                    }
                }
                NoteKind::Consecutive { step } => {
                    if dt <= approach && dt >= -good_win {
                        // Big Yellow (step 1) -> Medium Yellow (step 2) -> Small Yellow (step 3)!
                        let p = 1.0 - (dt as f32 / approach as f32).clamp(0.0, 1.0);
                        let (cx, cy) = if step == 1 && p < 0.88 {
                            if let Some(spr) = assets.sprite(sparkle_addr) {
                                r.draw_sprite(spr, note.x, note.y);
                            }
                            Self::flight_pos(note, p)
                        } else {
                            (note.x, note.y)
                        };
                        if p >= 0.85 || step > 1 {
                            let rad = match step {
                                1 => 36,
                                2 => 30,
                                _ => 25,
                            };
                            r.fill_circle(cx, cy, rad, ring_white);
                        } else {
                            let ring_r = 30 + ((1.0 - p) * 28.0) as i32;
                            r.draw_circle(cx, cy, ring_r, ring_pink);
                            r.draw_circle(cx, cy, ring_r + 1, ring_pink);
                        }
                        let bank_base = match step {
                            1 => 0usize, // Giant chubby yellow (57x66)
                            2 => 9,      // Medium yellow
                            _ => 18,     // Small yellow
                        };
                        let frame_off = if p >= 0.85 || step > 1 {
                            8 // wide-eyed blushing arrival frame!
                        } else {
                            ((now_ms.max(0) / 80) as usize) % 8
                        };
                        let t_addr = assets.big_tuney_frames.get(bank_base + frame_off).copied().unwrap_or(0);
                        if let Some(spr) = assets.sprite(t_addr) {
                            r.draw_sprite(spr, cx, cy);
                        }
                        if step == 1 && p >= 0.7 {
                            if let Some(spr) = assets.sprite(addr::TAG_TAP) {
                                r.draw_sprite(spr, cx - 22, cy - 30);
                            }
                        }
                    }
                }
                NoteKind::Tap { variant } => {
                    if dt <= approach && dt >= -good_win {
                        let p = 1.0 - (dt as f32 / approach as f32).clamp(0.0, 1.0);
                        let (cx, mut cy) = Self::flight_pos(note, p);
                        // After apex (late window dt < 0), gently start falling under gravity (matches oracle!)
                        if dt < 0 {
                            let late_f = ((-dt) as f32 / approach as f32).clamp(0.0, 1.0);
                            cy = note.y + ((400 - note.y) as f32 * late_f * late_f) as i32;
                        }

                        // 1. Target sparkle stays locked on the marked spot until arrival!
                        if p < 0.88 {
                            if let Some(spr) = assets.sprite(sparkle_addr) {
                                r.draw_sprite(spr, note.x, note.y);
                            }
                        }

                        // 2. Moving cyan ring centered on the flying Tuney -> turns into solid WHITE glow disc on arrival!
                        if p >= 0.88 {
                            let rad = if variant == 5 { 34 } else { 28 };
                            r.fill_circle(cx, cy, rad, ring_white);
                        } else {
                            let ring_r = 28 + ((1.0 - p) * 30.0) as i32;
                            let col = if variant >= 4 {
                                ring_bright_cyan
                            } else if p > 0.55 {
                                ring_bright_cyan
                            } else {
                                ring_cyan
                            };
                            r.draw_circle(cx, cy, ring_r, col);
                            if p > 0.45 {
                                r.draw_circle(cx, cy, ring_r + 1, col);
                            }
                            if p > 0.70 {
                                r.draw_circle(cx, cy, ring_r - 1, col);
                            }
                        }

                        // 3. Exact sprite: Yellow flight sets for all Tap notes (gradient-blue sprites are UI/bonus FX, not playable taps!)
                        let _ = variant;
                        let t_addr = self.pick_yellow_flight_sprite(assets, note, p);
                        if let Some(spr) = assets.sprite(t_addr) {
                            r.draw_sprite(spr, cx, cy);
                        }
                    }
                }
            }
        }
    }

    fn pick_yellow_flight_sprite(&self, assets: &AssetBank, note: &GameplayNote, p: f32) -> u32 {
        // Choose straight-up [8..17], angled-left [17..26], or angled-right [26..35] based on launch dx!
        let sx = if note.event.start_x_pct > 0 {
            note.event.start_screen_x()
        } else {
            note.x
        };
        let dx = note.x - sx;
        let bank_base = if dx < -24 {
            17usize // flying up-left
        } else if dx > 24 {
            26 // flying up-right
        } else {
            8 // straight upward launch (exact match to oracle Note 1!)
        };
        let offset = if p < 0.44 {
            0 // stretched launch sprite (0x01442b86)
        } else if p < 0.88 {
            // 7-frame mid-air somersault (0x01442fd5 .. 0x01443d67)
            let spin_t = ((p - 0.44) / 0.44).clamp(0.0, 0.999);
            1 + (spin_t * 7.0) as usize
        } else {
            8 // wide-eyed blushing landing sprite (0x014441c5)
        };
        assets
            .tuney_flight_frames
            .get(bank_base + offset)
            .copied()
            .unwrap_or(0)
    }

    fn render_shared_hud(&self, assets: &mut AssetBank, r: &mut Renderer) {
        let now_ms = self.song_time_ms as i64;

        // 1. Original 3-Tier Hit Bursts (Good/Great/Perfect/Blue) & Shocked Miss Tuneys!
        for j in &self.judgments {
            match j.kind {
                Judgment::Miss => match j.miss_anim {
                    MissAnim::Electrocuted => {
                        // Exact oracle early-tap death: 2-frame X-ray electrocuted skull!
                        if j.age_ms < 320 {
                            let ef = addr::ELECTROCUTE_DEATH[((j.age_ms / 55) as usize) % 2];
                            if let Some(spr) = assets.sprite(ef) {
                                r.draw_sprite(spr, j.x, j.y);
                            }
                        }
                    }
                    MissAnim::LateSquish => {
                        if j.age_ms < 320 {
                            if let Some(spr) = assets.sprite(addr::LATE_SQUISH_BODY) {
                                r.draw_sprite(spr, j.x, j.y);
                            }
                            if let Some(spr) = assets.sprite(addr::LATE_SQUISH_MARK) {
                                r.draw_sprite(spr, j.x, j.y + 2);
                            }
                        }
                    }
                    _ => {
                        // Parabolic fall to y=400 cycling shocked Miss Tuney + 2-frame sweatdrop overlay!
                        if j.age_ms < 750 && !assets.miss_tuney_frames.is_empty() {
                            let f = (j.age_ms as f32 / 750.0).clamp(0.0, 1.0);
                            let fy = j.y + ((400 - j.y) as f32 * f * f) as i32;
                            let mi = ((j.age_ms / 55) as usize) % assets.miss_tuney_frames.len().min(4);
                            if let Some(spr) = assets.sprite(assets.miss_tuney_frames[mi]) {
                                r.draw_sprite(spr, j.x, fy);
                            }
                            let sw = addr::MISS_SWEATDROP[((j.age_ms / 55) as usize) % 2];
                            if let Some(spr) = assets.sprite(sw) {
                                r.draw_sprite(spr, j.x, fy);
                            }
                        }
                    }
                },
                Judgment::Perfect => {
                    if j.is_blue && assets.blue_big_frames.len() >= 4 {
                        if j.age_ms < 260 {
                            let bi = 1 + ((j.age_ms / 85) as usize).min(2);
                            if let Some(spr) = assets.sprite(assets.blue_big_frames[bi]) {
                                r.draw_sprite(spr, j.x, j.y);
                            }
                        }
                    } else if j.age_ms < 360 && !assets.burst_perfect_frames.is_empty() {
                        let bi = ((j.age_ms / 60) as usize).min(assets.burst_perfect_frames.len() - 1);
                        if let Some(spr) = assets.sprite(assets.burst_perfect_frames[bi]) {
                            r.draw_sprite(spr, j.x, j.y);
                        }
                    }
                    if let Some(spr) = assets.sprite(addr::LABEL_PERFECT) {
                        r.draw_sprite(spr, j.x, j.y - 26 - j.age_ms / 22);
                    }
                }
                Judgment::Great => {
                    if j.is_blue && assets.blue_big_frames.len() >= 8 {
                        if j.age_ms < 260 {
                            let bi = 5 + ((j.age_ms / 85) as usize).min(2);
                            if let Some(spr) = assets.sprite(assets.blue_big_frames[bi]) {
                                r.draw_sprite(spr, j.x, j.y);
                            }
                        }
                    } else if j.age_ms < 320 && !assets.burst_great_frames.is_empty() {
                        let bi = ((j.age_ms / 54) as usize).min(assets.burst_great_frames.len() - 1);
                        if let Some(spr) = assets.sprite(assets.burst_great_frames[bi]) {
                            r.draw_sprite(spr, j.x, j.y);
                        }
                    }
                    let (cr, cg, cb) = j.kind.rgb();
                    r.draw_text_outlined(
                        j.x,
                        j.y - 28 - j.age_ms / 20,
                        "GREAT!",
                        r.pack_rgb(cr, cg, cb),
                        r.pack_rgb(10, 10, 20),
                        1,
                    );
                }
                Judgment::Good => {
                    if j.age_ms < 280 && !assets.burst_good_frames.is_empty() {
                        let bi = ((j.age_ms / 56) as usize).min(assets.burst_good_frames.len() - 1);
                        if let Some(spr) = assets.sprite(assets.burst_good_frames[bi]) {
                            r.draw_sprite(spr, j.x, j.y);
                        }
                    }
                    if let Some(spr) = assets.sprite(addr::LABEL_GOOD) {
                        r.draw_sprite(spr, j.x, j.y - 26 - j.age_ms / 22);
                    }
                }
            }
        }

        // 2. Bottom bouncing (or crying on miss!) Tuney crowd
        let bounce = if ((now_ms.max(0) / 220) % 2) == 0 { 0 } else { -3 };
        if let Some(spr) = assets.sprite(addr::CROWD_TUNEY_BACK) {
            for i in 0..8 {
                r.draw_sprite(spr, 28 + i * 30, 395 + bounce);
            }
        }
        let front_crowd = if self.crowd_cry_ms > 0 {
            addr::CROWD_TUNEY_CRY[((self.crowd_cry_ms / 120) as usize) % 2]
        } else if self.crowd_cheer_ms > 0 {
            addr::CROWD_TUNEY_CHEER[((self.crowd_cheer_ms / 110) as usize) % 2]
        } else {
            addr::CROWD_TUNEY_FRONT
        };
        if let Some(spr) = assets.sprite(front_crowd) {
            for i in 0..8 {
                r.draw_sprite(spr, 14 + i * 30, 400 - bounce);
            }
        }

        // 3. HP Gauge Frame & colored segments
        if let Some(spr) = assets.sprite(addr::HP_GAUGE_FRAME) {
            r.draw_sprite(spr, 120, 0);
        }
        for i in 0..self.hp.clamp(0, 24) {
            let seg = match i {
                0..=2 => addr::HP_BAR_SEGMENTS[0],
                3..=8 => addr::HP_BAR_SEGMENTS[1],
                9..=14 => addr::HP_BAR_SEGMENTS[2],
                _ => addr::HP_BAR_SEGMENTS[3],
            };
            if let Some(spr) = assets.sprite(seg) {
                r.draw_sprite(spr, 31 + i * 8, 7);
            }
        }

        // 4. Score digits right-aligned at (232, 30)
        let score_str = self.score.to_string();
        for (idx, b) in score_str.bytes().rev().enumerate() {
            let d = (b - b'0') as usize;
            if let Some(spr) = assets.sprite(assets.score_digits[d]) {
                r.draw_sprite(spr, 232 - (idx as i32) * 14, 30);
            }
        }

        // 5. Original COMBO logo + chunky red combo digits!
        if self.combo >= 2 {
            let logo = if (self.combo % 5) == 0 {
                addr::COMBO_LOGO_BIG
            } else {
                addr::COMBO_LOGO_SMALL
            };
            if let Some(spr) = assets.sprite(logo) {
                r.draw_sprite(spr, 46, 52);
            }
            let cstr = self.combo.to_string();
            let start_x = 46 - ((cstr.len() as i32 - 1) * 12);
            for (idx, b) in cstr.bytes().enumerate() {
                let d = (b - b'0') as usize;
                if let Some(spr) = assets.sprite(assets.combo_digits[d]) {
                    r.draw_sprite(spr, start_x + (idx as i32) * 24, 76);
                }
            }
        }

        // 6. Original 7-frame Animated FEVER! Tuney Banner when Fever activates!
        if self.fever_banner_ms > 0 && !assets.fever_banner_frames.is_empty() {
            let fi = ((1100 - self.fever_banner_ms) / 140).clamp(0, assets.fever_banner_frames.len() as i32 - 1) as usize;
            if let Some(spr) = assets.sprite(assets.fever_banner_frames[fi]) {
                r.draw_sprite(spr, 120, 170);
            }
        }

        // 7. Pause button (17, 383)
        if let Some(spr) = assets.sprite(addr::BACK_BTN_ANIM[3]) {
            r.draw_sprite(spr, 17, 383);
        }
        if let Some(spr) = assets.sprite(addr::PAUSE_ICON) {
            r.draw_sprite(spr, 17, 383);
        }

        // 8. Original Pause Overlay (exact 1:1 match to gameplay_pause.png!)
        if self.paused {
            if let Some(spr) = assets.sprite(addr::PAUSE_HEADER) {
                r.draw_sprite(spr, 120, 148);
            }
            let pills = [
                (170, addr::LABEL_CONTINUE),
                (210, addr::LABEL_RESTART),
                (250, addr::LABEL_MAIN_MENU),
            ];
            for (py, lbl_addr) in pills {
                if let Some(spr) = assets.sprite(addr::MENU_PILL_ANIM[3]) {
                    r.draw_sprite(spr, 120, py);
                }
                if let Some(spr) = assets.sprite(lbl_addr) {
                    r.draw_sprite(spr, 120, py);
                }
            }
        }
    }

    /// Render the exact oracle-verified multi-part animated Boss for stages 3, 6, 9, and 10.
    fn render_boss(boss: &BossController, now_ms: i64, assets: &mut AssetBank, r: &mut Renderer) {
        let t = now_ms.max(0);
        let shake_x = if boss.state == BossState::Damaged {
            if ((t / 40) % 2) == 0 { -4 } else { 4 }
        } else if boss.state == BossState::Attacking {
            if ((t / 55) % 2) == 0 { -2 } else { 2 }
        } else {
            0
        };

        // Subtle hit flash when boss takes damage
        if boss.state == BossState::Damaged && ((t / 60) % 2) == 0 {
            r.set_brightness(2);
        }

        let draw_part = |assets: &mut AssetBank, r: &mut Renderer, vaddr: u32, x: i32, y: i32, flip_x: bool| {
            if let Some(spr) = assets.sprite(vaddr) {
                r.draw_sprite_ex(spr, x, y, flip_x);
            }
        };

        let hp_pct = (boss.hp.max(0) * 100) / boss.max_hp.max(1);

        match boss.boss_idx {
            // Stage 3: Flowercula (0x0150_88E0, oracle origin (119, 393) / flip (120, 393))
            0 => {
                let p = assets.boss_flowercula.clone();
                if p.len() >= 33 {
                    let bob = (((t as f32) * 0.004).sin() * 2.0) as i32;
                    let lx = 119 + shake_x;
                    let rx = 120 + shake_x;
                    let by = 393;

                    // Stem/bud & back collar
                    draw_part(assets, r, p[4], lx, by, false);
                    draw_part(assets, r, p[5], lx, by + bob, false);

                    // Mirrored thorny spiral vines, back petals, and swaying ear tassels
                    let tassel = if ((t / 280) % 2) == 0 { p[8] } else { p[9] };
                    for &(idx_v, dy) in &[(p[6], 0), (p[7], 0), (p[2], bob), (tassel, bob)] {
                        draw_part(assets, r, idx_v, lx, by + dy, false);
                        draw_part(assets, r, idx_v, rx, by + dy, true);
                    }

                    // Torso & state-reactive head (1:1 oracle Telegraph crosshair eyes & Pollen Bloom Attack!)
                    draw_part(assets, r, p[0], lx, by + bob, false);
                    match boss.state {
                        BossState::Damaged => {
                            let face = if hp_pct <= 35 { p[15] } else { p[12] };
                            draw_part(assets, r, face, lx, by + bob, false);
                        }
                        BossState::Telegraph => {
                            // Exact oracle flower_atk_0.png & flower_atk_5.png: shadowed eyes + blue crosshair lasers!
                            draw_part(assets, r, p[16], lx, by + 7, false);
                            let glint_idx = 17 + (((boss.state_timer_ms / 110) as usize).min(3));
                            draw_part(assets, r, p[glint_idx], lx, by + 9, false);
                            draw_part(assets, r, p[glint_idx], rx, by + 9, true);
                            if boss.state_timer_ms >= 350 {
                                let beam_c = r.pack_rgb(130, 235, 255);
                                let beam_w = r.pack_rgb(245, 255, 255);
                                r.fill_rect(96, 0, 3, 400, beam_c);
                                r.fill_rect(97, 0, 1, 400, beam_w);
                                r.fill_rect(141, 0, 3, 400, beam_c);
                                r.fill_rect(142, 0, 1, 400, beam_w);
                                r.fill_rect(0, 202, 240, 3, beam_c);
                                r.fill_rect(0, 203, 240, 1, beam_w);
                            }
                        }
                        BossState::Attacking => {
                            // Exact oracle t=44500..44950ms: blooming petals + toxic pollen cloud!
                            draw_part(assets, r, p[27], lx, 400, false);
                            draw_part(assets, r, p[21], lx, 406, false);
                            draw_part(assets, r, p[22], lx, 406, false);
                            let spit_dy = (((t / 90) % 4) as i32) * 4;
                            draw_part(assets, r, p[23], lx, 406 + spit_dy, false);
                            let cloud = if ((t / 110) % 2) == 0 { p[24] } else { p[25] };
                            draw_part(assets, r, cloud, lx, 406, false);
                        }
                        _ => {
                            draw_part(assets, r, p[1], lx, by + bob, false);
                        }
                    }

                    // Front folded petals & tiny clawed paws
                    draw_part(assets, r, p[3], lx, 390 + bob, false);
                    draw_part(assets, r, p[3], rx, 390 + bob, true);
                    draw_part(assets, r, p[10], lx, 389 + bob, false);
                    draw_part(assets, r, p[10], rx + 1, 390 + bob, true);
                }
            }

            // Stage 6: Kongga (0x0154_007C, oracle origin (12, 80) / flip (227, 80))
            1 => {
                let p = assets.boss_kongga.clone();
                if p.len() >= 27 {
                    let bob = (((t as f32) * 0.005).sin() * 2.5) as i32;
                    let lx = 12 + shake_x;
                    let rx = 227 + shake_x;
                    let by = 80 + bob;

                    if boss.state == BossState::Damaged {
                        draw_part(assets, r, p[5], lx, 80, false);
                    } else {
                        // Giant pink/green gorilla body + skull headdress
                        draw_part(assets, r, p[0], lx, by, false);

                        // Mirrored arms, swinging gold hoop earrings, fists, legs, feet & anklets
                        let earring = if ((t / 240) % 2) == 0 { p[24] } else { p[25] };
                        let arm_bob = if boss.state == BossState::Attacking {
                            if ((t / 90) % 2) == 0 { -6 } else { 4 }
                        } else {
                            0
                        };
                        for &(vaddr, dy) in &[
                            (p[15], 0),
                            (earring, 0),
                            (p[16], arm_bob),
                            (p[17], arm_bob),
                            (p[20], -bob),
                            (p[21], -bob / 2),
                            (p[23], -bob),
                        ] {
                            draw_part(assets, r, vaddr, lx, by + dy, false);
                            draw_part(assets, r, vaddr, rx, by + dy, true);
                        }

                        // Telegraph (steam nostrils!) vs Attacking (roar + steam + starburst fist slam!)
                        if boss.state == BossState::Telegraph {
                            draw_part(assets, r, p[11], lx, by, false);
                        } else if boss.state == BossState::Attacking {
                            let roar = match (t / 140) % 3 {
                                0 => p[3],
                                1 => p[6],
                                _ => p[9],
                            };
                            draw_part(assets, r, roar, lx, by, false);
                            draw_part(assets, r, p[11], lx, by, false);
                            if ((t / 180) % 2) == 0 {
                                draw_part(assets, r, p[26], lx, by + 10, false);
                            } else {
                                draw_part(assets, r, p[26], rx, by + 10, true);
                            }
                        }
                    }
                }
            }

            // Stage 9: Space Invader Mecha Robot (0x015B_0654 + 0x015B_0680, origin (120, 542) / flip (119, 542))
            2 => {
                let heads = assets.boss_invader_heads.clone();
                let p = assets.boss_invader_parts.clone();
                if heads.len() >= 11 && p.len() >= 29 {
                    let bob = (((t as f32) * 0.0045).sin() * 2.0) as i32;
                    let arm_bob = if boss.state == BossState::Attacking {
                        if ((t / 80) % 2) == 0 { -5 } else { 5 }
                    } else {
                        bob
                    };
                    let lx = 120 + shake_x;
                    let rx = 119 + shake_x;

                    // Left half (flip=false at x=120) & Right half (flip=true at x=119)
                    let fist_spr = if boss.state == BossState::Damaged { p[14] } else { p[13] };
                    let mirrored_layers: [(u32, i32); 9] = [
                        (p[6], 541 + bob),     // Purple shoulder speakers
                        (p[3], 543 + bob),     // Red armor torso + purple zipper mouth
                        (p[20], 543 + bob),    // Neon-green chest LED bar (format 5!)
                        (p[10], 539 + bob),    // Red pelvis + green power gauge
                        (p[16], 544),          // Red footplates
                        (p[15], 544),          // Purple knee armor
                        (p[11], 538 + bob),    // Purple shoulder joint
                        (p[12], 542 + arm_bob),// Red upper arm
                        (fist_spr, 542 + arm_bob), // Giant mechanical fist
                    ];
                    for &(vaddr, y) in &mirrored_layers {
                        draw_part(assets, r, vaddr, lx, y, false);
                    }
                    for &(vaddr, y) in &mirrored_layers {
                        draw_part(assets, r, vaddr, rx, y, true);
                    }

                    // Progressive damage chest zipper overlay as boss HP drops
                    if hp_pct <= 33 {
                        draw_part(assets, r, p[5], lx, 543 + bob, false);
                    } else if hp_pct <= 66 {
                        draw_part(assets, r, p[4], lx, 543 + bob, false);
                    }

                    // Progressive damage helmet (pristine -> cracked -> sparking wrecked!)
                    let head_idx = if hp_pct <= 33 {
                        2
                    } else if hp_pct <= 66 {
                        1
                    } else {
                        0
                    };
                    draw_part(assets, r, heads[head_idx], lx, 538 + bob, false);

                    // Rotating neon-green forehead clock LEDs (rapid strobe during Telegraph/Attack!)
                    let led_step = if matches!(boss.state, BossState::Telegraph | BossState::Attacking) {
                        55
                    } else {
                        150
                    };
                    let led_base = ((t / led_step) as usize) % 8;
                    for k in 0..3 {
                        let led = heads[3 + ((led_base + k) % 8)];
                        draw_part(assets, r, led, lx, 538 + bob, false);
                    }

                    // Mirrored jaw breathing tubes
                    draw_part(assets, r, p[2], lx, 540 + bob, false);
                    draw_part(assets, r, p[2], rx, 540 + bob, true);

                    // Electric burst flash centered over the zipper chest during Telegraph/Attack!
                    if matches!(boss.state, BossState::Telegraph | BossState::Attacking) && ((t / 110) % 2) == 0 {
                        draw_part(assets, r, p[28], lx, 75, false);
                        draw_part(assets, r, p[28], rx, 75, true);
                    }
                }
            }

            // Stage 10: Prince Shutter Medusa Alien (0x015E_7860 + 0x015E_AF60, origin (120, 400) / flip (119, 400))
            _ => {
                let p = assets.boss_shutter_parts.clone();
                let gas = assets.boss_shutter_gas.clone();
                if p.len() >= 33 {
                    let bob = (((t as f32) * 0.005).sin() * 4.0) as i32;
                    let lx = 120 + shake_x;
                    let rx = 119 + shake_x;
                    let by = 400 + bob;

                    if boss.state == BossState::Damaged && hp_pct <= 35 {
                        draw_part(assets, r, p[15], lx, by, false);
                    } else {
                        // Fluttering purple robe with pink zipper collar
                        let robe = p[((t / 180) as usize) % 3];
                        draw_part(assets, r, robe, lx, by, false);

                        // State-reactive sinister green alien head
                        let face = match boss.state {
                            BossState::Damaged => p[5],
                            BossState::Telegraph | BossState::Attacking => p[4],
                            _ => p[3],
                        };
                        draw_part(assets, r, face, lx, by, false);

                        // Mirrored golden cobra-eye hood tentacles & gesturing clawed hands
                        let hood = if ((t / 320) % 2) == 0 { p[7] } else { p[6] };
                        let hand = if matches!(boss.state, BossState::Telegraph | BossState::Attacking) {
                            p[8 + (((t / 100) as usize) % 7)]
                        } else {
                            p[8]
                        };
                        draw_part(assets, r, hood, lx, by, false);
                        draw_part(assets, r, hand, lx, by, false);
                        draw_part(assets, r, hood, rx, by, true);
                        draw_part(assets, r, hand, rx, by, true);

                        // Attack FX: crackling cyan lightning arc, dark plasma orb & swirling green gas!
                        if boss.state == BossState::Attacking {
                            let bolt = p[21 + (((t / 90) as usize) % 4)];
                            draw_part(assets, r, bolt, lx, by, false);
                            let orb = p[29 + (((t / 100) as usize) % 4)];
                            draw_part(assets, r, orb, lx, by, false);
                            if !gas.is_empty() {
                                let g0 = gas[((t / 110) as usize) % gas.len()];
                                let g1 = gas[(((t / 110) as usize) + 3) % gas.len()];
                                draw_part(assets, r, g0, 56, 250 + bob, false);
                                draw_part(assets, r, g1, 184, 250 - bob, true);
                            }
                        }
                    }
                }
            }
        }

        r.set_brightness(3);
    }
}
