# Web Frontend

Anubus has a small WebAssembly build that runs a Macintosh SE or Macintosh Classic in a web browser. It is a single page: you choose a ROM and disk images from your computer, press Start, and the Mac runs on a canvas with sound, keyboard and mouse. It is much simpler than the desktop application: two models, no settings window, no save states, and nothing is written back to your files. This page explains how to build it, serve it, and use it.

## What it offers

| | |
|---|---|
| Models | Macintosh SE and Macintosh Classic only |
| ROM | Your own SE (`B2E362A8`) or Classic (`A49F9914`) ROM. The page accepts a 256 KB or 512 KB file |
| Memory | 1, 2 or 4 MB |
| Floppies | Drive 1 (internal) and drive 2 (external, inserted once the Finder runs). Raw or Disk Copy 4.2 images. The SE reads 800K disks only; the Classic reads 800K and 1.44 MB |
| Hard disks | SCSI ID 0 (a partitioned `.hda` image) and SCSI ID 1 (a `.hda`, or a bare `.hfv` volume wrapped with Apple's SCSI driver, which you supply) |
| Screen | 512x342, black and white, scaled up in the page |
| Sound | Yes, through the browser's audio (an AudioWorklet) |
| Keyboard and mouse | Yes, with pointer lock |

The ROM and disk images are read by the page in your browser and never leave your computer: there is no server-side part.

## Building

You need, besides the Rust toolchain:

1. The WebAssembly target:

   ```
   rustup target add wasm32-unknown-unknown
   ```

2. The `wasm-bindgen` command-line tool, **at exactly the version of the `wasm-bindgen` crate in `Cargo.lock`** (0.2.130 at the time of writing; check with `grep -A1 'name = "wasm-bindgen"' Cargo.lock`):

   ```
   cargo install wasm-bindgen-cli --version 0.2.130 --locked
   ```

   A mismatched version fails with an error about the schema version.

3. Build from the root of the checkout:

   ```
   sh scripts/build_web.sh
   ```

   The script builds `mac-web` in release mode for `wasm32-unknown-unknown`, finds Cargo's target folder (wherever it is configured to be), and runs `wasm-bindgen` to write the JavaScript glue and the `.wasm` file into `crates/mac-web/web/pkg/`. On Windows, run it from Git Bash or another POSIX shell.

The `pkg/` folder is generated and git-ignored; rebuild after updating the source.

## Serving

The page must be loaded over HTTP, not opened as a file: browsers refuse to load WebAssembly modules and audio worklets from `file://` URLs. Any static web server will do. With Python:

```
python -m http.server -d crates/mac-web/web 8080
```

Then open `http://localhost:8080` in the browser. `localhost` counts as a secure context, which the audio worklet needs; if you serve the page to other computers, serve it over HTTPS.

The folder to publish is `crates/mac-web/web/`: `index.html`, `main.js`, `audio-worklet.js` and the generated `pkg/`.

## Using it

1. **ROM**: choose your SE or Classic ROM file. The Start button becomes active and the status line shows the ROM's size.
2. **Machine**: Macintosh SE or Macintosh Classic. It must match the ROM.
3. **RAM**: 1024, 2048 or 4096 KB (4 MB is the default).
4. Optionally, the disks:
   - **Floppy**: the start-up floppy for drive 1.
   - **SCSI hard disk image**: a partitioned `.hda` at SCSI ID 0.
   - **Second floppy**: for the external drive; it goes in once the Finder is running.
   - **Second SCSI disk**: at ID 1, a `.hda` or a bare `.hfv`.
   - **SCSI driver**: Apple's SCSI driver file, needed only to wrap a bare `.hfv` given as the second SCSI disk.
5. Press **Start**. The first 100 frames (the start-up chime) play in real time, then the silent part of the cold start runs as fast as possible (at most 6,000 frames) and the Mac continues in real time at 60.15 frames a second.
6. **Click the screen** to capture the keyboard and mouse (pointer lock). Clicking also starts the sound if the browser held it back.
7. **Ctrl+Alt** releases the pointer. In most browsers Esc also ends pointer lock.

If a floppy does not suit the drive (for example a 1.44 MB disk in an SE), the status line says "This machine's drive cannot read that disk image (an SE reads 800K only; choose Macintosh Classic)." An error while starting (an unknown model, a ROM of the wrong size, RAM that is not 1, 2 or 4 MB) is shown in the status line as "Error: ...".

### Keys

The page maps keys by their position on a US keyboard:

| Host key | Mac key |
|---|---|
| Alt (either) | Option |
| Meta / Windows key (either) | Command |
| Ctrl | Control |
| Arrow keys | Arrow keys |
| Letters, digits, punctuation, Return, Tab, Space, Backspace (Delete), Esc, Caps Lock, Shift | The same keys |

The keypad and function keys are not mapped. Key repeat from the host is ignored (the Mac repeats keys itself). Only the left mouse button is used; the context menu is suppressed on the canvas.

## Limitations

- **Two models only**: the SE and the Classic. The other compact Macs and every later model need the desktop application.
- **No saving**: disk images live in the browser's memory. Whatever the Mac writes to them is lost when the page is closed or reloaded. There is no way to download a changed image from the page.
- **No save states, no PRAM persistence**: each start is a cold start with fresh parameter RAM.
- **No disk changes after Start**: floppies and hard disks are chosen before pressing Start (the second floppy is inserted automatically once the Finder runs). Reload the page to start again with other disks.
- **No CD-ROM, networking, printing, serial ports or clipboard exchange.**
- The page shows a fixed 1024-pixel-wide canvas (narrower in a small window) with pixelated scaling; there is no full-screen button, though the browser's own full-screen view works.

## For developers

The wrapper is `crates/mac-web/src/lib.rs` (an `Emulator` object with `new(rom, model, ram_kb)`, `insert_floppy`, `attach_hard_disk`, `step_frame`, `render`, `drain_audio`, `key`, `mouse_move`, `mouse_button` and a few more); the page's logic is `crates/mac-web/web/main.js`. `cargo test -p mac-web` runs the wrapper's tests natively, without a browser.
