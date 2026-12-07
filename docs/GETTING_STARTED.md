# Getting Started

This guide covers building and running **musicworld-rs** on desktop (Windows, macOS, Linux) and in the browser via WebAssembly.

> **Bring Your Own Files:** `musicworld-rs` contains **zero copyrighted game assets**. You must supply your own `MusicWorld.pxo` (compressed straight off an LG Cookie / Cookie Fresh GS290) or `uncompressed.pxo`.

## Prerequisites

- **Rust toolchain** (stable, edition 2021): install via [rustup.rs](https://rustup.rs/)
- Your own copy of **`MusicWorld.pxo`** or **`uncompressed.pxo`**
- **Optional audio files (for music):**
  - Lossless hardware recordings (`01 - Title Screen.flac` … `12 - Fanfare.flac`, plus optional `Game Over.wav`, `Score Counting.wav`, `Intro Attack.wav`) for **100% phone-accurate audio**, **or**
  - A General MIDI SoundFont (`.sf2`, e.g. `LG GS290 Soundfont.sf2`) for real-time pure-Rust MIDI synthesis.
  - All 7 gameplay/UI WAV sound effects are extracted directly from the `.pxo` automatically.

---

## Desktop Build (`mw-app`)

### Build & Run

```bash
cargo run --release -p mw-app -- --pxo path/to/MusicWorld.pxo
```

### CLI Options

| Flag | Description |
|---|---|
| `--pxo <path>` | Path to compressed `MusicWorld.pxo` or `uncompressed.pxo` (auto-detected if omitted) |
| `--music-dir <path>` | Folder containing hardware `.flac` recordings (`01 - Title Screen.flac`, etc.); auto-detected if omitted |
| `--sf2 <path>` | Path to a `.sf2` General MIDI SoundFont (used as fallback when FLACs are absent or with `--midi-only`) |
| `--midi-only` | Ignore local FLAC/WAV music files and synthesize all music from the PXO's embedded MIDIs via `--sf2` |
| `--scale <1..4>` | Initial integer window scale (`1` = `240×400`, `2` = `480×800`, `3` = `720×1200`, `4` = `960×1600`) |
| `--unlock-all` | Temporarily unlock all modes, difficulties, and songs without modifying your save file |

### Auto-Detection Layout

If you omit `--pxo`, `--music-dir`, or `--sf2`, `mw-app` checks standard relative locations:

- PXO: `MusicWorld.pxo`, `uncompressed.pxo`, `assets/`, `../Music-World/Music World/PXO/`
- FLAC music: `FLAC/`, `Music/FLAC/`, `assets/FLAC/`, `../Music-World/Music World/Music/FLAC/`, or `<pxo_dir>/../Music/FLAC/`
- MIDI-SFX WAVs: `Sounds/`, `assets/Sounds/`, `../Music-World/Music World/Sounds/`, or `<music_dir>/../../Sounds/`
- SoundFont: `LG GS290 Soundfont.sf2`, `assets/`, `../Music-World/Music World/Music/`

### Save Files

Progress, settings, and high scores are persisted to `savedata/MusicWorld.txt` in the exact 4,096-byte binary format used by the original LG GS290 game.

---

## Controls

| Input | Action |
|---|---|
| **Left Mouse Click / Drag** | Touchscreen tap, consecutive big-Tuney taps, 16-direction drag notes, bonus scratch vinyl disk, menus |
| **`A` / `S` / `D` / `F` / `G`** | 5-lane keyboard controls in **DJ Mode** (in addition to clicking/tapping) |
| **`1` / `2` / `3` / `4`** | Resize window (`1×` to `4×` integer scaling) |
| **`+` / `-`** or **`Up` / `Down`** | Adjust volume (`0`–`7`) |
| **`P` / `Space`** | Pause / Resume gameplay |
| **`Esc`** | Pause during gameplay, or exit from menus |

---

## WebAssembly Build (`mw-web`)

`crates/mw-web` compiles `mw-core` + `mw-pxo` to `wasm32-unknown-unknown` with an HTML5 Canvas renderer, WebAudio MIDI/WAV playback, and `localStorage` save persistence.

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.100

# Build wasm + JS glue into crates/mw-web/pkg/
cargo build --release --target wasm32-unknown-unknown -p mw-web
wasm-bindgen --target web --no-typescript --out-dir crates/mw-web/pkg \
  target/wasm32-unknown-unknown/release/mw_web.wasm

# Serve locally (ES modules + WASM require HTTP, not file://)
cd crates/mw-web
python -m http.server 8765
```

Open `http://127.0.0.1:8765` and drag-and-drop your `MusicWorld.pxo` (and optionally a `.sf2` SoundFont).

---

## Running Tests

```bash
cargo test --workspace
```

All unit tests run cleanly without any copyrighted assets present. Asset-backed integration checks automatically activate if a local `uncompressed.pxo` or `FLAC/` folder is detected on disk.
