<div align="center">
  <img src="https://raw.githubusercontent.com/musicworld-rs/android/main/app/src/main/res/drawable-nodpi/app_logo.png" alt="Music World RS" width="104" />
  <h1>Music World (<code>musicworld-rs/core</code>)</h1>
  <p><strong>Open-source, clean-room 1:1 Rust preservation rewrite of <em>Music World</em> (Com2uS, 2007 · LG Cookie / Cookie Fresh GS290)</strong></p>

  <p>
    <a href="https://github.com/musicworld-rs/core/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/musicworld-rs/core/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI" alt="CI Status" /></a>
    <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-Engine-DEA584?style=for-the-badge&logo=rust&logoColor=black" alt="Rust Engine" /></a>
    <a href="https://musicworld-rs.github.io/play/"><img src="https://img.shields.io/badge/Play%20in%20Browser-WebAssembly-325EE6?style=for-the-badge&logo=webassembly&logoColor=white" alt="Play in Browser" /></a>
    <a href="https://github.com/musicworld-rs/android/releases/latest"><img src="https://img.shields.io/github/v/release/musicworld-rs/android?style=for-the-badge&logo=android&logoColor=white&label=Download%20Android%20APK&color=3DDC84" alt="Download Android APK" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/github/license/musicworld-rs/core?style=for-the-badge&logo=apache&logoColor=white&color=5E35B1" alt="Apache-2.0 License" /></a>
  </p>
</div>

> [!IMPORTANT]
> **Bring Your Own Files — Zero Copyrighted Assets Included**
>
> This repository contains **zero copyrighted assets**. To play, supply your own raw compressed `MusicWorld.pxo` (directly off a phone that shipped it, such as the LG GS290, or extracted from its firmware with `--firmware`) or `uncompressed.pxo`, and optionally hardware-recorded `.flac` tracks or a General MIDI SoundFont (e.g. `LG GS290 Soundfont.sf2`) for music.
>
> *Independent, unofficial open-source fan preservation project — not affiliated with, endorsed by, or associated with Com2uS or LG Electronics. All original game assets and trademarks belong to their respective owners.*

---

## Documentation

