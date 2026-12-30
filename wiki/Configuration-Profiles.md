# Configuration Profiles

A configuration (also called a profile) describes one Mac: its model, memory, ROM, disks, cards, display and app settings. Each is a small TOML text file in the `configs/` folder. This page explains how configurations are created, saved and chosen at start-up, the ready-made presets, and every key you can put in a file, with examples.

## Where they live

Configurations are `.toml` files in `configs/`, in the Anubus home folder (normally the checkout Anubus was built from; see [Installation and Building](Installation-and-Building#the-folders-the-app-uses)). Next to them Anubus keeps two small files of its own:

| File | Holds |
|---|---|
| `configs/.last` | The configuration used last, for `--last`. |
| `configs/.seeded` | The default configurations Anubus has written, so one you delete is not written again. |
| `configs/.folders` | The folders you last chose a floppy, hard disk and CD-ROM image from. |

Other per-machine files live in their own folders: PRAM and NVRAM in `pram/` (`pram-<model>.bin`, `nvram-<model>.bin`), save states in `states/`, screenshots and videos in `captures/`, printouts in `prints/`.

## Working with configurations in the app

Everything is on **F12 > Configurations** (see [Hardware Properties Window](Hardware-Properties-Window#configurations)):

1. Pick a configuration in the list and **Load** it (or double-click it).
2. Change it on the other pages.
3. **Save** writes it back to its file; **Save As...** writes a new file.
4. **Start** (or **Reboot**) runs it.

The window title shows `*` when the configuration has unsaved changes, and **Quit** asks whether to save them.

**F12 > Quickstart** is a shortcut: choose a processor family, a model and one of Anubus's own configurations for it. These are always as they ship, without your disks; **Save** asks for a new name. Your saved configurations are on **F12 > Configurations**. Before the first start, large disks and CDs are read in the background: the window says so at the bottom, and **Start** pressed meanwhile starts the Mac as soon as they are read.

## What happens at start-up

| How Anubus is started | What it does |
|---|---|
| No options | Opens the settings window on the Configurations page, showing the configuration used last (or any saved one whose ROM is present). Nothing runs until you press **Start**. |
| `--last` | Starts the configuration used last at once. |
| `--profile NAME` | Starts that configuration. `NAME` can be a path to a `.toml` file, a file name in `configs/`, or a file name without `.toml`. If none matches, Anubus prints `no such profile ...` and exits. |
| `--no-profile` | Starts from the built-in defaults (a Macintosh SE with 4 MB). |

Other options (`--model`, `--rom`, `--disk`, `--hd`, `--scsi`, `--ram-kb`, `--speed` and more) change the configuration for that run only; when any is given, `.last` is not updated. See [Command Line](Command-Line).

If the configuration's ROM cannot be found, Anubus asks you for a ROM file, showing which ROM the model needs.

## Default configurations and presets

On its first start Anubus writes a set of configurations into `configs/`:

- **One default configuration per model**, named after the model's id (`se.toml`, `iici.toml`, `quadra700.toml`, `g3beige.toml`...). This is also what **F12 > Quickstart > Reset to Model Defaults** gives.
- **Three base configurations**: `se-6.0.3.toml`, `classic-6.0.8.toml` and `classic-7.0.1.toml`.
- **One file per preset**, named after the preset's id.

Their `rom` is filled in from the ROMs Anubus finds in `roms/` (see [ROMs](ROMs)). A default configuration you delete is not written again.

### The presets

Presets are configurations modelled on machines as Apple sold them.

| Preset id | Name |
|---|---|
| `mac-se-8` | Macintosh SE FDHD (8 MHz, 4 MB) |
| `mac-se30-16` | Macintosh SE/30 (16 MHz, 8 MB) |
| `mac-iici-25` | Macintosh IIci (25 MHz, 8 MB, System 7) |
| `mac-iisi-20` | Macintosh IIsi (20 MHz, 8 MB, System 7) |
| `mac-classic-ii` | Macintosh Classic II (16 MHz, 4 MB, System 7) |
| `mac-lc-ii` | Macintosh LC II (16 MHz, 4 MB, System 7) |
| `mac-lc-iii` | Macintosh LC III (25 MHz, 4 MB, System 7.5) |
| `quadra-700-25` | Macintosh Quadra 700 (25 MHz, 8 MB) |
| `quadra-900-25` | Macintosh Quadra 900 (25 MHz, 16 MB) |
| `quadra-950-33` | Macintosh Quadra 950 (33 MHz, 16 MB) |
| `quadra-650-33` | Macintosh Quadra 650 (33 MHz, 8 MB) |
| `quadra-800-33` | Macintosh Quadra 800 (33 MHz, 8 MB) |
| `centris-610-20` | Macintosh Centris 610 (20 MHz, 8 MB) |
| `quadra-610-25` | Macintosh Quadra 610 (25 MHz, 8 MB) |
| `centris-650-25` | Macintosh Centris 650 (25 MHz, 8 MB) |
| `pmac-6100-60` | Power Macintosh 6100/60 (60 MHz, 40 MB, 13-inch display) |
| `pmac-7100-66` | Power Macintosh 7100/66 (66 MHz, 40 MB, 13-inch display) |
| `pmac-8100-80` | Power Macintosh 8100/80 (80 MHz, 40 MB, 13-inch display) |
| `pmac-8500-120` | Power Macintosh 8500/120 (120 MHz, 64 MB, 13-inch display) |
| `g3-beige-desktop` | Power Macintosh G3 Desktop (64 MB, DDC monitor, Ethernet) |
| `g3-blue-white` | Power Macintosh G3 Blue & White (128 MB, Rage 128 card) |
| `g4-pci` | Power Macintosh G4/400 (PCI Graphics, 128 MB) |
| `g4-sawtooth-450` | Power Macintosh G4/450 (AGP Graphics, 128 MB) |
| `g4-sawtooth-500-max` | Power Macintosh G4/500 (AGP Graphics, 512 MB, two hard disks) |
| `g4-sawtooth-350-min` | Power Macintosh G4/350 (AGP Graphics, 64 MB, CD only) |
| `g4-sawtooth-750-compat` | Power Macintosh G4 board with a G3 (750) card, 400 MHz |

The presets come without disks: add a start-up disk or CD on **F12 > Quickstart** or **Drives** (see [Installing Mac OS](Installing-Mac-OS)).

## Validation

Every configuration is checked when it is loaded and while you edit it. Problems are shown above the footer of the settings window:

- **BLOCKED** problems stop it from starting. Examples: a RAM size the model never took (*... takes X of RAM, not N KB.*), SCSI disks on a 128K or 512K, an FPU on a model without one, a model that is not emulated, a G4 processor card or clock on another model, an unknown G4 board preset, a G4 clock the board's PLL cannot make, an unknown AGP card, a card in a slot that cannot take it.
- **Warnings** let it start. Examples: a G4 clock outside 350 to 500 MHz, a processor clock set on a model with a fixed clock, Ethernet on a model where it is not emulated, a JIT cache size outside its range (it is clamped), floppies on a model without a floppy drive, extra disks on IDs the G4 does not have.

Keys Anubus does not know are ignored, so a file written by a newer version still loads. A key with a value of the wrong type (text where a number is expected, say) makes the file fail to load, and it is left out of the Configurations list.

## Paths

Paths in a configuration (ROM, disks, folders) are relative to the Anubus folder unless they are absolute. Use forward slashes, which work on every host: `disks/System_7.0.1.hda`. When Anubus saves a configuration it writes paths inside the Anubus folder as relative ones.

**A running Mac writes to its disk images.** Point a configuration at a copy, not at your only copy of a disk.

## Key reference

Keys at the top level come first; then the tables (`[video]`, `[slots]` and so on). Keys left out take the default shown. Anubus leaves most keys at their default out when it saves.

### General

| Key | Type | Default | Meaning |
|---|---|---|---|
| `name` | text | `"Macintosh SE"` | The name shown in lists and the window title (up to 64 characters in the app). |
| `description` | text | empty | A note shown on the Configurations page. |
| `model` | text | `"se"` | The model id: see the table below. |
| `ram_kb` | number | `4096` | Memory in KB. Must be one of the sizes the model offers (see [Hardware Properties Window](Hardware-Properties-Window#cpu-rom--ram)). |
| `rom` | text | none | The ROM file. Left out: the best ROM found for the model. |
| `rom_search` | list of text | `[]` | More folders to search for ROMs, besides `roms/`. |
| `speed` | number | `1` | Emulation speed: `1`, `2`, `4`, `8`, or `0` for unthrottled. |
| `fast_boot` | true/false | `true` | Run fast through the start, after the chime (compact Macs and Mac II family). See [Sound](Sound). |
| `skip_chime` | true/false | `false` | Run fast from the first frame, skipping the chime. |
| `fast_floppy` | true/false | `true` | Run fast while a floppy is read or written (SE FDHD only). See [Speed and Performance](Speed-and-Performance#the-se-fdhds-floppies). |

### Model ids

| `model` | Machine |
|---|---|
| `mac128k`, `mac512k` | Macintosh 128K, 512K |
| `macplus` | Macintosh Plus |
| `se`, `sefdhd` | Macintosh SE, SE FDHD |
| `classic` | Macintosh Classic |
| `se30` | Macintosh SE/30 |
| `iix`, `iicx`, `iici`, `iisi` | Macintosh IIx, IIcx, IIci, IIsi |
| `classicii` | Macintosh Classic II |
| `lcii`, `lciii` | Macintosh LC II, LC III |
| `quadra700`, `quadra900`, `quadra950` | Macintosh Quadra 700, 900, 950 |
| `quadra650`, `quadra800`, `quadra610` | Macintosh Quadra 650, 800, 610 |
| `centris610`, `centris650` | Macintosh Centris 610, 650 |
| `lc580` | Macintosh LC 580 / Performa 580CD |
| `pm6100`, `pm7100`, `pm8100` | Power Macintosh 6100/60, 7100/66, 8100/80 |
| `pm8500` | Power Macintosh 8500/120 |
| `g3beige` | Power Macintosh G3 (Beige) |
| `g3bw` | Power Macintosh G3 (Blue & White) |
| `g4yikes` | Power Macintosh G4 (PCI Graphics) |
| `g4sawtooth` | Power Macintosh G4 (AGP Graphics) |

### Processor

| Key | Type | Default | Meaning |
|---|---|---|---|
| `fpu` | true/false | `false` | A 68881/68882 FPU on 68k models that could take one. |
| `cpu_boost` | number | `1` | Quadra 700 only: `1`, `2` or `4` times the 25 MHz clock. Timers and the clock keep real time. |
| `g4_preset` | text | `"g4-sawtooth-450"` | G4 (AGP Graphics) only: the board preset (drive wiring and defaults): `g4-sawtooth-450`, `g4-sawtooth-500-max`, `g4-sawtooth-350-min` or `g4-sawtooth-750-compat`. |
| `cpu_mhz` | number | `0` | G4 (AGP Graphics) only: processor clock in MHz (350, 400, 450, 500). `0` is the preset's own. |
| `cpu_card` | text | empty | G4 (AGP Graphics) only: empty for the PowerPC 7400 (G4), `"750"` for a G3 card. |

### Drives

| Key | Type | Meaning |
|---|---|---|
| `floppy1`, `floppy2` | text | Floppy images in the internal and external drives. |
| `scsi_hd` | text | The hard disk at SCSI ID 0. On the G3 and G4: the ATA master. |
| `scsi_hd2` | text | The hard disk at SCSI ID 1. On the G3 and G4: the ATA slave. |
| `ata_hd` | text | LC 580 only: the internal ATA hard disk. |
| `[scsi_extra]` | table | More hard disks by SCSI ID, `"2"` to `"6"`. On the Beige G3: disks on its built-in SCSI bus. Not used on the Blue & White G3 and the G4s. |
| `[scsi_cd]` | table | CD images (`.iso`, `.toast`, `.cdr`, `.img`, `.cue`) by SCSI ID, `"0"` to `"6"`. On the G3 and G4 the image with the lowest ID goes in the ATAPI CD-ROM drive. |
| `[host_folders]` | table | Host folders turned into disks by SCSI ID: the folder is packed into the disk image at that ID when the Mac starts, and what the Mac changes is copied back. See [Moving Files](Moving-Files). |
| `scsi_driver` | text | The Apple SCSI driver used to make bare HFS volumes bootable. Default: `disks/apple_scsi_driver.bin`. |
| `startup_scsi_id` | number | 68k Macs, 6100, 7100, 8100, 8500: the SCSI ID to start from, written into PRAM at every power-on (it wins over the Startup Disk control panel). Left out: the Mac's own choice. |
| `boot_device` | text | G3 and G4: the start-up disk. Empty: what the Mac left in NVRAM. `"hd"`, `"cd"`, `"scsi:ID"` (the Beige G3's own SCSI bus, 2 to 6), `"pci-scsi:SLOT:ID"` (a disk on a PCI SCSI card: the Beige G3 and the G4 (AGP Graphics)), or an Open Firmware path written as it is. |
| `scsi_external` | list of numbers | 8500 and 8100: the SCSI IDs on the external bus, e.g. `[4, 5]`. |

See [Disk Images and Drives](Disk-Images-and-Drives) and [CD-ROMs and Floppies](CD-ROMs-and-Floppies).

### Window, input and printing

| Key | Type | Default | Meaning |
|---|---|---|---|
| `scale` | text | `"fit"` | `"fit"`, `"integer"`, `"stretch"`, `"1x"`, `"2x"` or `"desktop"`. An unknown value is read as `"2x"`. See [Display and Video](Display-and-Video). |
| `crt` | text | empty | With `scale = "desktop"`: the CRT size as `"WIDTHxHEIGHT"`, e.g. `"1024x768"`. Empty: the Mac OS desktop's size. |
| `sharp` | true/false | `false` | Crisp pixels when scaling by a fraction. |
| `nearest` | true/false | `false` | No smoothing at all (wins over `sharp`). |
| `window_mode` | text | `"windowed"` | `"windowed"`, `"borderless"` or `"fullscreen"` (exclusive). An unknown value is read as `"windowed"`. |
| `status_bar` | true/false | `true` | Show the status bar. |
| `mouse_sensitivity` | number | `0.5` | `0.25`, `0.35`, `0.5`, `0.75` or `1.0`. |
| `pointer_follows_scale` | true/false | `false` | Divide mouse movement by the picture's scale. |
| `alt_command` | true/false | `true` | Left Alt and the Windows key are Command, Right Alt is Option. Off: Left Alt is Option. |
| `printer` | true/false | `true` | Capture ImageWriter output from the printer port. See [Printing](Printing). |
| `laserwriter` | true/false | `true` | A virtual LaserWriter on LocalTalk. |
| `localtalk` | true/false | `false` | LocalTalk between Anubus instances over UDP on 127.0.0.1. |
| `localtalk_port` | number | `9500` | The first of the eight UDP ports LocalTalk uses. |

### `[video]`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `width`, `height` | number | `0` | The screen size. `0`: the model's own screen. |
| `depth` | number | `0` | Bits per pixel: 1, 2, 4, 8, 16 or 24. |
| `vram_kb` | number | `0` | Video RAM in KB. `0`: the model's default. |
| `no_accel` | true/false | `false` | Turn off the video card's 2D acceleration. |
| `no_ddc` | true/false | `false` | G3 (Beige): a monitor without DDC (a multiple-scan display up to 1024x768) instead of one that reports modes up to 1600x1200. |

### `[slots]`

See [Expansion Cards](Expansion-Cards) for what each card does.

| Key | Type | Meaning |
|---|---|---|
| `[slots.nubus]` | table | NuBus cards by slot (`"9"` to `"E"`), e.g. `C = "anubus-gfx"`. |
| `[slots.pci]` | table | PCI cards by slot: `"A1"`, `"B1"`, `"C1"` on the G3 (Beige); `"2"`, `"3"`, `"4"` on the G4 (AGP Graphics); `"J12"`, `"J11"`, `"J10"`, `"J9"` on the G3 (Blue & White) and G4 (PCI Graphics). Cards: `usb`, `scsi-53c875`, `rage128-pci`, `voodoo2`, `voodoo4`, `voodoo5`, `anubus-gfx`. |
| `[slots.pci_rom]` | table | The expansion ROM file for a card, by slot. Left out: the first suitable ROM in `roms/PowerPC/expansion/`. |
| `[slots.pci_scsi."SLOT"]` | table | Disks on a PCI SCSI card, by SCSI ID: sparse images, used in place. |
| `voodoo2_raster` | text | What draws a Voodoo2's pixels: `"cpu"` (also when empty), `"compute"` or `"render"` (the host GPU). |
| `agp_video` | true/false | G4 (AGP Graphics): the AGP display card. Default `true`; `false` makes a PCI display card the only screen. |
| `gpu` | text | G4 (AGP Graphics): the AGP card, `"rage128"` (default) or `"radeon7500"`. |
| `radeon_3d` | text | The Radeon 7500's 3D: `"gpu"` (default) or `"cpu"`. |
| `onboard_video` | true/false | The machine's own display circuit. Left out: as the machine is built. `false` on the G3 (Beige) leaves out the on-board ATI so a PCI card is the only screen. |
| `anubus_size` | text | The Anubus Virtual Display's start-up size, e.g. `"1920x1080"` (even width 320 to 5120, height 200 to 2880). Empty: 640x480. |
| `anubus_3d` | true/false | The Anubus Virtual Display's built-in 3D engine. Default `true`. |
| `anubus_3d_texture_mb` | number | Texture memory per texture unit: 4, 8, 16 or 32. `0`: 16. |
| `anubus_3d_pair` | true/false | Present the 3D engine as a pair of Voodoo2 boards. Default `false`. |

### `[network]`

| Key | Type | Meaning |
|---|---|---|
| `ethernet` | true/false | Built-in Ethernet with NAT to the host's network, on the models that have it. |
| `modem_link` | text | The modem port carried to the host: `"listen:PORT"`, `"tcp:HOST:PORT"`, `"file:PATH"`, or empty (not connected). |
| `printer_link` | text | The printer port, the same way. |

Older profiles may have `ethernet_bridge` and `serial_ip`; they were never used, are ignored when read, and are left out when the profile is saved again. See [Networking and Serial](Networking-and-Serial).

### `[audio]`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `enabled` | true/false | `true` | **Sound output** in the app: off, the host hears nothing (see [Sound](Sound)). |

Older profiles may have `sample_rate`; it was never used (the host device's rate is), is ignored when read, and is left out when the profile is saved again.

### `[advanced]`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `jit_cache_pages` | number | `8192` | G3 and G4: pages of the PowerPC translator's code cache (512 to 16384). The environment variable `PPC_JIT_PAGES` wins over it. |
| `timing_log` | true/false | `false` | Write the per-second timing log to a file. See [Debug Drawer](Debug-Drawer). |
| `timing_log_path` | text | empty | The log file; a relative name is relative to the Anubus folder (see [Files and Folders](Files-and-Folders)). With no file named, no log is written (the Advanced page suggests `timing.log`). |

## Examples

### A compact Mac from a floppy

```toml
name = "Macintosh SE (4 MB, System 6.0.3)"
model = "se"
ram_kb = 4096
floppy1 = "disks/System_6.0.3.dsk"
fast_boot = true
speed = 1
scale = "2x"
```

No `rom` line: Anubus finds the SE's ROM in `roms/` by its contents, whatever the file is called.

### A Mac IIci with a hard disk and a CD

```toml
name = "IIci, System 7.5.3"
model = "iici"
ram_kb = 8192
fpu = true
scsi_hd = "disks/System_7.5.3.hda"
startup_scsi_id = 0

[scsi_cd]
3 = "disks/Utilities.iso"

[video]
width = 640
height = 480
depth = 8
```

### A Quadra 700 with a large second screen card

```toml
name = "Quadra 700, big screen"
model = "quadra700"
ram_kb = 16384
fpu = true
scsi_hd = "disks/Quadra_2047MB_ID1.hda"
scale = "fit"
sharp = true

[video]
width = 1280
height = 1024
depth = 8

[slots.nubus]
D = "anubus-gfx"
```

### A Beige G3 with Ethernet

```toml
name = "Power Macintosh G3, Mac OS 9.2.2"
model = "g3beige"
ram_kb = 131072
scsi_hd = "disks/G3_9.2.2_Sparse_2047MB_ID0.hda"
boot_device = "hd"

[video]
width = 1024
height = 768
depth = 16

[network]
ethernet = true
```

### A G4 under Mac OS X with a fixed monitor

```toml
name = "G4/450, Mac OS X 10.2"
model = "g4sawtooth"
ram_kb = 524288
g4_preset = "g4-sawtooth-450"
cpu_mhz = 450
scsi_hd = "disks/G4_OSX_8GB_ID0.hda"
scale = "desktop"
crt = "1280x1024"
window_mode = "borderless"

[scsi_cd]
0 = "disks/MacOSX_10.2.iso"

[advanced]
jit_cache_pages = 8192
```

The disk and CD file names in these examples are placeholders: use your own images.
