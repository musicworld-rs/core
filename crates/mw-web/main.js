import init, { MusicWorldWeb } from "./pkg/mw_web.js";

const $ = (id) => document.getElementById(id);
const drop = $("drop"), fileInput = $("file"), stage = $("stage"), canvas = $("cv");
const bar = $("bar"), help = $("help"), status = $("status");
const SAVE_KEY = "musicworld_rs_save";

let game = null, scale = 2, pointerDown = false, lastT = 0, saveTimer = 0;

function setStatus(msg) { status.textContent = msg; }

function applyScale() {
  canvas.style.width = 240 * scale + "px";
  canvas.style.height = 400 * scale + "px";
  $("scale").textContent = "Scale: " + scale + "×";
}

function toGame(e) {
  const r = canvas.getBoundingClientRect();
  const gx = Math.round(((e.clientX - r.left) / r.width) * 240);
  const gy = Math.round(((e.clientY - r.top) / r.height) * 400);
  return [Math.max(0, Math.min(239, gx)), Math.max(0, Math.min(399, gy))];
}

async function readFiles(files) {
  let pxo = null, sf2 = null;
  for (const f of files) {
    const buf = new Uint8Array(await f.arrayBuffer());
    const name = f.name.toLowerCase();
    if (name.endsWith(".sf2")) sf2 = buf;
    else if (name.endsWith(".pxo") || !pxo) pxo = buf;
  }
  return { pxo, sf2 };
}

async function start(pxo, sf2) {
  if (!pxo) { setStatus("No .pxo file found — drop MusicWorld.pxo (or uncompressed.pxo)."); return; }
  setStatus("Loading…");
  try {
    await init();
    game = new MusicWorldWeb(pxo, sf2 || new Uint8Array(0), canvas);
    const saved = localStorage.getItem(SAVE_KEY);
    if (saved) {
      try { game.load_save(Uint8Array.from(atob(saved), (c) => c.charCodeAt(0))); } catch (_) {}
    }
    drop.classList.add("hidden");
    stage.classList.remove("hidden");
    bar.classList.remove("hidden");
    help.classList.remove("hidden");
    applyScale();
    setStatus(game.has_soundfont() ? "SoundFont loaded — MIDI music active." : "No soundfont — WAV SFX only, MIDI muted.");
    lastT = performance.now();
    requestAnimationFrame(loop);
  } catch (err) {
    setStatus("Failed to start: " + err);
    console.error(err);
  }
}

function loop(t) {
  if (!game) return;
  const dt = Math.min(100, t - lastT);
  lastT = t;
  game.tick(dt);
  saveTimer += dt;
  if (saveTimer > 2000) { saveTimer = 0; persistSave(); }
  requestAnimationFrame(loop);
}

function persistSave() {
  if (!game) return;
  try {
    const bytes = game.save_bytes();
    let bin = ""; for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    localStorage.setItem(SAVE_KEY, btoa(bin));
  } catch (_) {}
}

// --- file input / drag-drop ---
drop.addEventListener("click", () => fileInput.click());
fileInput.addEventListener("change", async () => {
  const { pxo, sf2 } = await readFiles(fileInput.files);
  start(pxo, sf2);
});
["dragenter", "dragover"].forEach((ev) => drop.addEventListener(ev, (e) => { e.preventDefault(); drop.classList.add("hover"); }));
["dragleave", "drop"].forEach((ev) => drop.addEventListener(ev, (e) => { e.preventDefault(); drop.classList.remove("hover"); }));
drop.addEventListener("drop", async (e) => {
  const { pxo, sf2 } = await readFiles(e.dataTransfer.files);
  start(pxo, sf2);
});
// allow dropping onto the running game too (swap PXO / add SF2)
window.addEventListener("dragover", (e) => e.preventDefault());
window.addEventListener("drop", async (e) => {
  e.preventDefault();
  if (game && e.target !== drop) {
    const { pxo, sf2 } = await readFiles(e.dataTransfer.files);
    if (pxo) start(pxo, sf2);
  }
});

// --- pointer input ---
canvas.addEventListener("pointerdown", (e) => {
  e.preventDefault();
  if (!game) return;
  pointerDown = true;
  canvas.setPointerCapture(e.pointerId);
  const [x, y] = toGame(e);
  game.pointer_down(x, y);
});
canvas.addEventListener("pointermove", (e) => {
  if (!game || !pointerDown) return;
  const [x, y] = toGame(e);
  game.pointer_move(x, y);
});
function endPointer(e) {
  if (!game || !pointerDown) return;
  pointerDown = false;
  const [x, y] = toGame(e);
  game.pointer_up(x, y);
}
canvas.addEventListener("pointerup", endPointer);
canvas.addEventListener("pointercancel", endPointer);

// --- keyboard ---
const LANES = { KeyA: 0, KeyS: 1, KeyD: 2, KeyF: 3, KeyG: 4 };
window.addEventListener("keydown", (e) => {
  if (!game) return;
  if (e.code in LANES) { game.dj_lane(LANES[e.code]); e.preventDefault(); return; }
  switch (e.code) {
    case "KeyP": case "Space": game.toggle_pause(); e.preventDefault(); break;
    case "Escape": game.toggle_pause(); break;
    case "Equal": case "NumpadAdd": case "ArrowUp": game.set_volume(Math.min(7, game.volume() + 1)); break;
    case "Minus": case "NumpadSubtract": case "ArrowDown": game.set_volume(Math.max(0, game.volume() - 1)); break;
    case "Digit1": scale = 1; applyScale(); break;
    case "Digit2": scale = 2; applyScale(); break;
    case "Digit3": scale = 3; applyScale(); break;
    case "Digit4": scale = 4; applyScale(); break;
  }
});

// --- buttons ---
$("pause").addEventListener("click", () => game && game.toggle_pause());
$("volup").addEventListener("click", () => game && game.set_volume(Math.min(7, game.volume() + 1)));
$("voldown").addEventListener("click", () => game && game.set_volume(Math.max(0, game.volume() - 1)));
$("scale").addEventListener("click", () => { scale = (scale % 4) + 1; applyScale(); });
$("unlock").addEventListener("click", () => {
  if (!game) return;
  const on = $("unlock").dataset.on !== "1";
  $("unlock").dataset.on = on ? "1" : "0";
  $("unlock").textContent = on ? "Lock all" : "Unlock all";
  game.set_unlock_all(on);
});
$("reset").addEventListener("click", () => { localStorage.removeItem(SAVE_KEY); location.reload(); });

window.addEventListener("beforeunload", persistSave);
document.addEventListener("visibilitychange", () => { if (document.hidden) persistSave(); });
applyScale();