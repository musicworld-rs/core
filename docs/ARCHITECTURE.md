# Architecture

`musicworld-rs` is a clean-room 1:1 Rust rewrite of **Music World** (Com2uS, 2007, LG Cookie / Cookie Fresh GS290). Every gameplay mechanic, blitter mode, save-file field, beatmap offset, and UI screen is mapped directly from the original ARM Thumb-1 `PXO4` binary (`uncompressed.pxo`) with zero bundled copyrighted assets.

## Workspace Layout

```text
core/
├── crates/
│   ├── mw-pxo/    # PXO4 container parser, 8 KB paged LZ77 decompressor, asset/chart extractors
│   ├── mw-core/   # Platform-independent game engine, 240x400 RGB565 renderer, boss/note logic
│   ├── mw-app/    # Native desktop frontend (winit + softbuffer + cpal + claxon + rustysynth + hound)
│   └── mw-web/    # WebAssembly browser frontend (Canvas 2D + WebAudio + localStorage)
└── docs/          # Getting started & architecture documentation
```

### Design Boundary

- **`mw-pxo`** and **`mw-core`** have **zero OS, windowing, or audio-device dependencies**, enabling identical behavior across desktop (`mw-app`), browser (`mw-web`), future mobile frontends (e.g. Android), and deterministic headless tests (`verify_core.rs`).
- All visual assets, sprites, system bitmap fonts, beatmaps, song metadata, MIDIs, and WAV SFX are extracted at runtime from the user-supplied `.pxo` file.

---

## 1. Binary & Asset Layer (`mw-pxo`)

- **PXO4 Loader & Decompressor (`lib.rs`, `decompress.rs`):**
  - Parses both raw compressed `MusicWorld.pxo` (off an LG GS290) and pre-decompressed `uncompressed.pxo`.
  - Implements the exact 8 KB paged LZ77 decompressor (`0x0000`–`0x2000` pages), verified byte-for-byte against `uncompressed.pxo`.
  - Exposes virtual-address reads (`RO` + `RW` segments) matching the original ARM memory map.
- **Com2uS Sprite & Palette Decoder (`sprite.rs`):**
  - Decodes 1-, 2-, 4-, and 8-bpp palettized sprites (embedded RGB888 palettes and system master palette).
  - Precomputes all 7 RGB565 brightness curves (`0..=6`, `3` = normal).
  - Preserves exact signed anchor math — including the original binary's `if raw > 0x8000 { raw - 65535 }` large-header quirk (`0x04688..0x046a4`).
- **Audio & Chart Extraction (`audio.rs`, `songs.rs`):**
  - Extracts all **15 embedded Standard MIDI Files** (`MThd` + `MTrk`) and **7 embedded PCM WAV SFX**.
  - Parses all **30 beatmaps** (10 songs × Easy/Normal/Hard), BPM table, song durations, and user sync offsets (`-2..+2`).

---

## 2. Engine & Software Renderer (`mw-core`)

### Framebuffer Renderer (`renderer.rs`, `font.rs`)

- Internal **`240×400` RGB565** software framebuffer (`u16` per pixel) with a secondary backbuffer for frozen pause/transition snapshots.
- Exact `DrawImageEx` (`0x0675e`) implementation supporting:
  - Normal, horizontal flip (`BlitFlipX` `+1` anchor math), and 2× nearest-neighbor scale (`BlitScale2x` `3×anchor` offset).
  - All 7 RGB565 bit-masked blend modes (`Opaque`, `75/25`, `50/50`, `25/75`, `InvertSrc`, `Xor`, `Lighten`).
- Runtime-decoded proportional system bitmap font (`font.rs`) extracted from the PXO's 1-bpp RO tables (`3×5`, `5×7`, `5×11`).

### Cadence & Timing (`game.rs`, `gameplay.rs`)

- Both menus/cutscenes (`MENU_TICK_MS = 50.0`) and gameplay logic (`LOGIC_TICK_MS = 50.0`) run at the original LG GS290's native **20 Hz (`50 ms/tick`)** cadence.
- Render presentation runs at 60 FPS on desktop (`winit` + `softbuffer`) while stepping deterministic 50 ms logic ticks.

### 65-Slot Gameplay Engine (`gameplay.rs`, `boss.rs`)

- **65 fixed object slots**:
  - `0..10`: Hit bursts (`Good` / `Great` / `Perfect`), `BLUE_BIG_8` splash, `BONUS_BURST_4`
  - `10..55`: Active notes — Tap (`type=1`), Big Tuney 3-bounce shrinking (`type=2`), Bonus Scratch vinyl rub (`type=3`), 16-direction `SinDeg100` Drag arch (`type=4`), Boss Attack triggers (`type=5`), plus DJ Mode 5-lane notes
  - `55..65`: Miss/falling Tuneys, early-electrocute skull deaths (`0x19`), late-squish animations
- **Parabolic physics**: 43-tick flight (`t_hit = 21`), `±3`-tick judgment window, exact `0x0d7e8` scoring tiers (Great/Good, Perfect, Fever ×2), `0x0d82a` HP gain, 25-segment HP gauge lookup table (`0x0a40a`, including the 20 px step-down bar at slot 14), and accuracy-based `S..F` rank thresholds (`0x0ab62`).
- **All 4 Multi-Part Bosses (`boss.rs`):** Flowercula (Stage 3), Kongga (Stage 6), Space Invader Mecha (Stage 9), and Prince Shutter (Stage 10), each with phase transitions, attack patterns, boss warning sirens, and pre-battle comics.

### Save Persistence (`save.rs`)

- Reads and writes binary-compatible 4,096-byte (`1024 × u32` little-endian) `MusicWorld.txt` files (`SAVE_MAGIC = 0x0000_00AB`), preserving settings, Story continue state, and per-mode/difficulty/song high scores and unlock predicates.

---

## 3. Frontends (`mw-app` & `mw-web`)

- **Desktop (`mw-app`):**
  - `winit` event loop + `softbuffer` integer-scaled XRGB8888 presentation (`1×`–`4×`).
  - `cpal` real-time audio mixer combining:
    1. Optional hardware-recorded `.flac` / `.wav` tracks via `claxon` (lazily decoded off the audio thread)
    2. Pure-Rust `.sf2` MIDI synthesis fallback via `rustysynth`
    3. Embedded PXO WAV sound effects via `hound`
- **Web (`mw-web`):**
  - Compiles cleanly to `wasm32-unknown-unknown` with `wasm-bindgen`, rendering to an HTML5 `<canvas>` and mixing audio via WebAudio (`AudioContext` + `rustysynth` chunked lookahead scheduler).
