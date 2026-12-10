//! Native desktop frontend for the open-source Music World Rust rewrite.
//!
//! Bring your own compressed `MusicWorld.pxo` or `uncompressed.pxo` (and optionally
//! hardware-recorded `.flac` tracks via `--music-dir` or a General MIDI `.sf2` soundfont
//! via `--sf2`) by passing CLI flags or placing them in standard relative directories, or
//! import everything from your own phone firmware package with `--firmware <folder>`.

mod audio_backend;
mod firmware;

use audio_backend::AudioBackend;
use mw_core::{GameState, MusicWorldGame, Renderer, TouchAction, SCREEN_HEIGHT, SCREEN_WIDTH};
use mw_pxo::PxoFile;
use softbuffer::{Context, Surface};
use std::env;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

struct CliConfig {
    pxo_path: PathBuf,
    sf2_path: Option<PathBuf>,
    music_dir: Option<PathBuf>,
    sounds_dir: Option<PathBuf>,
    scale: usize,
    unlock_all: bool,
}

fn find_default_file(candidates: &[&str]) -> Option<PathBuf> {
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn find_default_dir(candidates: &[PathBuf]) -> Option<PathBuf> {
    for p in candidates {
        if p.is_dir() {
            return Some(p.clone());
        }
    }
    None
}

fn parse_args() -> CliConfig {
    let args: Vec<String> = env::args().collect();
    let mut pxo: Option<PathBuf> = None;
    let mut sf2: Option<PathBuf> = None;
    let mut music_dir: Option<PathBuf> = None;
    let mut midi_only = false;
    let mut scale: usize = 2;
    let mut unlock_all = false;
    let mut firmware: Option<PathBuf> = None;
    let mut firmware_sf2 = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--pxo" if i + 1 < args.len() => {
                pxo = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--sf2" if i + 1 < args.len() => {
                sf2 = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--music-dir" if i + 1 < args.len() => {
                music_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--midi-only" => {
                midi_only = true;
                i += 1;
            }
            "--scale" if i + 1 < args.len() => {
                if let Ok(s) = args[i + 1].parse::<usize>() {
                    scale = s.clamp(1, 4);
                }
                i += 2;
            }
            "--unlock-all" => {
                unlock_all = true;
                i += 1;
            }
            "--firmware" if i + 1 < args.len() => {
                firmware = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--firmware-sf2" => {
                firmware_sf2 = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    if let Some(dir) = firmware {
        match firmware::prepare(&dir, firmware_sf2, !midi_only) {
            Ok(fw) => {
                pxo = pxo.or(Some(fw.pxo));
                if !midi_only {
                    music_dir = music_dir.or(fw.music_dir);
                }
                sf2 = sf2.or(fw.sf2);
            }
            Err(e) => {
                eprintln!("Firmware import failed: {e}");
                std::process::exit(1);
            }
        }
    }

    let pxo_path = pxo.or_else(|| {
        find_default_file(&[
            "MusicWorld.pxo",
            "uncompressed.pxo",
            "assets/MusicWorld.pxo",
            "assets/uncompressed.pxo",
            "../Music-World/Music World/PXO/MusicWorld.pxo",
            "../Music-World/Music World/PXO/uncompressed.pxo",
        ])
    });

    let Some(pxo_path) = pxo_path else {
        eprintln!("Music World (Rust Rewrite) requires your own `MusicWorld.pxo` or `uncompressed.pxo` file.");
        eprintln!("Usage:");
        eprintln!("  mw-app --pxo <path/to/MusicWorld.pxo> [--music-dir <path/to/FLAC>] [--sf2 <path/to/soundfont.sf2>] [--midi-only] [--scale 1..4] [--unlock-all]");
        eprintln!("  mw-app --firmware <folder with your phone's MPEH.fls and CUST .dfat> [--firmware-sf2]");
        std::process::exit(1);
    };

    let sf2_path = sf2.or_else(|| {
        find_default_file(&[
            "LG GS290 Soundfont.sf2",
            "assets/LG GS290 Soundfont.sf2",
            "../Music-World/Music World/Music/LG GS290 Soundfont.sf2",
        ])
    });

    let (resolved_music_dir, resolved_sounds_dir) = if midi_only {
        (None, None)
    } else {
        let mut music_candidates = vec![
            PathBuf::from("FLAC"),
            PathBuf::from("Music/FLAC"),
            PathBuf::from("assets/FLAC"),
            PathBuf::from("../Music-World/Music World/Music/FLAC"),
        ];
        let mut sounds_candidates = vec![
            PathBuf::from("Sounds"),
            PathBuf::from("assets/Sounds"),
            PathBuf::from("../Music-World/Music World/Sounds"),
        ];
        if let Some(pxo_parent) = pxo_path.parent() {
            music_candidates.push(pxo_parent.join("FLAC"));
            music_candidates.push(pxo_parent.join("../Music/FLAC"));
            sounds_candidates.push(pxo_parent.join("../Sounds"));
        }
        let mdir = music_dir.or_else(|| find_default_dir(&music_candidates));
        if let Some(ref m) = mdir {
            sounds_candidates.insert(0, m.join("../../Sounds"));
            sounds_candidates.insert(1, m.join("../Sounds"));
        }
        let sdir = find_default_dir(&sounds_candidates);
        (mdir, sdir)
    };

    CliConfig {
        pxo_path,
        sf2_path,
        music_dir: resolved_music_dir,
        sounds_dir: resolved_sounds_dir,
        scale,
        unlock_all,
    }
}

const FRAME_DURATION: Duration = Duration::from_micros(16_667); // 60 FPS

struct App {
    game: MusicWorldGame,
    renderer: Renderer,
    audio: AudioBackend,
    scale: usize,
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    surface_size: Option<(u32, u32)>,
    mouse_down: bool,
    mouse_pos: (i32, i32),
    last_frame: Instant,
    next_frame: Instant,
}

impl App {
    fn resize_window(&mut self, new_scale: usize) {
        self.scale = new_scale.clamp(1, 4);
        if let Some(win) = &self.window {
            let _ = win.request_inner_size(PhysicalSize::new(
                (SCREEN_WIDTH * self.scale) as u32,
                (SCREEN_HEIGHT * self.scale) as u32,
            ));
        }
    }

    fn map_cursor(&self, x: f64, y: f64) -> (i32, i32) {
        if let Some(win) = &self.window {
            let sz = win.inner_size();
            let gx = ((x / (sz.width.max(1) as f64)) * (SCREEN_WIDTH as f64)) as i32;
            let gy = ((y / (sz.height.max(1) as f64)) * (SCREEN_HEIGHT as f64)) as i32;
            (
                gx.clamp(0, (SCREEN_WIDTH - 1) as i32),
                gy.clamp(0, (SCREEN_HEIGHT - 1) as i32),
            )
        } else {
            (0, 0)
        }
    }

    fn flush_audio(&mut self) {
        for cmd in self.game.drain_audio_commands() {
            self.audio.handle_command(cmd);
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Music World (Rust 1:1 Rewrite)")
            .with_inner_size(PhysicalSize::new(
                (SCREEN_WIDTH * self.scale) as u32,
                (SCREEN_HEIGHT * self.scale) as u32,
            ))
            .with_resizable(false);
        let win = Rc::new(event_loop.create_window(attrs).expect("create window"));
        let ctx = Context::new(Rc::clone(&win)).expect("softbuffer context");
        let surface = Surface::new(&ctx, Rc::clone(&win)).expect("softbuffer surface");
        let now = Instant::now();
        win.request_redraw();
        self.window = Some(win);
        self.surface = Some(surface);
        self.surface_size = None;
        self.last_frame = now;
        self.next_frame = now + FRAME_DURATION;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (gx, gy) = self.map_cursor(position.x, position.y);
                self.mouse_pos = (gx, gy);
                if self.mouse_down {
                    self.game.on_touch(TouchAction::Move, gx, gy);
                    self.flush_audio();
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let (gx, gy) = self.mouse_pos;
                match state {
                    ElementState::Pressed => {
                        self.mouse_down = true;
                        self.game.on_touch(TouchAction::Down, gx, gy);
                    }
                    ElementState::Released => {
                        self.mouse_down = false;
                        self.game.on_touch(TouchAction::Up, gx, gy);
                    }
                }
                self.flush_audio();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match code {
                        KeyCode::Escape => {
                            if self.game.state == GameState::Gameplay {
                                self.game.toggle_pause();
                            } else {
                                event_loop.exit();
                            }
                        }
                        KeyCode::KeyP | KeyCode::Space => {
                            self.game.toggle_pause();
                        }
                        KeyCode::KeyA => self.game.on_dj_lane_key(0),
                        KeyCode::KeyS => self.game.on_dj_lane_key(1),
                        KeyCode::KeyD => self.game.on_dj_lane_key(2),
                        KeyCode::KeyF => self.game.on_dj_lane_key(3),
                        KeyCode::KeyG => self.game.on_dj_lane_key(4),
                        KeyCode::Digit1 => self.resize_window(1),
                        KeyCode::Digit2 => self.resize_window(2),
                        KeyCode::Digit3 => self.resize_window(3),
                        KeyCode::Digit4 => self.resize_window(4),
                        KeyCode::Equal | KeyCode::NumpadAdd | KeyCode::ArrowUp => {
                            let v = self.game.volume.saturating_add(1).min(7);
                            self.game.set_volume(v);
                        }
                        KeyCode::Minus | KeyCode::NumpadSubtract | KeyCode::ArrowDown => {
                            let v = self.game.volume.saturating_sub(1);
                            self.game.set_volume(v);
                        }
                        _ => {}
                    }
                    self.flush_audio();
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt_ms = (now - self.last_frame).as_secs_f64() * 1000.0;
                self.last_frame = now;
                self.next_frame = if self.next_frame + FRAME_DURATION > now {
                    self.next_frame + FRAME_DURATION
                } else {
                    now + FRAME_DURATION
                };

                let audio_clock = if self.game.state == GameState::Gameplay {
                    self.audio.bgm_time_ms()
                } else {
                    None
                };
                self.game.update(dt_ms.min(100.0), audio_clock);
                self.flush_audio();

                if self.game.exit_requested {
                    event_loop.exit();
                    return;
                }

                self.game.render(&mut self.renderer);

                if let (Some(win), Some(surface)) = (&self.window, &mut self.surface) {
                    let phys = win.inner_size();
                    let w = phys.width.max(1);
                    let eff_scale = ((w as usize) / SCREEN_WIDTH).max(1);
                    let target_w = (SCREEN_WIDTH * eff_scale) as u32;
                    let target_h = (SCREEN_HEIGHT * eff_scale) as u32;
                    if let (Some(nw), Some(nh)) =
                        (NonZeroU32::new(target_w), NonZeroU32::new(target_h))
                    {
                        if self.surface_size != Some((target_w, target_h)) {
                            let _ = surface.resize(nw, nh);
                            self.surface_size = Some((target_w, target_h));
                        }
                        if let Ok(mut buf) = surface.buffer_mut() {
                            self.renderer.present_xrgb8888(&mut buf, eff_scale);
                            let _ = buf.present();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        // 2ms tolerance avoids Windows 15.6ms timer tick double-sleep (32 FPS cap)
        if now + Duration::from_millis(2) >= self.next_frame {
            if let Some(win) = &self.window {
                win.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + FRAME_DURATION));
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
        }
    }
}

fn main() {
    let cfg = parse_args();
    println!("Loading PXO4 binary: {}", cfg.pxo_path.display());
    let pxo = PxoFile::open(&cfg.pxo_path).expect("failed to parse PXO4 binary");
    let audio = AudioBackend::new(
        &pxo,
        cfg.sf2_path.as_deref(),
        cfg.music_dir.as_deref(),
        cfg.sounds_dir.as_deref(),
    );
    if audio.flac_track_count > 0 {
        println!(
            "Hardware FLAC/WAV audio enabled ({} tracks from {})",
            audio.flac_track_count,
            cfg.music_dir
                .as_ref()
                .or(cfg.sounds_dir.as_ref())
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
    }
    if audio.has_soundfont {
        println!(
            "SoundFont loaded: {}",
            cfg.sf2_path.as_ref().unwrap().display()
        );
    } else if audio.flac_track_count == 0 {
        println!("Note: No FLAC recordings or .sf2 SoundFont found — WAV SFX active, MIDI music muted (pass --music-dir <FLAC/> or --sf2 <file.sf2>).");
    }

    let save_path = PathBuf::from("savedata/MusicWorld.txt");
    let mut game = MusicWorldGame::with_save_path(pxo, Some(save_path))
        .expect("failed to initialize Music World");
    if cfg.unlock_all {
        game.set_unlock_all(true);
        println!("--unlock-all enabled: all modes, difficulties, and songs unlocked!");
    }
    let renderer = Renderer::new();

    let event_loop = EventLoop::new().expect("event loop");
    let now = Instant::now();
    let mut app = App {
        game,
        renderer,
        audio,
        scale: cfg.scale,
        window: None,
        surface: None,
        surface_size: None,
        mouse_down: false,
        mouse_pos: (0, 0),
        last_frame: now,
        next_frame: now + FRAME_DURATION,
    };
    event_loop.run_app(&mut app).expect("run app");
}
