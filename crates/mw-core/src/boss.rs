//! Exact 1:1 decompilation of the shared Boss Controller (`stBoss @ 0x0173a86c`,
//! `SetBossState @ 0x0d610`, `UpdateBoss @ 0x18004`, `DrawBossBG @ 0x0a38e`) and all 4 bosses:
//! - Stage 3 (`song_idx = 2`): Flowercula (`0x08fd0`, `0x08f98`)
//! - Stage 6 (`song_idx = 5`): Kongga (`0x085be`)
//! - Stage 9 (`song_idx = 8`): Space Invader Mecha (`0x09874`)
//! - Stage 10 (`song_idx = 9`): Prince Shutter Medusa (`0x09dd4`, `0x09d86`)

use crate::assets::AssetBank;
use crate::renderer::{BlendMode, Renderer};
use mw_pxo::{SCREEN_HEIGHT, SCREEN_WIDTH};

const HALF_W: i32 = (SCREEN_WIDTH / 2) as i32; // 120
const HALF_H: i32 = (SCREEN_HEIGHT / 2) as i32; // 200

/// RO address of Kongga pattern 0 (`40` `(x, y)` pairs = `80` `i32`s).
pub const KONGGA_PAT0_ADDR: u32 = 0x01CB9C;
/// RO address of Kongga pattern 1 (`40` `(x, y)` pairs = `80` `i32`s).
pub const KONGGA_PAT1_ADDR: u32 = 0x01CCDC;

/// RO `0x0001cb08`: Invader missile spawn interval per pattern `[5, 3, 1]`.
pub const INVADER_SPAWN_INTERVAL: [i32; 3] = [5, 3, 1];
/// RO `0x0001cb14`: Invader missile wave count per pattern `[5, 10, 15]`.
pub const INVADER_WAVE_COUNT: [i32; 3] = [5, 10, 15];

/// Returns true iff `song_idx` is one of the 4 boss stages (`{2, 5, 8, 9}`).
#[inline]
pub const fn is_boss_song(song_idx: usize) -> bool {
    song_idx == 2 || song_idx == 5 || song_idx == 8 || song_idx == 9
}

/// Exact `stBoss` struct (`0x0173a86c`).
#[derive(Debug, Clone)]
pub struct BossController {
    /// `0`=Idle, `1`=Hit/Damage, `2`=Attack Windup, `3`=Player Hit / Laugh, `4`=Active Attack
    pub n_state: i32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    /// Flowercula: slash side toggle (0/1). Invader: missed missile count.
    pub sub_var0: i32,
    /// Flowercula: swipe-zone latch (0/1). Invader: spawned missile count.
    pub sub_var1: i32,
    /// Flowercula: slash flash timer (4..0). Invader: counter-hit variant (0=normal, 1=counter).
    pub sub_var2: i32,
    /// Cycles `(old + 1) % 3` (`0, 1, 2`) on every `SetBossState(2)`.
    pub attack_pattern: i32,
    pub frame_cnt: i32,
    pub state_duration: i32,
    pub attack_progress: i32,
    pub attack_target: i32,
}

/// Side-effects emitted by `set_state` or `update` for the gameplay engine to execute.
#[derive(Debug, Clone, Default)]
pub struct BossActions {
    pub damage_player: i32,
    pub break_combo: bool,
    pub set_char_anim: Option<i32>,
    pub spawn_kongga_wave: Option<i32>, // attack_pattern (spawns 40 type=6 entities)
    pub spawn_invader_missile: Option<(i32, i32)>, // (missile_idx, attack_pattern)
    pub spawn_shutter_gas: Option<i32>, // attack_pattern (spawns 30 type=13 entities)
    pub spawn_shutter_laser: Option<i32>, // attack_pattern (spawns 1 type=12 entity)
}

impl Default for BossController {
    fn default() -> Self {
        Self::new(0)
    }
}

impl BossController {
    /// Exact `FUNC 0x0fcc0` (`InitBoss`).
    pub fn new(song_idx: usize) -> Self {
        let (x, y, w) = match song_idx {
            2 => (119, SCREEN_HEIGHT as i32, 1),        // Flowercula
            5 => (12, SCREEN_HEIGHT as i32 - 320, 215), // Kongga (y = 80, w = 215)
            8 => (120, SCREEN_HEIGHT as i32 + 140, 0),  // Invader (y = 540, w = 0)
            9 => (120, SCREEN_HEIGHT as i32, 0),        // Shutter (y = 400, w = 0)
            _ => (120, SCREEN_HEIGHT as i32, 0),
        };
        Self {
            n_state: 0,
            x,
            y,
            w,
            sub_var0: 0,
            sub_var1: 0,
            sub_var2: 0,
            attack_pattern: -1,
            frame_cnt: 0,
            state_duration: 0,
            attack_progress: 40,
            attack_target: 40,
        }
    }

    /// Exact 3-phase song-progress intensity check (`0x085f2`, `0x09004`, `0x0990c`, `0x09e0a`).
    /// Returns `1` (0..60%), `2` (60..80%), or `3` (>80% Rage).
    #[inline]
    pub fn idle_phase(elapsed_cs: i32, duration_cs: i32, sub_state: i32) -> i32 {
        let dur = duration_cs.max(1) as u32;
        let el = elapsed_cs as u32;
        if sub_state != 0 && ((4 * dur) / 5 < el || elapsed_cs < 1) {
            3
        } else if (3 * dur) / 5 < el {
            2
        } else {
            1
        }
    }

    /// Exact `0x0e556` (`IncBossAttackProgress`): increments `attack_progress`, returns true when `>= attack_target`.
    pub fn inc_attack_progress(&mut self) -> bool {
        self.attack_progress += 1;
        self.attack_progress >= self.attack_target
    }

