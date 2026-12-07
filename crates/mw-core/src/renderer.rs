//! Exact 1:1 `240x400` RGB565 software framebuffer renderer matching `0x031a8`, `0x03e04`,
//! `0x04744`, `0x056a2`, `0x0675e` (`DrawImageEx`), `0x01800..0x01e98`, and `0x07d68`.

use mw_pxo::sprite::{rgb888_to_rgb565_with_brightness, Sprite};
use mw_pxo::{SCREEN_HEIGHT, SCREEN_WIDTH};

/// Runtime-extracted proportional system font (see `font.rs`).
#[path = "font.rs"]
pub mod font;

#[derive(Debug, Clone, Copy)]
pub struct ClipRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// Exact `DrawImageEx` (`0x0675e`) blend mode (`0..=6`) on RGB565 pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum BlendMode {
    Opaque = 0,
    Src75Dst25 = 1,
    Src50Dst50 = 2,
    Src25Dst75 = 3,
    InvertSrc = 4,
    Xor = 5,
    Lighten = 6,
}

impl BlendMode {
    pub const fn from_u32(v: u32) -> Self {
        match v {
            0 => Self::Opaque,
            1 => Self::Src75Dst25,
            2 => Self::Src50Dst50,
            3 => Self::Src25Dst75,
            4 => Self::InvertSrc,
            5 => Self::Xor,
            6 => Self::Lighten,
            _ => Self::Opaque,
        }
    }
}

/// Exact RGB565 bit-masked pixel blend matching `0x031a8` / `0x03164`.
#[inline(always)]
pub fn blend_rgb565(src: u16, dst: u16, mode: BlendMode) -> u16 {
    const MASK_50: u16 = 0x7BEF; // 01111_011111_01111
    const MASK_25: u16 = 0x39E7; // 00111_001111_00111
    match mode {
        BlendMode::Opaque => src,
        BlendMode::Src75Dst25 => {
            ((dst >> 2) & MASK_25) + ((src >> 1) & MASK_50) + ((src >> 2) & MASK_25)
        }
        BlendMode::Src50Dst50 => ((dst >> 1) & MASK_50) + ((src >> 1) & MASK_50),
        BlendMode::Src25Dst75 => {
            ((dst >> 1) & MASK_50) + ((dst >> 2) & MASK_25) + ((src >> 2) & MASK_25)
        }
        BlendMode::InvertSrc => !src,
        BlendMode::Xor => src ^ dst,
        BlendMode::Lighten => {
            (dst & 0xF800).max(src & 0xF800)
                | (dst & 0x07E0).max(src & 0x07E0)
                | (dst & 0x001F).max(src & 0x001F)
        }
    }
}

