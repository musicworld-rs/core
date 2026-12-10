# AGENTS.md

Instructions and invariants for AI coding agents working on **musicworld-rs**.

## Project Overview

`musicworld-rs` is a clean-room 1:1 Rust rewrite of **Music World** (Com2uS, 2007, pre-installed on the LG Cookie / Cookie Fresh GS290). The Cargo workspace has six crates:

- `crates/mw-pxo` — `PXO4` loader, 8 KB paged LZ77 decompressor, sprite/MIDI/WAV/chart parsers (no OS deps)
- `crates/mw-core` — game state machine, `240×400` RGB565 renderer, 65-slot gameplay engine, 4 bosses, save format (no OS deps)
- `crates/mw-app` — desktop frontend (`winit`, `softbuffer`, `cpal`, `claxon`, `rustysynth`, `hound`)
- `crates/mw-web` — WebAssembly browser frontend (`wasm-bindgen`, `web-sys`)
- `crates/mw-firmware` — firmware import (FLS + FAT readers, staged report); no OS deps
- `crates/mw-jbs` — the phone's own synth on an ARM interpreter (phone-exact music, SoundFont); no OS deps

## Hard Rules

1. **Zero Copyrighted Assets:** Never commit, embed, or generate binary game assets (`.pxo`, `.sf2`, `.flac`, `.mp3`, `.wav`, `.mid`, `.png` rips, or `MusicWorld.txt`). All game data must be decoded at runtime from user-supplied files.
2. **Pull Requests Only:** Do not push directly to `main`. Create a feature/fix branch and open a Pull Request so CI checks run.
3. **Preserve 1:1 Binary Parity:** Do not "modernize" or guess UI layouts, colors, physics, scoring formulas, or sprite anchor math. Every constant in `mw-pxo` and `mw-core` is derived from the original ARM Thumb-1 binary:
   - Logic & menu cadence is **20 Hz (`50 ms/tick`)** (`MENU_TICK_MS = 50.0`, `LOGIC_TICK_MS = 50.0`).
   - `BlitFlipX` uses `x - (w - ax) + 1`; `BlitScale2x` uses `x - 3 * ax`, `y - 3 * ay`.
   - Large-header sprite anchors use `if raw > 0x8000 { raw - 65535 }` (matching `[0x4a84]`).
   - HP gauge uses the exact 25-slot LUT (`hp_bars_9[8]` is the 20 px step-down bar at slot 14).
4. **Keep `mw-pxo` and `mw-core` Platform-Agnostic:** Never add desktop-only (`winit`, `cpal`, filesystem assumptions) or WASM-only (`web-sys`) dependencies to `mw-pxo` or `mw-core`.
5. **Addresses are reference-build addresses:** Constants in `mw-pxo`/`mw-core` stay in the reference build's address space. Read pointers out of the file with `PxoFile::read_ptr` (never `read_u32`), so they map correctly on other builds. After adding an address constant, regenerate `crates/mw-pxo/src/anchors.rs` with `cargo run -p mw-pxo --example gen_anchors -- path/to/uncompressed.pxo`.
6. **Firmware privacy:** `mw-firmware` must only read `/LGAPP/Pxo/` and version strings from a disk image, and reports must never contain game, firmware or personal data.
7. **No Warnings:** All crates must compile cleanly with zero warnings under both `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`.

## Verification Commands

Run these before opening or updating any PR:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check --target wasm32-unknown-unknown -p mw-web
```

## Asset-Dependent Tests

Tests in `crates/mw-pxo/tests/verify_pxo.rs`, `crates/mw-core/tests/verify_core.rs`, and `crates/mw-app/src/audio_backend.rs` guard local file paths so they pass cleanly in CI without copyrighted files while running full asset/parity checks when local files are present. Keep all new tests safe to run in asset-free CI environments.
