# Music World (`musicworld-rs/core`)

[![CI](https://img.shields.io/github/actions/workflow/status/musicworld-rs/core/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/musicworld-rs/core/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-Engine-DEA584?style=for-the-badge&logo=rust&logoColor=black)](Cargo.toml)
[![WebAssembly](https://img.shields.io/badge/WebAssembly-Ready-654FF0?style=for-the-badge&logo=webassembly&logoColor=white)](crates/mw-web)
[![Download Android APK](https://img.shields.io/github/v/release/musicworld-rs/android?style=for-the-badge&logo=android&logoColor=white&label=Android%20APK&color=3DDC84)](https://github.com/musicworld-rs/android/releases/latest)
[![License: Apache-2.0](https://img.shields.io/github/license/musicworld-rs/core?style=for-the-badge&logo=apache&logoColor=white&color=5E35B1)](LICENSE)

Open-source, clean-room **1:1 Rust rewrite** of **Music World** (Com2uS, 2007 · LG Cookie / Cookie Fresh GS290).

> **Bring Your Own Files:** This repository contains **zero copyrighted assets**. To play, supply your own raw compressed `MusicWorld.pxo` (directly off an LG GS290) or `uncompressed.pxo`, and optionally hardware-recorded `.flac` tracks or a General MIDI SoundFont (e.g. `LG GS290 Soundfont.sf2`) for music.
>
> **Disclaimer:** `musicworld-rs` is an independent, unofficial open-source fan preservation project and is not affiliated with, endorsed by, or associated with Com2uS or LG Electronics. *Music World* and all original game assets and trademarks belong to their respective owners.

## Documentation

- [Getting Started](docs/GETTING_STARTED.md) — installation, CLI options, controls, and WASM setup
- [Architecture](docs/ARCHITECTURE.md) — crate structure, `PXO4` format, renderer, 65-slot engine, bosses, and save format
- [Contributing](CONTRIBUTING.md) — how to submit PRs, clean-room rules, and areas where help is welcome
- [AI Agent Guide](AGENTS.md) — invariants and verification commands for AI coding tools
- [Security Policy](SECURITY.md) — reporting vulnerabilities in binary parsers or the WASM frontend

## Architecture

- **`crates/mw-pxo`**: Pure-Rust `PXO4` / LG PXE binary parser and **built-in 8 KB paged LZ77 decompressor** (byte-for-byte verified against `uncompressed.pxo`). Extracts all sprites (1/2/4/8-bpp palettized bitmaps, exact transparency keys, signed anchor hotspots, RGB565 brightness curves), all 15 embedded MIDIs, all 7 embedded WAV SFX, song BPM/duration metadata, and all 30 beatmaps (10 songs × Easy/Normal/Hard).
- **`crates/mw-core`**: Pure-Rust game engine and `240×400` RGB565 software renderer (zero OS dependencies — shared across native desktop, WebAssembly, and future mobile frontends).
- **`crates/mw-app`**: Cross-platform desktop frontend built with `winit`, `softbuffer`, `cpal`, `claxon` (optional hardware-recorded `.flac` playback), `rustysynth` (pure-Rust `.sf2` MIDI synthesis fallback), and `hound` (in-memory WAV SFX).
- **`crates/mw-web`**: WebAssembly (`wasm32`) browser frontend using HTML5 Canvas, WebAudio (`rustysynth` + `hound`), and `localStorage` save persistence.

## Running

```bash
cargo run --release -p mw-app -- --pxo path/to/MusicWorld.pxo [--music-dir path/to/FLAC] [--sf2 path/to/soundfont.sf2] [--midi-only] [--unlock-all]
```

Both raw compressed `MusicWorld.pxo` and already-decompressed `uncompressed.pxo` are auto-detected and loaded seamlessly. If a hardware-recorded `FLAC/` folder (and optional `Sounds/` folder) is found alongside the PXO or passed via `--music-dir`, lossless LG Cookie Fresh recordings are played automatically with seamless fallback to `.sf2` MIDI synthesis (pass `--midi-only` to force SoundFont MIDI). Save data is persisted in binary-compatible `savedata/MusicWorld.txt` (4,096 bytes).

### Controls
- **Left Mouse Click / Drag**: Touchscreen input (tap, 3-hit consecutive tap, 16-direction drag, vinyl bonus scratch, menus)
- **`A` / `S` / `D` / `F` / `G`**: 5-lane keyboard controls in **DJ Mode** (in addition to clicking/tapping the lanes)
- **`1` / `2` / `3` / `4`**: Window scale (`240×400` up to `960×1600`)
- **`+` / `-`** (or **Up / Down**): Volume (`0–7`)
- **`P` / `Space`**: Pause / Resume during gameplay
- **`Esc`**: Pause (in-game) or Exit

## Implemented Features
- [x] `PXO4` loader + built-in 8 KB paged decompressor for raw compressed `MusicWorld.pxo` (100% byte-for-byte SHA-256 verified)
- [x] Exact Com2uS sprite/palette/transparency decoder, 15 MIDI & 7 WAV extractor
- [x] Exact 30-chart beatmap parser (`0x0C663C`, BPM table `0x0C6484`, sync offsets `0x01CA28`)
- [x] `240×400` RGB565 software renderer with 1:1 brightness fade curve (`0x03994`)
- [x] Com2uS Splash, animated Title Screen, Main Menu, Game Mode Select, Difficulty Select, Song Select, JukeBox, Settings, High Scores
- [x] Full Story Mode World Map (4 Islands), 6-page animated Instructions (`1/6..6/6` + 5-page Story tutorial), Intro Orchestra & 9-panel Comic, Boss Warning Siren & Pre-Battle Comics, Result Screen, Game Over, Pause Overlay, and Grand Ending Credits
- [x] Complete Note Mechanics: Tap, 3-hit Consecutive Taps, 16-direction Drag Sliders, Bonus Scratch Vinyl Disk, Fever x2, and exact `0x0D7E8` scoring
- [x] All 4 Boss Battles (Flowercula, Kongga, Space Invader, Prince Shutter) & Crazy Mode
- [x] 5-lane vertical-scrolling DJ Mode (mouse + `A/S/D/F/G` keyboard support)
- [x] Binary-compatible `MusicWorld.txt` (4,096-byte) save persistence + optional `--unlock-all`
- [x] Optional hardware-recorded `.flac`/`.wav` soundtrack playback (`--music-dir`) with automatic `.sf2` MIDI synthesis fallback
- [x] WebAssembly (`wasm32`) drag-and-drop web build (`crates/mw-web`)

> **Parity Note:** While gameplay mechanics, physics, and screens are mapped directly from the original binary, some edge-case mechanics or timing quirks may still behave slightly differently from the original LG GS290 hardware. If you notice any discrepancy, please [open an issue](https://github.com/musicworld-rs/core/issues)!

## Web (WASM) build

`crates/mw-web` is a browser frontend: canvas rendering + WebAudio (rustysynth MIDI via a
chunked lookahead scheduler, hound WAV SFX). Bring your own `MusicWorld.pxo` (and optional
`.sf2`) by drag-and-drop; saves persist to `localStorage`.

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.100
crates/mw-web/build.bat            # cargo build + wasm-bindgen -> crates/mw-web/pkg
cd crates/mw-web && python -m http.server 8765
# open http://127.0.0.1:8765 and drop your .pxo / .sf2
```

ES modules + wasm require an HTTP server (not `file://`). Controls match the desktop build
(click/drag = touch, `A/S/D/F/G` = DJ lanes, `P`/`Space` = pause, `+`/`-` = volume, `1`-`4` = scale).

## Credits & Acknowledgments

- **Original Game:** *Music World* by **Com2uS** (2007, LG Cookie / Cookie Fresh GS290) — original staff credited in-game: Mingyu Kim (Programmer), Jiyoung Shin (Designer), Hyungun Cho (Sound), and Sarah Choi (Q.A).
- **LG GS290 / Cookie SoundFont (`LG GS290 Soundfont.sf2`):** **William B. Santos**, with ongoing accuracy reconstructions by **Buu342**.
- **Game Preservation, Reverse Engineering & Hardware Recordings:** **[Buu342](https://github.com/buu342)** ([Music World RE write-up](https://buu342.me/blog/projects/00-MusicWorldRE.html)) for preserving the game files, documenting the PXO4/sprite formats, and recording the lossless LG Cookie Fresh soundtrack for the community.
- **LGUI:** External tool ([code.google.com/archive/p/lgui](https://code.google.com/archive/p/lgui/)) previously used by the preservation community to produce `uncompressed.pxo` (no LGUI code is used in `musicworld-rs`; `mw-pxo`'s decompressor is an independent clean-room Rust implementation).
- **Open-Source Dependencies:** Built with Rust and the [`winit`](https://crates.io/crates/winit), [`softbuffer`](https://crates.io/crates/softbuffer), [`cpal`](https://crates.io/crates/cpal), [`claxon`](https://crates.io/crates/claxon), [`rustysynth`](https://crates.io/crates/rustysynth), [`hound`](https://crates.io/crates/hound), [`wasm-bindgen`](https://crates.io/crates/wasm-bindgen), and [`web-sys`](https://crates.io/crates/web-sys) crates.

## License

Licensed under the [Apache License, Version 2.0](LICENSE). Contributions are welcome via Pull Requests — see [CONTRIBUTING.md](CONTRIBUTING.md).
