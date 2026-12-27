# Contributing to Anubus

This file is the map of the repository: what each crate does, how to build and test it, the rules every change follows, and where the hardware findings are written down.

The hardware findings, ROM addresses, register maps and bring-up notes are in `docs/`. Read the file for the machine or subsystem you are working on before changing it.

## Workspace (`crates/`)

| Crate | Role |
|---|---|
| `mac-core` | `Machine` trait, disk images, partition maps (`partition`), HFS/HFS Plus/MFS and ISO 9660 (`iso9660`) reading, Disk Copy 6 NDIF and wrapped images (`ndif`), the HFS writer (`hfs_build`), host folder packing, StuffIt and BinHex archives read and expanded on the host (`archive`, `stuffit`, `binhex`), classic StuffIt written (`sit_write`), ROM registry (`rom_db`), PCI expansion ROMs (`pci_rom`), boot ROMs built from Apple firmware updaters (`fw_update`), cue sheets for discs with audio tracks (`cdda`). |
| `mac-cpu-68k` | `no_std` 68000 core with 68020/030/040 variants, PMMUs and FPU; own `Bus` trait. |
| `mac-devices` | Peripherals: SCC, 5380 and 53C96 SCSI, MESH (`mesh`, the Beige G3's and the 8500's), ADB, Cuda (`cuda`, shared by the G3 and the LC 580), Valkyrie video (`valkyrie`), the CD drives' audio player (`cd_audio`), Apple's monitor sense codes (`sense`, the 8500's and the PDM's), the 128K's keyboard and quadrature mouse (`direct_input`), IWM, RTC, ASC, NuBus video card, DAFB, the DP83932 Sonic Ethernet (`sonic`), LocalTalk, NAT; the Power Mac I/O cells (DBDMA, ATA/ATAPI, Screamer, OHCI USB with HID devices); a PCI-to-PCI bridge (`pci_bridge`); PCI functions, cards and slots (`pci`: `PciCard`, `PciSlots`, `Card`, `CARDS`; the built-in `cmd646` Ultra ATA; the cards `usb_card`, `sym53c875`, `rage128_pci`, `voodoo2`, `vsa100`, `anubus_gfx`); the Anubus Virtual Display's ROM and Mac OS driver (`anubus_rom`, `anubus_ndrv`); the Rage 128 chip (`rage128`, `r128_engine`, its 3D engine `r128_3d`) shared by the G4's AGP card and the PCI card; the Voodoo2's and VSA-100's rasterisers (`voodoo2::raster`: the CPU reference, and wgpu render-pipeline and compute backends behind the feature `gpu`; `voodoo2::vsa_gpu` draws into a GPU copy of the VSA-100's memory); `gpu_host`, the one shared `wgpu::Instance` and the lock every GPU setup takes (the Vulkan loader crashed with parallel setups on Linux). |
| `mac-classic` | 68k machines: `Mac68k` (SE, Classic; the 128K and 512K, `Model::Mac128K`; the Plus, `Model::MacPlus`), `MacIIci` (also the IIsi, Classic II, LC III, SE/30, IIx and IIcx: `mac2::Board`), `Quadra700` (`quadra700/{bus,accel}.rs`; the Quadra 650 and 800's Wombat board in `quadra700/wombat.rs`, `Quadra700::new_wombat`), `Quadra630` (`q630`: the LC 580 / Performa 580CD); shared floppy and CD handling in `media68k`. |
| `ppc-core` | PowerPC 750 / 7400 (AltiVec), 604 and 601 (the POWER instructions, MQ, the real-time clock, unified BATs, memory-forced I/O segments: `power.rs`) interpreter and basic-block JIT (x86-64, feature `jit`; the emitter is `jit/emit.rs` with its instruction groups in `jit/emit/`); own `Bus` trait. |
| `ppc-g3` | Beige Power Macintosh G3, and the Blue and White G3 on its own board (`Board::Yosemite`), which the Power Mac G4 (PCI Graphics) shares. `lib.rs` holds `G3Bus`; `bus.rs`, `heathrow.rs`, `grackle.rs`, `interrupts.rs`, `dma.rs`, `drives.rs` and `timing.rs` its parts; `machine.rs` is `BeigeG3`, `state.rs` its save states, `input.rs` keys, pointer and console. The Beige G3's MESH takes SCSI disks (IDs 2 to 6 in the desktop app). |
| `ppc-g4` | Power Macintosh G4 "Sawtooth". |
| `ppc-tnt` | The PCI Power Macintoshes of 1995 ("TNT": 7500, 8500, 9500), the 8500/120 first (`Pm8500`, `TntBus`): the 604, Bandit and Chaos, Grand Central, the Hammerhead, Control video and the RaDACal (`control`), MESH and the 53C94 with their DBDMA channels (`scsi`), AWACS sound on the Screamer model with DBDMA channels 8 and 9 (`sound`). Reaches Open Firmware 1.0.5, plays the start-up chime and starts System 7.5.3 from a SCSI disk to the Finder, whose alert sounds play; in the desktop app as `pm8500` (`mac-desktop/src/pm8500.rs`); no floppy or Ethernet yet. |
| `ppc-pdm` | The NuBus Power Macintoshes of 1994 ("PDM": 6100, 7100, 8100; `Pdm`, `PdmBus`): the 601, the HMC, AMIC (VIA and Cuda, SCC, interrupts in 68k mode, the pseudo VIA2), the 53C94 with its pseudo-DMA port and AMIC's DMA channel, and the 8100's second chip on its internal bus with AMIC's second channel (`scsi`), the board's RAM and each model's SIMM banks (`Model::sockets`, `socket_sizes`, `PdmBus::ram_index`: the 7100's and 8100's eight windows, the 6100's one), the AWACS behind AMIC's sound buffers (`sound`), the on-board video and Ariel (`video`). Plays the chime, shows the "?" disk and starts System 7.5.3 from a SCSI disk (either 8100 bus) to the Finder with 16 to 128 MB (the 6100 with 8 to 72), whose alert sound plays; in the desktop app as `pm6100`, `pm7100` and `pm8100` (`mac-desktop/src/pdm.rs`); no floppy or Ethernet yet. |
| `mac-files` | Disk images as editable volumes for the disk manager: the volume model (folders and files with all their Mac metadata, edit operations) and safe saving (verified copy, `.bak`, refuses files changed elsewhere); new blank floppy and hard disk images (`blank`); previews (`picture`, `resource`, `preview`). |
| `mac-desktop` | Anubus, the native app: winit, the egui F12 window (menus and hardware pages; there is no menu bar), wgpu/softbuffer, cpal, TOML profiles in `configs/`. `main.rs` is the `App` and its start-up, with `App`'s methods by subject in `app_*.rs` and the event loop in `event_loop.rs` (`pacing.rs` the speed, `input.rs` the host keys); `builder.rs` builds machines, `actions.rs` handles menu actions, `draw.rs` presents, `viewport.rs` places the picture in the window and maps the pointer, `capture.rs` saves screenshots and records video, `clipboard.rs` carries text between the host's clipboard and the Mac's, `serial_link.rs` joins the serial ports to host TCP sockets or files. `g3.rs`, `g4.rs`, `pm8500.rs` and `pdm.rs` put the Power Macs behind `mac_core::Machine` (`Mac` in `machine.rs` holds every machine); `second.rs` is the second screen's window (a PCI display card); `props.rs` is the F12 settings window, a `mac_ui::EguiWindow` that draws `panel.rs` (the window and shared widgets; one file per page in `panel/`); `explorer.rs` is the Disk Explorer (the disk manager's file list, read-only). `packcache.rs` decides whether a host folder's image can be reused; `packjob.rs` packs host folders on a thread behind the window. |
| `mac-ui` | The egui software rasteriser (`soft`) and the egui desktop window (`window::EguiWindow`) that `mac-desktop` and `mac-disk-manager` share. |
| `mac-disk-manager` | The Anubus Disk Manager (library and binary): two panes of disk images or host folders, copy/move/edit/Get Info/export/import with undo and safe saving. `browser.rs` the file list (also the Disk Explorer's), `pane.rs` one side, `manager.rs` commands and dialogs without a window, `view.rs` drawing, `main.rs` the window, `romtool.rs` the `extract-rom` command (boot ROMs from firmware updaters; also the toolbar's Extract ROM..., `Cmd::ExtractRom`), `marktool.rs` the `mark-driver` command (Apple's driver mark for older SCSI disk images). |
| `mac-web` | wasm-bindgen wrapper and `web/` glue (compact Macs). |

## Build and test

```
cargo build --workspace
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p mac-desktop            # opens the configuration chooser; `-- --last` boots the last profile
cargo run --release -p mac-disk-manager       # the disk manager; `-- LEFT RIGHT` opens images or folders in its panes; `-- extract-rom UPDATE OUT.rom` builds a boot ROM
```

**Tests that need no ROM or disk** run with `cargo test --workspace` (debug is fine): CPU instruction tests, device models, file systems, profile and UI logic.

**Tests that boot real ROMs and disks** pass without checking anything when a file is missing or the build is a debug build, and say so: one `skipped: missing <file>` or `skipped: <reason>` line per reason on standard error, always shown (`mac_core::fixtures`: `read`, `read_any`, `exists`, `locate`, `skip`; use these in new tests, never a bare `eprintln!` and `return`). Run them with `--release`. Fixtures live in the git-ignored `roms/` and `disks/` ([disks/README.md](disks/README.md)); set `ANUBUS_FIXTURES_DIR` to read the ones missing there from a collection kept elsewhere. Use the path `locate` returns for every later open or copy, and boot copies in a `ScratchDir` made with `fixtures::copy`, never a shared image. The disk images the app also boots in place have read-only golden copies in the collection's `golden/` folder, which `locate` prefers; `scripts/fixture-tests.sh` checks them against `scripts/fixture-hashes.sha256` before building (`--check` alone). `sh scripts/fixture-tests.sh [cargo args]` runs them in release with `ANUBUS_REQUIRE_FIXTURES=1`, under which a missing file (a skip reason starting `missing `) fails instead of skipping. A fresh clone with no files passes `cargo test --workspace`; keep it so ([docs/testing.md](docs/testing.md)).

| What | Command |
|---|---|
| 68000 against the Tom Harte suite | `scripts/fetch_harte_tests.sh`, then `HARTE_STRICT=1 cargo test --release -p mac-cpu-68k --test harte -- --nocapture` |
| 128K/512K, Plus, SE, Classic, SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III, Quadra 700/900/950/650/800, LC 580 | `cargo test --release -p mac-classic` (tests `boot_mac128k`, `boot_macplus`, `boot_se`, `boot_se30`, `boot_floppy`, `screen_buffer`, `boot_iici`, `boot_iisi`, `boot_classic2`, `boot_lcii`, `boot_lciii`, `boot_quadra700`, `boot_quadra900`, `boot_quadra950`, `boot_quadra800`, `boot_lc580`, `scsi_probe`) |
| Beige G3 | `cargo test --release -p ppc-g3 --test open_firmware` / `--test mac_os` / `--test mac_os_hd` |
| Blue and White G3 | `cargo test --release -p ppc-g3 --test blue_white`; Mac OS 9.2.2 installed from its CD on it and on the G4 (PCI Graphics): `--test install_yosemite` |
| Power Mac 8500 | `cargo test --release -p ppc-tnt --test rom_start`; System 7.5.3 installed from its CD: `--test install`; in the app: `cargo test --release -p mac-desktop the_8500` |
| Power Mac 6100, 7100, 8100 | `cargo test --release -p ppc-pdm --test rom_start` |
| Sawtooth G4 | `cargo test --release -p ppc-g4 --test open_firmware` / `--test mac_os` / `--test mac_os_hd` / `--test big_disk` / `--test anubus` / `--test mac_os_x` / `--test two_gigabytes` |
| Desktop machines end to end | `cargo test --release -p mac-desktop` |
| Disk manager volumes (rewrites of real images) and the app | `cargo test --release -p mac-files -p mac-disk-manager`; the rewritten disk booted: `cargo test --release -p mac-classic --test boot_iici rewrote`; a blank disk it made mounted: `... boot_iici blank_disk`; an archive of ours unpacked by StuffIt Expander in the Mac: `... boot_iici stuffit_expander` |

A local `.cargo/config.toml` (git-ignored) may move the build output out of `target/`; nothing in the code depends on the location, and `cargo metadata` gives it.

`--profile fast` (release without link-time optimisation) relinks in about a second after a change, against about 13 for `--release`, and runs the boot suites roughly a quarter slower: use it when iterating on one test, `--release` for a full run.

Each machine has a headless runner in its crate's `examples/` (`mac128k`, `macplus`, `se30`, `classic_script`, `quadra700`, `q630`, `iici`, `g3`, `of_prompt`, `pm8500`, `pdm`), driven by environment variables listed in its doc. Work on a copy of a user's disk image: a boot writes to it.

## Rules

- **Zero warnings.** `cargo clippy --workspace --all-targets -- -D warnings` must pass. No blanket `#[allow]`; justify any targeted one with a comment.
- `unsafe` is denied workspace-wide, with one exception: `ppc-core/src/jit/native.rs`, the PowerPC JIT's entry into compiled code and its calls back (see docs/ppc-core.md, "The JIT"). Keep it to that file, each use with its `SAFETY` comment.
- `mac-cpu-68k` stays `no_std` and allocation-free, and the 68000 default must keep passing the full Harte suite (state, cycles, address-error frames).
- **Never commit ROMs, system software or disk images**: `roms/`, `disks/` and `pram/` (all but their READMEs), `captures/` and the image extensions are git-ignored. Tests that need them must skip gracefully when they are absent.
- **Findings go in `docs/`.** When a change teaches something about the hardware or a guest (an address, a register's behaviour, why a boot stalled, what was and was not verified), add it to the relevant file below and correct any statement it supersedes in place.

## The user wiki (`wiki/`)

The user documentation (installing, the app's windows and settings, ROMs and disks, each machine) is the wiki in `wiki/`, one Markdown page per file, linked as `[Text](Page-Name)`. It is kept here and changed with the code it describes; the project wiki is a published copy of it, never edited directly. Update the matching page when a change alters what a user sees.

```
sh scripts/publish-wiki.sh WIKI_REPO           # commit in a fresh clone of the wiki, to look at first
sh scripts/publish-wiki.sh WIKI_REPO --push    # and push it
sh scripts/publish-wiki.sh WIKI_REPO --gitlab --push
```

`WIKI_REPO` is the wiki's clone URL (on GitHub and Gitea the project's with `.wiki.git` for `.git`). The script refuses uncommitted changes in `wiki/`, removes pages that are no longer there, and names the commit after the source revision. `--gitlab` renames `_Sidebar.md` to GitLab's `_sidebar.md` and leaves out `_Footer.md`, which GitLab does not use.

## The app's home folder

The app finds `configs/`, `roms/`, `pram/` and `disks/` through `config::repo_root()` (`data_root`). It takes the first of: the folder named by `ANUBUS_HOME`; the nearest folder at or above the executable that holds `configs/` or `roms/`; the checkout it was built from, while that exists; the executable's own folder. Tests always use the checkout.

## Documentation (`docs/`)

| File | Read it when working on |
|---|---|
| [cpu-68k.md](docs/cpu-68k.md) | 68k cores: Harte options, 68020/030/040, FPU, PMMU. |
| [compact-macs.md](docs/compact-macs.md) | 128K/512K, Plus, SE and Classic (`Mac68k`); the SE/30, IIx and IIcx (`mac2::Board`). |
| [mac-iici.md](docs/mac-iici.md) | IIci: memory map, RBV, interrupts, floppy HLE, 5380 addresses. The IIsi: its identification, overlay, Egret. The Classic II (the V8-family Eagle), the LC III (Sonora, its colour video and monitor sense) and the LC II (the V8's colour video, 10 MB limit) (last sections). |
| [quadra-700.md](docs/quadra-700.md) | Quadra 700: memory map, 53C96, DAFB, floppy HLE, PRAM and 32-bit addressing, QuickDraw fast path. |
| [quadra-900.md](docs/quadra-900.md) | Quadra 900: the 700's board with Egret, the SWIM and SCC IOPs, two 53C96 chips, five NuBus slots; soft power. The Quadra 950 on the same board (last section). |
| [quadra-800.md](docs/quadra-800.md) | Quadra 650 and 800 (the Wombat board): the shared ROM and board ID, djMEMC banks, the I/O block, DAFB II, the Sonic Ethernet and its Mac driver. |
| [quadra-630.md](docs/quadra-630.md) | LC 580 / Performa 580CD (the Quadra 630 family): F108 and PrimeTime II map, Cuda, Valkyrie video, 53C96 and ATA, interrupts; what boots. |
| [nubus-video.md](docs/nubus-video.md) | The Anubus Virtual Display's NuBus card for the 68k Macs (`anubus-gfx`, once `color-video`) and its 68k driver. |
| [anubus-display.md](docs/anubus-display.md) | The Anubus Virtual Display (`anubus-gfx`): the PCI card's registers, its built-in ROM, the Mac OS driver that runs in the emulator, its built-in 3D (a Voodoo2's engine as its second function), its settings. |
| [ppc-core.md](docs/ppc-core.md) | PowerPC interpreter: MMU, caches, AltiVec, speed. |
| [ppc-g3.md](docs/ppc-g3.md) | Beige G3: Heathrow, Cuda, Open Firmware, ATA/DBDMA, ATI Rage, Screamer, floppy, Ethernet, Mac OS bring-up. The Blue and White G3 (last section): its boot ROM from the firmware updater, Paddington behind the 21154, the CMD646, the Rage 128's 3D, the Power Mac G4 (PCI Graphics), what runs. |
| [power-mac-8500.md](docs/power-mac-8500.md) | Power Macintosh 8500 (`ppc-tnt`): the ROM, memory map, Grand Central's cells and interrupts, what the start-up needed, the diagnostics runner, SCSI, AWACS sound. |
| [power-mac-pdm.md](docs/power-mac-pdm.md) | Power Macintosh 6100/7100/8100 (`ppc-pdm`): the ROM, memory map, HMC, AMIC's cells and interrupts, SCSI (pseudo-DMA, the host's ID in PRAM, the 8100's second bus), video, sound, the runner. |
| [ppc-g4.md](docs/ppc-g4.md) | Sawtooth G4: UniNorth, KeyLargo, PMU, OpenPIC, USB, Rage 128, Mac OS 9.2.2 and Mac OS X 10.2 bring-up. |
| [storage-and-hfs.md](docs/storage-and-hfs.md) | Disk images, SCSI CD-ROM and live disc changes, HFS/HFS Plus, MacBinary, host folder disks, StuffIt/BinHex expansion. |
| [testing.md](docs/testing.md) | Tests and their fixtures: what runs on a fresh clone, `mac_core::fixtures` and strict mode, the inventory of tests that need Apple's files and what runs without them. |
| [test-matrix.md](docs/test-matrix.md) | The per-machine test matrix (Classic to the G4 under Mac OS X): each configuration's profile (`configs/matrix/matrix-*.toml`), checklist and results. |
| [desktop-app.md](docs/desktop-app.md) | Desktop app: the F12 window and its menus, screenshots and video, profiles, presets, validation, ROM discovery, rendering, flags; web frontend. |

The machine docs are chronological notebooks: a later section corrects an earlier one, and each file opens with the current status. Many sections end with what was **not verified**; treat those as open.
