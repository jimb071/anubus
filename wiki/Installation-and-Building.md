# Installation and Building

Anubus is distributed as source code: you build it yourself with Rust's `cargo`. This page lists what each operating system needs, how to build and run the emulator and the Disk Manager, which build profile to use, and which folders the application reads and writes. It ends with how to update and which optional features exist.

## Prerequisites

### All systems

- **Rust, stable**, installed with [rustup](https://rustup.rs). Use a recent stable release: the project has been built with Rust 1.96 on Linux and 1.99 on Windows. Run `rustup update` if your toolchain is older.
- **Git**, to clone the repository and to update it later.
- About 2 GB of free disk space for the build output.
- A 64-bit little-endian host. The desktop application refuses to compile for a big-endian one.

### Windows

Rust is all that is needed. Install Rust with the default MSVC toolchain (rustup offers to install the Visual Studio Build Tools if they are missing).

- The build embeds the Anubus icon and product name into `mac-desktop.exe` and `mac-disk-manager.exe`. If no resource compiler is found the build still succeeds, with a warning, and the programs simply have no icon.
- GPU presentation uses **Vulkan** (wgpu's DirectX 12 backend is not built). Any current AMD, NVIDIA or Intel driver provides Vulkan. Without it the app falls back to its software renderer automatically.

### Linux

The audio and windowing libraries need their development packages.

On Arch, CachyOS or Manjaro:

```
sudo pacman -S --needed alsa-lib systemd-libs libxkbcommon wayland vulkan-icd-loader pkgconf
```

On Debian or Ubuntu:

```
sudo apt install libasound2-dev libudev-dev libxkbcommon-dev libwayland-dev libvulkan1 pkg-config
```

Notes for Linux:

- Both X11 and Wayland are supported in the same build; the one in use is picked at run time.
- File dialogs go through the **XDG desktop portal** (no GTK is linked), so a portal service (`xdg-desktop-portal` with a backend for your desktop) must be running for Open and Save dialogs to appear.
- The Vulkan loader (`vulkan-icd-loader`, `libvulkan1`) and your GPU's Vulkan driver are needed for GPU presentation and for the GPU rasterisers of the 3dfx and ATI cards. Without them everything is drawn on the CPU.
- Under a tiling window manager the window is sized by the compositor, so the Mac's picture is usually scaled by a fraction. The **Sharp** and **Nearest** options on the Display page keep pixels crisp (see [Display and Video](Display-and-Video)).

### macOS

Building on macOS has not yet been tested. The dependencies (winit, wgpu with its Metal backend, cpal, native file dialogs) support macOS, so it is expected to build with Rust alone, but no one has confirmed it. On Apple Silicon the PowerPC JIT is not available (it is x86-64 only) and the Power Macs run on the interpreter, which is slower.

## Getting the source

```
git clone https://github.com/jimb071/anubus.git
cd anubus
```

All commands below are run from the root of the checkout.

## Building

Build everything optimised:

```
cargo build --release
```

or only the two applications:

```
cargo build --release -p mac-desktop -p mac-disk-manager
```

The first build takes several minutes; later builds only recompile what changed.

### Running

```
cargo run --release -p mac-desktop          # Anubus, the emulator
cargo run --release -p mac-disk-manager     # the Anubus Disk Manager
```

Arguments for the program go after `--`:

```
cargo run --release -p mac-desktop -- --last
cargo run --release -p mac-disk-manager -- disks/System_7.0.1.hda disks/
```

Every flag is described on [Command Line](Command-Line).

### Where the programs land

Cargo puts the executables in its target folder, by default `target/` in the checkout:

| Build | Executables |
|---|---|
| `--release` | `target/release/mac-desktop`, `target/release/mac-disk-manager` (`.exe` on Windows) |
| `--profile fast` | `target/fast/...` |
| debug (no flag) | `target/debug/...` |

If you have set `CARGO_TARGET_DIR` or a `.cargo/config.toml` that moves the build output, the executables are there instead; `cargo metadata --format-version 1` prints the `target_directory` in use.

You can start the executables directly instead of through `cargo run`, or copy them elsewhere: read "The folders the app uses" below for where a copy keeps its files.

### Build profiles

| Profile | Command | Use it for | Trade-off |
|---|---|---|---|
| Release | `--release` | Running the emulator. | Link-time optimisation: the fastest emulation, about 13 s to relink after a change. |
| Fast | `--profile fast` | Rebuilding often (for example while trying a change). | No link-time optimisation: relinks in about a second, emulates roughly a quarter slower. |
| Debug | (no flag) | Development only. | Far too slow for running a Mac. The emulator crates are optimised even in debug builds, but the application is not. |

Always run the emulator from a `--release` (or `fast`) build.

## The folders the app uses

Anubus keeps all of its files under one folder, its **home**, which it chooses at start-up (the first that applies):

1. The folder named by the environment variable `ANUBUS_HOME`, if it is set.
2. The nearest folder at or above the executable that holds a `configs/` or `roms/` folder. A build in the checkout's own `target/` finds the checkout this way, and so does a copy of `mac-desktop` placed in a folder with its own `configs/` or `roms/` beside it (a portable install).
3. The checkout the program was built from, while it still exists (for a build whose output is somewhere else).
4. The executable's own folder.

To run a copy of Anubus away from the source, put `mac-desktop` in a folder, create `roms/` beside it with your ROMs, and start it: it uses that folder and creates the others as it needs them.

Paths in profiles, and relative paths given on the command line (`--disk disks/x.dsk`), are relative to the home folder, not to the current directory.

| Folder | What goes there | Who creates it |
|---|---|---|
| `roms/` | Your ROM images. Sub-folders are searched; file names do not matter (ROMs are recognised by their contents). Expansion ROMs for PCI cards go in `roms/PowerPC/expansion/`. See [ROMs](ROMs). | You. Only its `README.md` is in the repository. |
| `disks/` | Your floppy, hard disk and CD images. The default configurations start with empty drives: mount an image from here, or from anywhere. See [Disk Images and Drives](Disk-Images-and-Drives). | You. Only its `README.md` is in the repository. |
| `configs/` | Configuration profiles (`.toml`), one per machine setup. The app writes a default profile for each model and preset on first start, and also keeps `configs/.last` (the last profile used), `configs/.seeded` (the profiles it has written) and `configs/desktop-<model>.txt` (the last desktop size, for the Desktop scale). See [Configuration Profiles](Configuration-Profiles). | The repository holds three base profiles; the app adds the rest. `configs/matrix/` holds the developers' test profiles, which the app does not list. |
| `pram/` | Each model's parameter RAM: `pram-<model>.bin` (256 bytes) and, for the Power Macs with Open Firmware, `nvram-<model>.bin`. Delete a model's file to "zap the PRAM". | The app, on first need. |
| `states/` | Save states, including the quick state `quick-<profile name>.state` written by **F5**. See [Save States](Save-States). | The app. |
| `captures/` | Screenshots (PNG) and video recordings (MP4); the save dialogs start here. | The app. |
| `prints/` | What the Mac prints: ImageWriter output as `.imagewriter` plus a PNG per page, LaserWriter jobs as `.ps` and `.txt` (and `.pdf` when Ghostscript is installed). See [Printing](Printing). | The app. |
| `sounds/` | Optional: `sounds/quadra_chime.wav`, a recording of the Quadra start-up chime that the app plays in place of the Quadra 700/900's own (which is hardware-compressed and not reproduced). Not shipped; without it the Quadra 700 and 900 start silently. | You, if you want the chime. |

Git ignores everything in these folders except their README files, and also ignores ROM and disk image extensions anywhere in the tree, so your files are never committed by accident.

## Updating

```
git pull
cargo build --release -p mac-desktop -p mac-disk-manager
```

What survives an update:

- **Profiles** in `configs/` are kept. Settings added in a newer version get their defaults when an older profile is read. New default profiles (for models added since) are written at the next start; a default profile you deleted is not written again.
- **PRAM and NVRAM** in `pram/` are kept.
- **Disk images** are never changed by an update.
- **Save states** may stop loading. When a machine's emulation gains new state, its save-state format number goes up and older states of that machine are refused with the message "this state was saved by another version of the emulator". Start the Mac from its disks instead. Before updating, shut the Macs you care about down properly (Special > Shut Down) rather than relying on a state.

## Optional features and switches

| Feature | Default | What it does | How to change it |
|---|---|---|---|
| PowerPC JIT (`ppc-core` feature `jit`) | On, on x86-64 hosts | Compiles PowerPC code to native x86-64 for the Power Macs. Other hosts always use the interpreter. | Set the environment variable `PPC_NOJIT` (any value) when starting the app to run the interpreter instead, for example to rule out a JIT problem. The JIT's instruction cache size is on the CPU, ROM & RAM page (see [Hardware Properties Window](Hardware-Properties-Window)). |
| GPU rasterisers (`mac-devices` feature `gpu`) | Always built into `mac-desktop` | Lets the 3dfx Voodoo cards and the ATI Rage 128 / Radeon 7500 draw 3D on the host GPU through wgpu. | Chosen per card on the Expansion Slots page; without a usable GPU adapter the cards fall back to the CPU. See [Expansion Cards](Expansion-Cards). |
| GPU presentation | Automatic | Draws the Mac's picture through wgpu (Vulkan, or Metal on macOS), falling back to a software surface when no adapter is found or presenting fails. | `--renderer auto\|gpu\|software` or the `MAC_RENDERER` environment variable. See [Command Line](Command-Line). |
| Video encoder | Built in | Records MP4 with the bundled OpenH264 encoder (video only). If `ffmpeg` is on the `PATH`, it is used instead and the sound is recorded too. | Install ffmpeg, or point `MAC_FFMPEG` at it. See [Display and Video](Display-and-Video). |

A note on the built-in H.264 encoder: it is Cisco's OpenH264 compiled from source. Cisco's patent cover applies only to the binaries Cisco itself distributes, which matters if you give a build of Anubus to others.

## Building the web frontend

The WebAssembly build of the SE and Classic has its own steps (a wasm target and `wasm-bindgen-cli`); see [Web Frontend](Web-Frontend).

## Checking the build

`cargo test --workspace` runs the tests that need no ROMs or disks (processor, devices, file systems, application logic) and should pass on a fresh clone. The tests that boot real Apple software need your own files and a `--release` build; without the files they pass while printing `skipped: missing <file>`. This is only of interest if you change the code.
