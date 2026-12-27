# Anubus

<img src="icon/anubus_icon.png" alt="The Anubus icon" width="160">

**Anubus** is an emulator of classic Macintosh computers, written in Rust: from the 68000 compact Macs to the Power Macintosh G4. It runs Apple's own ROMs and system software unmodified, from the 1984 Macintosh's System 1.1 to Mac OS 9.2.2 and Mac OS X 10.2, in a native desktop application. With it comes the **Anubus Disk Manager**, a two-pane file manager for Macintosh disk images.

The Cargo packages keep their names: `mac-desktop` is Anubus, `mac-disk-manager` the Anubus Disk Manager.

No ROMs, system software or disk images are included. You supply your own (see [ROMs and disks](#roms-and-disks)).

## Machines

Thirty models, by family. The [wiki](wiki/Home.md) has a page for each family's details ([Supported Machines](wiki/Supported-Machines.md)): the RAM offered, the drives, what has been started on each, and what is missing.

| Family | Models | Processor | Known to start | Notes |
|---|---|---|---|---|
| Compact Macs | Macintosh 128K, 512K, Plus, SE, SE FDHD, Classic | 68000 | System 1.1 (128K/512K); System 6.0.3 to 7.0.1 | Floppies (400K, 800K, 1.44 MB on the SE FDHD and Classic), SCSI from the Plus on, LocalTalk, printing. The 128K and 512K have the original keyboard and mouse and no SCSI, as the real machines. |
| Mac II family | SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III | 68030 | System 6.0.3 to 7.5.3 | Built-in video or a NuBus card, floppies, SCSI disks and CD-ROM. |
| Quadras and Centrises | Quadra 700, 900, 950, 610, 650, 800; Centris 610, 650 | 68040 (68LC040 in the Centris 610) | System 7.0.1 to Mac OS 8.1 | NuBus video cards up to 5120x1440, floppies, SCSI disks and CD-ROM; built-in Ethernet (through a NAT) on the 610, 650 and 800 and the Centrises. |
| LC 580 / Performa 580CD | | 68LC040 | System 7.5.1, 7.5.3 | SCSI and the internal ATA disk, a CD-ROM drive; no floppy. |
| NuBus Power Macs | Power Macintosh 7100/66, 8100/80 | PowerPC 601 | System 7.5.3 | SCSI disks and CD-ROM (the 8100 on both of its buses), on-board video at 640x480, AWACS sound, ADB. No floppy or Ethernet yet. |
| PCI Power Mac | Power Macintosh 8500/120 | PowerPC 604 | System 7.5.3 | SCSI on MESH and the 53C94, Control video, AWACS sound. No floppy or Ethernet yet. |
| Power Mac G3 | Beige; Blue & White | PowerPC 750 | Mac OS 8.5 to 9.2.2 (Beige); 9.2.2 (Blue & White) | ATA and ATAPI, SCSI disks on the Beige G3's MESH, ATI video up to 1600x1200, sound, a 1.44 MB floppy on the Beige, Ethernet through a NAT. |
| Power Mac G4 | Sawtooth (AGP Graphics); PCI Graphics | PowerPC 7400 (AltiVec) | Mac OS 9.2.2, Mac OS X 10.2 (Sawtooth) | Up to 2 GB of RAM, AGP Rage 128 or Radeon 7500 (Quartz Extreme), USB keyboard and mouse, Ethernet through the NAT. PCI cards: 3dfx Voodoo2 and Voodoo4/5 (Quake II runs on them), a PCI Rage 128 as a second screen, a SCSI card, a USB card, and the Anubus Virtual Display. |

Save states work on every model. Each machine's documentation in `docs/` says what was tested and what was not; much of the desktop application is covered by logic tests but has had little hands-on use. [docs/test-matrix.md](docs/test-matrix.md) has the checklist each machine was run through, and the results.

## Building

Rust (stable) is all that is needed on Windows and macOS. On Linux the audio and windowing libraries need their development packages.

On Arch, CachyOS or Manjaro:

```
sudo pacman -S --needed alsa-lib systemd-libs libxkbcommon wayland vulkan-icd-loader pkgconf
```

On Debian or Ubuntu:

```
sudo apt install libasound2-dev libudev-dev libxkbcommon-dev libwayland-dev libvulkan1 pkg-config
```

The Vulkan loader (`vulkan-icd-loader`, `libvulkan1`) and your GPU's Vulkan driver are only needed for the Voodoo2's GPU rasterisers. Without them the card draws on the CPU.

```
cargo build --release
cargo run --release -p mac-desktop        # Anubus
cargo run --release -p mac-disk-manager   # the Anubus Disk Manager
```

There are two optimised build profiles:

| Profile | Use it for | Trade-off |
|---|---|---|
| `--release` | Running the emulator; a full run of the test suites. | Link-time optimisation: fastest emulation, about 13 s to relink after a change. |
| `--profile fast` | Iterating on one test that boots a ROM. | No link-time optimisation: relinks in about a second, runs about a quarter slower. |

## ROMs and disks

Put ROM images under `roms/` (sub-folders are searched). They are recognised by checksum, not by file name, so any name works. The F12 panel shows which ROMs were found and whether they verify.

| Machine | ROM checksum | Size |
|---|---|---|
| Macintosh 128K / 512K | `28BA61CE` or `28BA4E50` | 64 KB |
| Macintosh Plus | `4D1F8172` (or `4D1EEEE1`, `4D1EEAE1`) | 128 KB |
| Macintosh SE / SE FDHD | `B2E362A8` / `B306E171` | 256 KB |
| Macintosh Classic | `A49F9914` | 256 KB |
| SE/30, IIx, IIcx | `97221136` | 256 KB |
| IIci / IIsi / Classic II / LC II | `368CADFE` / `36B7FB6C` / `3193670E` / `35C28F5F` | 512 KB |
| LC III | `ECBBC41C` | 1 MB |
| Quadra 700 and 900 / Quadra 950 | `420DBFF3` / `3DC27823` | 1 MB |
| Quadra 610, 650, 800; Centris 610, 650 | `F1ACAD13` | 1 MB |
| LC 580 | `06684214` | 1 MB |
| Power Macintosh 7100, 8100 | `9FEB69B3` | 4 MB |
| Power Macintosh 8500 | `96CD923D` | 4 MB |
| Power Macintosh G3 (Beige) | `79D68D63` or `78F57389` | 4 MB |
| Power Macintosh G3 (Blue & White), G4 (PCI Graphics) | Boot ROM 1.1f4 (CRC32 `35C1363F`) | 1 MB |
| Power Macintosh G4 (Sawtooth) | Open Firmware 4.2.8f1 (CRC32 `EF98482C`) | 1 MB |

The two New World boot ROMs (the Blue & White G3's, also the G4 (PCI Graphics)'s, and the Sawtooth G4's) are not dumps: they are built from Apple's firmware updaters with `cargo run --release -p mac-disk-manager -- extract-rom UPDATER OUT.rom` ([Extracting ROMs from Firmware Updates](wiki/Extracting-ROMs-from-Firmware-Updates.md)).

Disk images go anywhere; `disks/` is the conventional place. Supported: raw floppy and hard disk images (`.dsk`, `.img`, `.hda`, `.hfv`), Disk Copy 4.2 images (also inside MacBinary, `.image.bin`), CD images (`.iso`, `.toast`, `.cdr`) and the emulator's own sparse hard disk format, which takes host space only for what the Mac has written.

[configs/README.md](configs/README.md) lists the ROMs (with their CRC32s) and the disk images the included profiles expect.

`roms/` and `disks/` are where your ROMs and disk images go ([roms/README.md](roms/README.md), [disks/README.md](disks/README.md)); git ignores everything in them but their READMEs, and the image file extensions everywhere. Never commit ROMs or system software. The app keeps PRAM in `pram/`, also ignored. It looks for these folders in its home: the folder named by `ANUBUS_HOME` when that is set, else the nearest folder at or above the executable that holds `configs/` or `roms/`, else the checkout it was built from, else the executable's own folder. The tests that boot real software find their files under `roms/` and `disks/`, or in a collection kept elsewhere named by `ANUBUS_FIXTURES_DIR`, and skip when they are missing.

## Using the desktop application

The user guide is the wiki in [`wiki/`](wiki/Home.md): installing, every page of the settings window, ROMs and disk images, installing Mac OS on each machine, moving files, networking, and troubleshooting. What follows is the short version.

`cargo run --release -p mac-desktop` opens on a list of configurations. Pick one and press Start, or attach drives first: nothing boots until you start it. `-- --last` boots the configuration you used last.

- **F12** opens Hardware Properties: model, ROM, RAM, display, drives, expansion slots, sound, network and input. The footer has Start, Apply, Save, Reset, Reboot, Close and Quit.
- **Click the screen** to capture the mouse and keyboard. Middle-click, Right Ctrl or Ctrl+Alt releases them. Left Alt and the Windows key are Command; Right Alt is Option.
- **F11** toggles fullscreen; **F5 / F9** save and load a quick state on the machines that have save states.
- **Floppies and CD-ROMs can be changed while the Mac runs**, from the Floppy Drive and SCSI Hard Disk menus or by dropping an image on the window. A mounted CD is ejected by the Mac itself, as on the real machine. On the 68k Macs this needs Apple's CD-ROM software in the System Folder (System 7.5 has it); without it a CD is seen at start-up only.
- **Hard disks, the model, RAM and the ROM** take effect at a restart. While the Mac runs the app asks whether to restart now or wait until the Mac restarts by itself.

### Moving files in and out

- **Shared host folder** (F12 > Drives, or drop a folder on the window): a folder on the host appears in the Mac as a disk. It is packed into a disk image each time the machine starts, and what the Mac changed is copied back when the disk is ejected, at restart and at quit. Changes on the host side show at the next start. Files with a resource fork come back as MacBinary (`.bin`).
- **Disk Explorer** (File > Disk Explorer): browse any HFS or HFS Plus image, or a drive of the running machine, and copy files or whole folders to the host.
- **Duplicate a Disk Image** (File menu): copy an image, for example before experimenting on it.
- **Pack Host Folder to HDA** (SCSI Hard Disk menu): a one-off disk image made from a folder.

### The Anubus Disk Manager

`cargo run --release -p mac-disk-manager` opens two panes, each a disk image or a host folder (`-- LEFT RIGHT` opens two at start). Copy and move between them, rename, edit Finder info, Get Info, export and import files (MacBinary, BinHex, AppleDouble), and make new blank floppy and hard disk images. Every change can be undone. Saving writes a verified copy and keeps a `.bak`, and it refuses a file that changed on disk in the meantime.

### Command line

Flags override the loaded configuration:

```
cargo run --release -p mac-desktop -- --model classic --disk disks/System_6.0.8.dsk
cargo run --release -p mac-desktop -- --model classic --hda disks/System_7.0.1.hda --scsi 3=disks/games.iso
cargo run --release -p mac-desktop -- --profile quadra700 --speed 0
```

| Flag | Meaning |
|---|---|
| `--profile NAME\|PATH`, `--no-profile`, `--last` | Which saved configuration to use. |
| `--model mac128k\|mac512k\|macplus\|se\|sefdhd\|classic`, `--rom PATH`, `--ram-kb N` | The machine. Other models are chosen in the app or a profile. |
| `--disk PATH`, `--disk2 PATH` | Floppy images for the internal and external drive. |
| `--hda PATH`, `--hda2 PATH`, `--scsi ID=PATH` | Hard disk images at SCSI ID 0, 1 or any ID. |
| `--speed N` | Speed limit; 0 is unthrottled. |
| `--renderer auto\|gpu\|software` | Presentation through wgpu or a software surface. |
| `--no-fast-boot`, `--skip-chime` | Start-up pacing. |
| `--help` | The whole list. |

There is also a WebAssembly frontend for the compact Macs: `sh scripts/build_web.sh`, then serve `crates/mac-web/web`.

## Layout

| Crate | Role |
|---|---|
| `mac-core` | The `Machine` trait frontends drive, disk image formats, HFS, HFS Plus and MFS, ISO 9660, StuffIt and BinHex, host folder packing, the ROM registry. |
| `mac-cpu-68k` | 68000 / 68020 / 68030 / 68040 cores with FPU and MMUs. `no_std`, no dependencies on the rest. |
| `ppc-core` | PowerPC 601, 604, 750 and 7400 (AltiVec) interpreter, and a basic-block JIT for x86-64. |
| `mac-devices` | Peripheral chips and cards shared by the machines: serial, SCSI, ADB, floppy, sound, video cards, ATA, DBDMA, USB, the PCI cards (Voodoo2, Voodoo4/5, Rage 128), the NAT. |
| `mac-classic` | The 68k machines: the compact Macs, the Mac II family, the Quadras and Centrises, the LC 580. |
| `ppc-pdm`, `ppc-tnt` | The NuBus Power Macs (7100, 8100) and the PCI Power Mac 8500. |
| `ppc-g3`, `ppc-g4` | The Beige and Blue & White G3 (and the G4 (PCI Graphics) on its board), and the Sawtooth G4. |
| `mac-desktop` | Anubus, the desktop application. |
| `mac-files`, `mac-disk-manager` | Disk images as editable volumes, and the Anubus Disk Manager. |
| `mac-ui` | The egui window and software rasteriser both applications use. |
| `mac-web` | The WebAssembly wrapper. |

The hardware findings behind each machine (memory maps, register behaviour, ROM addresses, what each bring-up bug turned out to be) are in [`docs/`](docs/), one file per machine or subsystem. [CONTRIBUTING.md](CONTRIBUTING.md) is the index, with the project's rules and the test suites by machine.

## Tests

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`cargo test --workspace` needs no ROMs or disks: it runs the processor, device, file system and application-logic tests.

The tests that boot real ROMs and system disks need `--release` and the files in place. A test whose files are missing does not fail; it passes without checking anything and says so on standard error, one line per reason:

```
skipped: missing roms/68040/Quadra700-900_420DBFF3.rom
skipped: missing disks/System_7.0.1.hda
skipped: debug build (run with --release)
```

So read those lines before trusting a green run. With everything in place:

```
cargo test --release --workspace
cargo test --release -p mac-classic --test boot_quadra700      # one machine
cargo test --profile fast -p mac-classic --test boot_iici a_cd  # one test, quick relink
HARTE_STRICT=1 cargo test --release -p mac-cpu-68k --test harte -- --nocapture
```

The last one checks the 68000 against the Tom Harte single-step suite (`scripts/fetch_harte_tests.sh` downloads it). [CONTRIBUTING.md](CONTRIBUTING.md) lists each machine's boot suites.

## License

[MIT](LICENSE). Apple's ROMs and system software are Apple's; this repository contains none of them.
