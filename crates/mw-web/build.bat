@echo off
REM Build the Music World WebAssembly frontend (requires: rustup target add wasm32-unknown-unknown, cargo install wasm-bindgen-cli --version 0.2.100)
cd /d "%~dp0..\.."
cargo build --release -p mw-web --target wasm32-unknown-unknown || exit /b 1
wasm-bindgen --target web --out-dir crates\mw-web\pkg target\wasm32-unknown-unknown\release\mw_web.wasm || exit /b 1
echo.
echo Build OK. Serve crates\mw-web over HTTP (ES modules + wasm need a server), e.g.:
echo   cd crates\mw-web ^&^& python -m http.server 8765
echo Then open http://127.0.0.1:8765 and drop your MusicWorld.pxo (and optional .sf2).