| Guide | What's Inside |
|---|---|
| [**Website & Web Player**](https://musicworld-rs.github.io/) | Live browser player ([`musicworld-rs.github.io/play`](https://musicworld-rs.github.io/play/)) and downloads hub |
| [**Getting Started**](docs/GETTING_STARTED.md) | Desktop installation, CLI options, firmware import, controls, FLAC/SoundFont setup, and WASM guide |
| [**Compatibility**](docs/COMPATIBILITY.md) | Phones and game builds known to work, and how to report yours |
| [**Architecture**](docs/ARCHITECTURE.md) | Crate layout, `PXO4` format, RGB565 blitter, 65-slot gameplay engine, bosses, and save layout |
| [**Android App**](https://github.com/musicworld-rs/android) | Native Material 3 Expressive Android client ([**Download latest APK**](https://github.com/musicworld-rs/android/releases/latest)) |
| [**Contributing**](CONTRIBUTING.md) | Pull request workflow, clean-room asset rules, and open areas for help |
| [**AI Agent Guide**](AGENTS.md) | Invariants and verification commands for AI coding tools |
| [**Security Policy**](SECURITY.md) | Reporting binary-parser or WebAssembly security issues |

---

## Workspace Crates

| Crate | Purpose |
|---|---|
| `crates/mw-pxo` | Pure-Rust `PXO4` / LG PXE binary parser and **built-in 8 KB paged LZ77 decompressor** (byte-for-byte SHA-256 verified against `uncompressed.pxo`). Extracts all sprites, 15 MIDIs, 7 WAV SFX, song BPM/duration metadata, and all 30 beatmaps (10 songs × Easy/Normal/Hard). |
| `crates/mw-firmware` | **Firmware import**: give it your own phone's firmware package (`MPEH.fls` + CUST `.dfat`) and it identifies the phone, extracts `MusicWorld.pxo`, and checks it in stages (PASS / WARN / FAIL), producing a report for GitHub issues. No OS dependencies. |
| `crates/mw-jbs` | Runs the phone's **own MIDI synth** from your firmware (the GS290's engine so far) on a small built-in ARM interpreter: **phone-exact music** (bit-identical to the phone) and an optional SoundFont of its instrument bank. |
| `crates/mw-core` | Pure-Rust game engine and `240×400` RGB565 software renderer with zero OS dependencies — shared across Desktop, WebAssembly, and Android. |
| `crates/mw-app` | Cross-platform desktop app (`winit`, `softbuffer`, `cpal`, `claxon` optional hardware `.flac` playback, `rustysynth` `.sf2` MIDI fallback, and `hound` in-memory WAV SFX). |
| `crates/mw-web` | WebAssembly (`wasm32`) browser frontend with HTML5 Canvas, WebAudio (`rustysynth` + `hound`), drag-and-drop file loading, and `localStorage` save persistence. |

---

## Quick Start (Desktop)

```bash
# From your own phone's firmware package (extracts the game + phone-exact music, cached after the first run)
cargo run --release -p mw-app -- --firmware path/to/firmware-folder

# Or from a MusicWorld.pxo you already have
cargo run --release -p mw-app -- \
  --pxo path/to/MusicWorld.pxo \
  [--music-dir path/to/FLAC] \
  [--sf2 path/to/soundfont.sf2] \
  [--midi-only] \
  [--unlock-all]
```

Both raw compressed `MusicWorld.pxo` and already-decompressed `uncompressed.pxo` are auto-detected. If a hardware-recorded `FLAC/` folder (and optional `Sounds/` folder) sits beside the `.pxo` or is passed via `--music-dir`, lossless LG Cookie Fresh recordings play automatically with seamless fallback to `.sf2` MIDI synthesis (pass `--midi-only` to force MIDI). Saves persist to binary-compatible `savedata/MusicWorld.txt` (4,096 bytes).

### Controls

| Input | Action |
|---|---|
| **Left Click / Drag** | Touchscreen input (Tap, 3-hit Big Tuney, 16-direction Drag, Vinyl Scratch, menus) |
| **`A` / `S` / `D` / `F` / `G`** | 5-lane keyboard controls in **DJ Mode** (in addition to clicking/tapping) |
| **`1` / `2` / `3` / `4`** | Window scale (`240×400` up to `960×1600`) |
| **`+` / `-`** (or **`↑` / `↓`**) | Volume (`0–7`) |
| **`P` / `Space`** | Pause / Resume during gameplay |
| **`Esc`** | Pause (in-game) or Exit |

---

## Implemented Features

- [x] `PXO4` loader + built-in 8 KB paged LZ77 decompressor for raw `MusicWorld.pxo` (100% byte-for-byte verified)
- [x] Exact Com2uS sprite/palette/transparency decoder, 15 MIDI & 7 WAV extractor
- [x] Exact 30-chart beatmap parser (`0x0C663C`, BPM table `0x0C6484`, sync offsets `0x01CA28`)
- [x] `240×400` RGB565 software renderer with 7 blend modes and 1:1 brightness fade curve (`0x03994`)
- [x] All 33 menu, cutscene, pause, result, and game-over screens verified at **95.3%–100.0% exact pixel match** against an ARM emulator oracle
- [x] The original's menu button animations (grow in, press, shrink out) on every menu, the pause menu and the results screen, checked frame by frame against the real game running in a full-system GS290 emulator
- [x] Complete Story Mode (4 Islands, Intro Orchestra & 9-panel Comic, Boss Warning Siren, Pre-Battle Comics with each boss's looping "weakness" demo, Grand Ending Credits)
- [x] All Note Mechanics (Tap, 3-hit Consecutive Taps, 16-direction Drag Sliders, Bonus Scratch Vinyl Disk, Fever ×2, exact `0x0D7E8` scoring)
- [x] All 4 Boss Battles (Flowercula, Kongga, Space Invader, Prince Shutter), DJ Mode, and Crazy Mode
- [x] Binary-compatible `MusicWorld.txt` (4,096-byte) save persistence + optional `--unlock-all`
- [x] Optional hardware-recorded `.flac`/`.wav` soundtrack playback with automatic `.sf2` MIDI synthesis fallback
- [x] WebAssembly (`wasm32`) drag-and-drop browser build (`crates/mw-web`)
- [x] **Import from your own phone firmware** (`--firmware`): extracts the game and renders **phone-exact music** with the phone's own synth
- [x] **Build-independent addressing**: other builds of the game (other firmware revisions, possibly other phones) are located by content. See [Compatibility](docs/COMPATIBILITY.md)

> [!NOTE]
> While gameplay mechanics, physics, and screens are mapped directly from the original binary, some edge-case mechanics or timing quirks may still behave slightly differently from original LG GS290 hardware. If you notice any discrepancy, please [open an issue](https://github.com/musicworld-rs/core/issues)!

---

## WebAssembly (`mw-web`)

Bring your own `MusicWorld.pxo` (and optional `.sf2`) by drag-and-drop in any modern browser; saves persist to `localStorage`:

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.100
crates/mw-web/build.bat            # cargo build + wasm-bindgen -> crates/mw-web/pkg
cd crates/mw-web && python -m http.server 8765
# open http://127.0.0.1:8765 and drop your .pxo / .sf2
```

*(ES modules + WASM require an HTTP server rather than `file://`.)*

---

## Credits & Acknowledgments

- **Original Game:** *Music World* by **Com2uS** (2007, LG Cookie / Cookie Fresh GS290) — original staff credited in-game: Mingyu Kim (Programmer), Jiyoung Shin (Designer), Hyungun Cho (Sound), and Sarah Choi (Q.A).
- **Game Preservation, Reverse Engineering & Hardware Recordings:** **[Buu342](https://github.com/buu342)** ([Music World RE write-up](https://buu342.me/blog/projects/00-MusicWorldRE.html)) for preserving the game files, documenting the PXO4/sprite formats, and recording the lossless LG Cookie Fresh soundtrack for the community.
- **LG GS290 / Cookie SoundFont (`LG GS290 Soundfont.sf2`):** **William B. Santos**, with ongoing accuracy reconstructions by **Buu342**.
- **LGUI:** External tool ([code.google.com/archive/p/lgui](https://code.google.com/archive/p/lgui/)) previously used by the preservation community to produce `uncompressed.pxo` (no LGUI code is used in `musicworld-rs`; `mw-pxo`'s decompressor is an independent clean-room Rust implementation).
- **Open-Source Dependencies:** Built with Rust and [`winit`](https://crates.io/crates/winit), [`softbuffer`](https://crates.io/crates/softbuffer), [`cpal`](https://crates.io/crates/cpal), [`claxon`](https://crates.io/crates/claxon), [`rustysynth`](https://crates.io/crates/rustysynth), [`hound`](https://crates.io/crates/hound), [`wasm-bindgen`](https://crates.io/crates/wasm-bindgen), and [`web-sys`](https://crates.io/crates/web-sys).

---

## License

Licensed under the [**Apache License, Version 2.0**](LICENSE). Contributions are welcome via Pull Requests — see [CONTRIBUTING.md](CONTRIBUTING.md).
