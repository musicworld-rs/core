# Getting Started

This guide covers building and running **musicworld-rs** on desktop (Windows, macOS, Linux) and in the browser via WebAssembly.

> **Bring Your Own Files:** `musicworld-rs` contains **zero copyrighted game assets**. You must supply your own `MusicWorld.pxo` (compressed, straight off a phone that shipped it such as the LG Cookie Fresh GS290), an `uncompressed.pxo`, or your phone's firmware package (see [Importing From Firmware](#importing-from-firmware)).

## Prerequisites

- **Rust toolchain** (stable, edition 2021): install via [rustup.rs](https://rustup.rs/)
- Your own copy of **`MusicWorld.pxo`** or **`uncompressed.pxo`**, **or** your phone's firmware package, which gives you both the game and phone-exact music (see [Importing From Firmware](#importing-from-firmware))
- **Optional audio files (for music, if you didn't import from firmware):**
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
| `--firmware <folder>` | Import from your own phone firmware package (the folder holding `MPEH.fls` and the CUST `.dfat`). Extracts `MusicWorld.pxo` and renders the 15 music tracks through the phone's own synth (a few minutes, once; cached in `savedata/firmware/`). Prints each stage as PASS / WARN / FAIL and writes `savedata/firmware/report.txt` for GitHub issues |
| `--firmware-sf2` | With `--firmware`, also build a SoundFont of the phone's instrument bank (about 4 minutes, once) |
| `--pxo <path>` | Path to compressed `MusicWorld.pxo` or `uncompressed.pxo` (auto-detected if omitted) |
| `--music-dir <path>` | Folder containing hardware `.flac` recordings (`01 - Title Screen.flac`, etc.); auto-detected if omitted |
| `--sf2 <path>` | Path to a `.sf2` General MIDI SoundFont (used as fallback when FLACs are absent or with `--midi-only`) |
| `--midi-only` | Ignore local FLAC/WAV music files and synthesize all music from the PXO's embedded MIDIs via `--sf2` |
| `--scale <1..4>` | Initial integer window scale (`1` = `240×400`, `2` = `480×800`, `3` = `720×1200`, `4` = `960×1600`) |
| `--unlock-all` | Temporarily unlock all modes, difficulties, and songs without modifying your save file |

### Importing From Firmware

```bash
cargo run --release -p mw-app -- --firmware path/to/firmware-folder
```

Files are recognised by content, not name. The import runs in stages:

| Stage | What it checks |
|---|---|
| Read firmware | Finds the code image's build banner (model, version, region, build date) |
| Model check | PASS for supported models, WARN (and continue) for untested ones |
| Extract game | Finds `/LGAPP/Pxo/MusicWorld.pxo` on the CUST disk image |
| Validate game data | All 15 MIDIs, 7 sounds and 30 charts must be found |
| Find phone synth | Recognises the firmware's synth engine |
| Phone-exact music | Renders the 15 tracks through it |
| Build SoundFont | Optional (`--firmware-sf2`) |

A failed music stage is not fatal: the game still plays, with FLAC recordings or a SoundFont. Only `/LGAPP/Pxo/` and the version strings are read from the disk image, so personal files on a dump of your own phone are never touched. The report contains no game, firmware or personal data. See [Compatibility](COMPATIBILITY.md) for what is known to work.

Audio produced from your firmware (the rendered music and any SoundFont) is for your own use: please don't share it.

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