pub struct Renderer {
    pub fb: Vec<u16>,
    pub backbuf: Vec<u16>,
    pub brightness: i32, // 0..=6 (3 = normal)
    pub clip: ClipRect,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            fb: vec![0u16; SCREEN_WIDTH * SCREEN_HEIGHT],
            backbuf: vec![0u16; SCREEN_WIDTH * SCREEN_HEIGHT],
            brightness: 3,
            clip: ClipRect {
                x0: 0,
                y0: 0,
                x1: SCREEN_WIDTH as i32,
                y1: SCREEN_HEIGHT as i32,
            },
        }
    }

    /// `0x06dbc`: `CopyPrimaryToBackbuf` (`fb_backbuf <- fb_primary`).
    pub fn copy_primary_to_backbuf(&mut self) {
        self.backbuf.copy_from_slice(&self.fb);
    }

    /// `0x06dcc`: `CopyBackbufToPrimary` (`fb_primary <- fb_backbuf`).
    pub fn copy_backbuf_to_primary(&mut self) {
        self.fb.copy_from_slice(&self.backbuf);
    }

    pub fn set_brightness(&mut self, b: i32) {
        self.brightness = b.clamp(0, 6);
    }

    pub fn set_clip(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        self.clip = ClipRect {
            x0: x0.clamp(0, SCREEN_WIDTH as i32),
            y0: y0.clamp(0, SCREEN_HEIGHT as i32),
            x1: x1.clamp(0, SCREEN_WIDTH as i32),
            y1: y1.clamp(0, SCREEN_HEIGHT as i32),
        };
    }

    pub fn reset_clip(&mut self) {
        self.clip = ClipRect {
            x0: 0,
            y0: 0,
            x1: SCREEN_WIDTH as i32,
            y1: SCREEN_HEIGHT as i32,
        };
    }

    #[inline]
    pub fn pack_rgb(&self, r: u8, g: u8, b: u8) -> u16 {
        rgb888_to_rgb565_with_brightness(r, g, b, self.brightness)
    }

    pub fn clear_rgb(&mut self, r: u8, g: u8, b: u8) {
        let c = self.pack_rgb(r, g, b);
        self.fb.fill(c);
    }

    #[inline]
    pub fn put_pixel(&mut self, x: i32, y: i32, color: u16) {
        if x >= self.clip.x0 && x < self.clip.x1 && y >= self.clip.y0 && y < self.clip.y1 {
            self.fb[(y as usize) * SCREEN_WIDTH + (x as usize)] = color;
        }
    }

    /// `0x01800`: `DrawHLine(x0, x1, y)`.
    pub fn draw_hline(&mut self, x0: i32, x1: i32, y: i32, color: u16) {
        let (a, b) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
        self.fill_rect(a, y, (b - a).max(1), 1, color);
    }

    /// `0x01892`: `DrawVLine(x, y0, y1)`.
    pub fn draw_vline(&mut self, x: i32, y0: i32, y1: i32, color: u16) {
        let (a, b) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
        self.fill_rect(x, a, 1, (b - a).max(1), color);
    }

    /// Bresenham 1px line.
    pub fn draw_line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: u16) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.put_pixel(x0, y0, color);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    /// `0x07d68`: `DrawThickLine(x0, y0, x1, y1, thickness)` — draws `thickness` parallel
    /// diagonal strokes (used for Flowercula's white slash lines in State 4!).
    pub fn draw_thick_line(
        &mut self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        thickness: i32,
        color: u16,
    ) {
        let half = thickness / 2;
        for k in -half..=half {
            self.draw_line(x0 + k, y0, x1 + k, y1, color);
            self.draw_line(x0, y0 + k, x1, y1 + k, color);
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u16) {
        let x0 = x.max(self.clip.x0);
        let y0 = y.max(self.clip.y0);
        let x1 = (x + w).min(self.clip.x1);
        let y1 = (y + h).min(self.clip.y1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for py in y0..y1 {
            let row = (py as usize) * SCREEN_WIDTH;
            self.fb[row + (x0 as usize)..row + (x1 as usize)].fill(color);
        }
    }

    /// `0x01d5a`: `FillRoundRect(x0, y0, x1, y1, r)` (inclusive box `x0..x1`, `y0..y1`).
    pub fn fill_round_rect(&mut self, x0: i32, y0: i32, w: i32, h: i32, radius: i32, color: u16) {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = radius.min(w / 2).min(h / 2).max(0);
        if r == 0 {
            self.fill_rect(x0, y0, w, h, color);
            return;
        }
        // Center body
        self.fill_rect(x0, y0 + r, w, h - 2 * r, color);
        let r2 = r * r;
        for dy in 0..r {
            let cy_off = r - dy;
            let dx = ((r2 - cy_off * cy_off).max(0) as f32).sqrt() as i32;
            let inset = (r - dx).max(0);
            let span_w = (w - 2 * inset).max(0);
            self.fill_rect(x0 + inset, y0 + dy, span_w, 1, color);
            self.fill_rect(x0 + inset, y0 + h - 1 - dy, span_w, 1, color);
        }
    }

    pub fn draw_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u16) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, color);
        self.fill_rect(x, y + h - 1, w, 1, color);
        self.fill_rect(x, y, 1, h, color);
        self.fill_rect(x + w - 1, y, 1, h, color);
    }

    /// `0x01e98`: `FillCircle(cx, cy, r)` (white arrival glow flash behind landing Tuneys & Kongga/Invader FX).
    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, color: u16) {
        if radius <= 0 {
            return;
        }
        let r2 = radius * radius;
        for dy in -radius..=radius {
            let py = cy + dy;
            if py < self.clip.y0 || py >= self.clip.y1 {
                continue;
            }
            let rem = r2 - dy * dy;
            let dx = (rem as f32).sqrt() as i32;
            let x0 = (cx - dx).max(self.clip.x0);
            let x1 = (cx + dx + 1).min(self.clip.x1);
            if x0 < x1 {
                let row = (py as usize) * SCREEN_WIDTH;
                self.fb[row + (x0 as usize)..row + (x1 as usize)].fill(color);
            }
        }
    }

    pub fn fill_ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, color: u16) {
        if rx <= 0 || ry <= 0 {
            return;
        }
        let rxf = rx as f32;
        let ryf = ry as f32;
        for dy in -ry..=ry {
            let py = cy + dy;
            if py < self.clip.y0 || py >= self.clip.y1 {
                continue;
            }
            let ny = (dy as f32) / ryf;
            let rem = (1.0 - ny * ny).max(0.0);
            let dx = (rxf * rem.sqrt()) as i32;
            let x0 = (cx - dx).max(self.clip.x0);
            let x1 = (cx + dx + 1).min(self.clip.x1);
            if x0 < x1 {
                let row = (py as usize) * SCREEN_WIDTH;
                self.fb[row + (x0 as usize)..row + (x1 as usize)].fill(color);
            }
        }
    }

    /// `0x01e00`: `DrawEllipse(cx, cy, rx, ry)` outline (used by approach rings `0x0b552`,
    /// drag rings `0x0c98e`, and Shutter laser impact rings `0x09d86`).
    pub fn draw_ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, color: u16) {
        if rx <= 0 || ry <= 0 {
            return;
        }
        if rx == ry {
            self.draw_circle(cx, cy, rx, color);
            return;
        }
        let rx2 = (rx as i64) * (rx as i64);
        let ry2 = (ry as i64) * (ry as i64);
        let two_rx2 = 2 * rx2;
        let two_ry2 = 2 * ry2;
        let mut x: i64 = 0;
        let mut y: i64 = ry as i64;
        let mut px: i64 = 0;
        let mut py: i64 = two_rx2 * y;

        // Region 1
        let mut p = (ry2 as f64 - (rx2 as f64 * ry as f64) + (0.25 * rx2 as f64)).round() as i64;
        while px < py {
            self.put_pixel(cx + x as i32, cy + y as i32, color);
            self.put_pixel(cx - x as i32, cy + y as i32, color);
            self.put_pixel(cx + x as i32, cy - y as i32, color);
            self.put_pixel(cx - x as i32, cy - y as i32, color);
            x += 1;
            px += two_ry2;
            if p < 0 {
                p += ry2 + px;
            } else {
                y -= 1;
                py -= two_rx2;
                p += ry2 + px - py;
            }
        }
        // Region 2
        let mut p2 = (ry2 as f64 * (x as f64 + 0.5) * (x as f64 + 0.5)
            + rx2 as f64 * ((y - 1) as f64) * ((y - 1) as f64)
            - (rx2 * ry2) as f64)
            .round() as i64;
        while y >= 0 {
            self.put_pixel(cx + x as i32, cy + y as i32, color);
            self.put_pixel(cx - x as i32, cy + y as i32, color);
            self.put_pixel(cx + x as i32, cy - y as i32, color);
            self.put_pixel(cx - x as i32, cy - y as i32, color);
            y -= 1;
            py -= two_rx2;
            if p2 > 0 {
                p2 += rx2 - py;
            } else {
                x += 1;
                px += two_ry2;
                p2 += rx2 - py + px;
            }
        }
    }

    pub fn draw_circle(&mut self, cx: i32, cy: i32, radius: i32, color: u16) {
        if radius <= 0 {
            return;
        }
        let mut x = radius;
        let mut y = 0;
        let mut err = 1 - x;
        while x >= y {
            self.put_pixel(cx + x, cy + y, color);
            self.put_pixel(cx + y, cy + x, color);
            self.put_pixel(cx - y, cy + x, color);
            self.put_pixel(cx - x, cy + y, color);
            self.put_pixel(cx - x, cy - y, color);
            self.put_pixel(cx - y, cy - x, color);
            self.put_pixel(cx + y, cy - x, color);
            self.put_pixel(cx + x, cy - y, color);
            y += 1;
            if err < 0 {
                err += 2 * y + 1;
            } else {
                x -= 1;
                err += 2 * (y - x + 1);
            }
        }
    }

    /// `0x03d16`: `DrawImage(x, y, spr)`.
    pub fn draw_sprite(&mut self, spr: &Sprite, x: i32, y: i32) {
        self.draw_image_ex(spr, x, y, 0, BlendMode::Opaque, false);
    }

    /// `0x04634`: `DrawImageFlip(x, y, spr, flip)` — `flip=0` normal, `flip=1` FlipX,
    /// any other `flip` value (`>= 2`) is an exact binary no-op!
    pub fn draw_sprite_flip(&mut self, spr: &Sprite, x: i32, y: i32, flip: u32) {
        self.draw_image_ex(spr, x, y, flip, BlendMode::Opaque, false);
    }

    /// Convenience bool wrapper for `flip_x`.
    pub fn draw_sprite_ex(&mut self, spr: &Sprite, x: i32, y: i32, flip_x: bool) {
        self.draw_image_ex(spr, x, y, u32::from(flip_x), BlendMode::Opaque, false);
    }

    /// Exact `0x0675e`: `DrawImageEx(x, y, spr, flip, blend_mode, scale_2x)`.
    /// Matches `BlitNormal` (`0x031a8`), `BlitFlipX` (`0x03e04`),
    /// `BlitScale2x` (`0x056a2`), and `BlitFlipXScale2x` (`0x04744`) bit-for-bit!
    pub fn draw_image_ex(
        &mut self,
        spr: &Sprite,
        x: i32,
        y: i32,
        flip: u32,
        blend: BlendMode,
        scale_2x: bool,
    ) {
        // Exact 0x0680c..0x06812 / 0x046e2..0x046e8 check: only flip 0 or 1 draws!
        if flip > 1 {
            return;
        }
        let flip_x = flip == 1;
        let sw = spr.width as i32;
        let sh = spr.height as i32;
        if sw <= 0 || sh <= 0 {
            return;
        }

        let pal = spr.rgb565_palette(self.brightness);
        let pal_len = pal.len();
        let trans = spr.transparent_index;
        let spr_w = spr.width as usize;

        if !scale_2x {
            let dst_x0 = if flip_x {
                x - (sw - (spr.anchor_x as i32)) + 1
            } else {
                x - (spr.anchor_x as i32)
            };
            let dst_y0 = y - (spr.anchor_y as i32);

            let cx0 = dst_x0.max(self.clip.x0);
            let cy0 = dst_y0.max(self.clip.y0);
            let cx1 = (dst_x0 + sw).min(self.clip.x1);
            let cy1 = (dst_y0 + sh).min(self.clip.y1);
            if cx0 >= cx1 || cy0 >= cy1 {
                return;
            }

            let src_x_off = (cx0 - dst_x0) as usize;
            let src_y_off = (cy0 - dst_y0) as usize;
            let blit_w = (cx1 - cx0) as usize;
            let blit_h = (cy1 - cy0) as usize;

            for row in 0..blit_h {
                let sy_row = (src_y_off + row) * spr_w;
                let dy = ((cy0 as usize) + row) * SCREEN_WIDTH + (cx0 as usize);
                let src_line = &spr.pixels[sy_row..sy_row + spr_w];
                let dst_row = &mut self.fb[dy..dy + blit_w];

                if blend == BlendMode::Opaque {
                    if !flip_x {
                        if let Some(t) = trans {
                            for i in 0..blit_w {
                                let idx = src_line[src_x_off + i];
                                if idx != t && (idx as usize) < pal_len {
                                    dst_row[i] = pal[idx as usize];
                                }
                            }
                        } else {
                            for i in 0..blit_w {
                                let idx = src_line[src_x_off + i] as usize;
                                if idx < pal_len {
                                    dst_row[i] = pal[idx];
                                }
                            }
                        }
                    } else if let Some(t) = trans {
                        for i in 0..blit_w {
                            let idx = src_line[spr_w - 1 - (src_x_off + i)];
                            if idx != t && (idx as usize) < pal_len {
                                dst_row[i] = pal[idx as usize];
                            }
                        }
                    } else {
                        for i in 0..blit_w {
                            let idx = src_line[spr_w - 1 - (src_x_off + i)] as usize;
                            if idx < pal_len {
                                dst_row[i] = pal[idx];
                            }
                        }
                    }
                } else if !flip_x {
                    for i in 0..blit_w {
                        let idx = src_line[src_x_off + i];
                        if trans != Some(idx) && (idx as usize) < pal_len {
                            dst_row[i] = blend_rgb565(pal[idx as usize], dst_row[i], blend);
                        }
                    }
                } else {
                    for i in 0..blit_w {
                        let idx = src_line[spr_w - 1 - (src_x_off + i)];
                        if trans != Some(idx) && (idx as usize) < pal_len {
                            dst_row[i] = blend_rgb565(pal[idx as usize], dst_row[i], blend);
                        }
                    }
                }
            }
        } else {
            // Exact 2x scale blitters (0x056a2 BlitScale2x / 0x04744 BlitFlipXScale2x).
            // BlitScale2x subtracts anchor once before culling and 2*anchor again (total 3*anchor).
            let w2 = sw * 2;
            let h2 = sh * 2;
            let dst_x0 = if flip_x {
                x - (w2 - 2 * (spr.anchor_x as i32)) + 1
            } else {
                x - 3 * (spr.anchor_x as i32)
            };
            let dst_y0 = if flip_x {
                y - 2 * (spr.anchor_y as i32)
            } else {
                y - 3 * (spr.anchor_y as i32)
            };

            let cx0 = dst_x0.max(self.clip.x0);
            let cy0 = dst_y0.max(self.clip.y0);
            let cx1 = (dst_x0 + w2).min(self.clip.x1);
            let cy1 = (dst_y0 + h2).min(self.clip.y1);
            if cx0 >= cx1 || cy0 >= cy1 {
                return;
            }

            for py in cy0..cy1 {
                let sy = ((py - dst_y0) / 2) as usize;
                let src_line = &spr.pixels[sy * spr_w..(sy + 1) * spr_w];
                let dst_row = (py as usize) * SCREEN_WIDTH;
                for px in cx0..cx1 {
                    let sx_raw = ((px - dst_x0) / 2) as usize;
                    let sx = if flip_x { spr_w - 1 - sx_raw } else { sx_raw };
                    let idx = src_line[sx];
                    if trans != Some(idx) && (idx as usize) < pal_len {
                        let di = dst_row + (px as usize);
                        self.fb[di] = blend_rgb565(pal[idx as usize], self.fb[di], blend);
                    }
                }
            }
        }
    }

    /// Proportional system font (oracle layout `0x2E4A`, glyphs `0x1F3C`), loaded
    /// from the user's PXO. The 5x11 face is magnified `scale`x with nearest-neighbour
    /// blocks; advances follow the oracle's per-mode constant (6px at 1x, 12px at 2x).
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, color: u16, scale: i32) {
        self.draw_text_impl(x, y, text, color, scale, false);
    }

    pub fn draw_text_centered(&mut self, cx: i32, y: i32, text: &str, color: u16, scale: i32) {
        let s = scale.max(1);
        let adv = {
            let guard = font::lock();
            guard
                .as_ref()
                .map(|f| f.face(font::FontSize::Large).advance)
                .unwrap_or(6)
        };
        let w = (text.len() as i32) * adv * s;
        self.draw_text(cx - w / 2, y, text, color, scale);
    }

    pub fn draw_text_outlined(
        &mut self,
        cx: i32,
        y: i32,
        text: &str,
        fg: u16,
        outline: u16,
        scale: i32,
    ) {
        // Outlined labels use the oracle's smoothed (anti-aliased) stroke edges.
        for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            self.draw_text_centered_smooth(cx + ox, y + oy, text, outline, scale);
        }
        self.draw_text_centered_smooth(cx, y, text, fg, scale);
    }

    fn draw_text_centered_smooth(&mut self, cx: i32, y: i32, text: &str, color: u16, scale: i32) {
        let s = scale.max(1);
        let adv = {
            let guard = font::lock();
            guard
                .as_ref()
                .map(|f| f.face(font::FontSize::Large).advance)
                .unwrap_or(6)
        };
        let w = (text.len() as i32) * adv * s;
        self.draw_text_impl(cx - w / 2, y, text, color, scale, true);
    }

    fn draw_text_impl(&mut self, x: i32, y: i32, text: &str, color: u16, scale: i32, smooth: bool) {
        let guard = font::lock();
        let Some(fam) = guard.as_ref() else {
            return;
        };
        let face = fam.face(font::FontSize::Large);
        let s = scale.max(1);
        let mut cx = x;
        for ch in text.bytes() {
            self.draw_glyph(face, ch, cx, y, s, color, smooth);
            cx += face.advance * s;
        }
    }

    /// Alpha-blend `src` over the framebuffer pixel at `(x, y)` with 8-bit coverage.
    #[inline]
    fn blend_pixel_aa(&mut self, x: i32, y: i32, src: u16, a: u8) {
        if x < self.clip.x0 || x >= self.clip.x1 || y < self.clip.y0 || y >= self.clip.y1 {
            return;
        }
        let di = (y as usize) * SCREEN_WIDTH + (x as usize);
        if a == 255 {
            self.fb[di] = src;
            return;
        }
        let dst = self.fb[di];
        let af = a as u32;
        let inv = 255 - af;
        let sr = ((src >> 11) & 0x1F) as u32;
        let sg = ((src >> 5) & 0x3F) as u32;
        let sb = (src & 0x1F) as u32;
        let dr = ((dst >> 11) & 0x1F) as u32;
        let dg = ((dst >> 5) & 0x3F) as u32;
        let db = (dst & 0x1F) as u32;
        let r = (sr * af + dr * inv) / 255;
        let g = (sg * af + dg * inv) / 255;
        let b = (sb * af + db * inv) / 255;
        self.fb[di] = ((r << 11) | (g << 5) | b) as u16;
    }

    /// Render one glyph: solid ink plus (when `smooth`) half-coverage convex corners,
    /// blended over the background to reproduce the oracle's anti-aliased edges.
    #[allow(clippy::too_many_arguments)]
    fn draw_glyph(
        &mut self,
        face: &font::FontFace,
        ch: u8,
        x: i32,
        y: i32,
        s: i32,
        color: u16,
        smooth: bool,
    ) {
        let w = face.width as i32;
        let h = face.height as i32;
        let (gy0, gy1, gx0, gx1) = if smooth {
            (-1, h, -1, w)
        } else {
            (0, h - 1, 0, w - 1)
        };
        for gy in gy0..=gy1 {
            for gx in gx0..=gx1 {
                let a = glyph_coverage(face, ch, gx, gy, smooth);
                if a == 0 {
                    continue;
                }
                let px = x + gx * s;
                let py = y + gy * s;
                for dy in 0..s {
                    for dx in 0..s {
                        self.blend_pixel_aa(px + dx, py + dy, color, a);
                    }
                }
            }
        }
    }

    /// Convert the internal `240x400` RGB565 framebuffer into `0x00RRGGBB` pixels
    /// scaled by `scale` directly into a `softbuffer` surface buffer.
    pub fn present_xrgb8888(&self, dst: &mut [u32], scale: usize) {
        let dst_w = SCREEN_WIDTH * scale;
        for y in 0..SCREEN_HEIGHT {
            let src_row = &self.fb[y * SCREEN_WIDTH..(y + 1) * SCREEN_WIDTH];
            let dst_y0 = y * scale;
            let line0 = &mut dst[dst_y0 * dst_w..(dst_y0 + 1) * dst_w];
            for (x, &px) in src_row.iter().enumerate() {
                let r5 = ((px >> 11) & 0x1F) as u32;
                let g6 = ((px >> 5) & 0x3F) as u32;
                let b5 = (px & 0x1F) as u32;
                let r = (r5 << 3) | (r5 >> 2);
                let g = (g6 << 2) | (g6 >> 4);
                let b = (b5 << 3) | (b5 >> 2);
                let rgb = (r << 16) | (g << 8) | b;
                let dx = x * scale;
                for s in 0..scale {
                    line0[dx + s] = rgb;
                }
            }
            for sy in 1..scale {
                let src_start = dst_y0 * dst_w;
                let dst_start = (dst_y0 + sy) * dst_w;
                dst.copy_within(src_start..src_start + dst_w, dst_start);
            }
        }
    }
}

/// 8-bit coverage for a glyph sample: solid ink inside the mask; when `smooth`,
/// half coverage on convex corners (an L-pair of orthogonal ink neighbours) to
/// reproduce the oracle's anti-aliased stroke edges without closing 1px counters.
fn glyph_coverage(face: &font::FontFace, ch: u8, gx: i32, gy: i32, smooth: bool) -> u8 {
    if face.ink(ch, gx, gy) {
        return 255;
    }
    if !smooth {
        return 0;
    }
    let up = face.ink(ch, gx, gy - 1);
    let down = face.ink(ch, gx, gy + 1);
    let left = face.ink(ch, gx - 1, gy);
    let right = face.ink(ch, gx + 1, gy);
    if (up && left) || (up && right) || (down && left) || (down && right) {
        128
    } else {
        0
    }
}