    /// Exact `SetBossState` (`0x0d610`).
    pub fn set_state(
        &mut self,
        new_state: i32,
        song_idx: usize,
        difficulty: usize,
        out: &mut BossActions,
    ) {
        if !is_boss_song(song_idx) {
            return;
        }
        let cur = self.n_state;
        let allowed = new_state == 0
            || new_state == 2
            || new_state == 4
            || (new_state == 3 && cur != 3)
            || cur == 0
            || (new_state == 1 && cur == 4)
            || (difficulty == 2 && song_idx == 9);
        if !allowed {
            return;
        }

        let old = self.n_state;
        self.n_state = new_state;

        // Exact 0x0d69a: skip Invader's 12-frame entry fade when returning from normal Hit (state 1 -> 0).
        if song_idx == 8 && old == 1 && self.sub_var2 == 0 && new_state == 0 {
            self.frame_cnt = 12;
        } else {
            self.frame_cnt = 0;
        }

        match new_state {
            0 => {
                self.sub_var2 = 0;
            }
            1 => {
                self.state_duration = 4; // 5 frames: 0..=4
            }
            2 => {
                self.attack_pattern = (self.attack_pattern + 1) % 3;
                out.set_char_anim = Some(7);
                self.state_duration = match song_idx {
                    2 => 11,
                    5 => 6,
                    8 => 30,
                    9 => {
                        if self.attack_pattern < 2 {
                            18
                        } else {
                            26
                        }
                    }
                    _ => 11,
                };
            }
            3 => {
                if song_idx != 8 {
                    self.attack_progress = self.attack_target;
                }
                out.damage_player += 50;
                out.break_combo = true;
                out.set_char_anim = Some(5);
                self.state_duration = 17; // 18 frames: 0..=17
            }
            4 => match song_idx {
                2 => {
                    self.state_duration = 50;
                    self.attack_target = 80;
                    self.attack_progress = 0;
                    self.sub_var0 = 0;
                    self.sub_var1 = 0;
                    self.sub_var2 = 0;
                }
                5 => {
                    self.state_duration = 32_000;
                    self.attack_target = 40;
                    self.attack_progress = 0;
                }
                8 => {
                    self.state_duration = 32_000;
                    let pat = self.attack_pattern.clamp(0, 2) as usize;
                    self.attack_target = INVADER_WAVE_COUNT[pat];
                    self.attack_progress = 0;
                    self.sub_var0 = 0;
                    self.sub_var1 = 0;
                }
                9 => {
                    self.state_duration = 32_000;
                    self.attack_target = 30;
                    self.attack_progress = 0;
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// Exact `UpdateBoss` (`0x18004`, called once per logic tick from `0x190f2`).
    pub fn update(&mut self, song_idx: usize, difficulty: usize) -> BossActions {
        let mut out = BossActions::default();
        if !is_boss_song(song_idx) {
            return out;
        }
        match self.n_state {
            0 => {
                self.frame_cnt = (self.frame_cnt + 1) % 65_500;
            }
            1 | 3 => {
                if self.frame_cnt <= self.state_duration {
                    self.frame_cnt += 1;
                } else if song_idx == 8
                    && self.n_state == 3
                    && (self.sub_var0 + self.attack_progress) < self.attack_target
                {
                    self.frame_cnt = 0;
                } else {
                    self.set_state(0, song_idx, difficulty, &mut out);
                }
            }
            2 => {
                if self.frame_cnt <= self.state_duration {
                    self.frame_cnt += 1;
                } else {
                    let pat = self.attack_pattern.clamp(0, 2);
                    if song_idx == 5 {
                        out.spawn_kongga_wave = Some(pat);
                    } else if song_idx == 9 {
                        if pat < 2 {
                            out.spawn_shutter_gas = Some(pat);
                        } else {
                            out.spawn_shutter_laser = Some(pat);
                        }
                    }
                    self.set_state(4, song_idx, difficulty, &mut out);
                }
            }
            4 => {
                if self.frame_cnt > self.state_duration {
                    if song_idx == 2 {
                        self.set_state(3, song_idx, difficulty, &mut out);
                    } else {
                        self.frame_cnt = 0;
                    }
                } else {
                    match song_idx {
                        2 => {
                            if self.sub_var2 > 0 {
                                self.sub_var2 -= 1;
                            }
                        }
                        8 => {
                            let pat = self.attack_pattern.clamp(0, 2) as usize;
                            let interval = INVADER_SPAWN_INTERVAL[pat].max(1);
                            if self.sub_var1 < self.attack_target
                                && (self.frame_cnt % interval) == 0
                            {
                                out.spawn_invader_missile = Some((self.sub_var1, pat as i32));
                                self.sub_var1 += 1;
                            }
                        }
                        9 if (self.frame_cnt & 3) == 0 && self.attack_pattern < 2 => {
                            let rem = (self.attack_target - self.attack_progress).max(0);
                            out.damage_player += rem / 3 + 1;
                        }
                        _ => {}
                    }
                    self.frame_cnt += 1;
                }
            }
            _ => {}
        }
        out
    }

    /// Flowercula swipe input (`0x1b2d2..0x1b348`, called on TouchMove while touch held).
    ///
    /// On the original 2009 LG GS290 resistive touchscreen, `TouchMove` polled at ~30–60 Hz so
    /// reaching `attack_target = 80` required ~5 vigorous slaps across Flowercula's face.
    /// Modern 125–1000 Hz mice/touchscreens fire far more move events per swipe, so we normalize
    /// progress by horizontal travel (`sub_var1` accumulates pixels; every `110 px` of swiping
    /// counts as one full slap = `+16` progress -> 5 slaps to reach `80`).
    pub fn handle_flowercula_swipe(
        &mut self,
        prev_x: i32,
        touch_x: i32,
        song_idx: usize,
        difficulty: usize,
    ) -> BossActions {
        let mut out = BossActions::default();
        if song_idx != 2 || self.n_state != 4 {
            return out;
        }
        let dx = (touch_x - prev_x).abs();
        if dx == 0 {
            return out;
        }
        // Only register movement once the pointer is in or crossing Flowercula's face area
        let w = SCREEN_WIDTH as i32;
        if touch_x <= w / 6 && prev_x <= w / 6 {
            return out;
        }
        const PX_PER_SLAP: i32 = 110;
        const PROGRESS_PER_SLAP: i32 = 16; // 5 slaps * 16 = 80 (`attack_target`)
        self.sub_var1 += dx;
        if self.sub_var1 >= PX_PER_SLAP {
            self.sub_var1 %= PX_PER_SLAP;
            self.attack_progress += PROGRESS_PER_SLAP;
            // Trigger alternating diagonal slap flash (`sub_var2 = 4`, flip `sub_var0`)
            self.sub_var2 = 4;
            self.sub_var0 = 1 - self.sub_var0;
        }
        if self.attack_progress >= self.attack_target {
            self.set_state(1, song_idx, difficulty, &mut out);
        }
        out
    }

    /// Exact `0x0a38e` (`DrawBossBG`): draws boss hyperspace tunnel + white/red damage/taunt flashes.
    /// Returns `true` if a full-screen white/red flash replaced the background.
    pub fn render_bg(
        &self,
        r: &mut Renderer,
        assets: &mut AssetBank,
        song_idx: usize,
        sub_state: i32,
        global_frame: i32,
    ) -> bool {
        if self.n_state == 1 && sub_state != 3 && (self.frame_cnt & 1) == 0 {
            let white = r.pack_rgb(255, 255, 255);
            r.fill_rect(0, 0, SCREEN_WIDTH as i32, SCREEN_HEIGHT as i32, white);
            return true;
        }
        if self.n_state == 3 && (self.frame_cnt & 1) == 0 {
            let col = if (self.frame_cnt % 4) == 0 {
                r.pack_rgb(255, 255, 255)
            } else {
                r.pack_rgb(255, 0, 0)
            };
            r.fill_rect(0, 0, SCREEN_WIDTH as i32, SCREEN_HEIGHT as i32, col);
            return true;
        }
        if self.n_state == 2 && song_idx == 8 {
            return false; // Invader State 2 draws its own background
        }
        if !assets.tunnel_bgs.is_empty() {
            let idx = ((global_frame.max(0) / 3) as usize) % assets.tunnel_bgs.len();
            let va = assets.tunnel_bgs[idx];
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite(spr, 0, 0);
            }
        }
        false
    }

    /// Exact `0x0a35e` (`DrawBoss`) dispatching to all 4 bosses.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        r: &mut Renderer,
        assets: &mut AssetBank,
        song_idx: usize,
        sub_state: i32,
        elapsed_cs: i32,
        duration_cs: i32,
        global_frame: i32,
    ) {
        let phase = Self::idle_phase(elapsed_cs, duration_cs, sub_state);
        match song_idx {
            2 => self.render_flowercula(r, assets, phase),
            5 => self.render_kongga(r, assets, phase),
            8 => self.render_invader(r, assets, phase, sub_state, global_frame),
            9 => self.render_shutter(r, assets, phase),
            _ => {}
        }
    }

    // -------------------------------------------------------------------------
    // A. Stage 3 — Flowercula (`0x08fd0` + `0x08f98`)
    // -------------------------------------------------------------------------
    fn draw_flw(r: &mut Renderer, assets: &mut AssetBank, idx: usize, x: i32, y: i32, flip: u32) {
        if let Some(&va) = assets.boss_flowercula.get(idx) {
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite_flip(spr, x, y, flip);
            }
        }
    }

    fn draw_flw_sparkle(r: &mut Renderer, assets: &mut AssetBank, px: i32, py: i32, phase: i32) {
        let (idx, blend) = match phase {
            0 => (31, BlendMode::Opaque),
            1 => (32, BlendMode::Opaque),
            _ => (32, BlendMode::Src50Dst50),
        };
        if let Some(&va) = assets.boss_flowercula.get(idx) {
            if let Some(spr) = assets.sprite(va) {
                r.draw_image_ex(spr, px, py, 0, blend, false);
            }
        }
    }

    fn render_flowercula(&self, r: &mut Renderer, assets: &mut AssetBank, phase: i32) {
        let (x, y, w) = (self.x, self.y, self.w);
        let sw = SCREEN_WIDTH as i32;
        let sh = SCREEN_HEIGHT as i32;

        match self.n_state {
            0 => {
                if phase == 3 {
                    // Phase 3 (>80% elapsed, 0x09016..0x0913c)
                    let f = (self.frame_cnt / 6) & 1;
                    let yc = y + 5 * f;
                    let span = w + 4 * f;
                    Self::draw_flw(r, assets, 4, x, yc, 0);
                    Self::draw_flw(r, assets, 5, x, yc, 0);
                    for i in 0..2 {
                        let px = (sw - span) / 2 + i * span;
                        Self::draw_flw(r, assets, 6, px, yc, i as u32);
                        Self::draw_flw(r, assets, 7, px, yc, i as u32);
                        Self::draw_flw(r, assets, 2, x + i * (w + 30) - 15, yc + 28, i as u32);
                        Self::draw_flw(
                            r,
                            assets,
                            (8 + f) as usize,
                            x + i * w,
                            yc + 41 - 6 * f,
                            i as u32,
                        );
                    }
                    Self::draw_flw(r, assets, 12, x, yc, 0);
                    if f == 0 {
                        Self::draw_flw(r, assets, 13, x, yc, 0);
                    }
                    for i in 0..2 {
                        Self::draw_flw(
                            r,
                            assets,
                            3,
                            x + i * (w + 3 * f),
                            yc + 4 * f + 13,
                            i as u32,
                        );
                    }
                    Self::draw_flw(r, assets, 14, x, yc + 4 * f - 11, 0);
                } else {
                    // Phases 1 & 2 (<=80% elapsed, 0x0913e..0x092b8)
                    let f = (self.frame_cnt / 6) % 3;
                    let yc = y - 7 * f;
                    let span = if f == 0 { w + 4 } else { w };
                    let hand = if f == 0 { 9 } else { 8 };
                    Self::draw_flw(r, assets, 4, x, yc, 0);
                    Self::draw_flw(r, assets, 5, x, yc, 0);
                    for i in 0..2 {
                        let px = (sw - span) / 2 + i * span;
                        Self::draw_flw(r, assets, 6, px, yc, i as u32);
                        Self::draw_flw(r, assets, 7, px, yc, i as u32);
                        Self::draw_flw(r, assets, 2, x + i * w, yc, i as u32);
                        Self::draw_flw(r, assets, hand, x + i * w, yc, i as u32);
                    }
                    Self::draw_flw(r, assets, 0, x, yc, 0);
                    Self::draw_flw(r, assets, 1, x, yc, 0);
                    if phase == 2 {
                        Self::draw_flw(r, assets, 11, x, yc, 0);
                    }
                    let extra = if f == 0 { 3 } else { 0 };
                    for i in 0..2 {
                        Self::draw_flw(r, assets, 3, x + i * (w + extra), yc - 3 * f, i as u32);
                    }
                    let dx = if f == 0 { 2 } else { 0 };
                    Self::draw_flw(r, assets, 10, x + dx, yc - 4 * f, 0);
                    Self::draw_flw(r, assets, 10, x + 2 * w - dx, yc - 3 * f, 1);
                }
            }
            1 => {
                // State 1 — Hit (0x092ba..0x0935a)
                Self::draw_flw(r, assets, 4, x, y, 0);
                Self::draw_flw(r, assets, 5, x, y, 0);
                let span = w - 4;
                for i in 0..2 {
                    Self::draw_flw(r, assets, 6, x + i * w, y, i as u32);
                    Self::draw_flw(r, assets, 7, x + i * w, y, i as u32);
                    Self::draw_flw(r, assets, 2, (sw - span) / 2 + i * span, y, i as u32);
                }
                Self::draw_flw(r, assets, 15, x, y, 0);
                for i in 0..2 {
                    Self::draw_flw(r, assets, 3, x + i * w, y + 2, i as u32);
                }
            }
            2 => {
                // State 2 — Windup + Eye-Beam Crosshairs (0x0935e..0x095ec)
                let f = ((self.frame_cnt - 1).max(0) / 3) % 4;
                Self::draw_flw(r, assets, 4, x, y, 0);
                Self::draw_flw(r, assets, 5, x, y, 0);
                let span = w - 4;
                for i in 0..2 {
                    Self::draw_flw(r, assets, 6, x + i * w, y, i as u32);
                    Self::draw_flw(r, assets, 7, x + i * w, y, i as u32);
                    Self::draw_flw(r, assets, 2, (sw - span) / 2 + i * span, y, i as u32);
                }
                Self::draw_flw(r, assets, 0, x, y + 6, 0);
                Self::draw_flw(r, assets, 16, x, y + 2 * f, 0);

                // Query [20] metrics for exact eye crosshair anchor
                let (spr20_w, spr20_ax, spr20_ay) = assets
                    .boss_flowercula
                    .get(20)
                    .copied()
                    .and_then(|va| assets.sprite(va))
                    .map(|s| (s.width as i32, s.anchor_x as i32, s.anchor_y as i32))
                    .unwrap_or((22, 33, 210));

                for i in 0..2 {
                    let cx = x + i * w;
                    Self::draw_flw(r, assets, 3, cx, y + 2, i as u32);
                    if f == 3 {
                        let eye_y = y - spr20_ay + spr20_w / 2 + 3;
                        let eye_x = if i > 0 {
                            cx + spr20_ax - spr20_w / 2
                        } else {
                            cx - spr20_ax + spr20_w / 2
                        };
                        let white = r.pack_rgb(255, 255, 255);
                        let cyan = r.pack_rgb(97, 175, 199);
                        r.draw_hline(0, sw, eye_y, white);
                        r.draw_vline(eye_x, 0, sh, white);
                        r.draw_vline(eye_x - 1, 0, sh, cyan);
                        r.draw_vline(eye_x + 1, 0, sh, cyan);
                        r.draw_hline(0, sw, eye_y - 1, cyan);
                        r.draw_hline(0, sw, eye_y + 1, cyan);
                    }
                }
                for i in 0..2 {
                    Self::draw_flw(r, assets, (17 + f) as usize, x + i * w, y + 2, i as u32);
                }
                Self::draw_flw(r, assets, 10, x, y, 0);
                Self::draw_flw(r, assets, 10, x + 2 * w, y, 1);
            }
            3 => {
                // State 3 — Laugh / Player Hit (0x095ee..0x09712)
                let f = ((self.frame_cnt - 1).max(0) / 3) % 4;
                for i in 0..2 {
                    Self::draw_flw(r, assets, 6, x + i * w, y, i as u32);
                    Self::draw_flw(r, assets, 7, x + i * w, y, i as u32);
                }
                Self::draw_flw(r, assets, 4, x, y, 0);
                Self::draw_flw(r, assets, 27, x, y, 0);
                Self::draw_flw(r, assets, 21, x, y + 6, 0);
                Self::draw_flw(r, assets, 22, x, y + 6, 0);
                Self::draw_flw(r, assets, (24 + (f % 2)) as usize, x, y + 6, 0);
                Self::draw_flw(r, assets, 23, x, y + 4 * f + 6, 0);

                // RO 0x00106e34 / 0x00106e4c sparkle offsets
                const DX: [i32; 6] = [70, -79, 70, -76, 86, -36];
                const DY: [i32; 6] = [-121, 33, 108, -117, 7, 119];
                if f < 3 {
                    for k in 0..3 {
                        Self::draw_flw_sparkle(r, assets, HALF_W + DX[k], HALF_H + DY[k], f.min(2));
                    }
                }
                if f > 0 {
                    for k in 3..6 {
                        Self::draw_flw_sparkle(
                            r,
                            assets,
                            HALF_W + DX[k],
                            HALF_H + DY[k],
                            (f - 1).min(2),
                        );
                    }
                }
            }
            4 => {
                // State 4 — Active Swipe Minigame (0x09714..0x09872)
                let f = ((self.frame_cnt - 1).max(0) / 3) % 4;
                for i in 0..2 {
                    Self::draw_flw(r, assets, 6, x + i * w, y, i as u32);
                    Self::draw_flw(r, assets, 7, x + i * w, y, i as u32);
                }
                Self::draw_flw(r, assets, 4, x, y, 0);
                Self::draw_flw(r, assets, 27, x, y, 0);
                if self.sub_var2 == 0 {
                    Self::draw_flw(r, assets, 21, x, y + 6, 0);
                    Self::draw_flw(r, assets, 22, x, y + 6, 0);
                    Self::draw_flw(r, assets, (24 + (f % 2)) as usize, x, y + 6, 0);
                    Self::draw_flw(r, assets, 23, x, y + 4 * f + 6, 0);
                } else {
                    let shift = 10 * (self.sub_var2 / 3);
                    let white = r.pack_rgb(255, 255, 255);
                    if self.sub_var0 == 1 {
                        Self::draw_flw(r, assets, 28, x + shift, y + 6, 0);
                        r.draw_thick_line(237, 0, -7, sh, 8, white);
                        r.draw_thick_line(-13, 122, sw, 196, 15, white);
                    } else {
                        Self::draw_flw(r, assets, 28, x + w - shift, y + 6, 1);
                        r.draw_thick_line(-5, 0, 239, sh, 8, white);
                        r.draw_thick_line(-13, 194, sw, 122, 15, white);
                    }
                    Self::draw_flw(r, assets, 29, x + w, y + 6, 1);
                    Self::draw_flw(r, assets, 30, x, y + 6, 0);
                }
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------------------
    // B. Stage 6 — Kongga (`0x085be`)
    // -------------------------------------------------------------------------
    fn draw_kng(r: &mut Renderer, assets: &mut AssetBank, idx: usize, x: i32, y: i32, flip: u32) {
        if let Some(&va) = assets.boss_kongga.get(idx) {
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite_flip(spr, x, y, flip);
            }
        }
    }

    fn render_kongga(&self, r: &mut Renderer, assets: &mut AssetBank, phase: i32) {
        const K_P1_BODY: [i32; 3] = [0, -3, 7];
        const K_P2_BODY: [i32; 2] = [0, 10];
        const K_P3_BODY: [i32; 2] = [0, 13];
        const K_ARM0: [i32; 6] = [0, 7, 3, 0, -1, -14];
        const K_ARM1: [i32; 6] = [0, 10, 5, 0, -1, -16];
        const K_HAND: [i32; 6] = [0, 10, 7, 0, -4, -27];
        const K_LEG1: [i32; 6] = [0, 1, 2, 0, 1, -9];
        const K_FOOT: [i32; 6] = [0, 3, 0, 0, 3, -7];
        const K_HIP: [i32; 6] = [0, 3, -24, 0, 3, -7];
        const K_ATK_BODY: [i32; 3] = [0, 5, 33];

        let (x, y, w) = (self.x, self.y, self.w);

        match self.n_state {
            0 => match phase {
                3 => {
                    // Phase 3 (>80%, 0x08620..0x0877c)
                    let f = ((self.frame_cnt >> 2) % 2) as usize;
                    let dy = K_P3_BODY[f];
                    Self::draw_kng(r, assets, 0, x, y + dy, 0);
                    Self::draw_kng(r, assets, 3, x, y + dy, 0);
                    Self::draw_kng(r, assets, 4, x, y + dy - 3 * (f as i32), 0);
                    for i in 0..2 {
                        let px = x + i * w;
                        Self::draw_kng(r, assets, 20, px, y, i as u32);
                        Self::draw_kng(r, assets, 21, px, y, i as u32);
                        Self::draw_kng(r, assets, 23, px, y, i as u32);
                        Self::draw_kng(r, assets, 18, x + i * (w - 14) + 7, y - 17 + dy, i as u32);
                        Self::draw_kng(r, assets, 24 + f, px, y + dy, i as u32);
                    }
                }
                2 => {
                    // Phase 2 (60..80%, 0x0878e..0x0894a)
                    let f = ((self.frame_cnt >> 2) % 2) as usize;
                    Self::draw_kng(r, assets, 0, x, y + K_P2_BODY[f], 0);
                    Self::draw_kng(r, assets, 2, x, y + K_P2_BODY[f], 0);
                    for i in 0..2 {
                        let px = x + i * w;
                        if f == 0 {
                            for &part in &[24, 15, 16, 17, 20, 21, 23] {
                                Self::draw_kng(r, assets, part, px, y, i as u32);
                            }
                        } else {
                            Self::draw_kng(r, assets, 25, px, y + 13, i as u32);
                            Self::draw_kng(r, assets, 15, px, y + 7, i as u32);
                            Self::draw_kng(r, assets, 16, x + i * (w - 4) + 2, y + 4, i as u32);
                            Self::draw_kng(r, assets, 17, x + i * (w - 12) + 6, y + 2, i as u32);
                            Self::draw_kng(r, assets, 20, px, y, i as u32);
                            Self::draw_kng(r, assets, 21, px, y + 7, i as u32);
                            Self::draw_kng(r, assets, 23, px, y + 1, i as u32);
                        }
                    }
                }
                _ => {
                    // Phase 1 (<=60%, 0x0894c..0x08ada)
                    let step = (self.frame_cnt / 3) as usize;
                    let b = step % 3;
                    let yc = y + K_P1_BODY[b];
                    Self::draw_kng(r, assets, 0, x, yc, 0);
                    if b == 2 {
                        Self::draw_kng(r, assets, 1, x, yc, 0);
                    }
                    for i in 0..2 {
                        let px = x + i * w;
                        let k = (step + 3 * (i as usize)) % 6;
                        Self::draw_kng(r, assets, 15, px, yc + K_ARM0[k], i as u32);
                        let ear = if k == 2 || k == 5 { 25 } else { 24 };
                        Self::draw_kng(r, assets, ear, px, yc, i as u32);
                        Self::draw_kng(r, assets, 16, px, yc + K_ARM1[k], i as u32);
                        Self::draw_kng(r, assets, 17, px, yc + K_HAND[k], i as u32);
                        Self::draw_kng(r, assets, 20, px, yc + K_HIP[k], i as u32);
                        if k == 2 {
                            Self::draw_kng(r, assets, 22, px, yc + K_LEG1[2], i as u32);
                        } else {
                            Self::draw_kng(r, assets, 21, px, yc + K_LEG1[k], i as u32);
                            Self::draw_kng(r, assets, 23, px, yc + K_FOOT[k], i as u32);
                        }
                    }
                }
            },
            1 => {
                // State 1 — Hit (0x08adc..0x08b0a)
                Self::draw_kng(r, assets, 5, x, y, 0);
                Self::draw_kng(r, assets, 20, x, y + 3, 0);
                Self::draw_kng(r, assets, 21, x, y + 1, 0);
                Self::draw_kng(r, assets, 23, x, y + 3, 0);
            }
            2..=4 => {
                // States 2/3 (0x08b0c..0x08d54) and 4 (0x08d56..0x08f96)
                let t = if self.n_state == 4 {
                    (((self.frame_cnt - 1).max(0) / 3) % 4) + 2
                } else {
                    (self.frame_cnt - 1).max(0) / 3
                };
                let b = (t as usize) % 3;
                let yc = y + K_ATK_BODY[b];
                Self::draw_kng(r, assets, 0, x, yc, 0);
                match t {
                    0 => {
                        Self::draw_kng(r, assets, 7, x, yc, 0);
                        Self::draw_kng(r, assets, 8, x, yc, 0);
                    }
                    1 => {
                        Self::draw_kng(r, assets, 7, x, yc, 0);
                    }
                    2 => {
                        Self::draw_kng(r, assets, 9, x, yc, 0);
                        Self::draw_kng(r, assets, 10, x, yc, 0);
                        Self::draw_kng(r, assets, 11, x, yc, 0);
                    }
                    3 | 5 => {
                        Self::draw_kng(r, assets, 9, x, yc, 0);
                        Self::draw_kng(r, assets, 10, x, yc, 0);
                    }
                    4 => {
                        Self::draw_kng(r, assets, 9, x, yc, 0);
                        Self::draw_kng(r, assets, 10, x, yc, 0);
                        Self::draw_kng(r, assets, 14, x, yc, 0);
                    }
                    _ => {}
                }
                for i in 0..2 {
                    let px = x + i * w;
                    match t {
                        0 | 1 => {
                            Self::draw_kng(r, assets, 19, px, yc, i as u32);
                        }
                        2 | 4 => {
                            let giant_fist =
                                self.n_state == 3 && ((t == 2 && i == 0) || (t == 4 && i == 1));
                            if giant_fist {
                                Self::draw_kng(r, assets, 26, px, yc, i as u32);
                            } else {
                                Self::draw_kng(r, assets, 15, px, yc - 14, i as u32);
                                Self::draw_kng(r, assets, 16, px, yc - 16, i as u32);
                                Self::draw_kng(r, assets, 17, px, yc - 27, i as u32);
                            }
                            if t == 4 {
                                // Exact binary passes flip = i + 2 (no-op in DrawImageFlip 0x04634)
                                Self::draw_kng(r, assets, 14, px, yc - 27, (i + 2) as u32);
                            }
                        }
                        3 | 5 => {
                            Self::draw_kng(r, assets, 15, px, yc, i as u32);
                            Self::draw_kng(r, assets, 16, px, yc, i as u32);
                            Self::draw_kng(r, assets, 17, px, yc, i as u32);
                            if t == 3 {
                                Self::draw_kng(r, assets, 13, px, yc - 27, (i + 2) as u32);
                            }
                        }
                        _ => {}
                    }
                    if b == 2 {
                        Self::draw_kng(r, assets, 20, px, yc - 24, i as u32);
                        Self::draw_kng(r, assets, 22, px, yc + 2, i as u32);
                    } else {
                        Self::draw_kng(r, assets, 20, px, yc + 3, i as u32);
                        Self::draw_kng(r, assets, 23, px, yc + 3, i as u32);
                        Self::draw_kng(r, assets, 21, px, yc + 1, i as u32);
                    }
                }
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------------------
    // C. Stage 9 — Space Invader Mecha (`0x09874`)
    // -------------------------------------------------------------------------
    fn draw_inv_h(r: &mut Renderer, assets: &mut AssetBank, idx: usize, x: i32, y: i32) {
        if let Some(&va) = assets.boss_invader_heads.get(idx) {
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite(spr, x, y);
            }
        }
    }

    fn draw_inv_p(
        r: &mut Renderer,
        assets: &mut AssetBank,
        idx: usize,
        x: i32,
        y: i32,
        flip: u32,
        blend: BlendMode,
    ) {
        if let Some(&va) = assets.boss_invader_parts.get(idx) {
            if let Some(spr) = assets.sprite(va) {
                r.draw_image_ex(spr, x, y, flip, blend, false);
            }
        }
    }

    fn render_invader(
        &self,
        r: &mut Renderer,
        assets: &mut AssetBank,
        phase: i32,
        sub_state: i32,
        global_frame: i32,
    ) {
        const I_HEAD: [i32; 3] = [0, 2, -2];
        const I_SHLD: [i32; 3] = [0, -1, 1];
        const I_TORS: [i32; 3] = [0, -2, 3];
        const I_LOW: [i32; 3] = [0, 2, -1];
        const I_PELV: [i32; 3] = [0, -2, 4];
        const I_UARM: [i32; 3] = [0, -4, -2];
        const I_FARM: [i32; 3] = [0, -7, 2];

        let (x, y) = (self.x, self.y);

        match self.n_state {
            0 => {
                // 12-frame entry fade (0x0989a..0x098fa)
                if sub_state != 2 && self.frame_cnt < 12 {
                    let p = self.frame_cnt >> 2;
                    for i in 0..2 {
                        let px = HALF_W - i;
                        match p {
                            0 => {
                                Self::draw_inv_p(r, assets, 23, px, 0, i as u32, BlendMode::Opaque)
                            }
                            1 => Self::draw_inv_p(
                                r,
                                assets,
                                23,
                                px,
                                0,
                                i as u32,
                                BlendMode::Src75Dst25,
                            ),
                            _ => Self::draw_inv_p(
                                r,
                                assets,
                                22,
                                px,
                                0,
                                i as u32,
                                BlendMode::Src75Dst25,
                            ),
                        }
                    }
                    return;
                }

                // Main Idle (0x098fc..0x09c02)
                let f = ((self.frame_cnt >> 2) % 3) as usize;
                for i in 0..2 {
                    let px = x - i;
                    let fl = i as u32;
                    Self::draw_inv_p(r, assets, 6, px, y + I_SHLD[f], fl, BlendMode::Opaque);
                    match phase {
                        3 => {
                            Self::draw_inv_p(r, assets, 9, px, y + I_SHLD[f], fl, BlendMode::Opaque)
                        }
                        2 => {
                            Self::draw_inv_p(r, assets, 8, px, y + I_SHLD[f], fl, BlendMode::Opaque)
                        }
                        _ => {
                            if f == 1 {
                                Self::draw_inv_p(r, assets, 7, px, y - 1, fl, BlendMode::Opaque);
                            }
                        }
                    }
                    Self::draw_inv_p(r, assets, 3, px, y + I_TORS[f], fl, BlendMode::Opaque);
                    Self::draw_inv_p(r, assets, 18 + f, px, y + I_TORS[f], fl, BlendMode::Opaque);
                    Self::draw_inv_p(r, assets, 10, px, y + I_LOW[f], fl, BlendMode::Opaque);
                    Self::draw_inv_p(r, assets, 16, px, y + I_PELV[f], fl, BlendMode::Opaque);
                    Self::draw_inv_p(r, assets, 15, px, y + I_PELV[f], fl, BlendMode::Opaque);
                    Self::draw_inv_p(r, assets, 11, px, y + I_UARM[f], fl, BlendMode::Opaque);
                    if phase == 3 {
                        Self::draw_inv_p(r, assets, 14, px, y + I_FARM[f], fl, BlendMode::Opaque);
                    } else {
                        Self::draw_inv_p(r, assets, 12, px, y + I_FARM[f], fl, BlendMode::Opaque);
                        Self::draw_inv_p(r, assets, 13, px, y + I_FARM[f], fl, BlendMode::Opaque);
                    }
                }
                // Center chest core
                match phase {
                    3 => Self::draw_inv_p(r, assets, 5, x, y + I_TORS[f], 0, BlendMode::Opaque),
                    2 => Self::draw_inv_p(r, assets, 4, x, y + I_TORS[f], 0, BlendMode::Opaque),
                    _ => {}
                }
                // Center head + 3 rotating forehead LEDs
                match phase {
                    3 => Self::draw_inv_h(r, assets, 2, x, y + I_HEAD[f]),
                    2 => Self::draw_inv_h(r, assets, 1, x, y + I_HEAD[f]),
                    _ => {
                        Self::draw_inv_h(r, assets, 0, x, y + I_HEAD[f]);
                        for j in 0..3 {
                            let led = 3 + (((global_frame.max(0) + j) as usize) % 8);
                            Self::draw_inv_h(r, assets, led, x, y + I_HEAD[f]);
                        }
                    }
                }
                // Collar
                for i in 0..2 {
                    Self::draw_inv_p(r, assets, f, x - i, y, i as u32, BlendMode::Opaque);
                }
                // Green Equalizer Bars (0x09bb6..0x09c00): 10x2 px bars stacked every 3 px
                let green = r.pack_rgb(0, 255, 0);
                let count = 3 * (f as i32) + 4;
                for j in 0..count {
                    let by = y - 3 * j + I_LOW[f];
                    r.fill_rect(x - 5, by - 276, 10, 2, green);
                }
            }
            1 => {
                // State 1 — Hit (0x09c04..0x09c1e)
                if self.sub_var2 == 0 {
                    Self::draw_inv_p(r, assets, 17, x, y, 0, BlendMode::Opaque);
                } else {
                    Self::draw_inv_p(r, assets, 32, x, 0, 0, BlendMode::Opaque);
                }
            }
            2 => {
                // State 2 — Windup / Mecha Zoom-In (0x09c20..0x09d08)
                let s = (self.frame_cnt >> 2) & 7;
                if matches!(s, 1..=3) {
                    for i in 0..2 {
                        Self::draw_inv_p(r, assets, 22, HALF_W - i, 0, i as u32, BlendMode::Opaque);
                    }
                } else if !assets.tunnel_bgs.is_empty() {
                    let bg_idx = ((global_frame.max(0) / 3) as usize) % assets.tunnel_bgs.len();
                    let va = assets.tunnel_bgs[bg_idx];
                    if let Some(spr) = assets.sprite(va) {
                        r.draw_sprite(spr, 0, 0);
                    }
                }
                for i in 0..2 {
                    let px = HALF_W - i;
                    let fl = i as u32;
                    match s {
                        0 => Self::draw_inv_p(r, assets, 21, x - i, y, fl, BlendMode::Opaque),
                        1 => {}
                        2 => Self::draw_inv_p(r, assets, 23, px, 0, fl, BlendMode::Src75Dst25),
                        3 => Self::draw_inv_p(r, assets, 23, px, 0, fl, BlendMode::Opaque),
                        4 => Self::draw_inv_p(r, assets, 24, px, 0, fl, BlendMode::Opaque),
                        5 => Self::draw_inv_p(r, assets, 25, px, 0, fl, BlendMode::Opaque),
                        6 => {
                            Self::draw_inv_p(r, assets, 26, px, 0, fl, BlendMode::Opaque);
                            Self::draw_inv_p(r, assets, 28, px, 0, fl, BlendMode::Opaque);
                        }
                        _ => {
                            Self::draw_inv_p(r, assets, 27, px, 0, fl, BlendMode::Opaque);
                            Self::draw_inv_p(r, assets, 29, px, 0, fl, BlendMode::Opaque);
                            Self::draw_inv_p(r, assets, 30, px, 0, fl, BlendMode::Opaque);
                        }
                    }
                }
            }
            3 | 4 => {
                // States 3 & 4 (0x09d0a..0x09d84)
                let f = ((self.frame_cnt >> 2) & 1) as usize;
                for i in 0..2 {
                    let px = HALF_W - i;
                    Self::draw_inv_p(r, assets, 26 + f, px, 0, i as u32, BlendMode::Opaque);
                    Self::draw_inv_p(r, assets, 31, px, f as i32, i as u32, BlendMode::Opaque);
                }
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------------------
    // D. Stage 10 — Prince Shutter Medusa (`0x09dd4` + `0x09d86`)
    // -------------------------------------------------------------------------
    fn draw_sht(r: &mut Renderer, assets: &mut AssetBank, idx: usize, x: i32, y: i32, flip: u32) {
        if let Some(&va) = assets.boss_shutter_parts.get(idx) {
            if let Some(spr) = assets.sprite(va) {
                r.draw_sprite_flip(spr, x, y, flip);
            }
        }
    }

    /// Exact `0x09d86`: 3 concentric impact circles (`r = 24 + 2*c_idx + {0, 1, 2}`).
    pub fn draw_shutter_impact_rings(r: &mut Renderer, cx: i32, cy: i32, c_idx: i32) {
        let (cr, cg, cb) = match c_idx {
            0 => (255, 0, 0),
            1 => (255, 156, 0),
            _ => (248, 240, 19),
        };
        let col = r.pack_rgb(cr, cg, cb);
        let base_r = 24 + 2 * c_idx;
        for dr in 0..3 {
            r.draw_ellipse(cx, cy, base_r + dr, base_r + dr, col);
        }
    }

    fn render_shutter(&self, r: &mut Renderer, assets: &mut AssetBank, phase: i32) {
        const S_HEAD12: [i32; 3] = [0, -10, -3];
        const S_ARM2Y: [i32; 3] = [7, -6, 0];
        const S_ARM2X: [i32; 3] = [3, -3, 0];
        const S_BODY2Y: [i32; 3] = [0, 1, 6];
        const S_BODY3I: [usize; 3] = [0, 2, 1];
        const S_HEAD3Y: [i32; 3] = [-6, -10, -1];
        const S_BODY3Y: [i32; 3] = [0, 0, 4];
        const S_WING3Y: [i32; 3] = [-4, -8, 1];

        let (x, y) = (self.x, self.y);
        let step = (self.frame_cnt >> 2) as usize;

        match self.n_state {
            0 => match phase {
                3 => {
                    let f = step % 3;
                    Self::draw_sht(r, assets, S_BODY3I[f], x, y + S_BODY3Y[f], 0);
                    for i in 0..2 {
                        Self::draw_sht(r, assets, 12 + f, x - i, y, i as u32);
                    }
                    Self::draw_sht(r, assets, 5, x, y + S_HEAD3Y[f], 0);
                    let wing = if f == 0 { 6 } else { 7 };
                    for i in 0..2 {
                        Self::draw_sht(r, assets, wing, x - i, y + 8 + S_WING3Y[f], i as u32);
                    }
                }
                2 => {
                    let f = step % 3;
                    Self::draw_sht(r, assets, f.min(1), x, y + S_BODY2Y[f], 0);
                    Self::draw_sht(r, assets, 4, x, y + S_HEAD12[f], 0);
                    let wing = if f == 1 { 6 } else { 7 };
                    let dx = S_ARM2X[f];
                    for i in 0..2 {
                        Self::draw_sht(r, assets, wing, x - i, y + S_HEAD12[f], i as u32);
                        let ax = (x - i) + if i == 0 { -dx } else { dx };
                        Self::draw_sht(r, assets, 11, ax, y + S_ARM2Y[f], i as u32);
                    }
                }
                _ => {
                    let f = step % 3;
                    Self::draw_sht(r, assets, f, x, y, 0);
                    Self::draw_sht(r, assets, 3, x, y + S_HEAD12[f], 0);
                    let wing = if f == 1 { 6 } else { 7 };
                    for i in 0..2 {
                        Self::draw_sht(r, assets, wing, x - i, y + S_HEAD12[f], i as u32);
                        Self::draw_sht(r, assets, 8 + f, x - i, y, i as u32);
                    }
                }
            },
            1 => {
                Self::draw_sht(r, assets, 15, x, y, 0);
            }
            2 => {
                let f = step % 7;
                if f < 4 {
                    Self::draw_sht(r, assets, 16 + (f % 2), x, y, 0);
                    let sub = if self.attack_pattern < 2 {
                        25 + f
                    } else {
                        21 + f
                    };
                    Self::draw_sht(r, assets, sub, x, y, 0);
                } else {
                    for i in 0..2 {
                        Self::draw_sht(r, assets, 14 + f, x - i, y, i as u32);
                    }
                    if self.attack_pattern < 2 {
                        if f == 4 {
                            for i in 0..2 {
                                Self::draw_sht(r, assets, 33, x - i, y, i as u32);
                            }
                        }
                    } else {
                        // Exact vertical cyan laser beam (0x0a082 / 0x0a26a)
                        let (spr29_h, spr29_ay) = assets
                            .boss_shutter_parts
                            .get(29)
                            .copied()
                            .and_then(|va| assets.sprite(va))
                            .map(|s| (s.height as i32, s.anchor_y as i32))
                            .unwrap_or((52, 271));
                        let y0 = y - spr29_ay + spr29_h / 2;
                        let y1 = (3 * SCREEN_HEIGHT as i32) / 4; // 300
                        let c_core = r.pack_rgb(156, 255, 216);
                        let c_mid = r.pack_rgb(2, 206, 209);
                        let c_out = r.pack_rgb(1, 173, 207);
                        if f == 5 {
                            r.draw_vline(x, y0, y1, c_core);
                            r.draw_vline(x - 1, y0, y1, c_mid);
                            r.draw_vline(x + 1, y0, y1, c_mid);
                        } else if f == 6 {
                            for dx in -1..=1 {
                                r.draw_vline(x + dx, y0, y1, c_core);
                            }
                            r.draw_vline(x - 2, y0, y1, c_mid);
                            r.draw_vline(x + 2, y0, y1, c_mid);
                            r.draw_vline(x - 3, y0, y1, c_out);
                            r.draw_vline(x + 3, y0, y1, c_out);
                        }
                        Self::draw_sht(r, assets, 29 + (f % 4), x, y, 0);
                        if f == 5 || f == 6 {
                            let li = f - 5;
                            if let Some(&va) = assets.shutter_lasers.get(li) {
                                if let Some(spr) = assets.sprite(va) {
                                    r.draw_sprite(spr, x, y1);
                                }
                            }
                            Self::draw_shutter_impact_rings(r, x, y1, li as i32);
                        }
                    }
                }
            }
            3 | 4 => {
                let f = step % 10;
                for i in 0..2 {
                    Self::draw_sht(r, assets, 18 + (f % 3), x - i, y, i as u32);
                }
                Self::draw_sht(r, assets, 29 + (f % 4), x, y, 0);
            }
            _ => {}
        }
    }
}
