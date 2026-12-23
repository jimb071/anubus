// Browser glue for the mac-web WASM module (generated into ./pkg by wasm-bindgen).
import init, { Emulator } from "./pkg/mac_web.js";

const FRAME_MS = 1000 / 60.15;
const $ = (id) => document.getElementById(id);
const canvas = $("screen");
const ctx = canvas.getContext("2d");
const status = (msg) => ($("status").textContent = msg);

// Host KeyboardEvent.code -> ADB raw key code (US ANSI layout).
const ADB = {
  KeyA: 0x00, KeyS: 0x01, KeyD: 0x02, KeyF: 0x03, KeyH: 0x04, KeyG: 0x05, KeyZ: 0x06, KeyX: 0x07,
  KeyC: 0x08, KeyV: 0x09, KeyB: 0x0b, KeyQ: 0x0c, KeyW: 0x0d, KeyE: 0x0e, KeyR: 0x0f, KeyY: 0x10,
  KeyT: 0x11, Digit1: 0x12, Digit2: 0x13, Digit3: 0x14, Digit4: 0x15, Digit6: 0x16, Digit5: 0x17,
  Equal: 0x18, Digit9: 0x19, Digit7: 0x1a, Minus: 0x1b, Digit8: 0x1c, Digit0: 0x1d, BracketRight: 0x1e,
  KeyO: 0x1f, KeyU: 0x20, BracketLeft: 0x21, KeyI: 0x22, KeyP: 0x23, Enter: 0x24, KeyL: 0x25,
  KeyJ: 0x26, Quote: 0x27, KeyK: 0x28, Semicolon: 0x29, Backslash: 0x2a, Comma: 0x2b, Slash: 0x2c,
  KeyN: 0x2d, KeyM: 0x2e, Period: 0x2f, Tab: 0x30, Space: 0x31, Backquote: 0x32, Backspace: 0x33,
  Escape: 0x35, MetaLeft: 0x37, MetaRight: 0x37, ShiftLeft: 0x38, ShiftRight: 0x38, CapsLock: 0x39,
  AltLeft: 0x3a, AltRight: 0x3a, ControlLeft: 0x36, ControlRight: 0x36,
  ArrowLeft: 0x3b, ArrowRight: 0x3c, ArrowDown: 0x3d, ArrowUp: 0x3e,
};

let emu = null;
let romBytes = null;
let diskBytes = null;
let hdaBytes = null;
let disk2Bytes = null;
let hda2Bytes = null;
let driverBytes = null;
let audio = null; // { ctx, node }

const readFile = async (input) => {
  const f = input.files[0];
  return f ? new Uint8Array(await f.arrayBuffer()) : null;
};

$("rom").addEventListener("change", async () => {
  romBytes = await readFile($("rom"));
  $("start").disabled = !romBytes;
  status(romBytes ? `ROM loaded (${romBytes.length} bytes).` : "Choose a ROM to begin.");
});
$("disk").addEventListener("change", async () => {
  diskBytes = await readFile($("disk"));
});
$("hda").addEventListener("change", async () => {
  hdaBytes = await readFile($("hda"));
});

$("disk2").addEventListener("change", async () => {
  disk2Bytes = await readFile($("disk2"));
});
$("hda2").addEventListener("change", async () => {
  hda2Bytes = await readFile($("hda2"));
});
$("driver").addEventListener("change", async () => {
  driverBytes = await readFile($("driver"));
});

async function startAudio(rate) {
  const actx = new AudioContext({ latencyHint: "interactive" });
  await actx.audioWorklet.addModule("./audio-worklet.js");
  const node = new AudioWorkletNode(actx, "mac-sound", {
    numberOfInputs: 0,
    outputChannelCount: [1],
    processorOptions: { sourceRate: rate },
  });
  node.connect(actx.destination);
  audio = { ctx: actx, node };
}

$("start").addEventListener("click", async () => {
  try {
    await init();
    emu = new Emulator(romBytes, $("model").value, Number($("ram").value));
    if (diskBytes && !emu.insert_floppy(diskBytes)) {
      status("This machine's drive cannot read that disk image (an SE reads 800K only; choose Macintosh Classic).");
    }
    if (hdaBytes) emu.attach_hard_disk(hdaBytes);
    if (hda2Bytes) emu.attach_hard_disk2(hda2Bytes, driverBytes || undefined);
    if (disk2Bytes && !emu.insert_floppy2(disk2Bytes)) {
      status("The external drive cannot read that disk image (an SE reads 800K only).");
    }
    await startAudio(emu.audio_rate());
    // Play the startup tone in real time, then skip the silent part of the cold boot.
    for (let i = 0; i < 100; i++) emu.step_frame();
    emu.fast_boot(6000);
    status("Running. Click the screen to use the keyboard and mouse.");
    canvas.focus();
    requestAnimationFrame(loop);
  } catch (e) {
    console.error(e);
    status("Error: " + e);
  }
});

let last = performance.now();
let acc = 0;
function loop(now) {
  acc += Math.min(now - last, 100);
  last = now;
  let ran = false;
  while (acc >= FRAME_MS) {
    emu.step_frame();
    acc -= FRAME_MS;
    ran = true;
    const samples = emu.drain_audio();
    if (audio && samples.length) audio.node.port.postMessage(samples, [samples.buffer]);
  }
  if (ran) {
    const rgba = emu.render();
    ctx.putImageData(new ImageData(new Uint8ClampedArray(rgba.buffer), emu.width(), emu.height()), 0, 0);
  }
  requestAnimationFrame(loop);
}

// ---- input -------------------------------------------------------------
canvas.addEventListener("click", () => {
  canvas.focus();
  if (audio && audio.ctx.state === "suspended") audio.ctx.resume();
  if (document.pointerLockElement !== canvas) canvas.requestPointerLock();
});

canvas.addEventListener("mousemove", (e) => {
  if (!emu || document.pointerLockElement !== canvas) return;
  // Relative motion in Mac pixels (the canvas is scaled for display).
  const s = canvas.getBoundingClientRect().width / canvas.width;
  emu.mouse_move(Math.round(e.movementX / s), Math.round(e.movementY / s));
});
canvas.addEventListener("mousedown", (e) => emu && e.button === 0 && emu.mouse_button(true));
window.addEventListener("mouseup", (e) => emu && e.button === 0 && emu.mouse_button(false));
canvas.addEventListener("contextmenu", (e) => e.preventDefault());

function key(e, down) {
  if (!emu || document.pointerLockElement !== canvas) return;
  if (e.ctrlKey && e.altKey) {
    document.exitPointerLock();
    return;
  }
  const code = ADB[e.code];
  if (code === undefined) return;
  e.preventDefault();
  if (!e.repeat) emu.key(code, down);
}
window.addEventListener("keydown", (e) => key(e, true));
window.addEventListener("keyup", (e) => key(e, false));
