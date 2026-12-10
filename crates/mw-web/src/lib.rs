//! WebAssembly frontend for Music World: canvas rendering + WebAudio, BYO PXO/SF2
//! via browser drag-and-drop. The engine (`mw-core`) and parser (`mw-pxo`) are
//! OS-free; this crate only adds the browser glue.

mod audio_web;

use audio_web::WebAudio;
use mw_core::{MusicWorldGame, Renderer, SaveData, TouchAction, SCREEN_HEIGHT, SCREEN_WIDTH};
use mw_pxo::PxoFile;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, ImageData};

#[wasm_bindgen]
pub struct MusicWorldWeb {
    game: MusicWorldGame,
    renderer: Renderer,
    audio: WebAudio,
    ctx: CanvasRenderingContext2d,
    rgba: Vec<u8>,
}

#[wasm_bindgen]
impl MusicWorldWeb {
    #[wasm_bindgen(constructor)]
    pub fn new(
        pxo_bytes: &[u8],
        sf2_bytes: &[u8],
        canvas: HtmlCanvasElement,
    ) -> Result<MusicWorldWeb, JsValue> {
        let pxo = PxoFile::from_bytes(pxo_bytes)
            .map_err(|e| JsValue::from_str(&format!("PXO parse failed: {e}")))?;
        let sf2 = if sf2_bytes.is_empty() {
            None
        } else {
            Some(sf2_bytes)
        };
        let audio = WebAudio::new(&pxo, sf2).map_err(|e| JsValue::from_str(&e))?;
        let game = MusicWorldGame::new(pxo)
            .map_err(|e| JsValue::from_str(&format!("game init failed: {e}")))?;
        let renderer = Renderer::new();

        canvas.set_width(SCREEN_WIDTH as u32);
        canvas.set_height(SCREEN_HEIGHT as u32);
        let ctx = canvas
            .get_context("2d")
            .map_err(|e| JsValue::from_str(&format!("2d context: {e:?}")))?
            .ok_or_else(|| JsValue::from_str("no 2d context"))?
            .dyn_into::<CanvasRenderingContext2d>()
            .map_err(|_| JsValue::from_str("not a 2d context"))?;
        ctx.set_image_smoothing_enabled(false);

        Ok(Self {
            game,
            renderer,
            audio,
            ctx,
            rgba: vec![0u8; SCREEN_WIDTH * SCREEN_HEIGHT * 4],
        })
    }

    /// Advance one display frame: step the game, drain audio, render to canvas.
    pub fn tick(&mut self, dt_ms: f64) {
        self.audio.resume_context();
        let clock = self.audio.bgm_time_ms();
        self.game.update(dt_ms.min(100.0), clock);
        self.flush_audio();
        self.audio.pump();
        self.game.render(&mut self.renderer);
        self.present();
    }

    pub fn pointer_down(&mut self, x: i32, y: i32) {
        self.game.on_touch(TouchAction::Down, x, y);
        self.flush_audio();
    }
    pub fn pointer_move(&mut self, x: i32, y: i32) {
        self.game.on_touch(TouchAction::Move, x, y);
        self.flush_audio();
    }
    pub fn pointer_up(&mut self, x: i32, y: i32) {
        self.game.on_touch(TouchAction::Up, x, y);
        self.flush_audio();
    }
    pub fn dj_lane(&mut self, lane: usize) {
        self.game.on_dj_lane_key(lane);
        self.flush_audio();
    }
    pub fn toggle_pause(&mut self) {
        self.game.toggle_pause();
        self.flush_audio();
    }
    pub fn set_volume(&mut self, v: u8) {
        self.game.set_volume(v);
        self.flush_audio();
    }
    pub fn volume(&self) -> u8 {
        self.game.volume
    }
    pub fn set_unlock_all(&mut self, unlock: bool) {
        self.game.set_unlock_all(unlock);
    }
    pub fn exit_requested(&self) -> bool {
        self.game.exit_requested
    }
    pub fn state_name(&self) -> String {
        format!("{:?}", self.game.state)
    }
    pub fn has_soundfont(&self) -> bool {
        self.audio.has_soundfont
    }
    pub fn save_bytes(&self) -> Vec<u8> {
        self.game.save.to_bytes().to_vec()
    }
    pub fn load_save(&mut self, bytes: &[u8]) {
        if bytes.len() == 4096 {
            self.game.save = SaveData::from_bytes(bytes);
        }
    }

    fn flush_audio(&mut self) {
        for cmd in self.game.drain_audio_commands() {
            self.audio.handle_command(cmd);
        }
    }

    fn present(&mut self) {
        let fb = &self.renderer.fb;
        for (i, &px) in fb.iter().enumerate() {
            let r5 = ((px >> 11) & 0x1F) as u8;
            let g6 = ((px >> 5) & 0x3F) as u8;
            let b5 = (px & 0x1F) as u8;
            let o = i * 4;
            self.rgba[o] = (r5 << 3) | (r5 >> 2);
            self.rgba[o + 1] = (g6 << 2) | (g6 >> 4);
            self.rgba[o + 2] = (b5 << 3) | (b5 >> 2);
            self.rgba[o + 3] = 255;
        }
        if let Ok(img) = ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(&self.rgba),
            SCREEN_WIDTH as u32,
            SCREEN_HEIGHT as u32,
        ) {
            let _ = self.ctx.put_image_data(&img, 0.0, 0.0);
        }
    }
}

/// Result of importing a phone firmware package in the browser.
#[wasm_bindgen]
pub struct FirmwareImport {
    ready: bool,
    report: String,
    pxo: Vec<u8>,
}

#[wasm_bindgen]
impl FirmwareImport {
    /// True if the game was extracted and passed validation.
    #[wasm_bindgen(getter)]
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Staged report (model, versions, PASS/WARN/FAIL per stage) for display or a GitHub issue.
    #[wasm_bindgen(getter)]
    pub fn report(&self) -> String {
        self.report.clone()
    }

    /// The extracted `MusicWorld.pxo` (empty if not ready).
    pub fn pxo(&self) -> Vec<u8> {
        self.pxo.clone()
    }
}

/// Import Music World from the files of a phone firmware package (e.g. `MPEH.fls` and the CUST
/// `.dfat`), given as an array of `Uint8Array`s. Files are recognised by content. Music is not
/// rendered here (the phone synth is too slow to run in a browser tab); use FLAC or a SoundFont.
#[wasm_bindgen]
pub fn import_firmware(files: js_sys::Array) -> FirmwareImport {
    let bufs: Vec<Vec<u8>> = files
        .iter()
        .map(|v| js_sys::Uint8Array::new(&v).to_vec())
        .collect();
    let refs: Vec<(&str, &[u8])> = bufs.iter().map(|b| ("", b.as_slice())).collect();
    let mut imp = mw_firmware::import(&refs);
    imp.push(
        mw_firmware::STAGE_MUSIC,
        mw_firmware::Status::Skipped,
        "not available in the browser; use FLAC recordings or a SoundFont",
    );
    FirmwareImport {
        ready: imp.game_ready(),
        report: imp.report(),
        pxo: imp.pxo.take().unwrap_or_default(),
    }
}
