# Contributing to `musicworld-rs`

Contributions are warmly welcome! Whether it's fixing a subtle pixel/gameplay parity bug, improving audio or WASM support, adding documentation, or helping with testing — we'd love your help.

## Golden Rule: Clean-Room & Zero Copyrighted Assets

To keep this preservation project legal and open source:

- **Never commit copyrighted game files** (`.pxo`, `.sf2`, `.flac`, `.mp3`, `.wav`, `.mid`, ripped sprite `.png`s, or `MusicWorld.txt`). CI automatically blocks PRs containing these file types.
- All code contributions must be clean-room implementations licensed under **Apache-2.0**.

## How to Contribute

All changes go through **Pull Requests** targeting `main`:

1. **Fork** the repository and create a branch from `main`:
   ```bash
   git checkout -b fix/my-change
   ```
2. **Make your changes** and keep commits focused and clear.
3. **Run the full check suite locally** before pushing:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo check --target wasm32-unknown-unknown -p mw-web
   ```
4. **Open a Pull Request** against `main` using the PR template. Explain what changed, why, and how you tested it (screenshots or parity numbers are super helpful for visual changes!).

## Areas Where Help Is Welcome

- **Gameplay & Boss Parity:** Testing edge cases across all 10 songs, 3 difficulties, Crazy Mode, DJ Mode, and all 4 boss battles.
- **Audio & Web Frontend:** Adding optional FLAC/WAV drop support to `crates/mw-web`, mobile touch polish, and audio sync testing across platforms.
- **Firmware Reports From Other Phones:** Try `--firmware` (or the Android import) with firmware from other phones that shipped Music World and open an issue with the report. Never attach the firmware itself. See [Compatibility](docs/COMPATIBILITY.md).
- **Recognising Other Synth Engines:** Phone-exact music currently needs the GS290's synth engine (matched by hash). Finding the engine by code patterns would extend it to other firmware.
- **Cross-Platform Testing:** Verifying desktop builds on Linux and macOS (window scaling, HiDPI, `cpal` audio devices).
- **Documentation & Tests:** Expanding unit tests (must pass without external copyrighted files in CI) and improving docs.

## Code Style & Guidelines

- Standard `rustfmt` formatting and warning-free `clippy`.
- Keep `mw-pxo`, `mw-core`, `mw-firmware` and `mw-jbs` free of OS/platform dependencies so both desktop (`mw-app`) and browser (`mw-web`) builds stay in sync.
- When changing game mechanics, blitter behavior, or UI coordinates, document the verified binary behavior or test case in your PR description.

## License

By contributing, you agree that your contributions will be licensed under the [Apache License, Version 2.0](LICENSE).
