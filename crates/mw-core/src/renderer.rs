//! Exact 1:1 `240x400` RGB565 software framebuffer renderer matching `0x031a8` & `0x03994`.

use mw_pxo::sprite::{rgb888_to_rgb565_with_brightness, Sprite};
use mw_pxo::{SCREEN_HEIGHT, SCREEN_WIDTH};

#[derive(Debug, Clone, Copy)]
pub struct ClipRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

pub struct Renderer {
    pub fb: Vec<u16>,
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
            brightness: 3,
            clip: ClipRect {
                x0: 0,
                y0: 0,
                x1: SCREEN_WIDTH as i32,
                y1: SCREEN_HEIGHT as i32,
            },
        }
    }

    pub fn set_brightness(&mut self, b: i32) {
        self.brightness = b.clamp(0, 6);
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

    pub fn draw_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u16) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, color);
        self.fill_rect(x, y + h - 1, w, 1, color);
        self.fill_rect(x, y, 1, h, color);
        self.fill_rect(x + w - 1, y, 1, h, color);
    }

    /// Draw a filled circle (used for the exact white arrival glow flash behind landing Tuneys).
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

    /// Draw a filled ellipse (used for the original concentric stage ovals on menus).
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

    /// Draw a 1px or 2px anti-gap circle outline (used for approach rings around flying Tuneys).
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

    /// Blit a decoded Com2uS `Sprite` at `(x, y)` applying its exact anchor hotspot,
    /// brightness-adjusted palette, clipping, and transparency key (`0x031a8`).
    pub fn draw_sprite(&mut self, spr: &Sprite, x: i32, y: i32) {
        self.draw_sprite_ex(spr, x, y, false);
    }

    /// Blit a decoded Com2uS `Sprite` at `(x, y)` with optional horizontal mirroring
    /// matching `0x04634` -> `0x03e04` (`dst_x0 = x - (sw - anchor_x) + 1` when `flip_x`).
    pub fn draw_sprite_ex(&mut self, spr: &Sprite, x: i32, y: i32, flip_x: bool) {
        let sw = spr.width as i32;
        let sh = spr.height as i32;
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

        let pal = spr.rgb565_palette(self.brightness);
        let pal_len = pal.len();
        let trans = spr.transparent_index;
        let src_x_off = (cx0 - dst_x0) as usize;
        let src_y_off = (cy0 - dst_y0) as usize;
        let blit_w = (cx1 - cx0) as usize;
        let blit_h = (cy1 - cy0) as usize;
        let spr_w = spr.width as usize;

        if !flip_x {
            for row in 0..blit_h {
                let sy = (src_y_off + row) * spr_w + src_x_off;
                let dy = ((cy0 as usize) + row) * SCREEN_WIDTH + (cx0 as usize);
                let src_row = &spr.pixels[sy..sy + blit_w];
                let dst_row = &mut self.fb[dy..dy + blit_w];

                if let Some(t) = trans {
                    for i in 0..blit_w {
                        let idx = src_row[i];
                        if idx != t && (idx as usize) < pal_len {
                            dst_row[i] = pal[idx as usize];
                        }
                    }
                } else {
                    for i in 0..blit_w {
                        let idx = src_row[i] as usize;
                        if idx < pal_len {
                            dst_row[i] = pal[idx];
                        }
                    }
                }
            }
        } else {
            for row in 0..blit_h {
                let sy_row = (src_y_off + row) * spr_w;
                let dy = ((cy0 as usize) + row) * SCREEN_WIDTH + (cx0 as usize);
                let src_line = &spr.pixels[sy_row..sy_row + spr_w];
                let dst_row = &mut self.fb[dy..dy + blit_w];

                if let Some(t) = trans {
                    for i in 0..blit_w {
                        let sx = spr_w - 1 - (src_x_off + i);
                        let idx = src_line[sx];
                        if idx != t && (idx as usize) < pal_len {
                            dst_row[i] = pal[idx as usize];
                        }
                    }
                } else {
                    for i in 0..blit_w {
                        let sx = spr_w - 1 - (src_x_off + i);
                        let idx = src_line[sx] as usize;
                        if idx < pal_len {
                            dst_row[i] = pal[idx];
                        }
                    }
                }
            }
        }
    }

    /// Minimal built-in 5x7 crisp bitmap font for song labels, sync HUD, and judgments.
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, color: u16, scale: i32) {
        let mut cx = x;
        for ch in text.bytes() {
            let glyph = glyph_5x7(ch);
            for (row, &bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if (bits & (1 << (4 - col))) != 0 {
                        self.fill_rect(
                            cx + (col as i32) * scale,
                            y + (row as i32) * scale,
                            scale,
                            scale,
                            color,
                        );
                    }
                }
            }
            cx += 6 * scale;
        }
    }

    pub fn draw_text_centered(&mut self, cx: i32, y: i32, text: &str, color: u16, scale: i32) {
        let w = (text.len() as i32) * 6 * scale - scale;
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
        for (ox, oy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            self.draw_text_centered(cx + ox, y + oy, text, outline, scale);
        }
        self.draw_text_centered(cx, y, text, fg, scale);
    }

    /// Convert the internal `240x400` RGB565 framebuffer into `0x00RRGGBB` pixels
    /// scaled by `scale` directly into a `softbuffer` surface buffer.
    pub fn present_xrgb8888(&self, dst: &mut [u32], scale: usize) {
        let dst_w = SCREEN_WIDTH * scale;
        for y in 0..SCREEN_HEIGHT {
            let src_row = &self.fb[y * SCREEN_WIDTH..(y + 1) * SCREEN_WIDTH];
            let dst_y0 = y * scale;
            // Write first scaled scanline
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
            // Duplicate scanline vertically for scale > 1
            for sy in 1..scale {
                let src_start = dst_y0 * dst_w;
                let dst_start = (dst_y0 + sy) * dst_w;
                dst.copy_within(src_start..src_start + dst_w, dst_start);
            }
        }
    }
}

fn glyph_5x7(ch: u8) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        b'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        b'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        b'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        b'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        b'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        b'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        b'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        b'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        b'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        b'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        b'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        b'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        b'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        b'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        b'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        b'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        b'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        b'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        b'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        b'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        b'0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        b'1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        b'3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        b'4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        b'5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        b'6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        b'7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        b'8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        b'9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        b'-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        b'+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        b':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        b'!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        b'/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x06],
        b'\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        b'(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        b')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        b'<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        b'>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        _ => [0x00; 7],
    }
}
