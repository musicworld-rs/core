# Security Policy

## Scope

`musicworld-rs` is a local offline game engine and browser WebAssembly app with no network telemetry or backend servers. The primary attack surface is **parsing untrusted user-supplied binary files**:

- Compressed or uncompressed `.pxo` (`PXO4`) binaries (`mw-pxo`)
- Save files (`MusicWorld.txt`) (`mw-core`)
- SoundFont (`.sf2`), `.flac`, and `.wav` files (`mw-app`, `mw-web`)

Memory-safety bugs, panics/DoS on malformed inputs, integer overflows in decompression/sprite decoding, or unsafe browser interactions in `mw-web` are all in scope.

## Supported Versions

Security fixes are applied to the latest `main` branch.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via **GitHub Security Advisories** ("Security" → "Advisories" → "Report a vulnerability" in this repository). Include:

- A description of the issue and potential impact
- Steps to reproduce (or a minimal malformed test case — please do not attach copyrighted `.pxo` files)
- Any suggested fix, if you have one

We aim to acknowledge reports within a few days and coordinate a fix before public disclosure.
