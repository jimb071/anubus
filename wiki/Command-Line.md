# Command Line

Both applications can be started from a terminal with options: Anubus (`mac-desktop`) takes flags that choose a configuration and override parts of it, and the Disk Manager (`mac-disk-manager`) takes the images to open and the commands `extract-rom` and `mark-driver`. A few environment variables change how the emulator runs. At the end, an advanced section lists the headless runners, programs that run one machine without a window, for diagnosis.

With `cargo run`, the program's own arguments go after `--`:

```
cargo run --release -p mac-desktop -- --profile quadra700 --speed 0
```

With a built executable, give them directly:

```
target/release/mac-desktop --profile quadra700 --speed 0
```

## Anubus (`mac-desktop`)

```
mac-desktop [--profile NAME|PATH] [--no-profile] [--last]
            [--model se|sefdhd|classic|mac128k|mac512k|macplus] [--rom PATH]
            [--disk PATH] [--disk2 PATH] [--hda PATH] [--hda2 PATH]
            [--scsi ID=PATH] [--scsi-driver PATH] [--ram-kb N] [--speed N]
            [--fast-boot | --no-fast-boot] [--skip-chime]
            [--renderer auto|gpu|software]
mac-desktop --help
```

An unknown argument, or a flag missing its value, prints a message and the list of flags and exits with status 2. `--help` (or `-h`) prints the list alone.

### Which configuration

| Flag | Meaning |
|---|---|
| (none) | Open on the configuration chooser: the settings window's Configurations page, with the last-used configuration shown and nothing running. Press Start to boot. |
| `--last` | Boot the last-used configuration at once, without the chooser. |
| `--profile NAME\|PATH` | Load a saved configuration and boot it. `NAME` is tried as a path first, then as `configs/NAME` and `configs/NAME.toml`, so `--profile quadra700` loads `configs/quadra700.toml`. If none exists the app prints "no such profile" and exits. |
| `--no-profile` | Start from the built-in defaults (a Macintosh SE with no disks) instead of any saved configuration. Combine it with the flags below. |

Giving any of the override flags below also skips the chooser and boots straight away. When a profile is loaded without overrides, it becomes the "last used" one for next time; with overrides it does not.

### Overrides

These change the loaded configuration for this run only. They are not saved unless you save the configuration from the settings window.

| Flag | Meaning |
|---|---|
| `--model M` | The model, for the compact Macs only: `se`, `sefdhd`, `classic`, `mac128k`, `mac512k` or `macplus`. `mac128k` and `mac512k` also set the memory to 128 or 512 KB unless `--ram-kb` is given. Other models are chosen in the app or in a profile. |
| `--rom PATH` | The ROM file. Without it, the profile's ROM is used, or the best ROM the scan finds for the model. |
| `--ram-kb N` | Memory in KB, for example `4096` for 4 MB. It must be a size the model offers (see [Supported Machines](Supported-Machines)). |
| `--disk PATH` | The floppy in drive 1 (the internal drive). Raw or Disk Copy 4.2 images. An SE reads 800K disks only. |
| `--disk2 PATH` | The floppy in drive 2 (the external drive). It is inserted once the Finder is running. |
| `--hda PATH` | The hard disk at SCSI ID 0 (`--hd` is the same). On the G3 and G4 this is the ATA master. |
| `--hda2 PATH` | The hard disk at SCSI ID 1 (the ATA slave on the G3 and G4). |
| `--scsi ID=PATH` | A hard disk at any SCSI ID from 0 to 6, for example `--scsi 3=disks/games.iso`. May be repeated. |
| `--scsi-driver PATH` | The Apple SCSI driver used to wrap a bare HFS volume (`.hfv`) into a bootable partitioned disk. Default `disks/apple_scsi_driver.bin`. |
| `--speed N` | The speed: `1` real time, `2`, `4` or `8` times, `0` unthrottled. |
| `--fast-boot` / `--no-fast-boot` | Fast boot (on by default) runs the silent part of a cold start (the memory test, the ROM's wait for SCSI disks) unthrottled until the ROM starts reading the start-up disk or shows the flashing disk icon. |
| `--skip-chime` | Start the fast boot straight away instead of letting the first 100 frames (the start-up chime) play in real time. |
| `--renderer auto\|gpu\|software` | How the picture reaches the screen: `gpu` through wgpu (Vulkan, or Metal on macOS), `software` through a plain surface, `auto` (the default) the GPU when an adapter is found, else software. Also settable with `MAC_RENDERER`. |

Relative paths (`disks/...`, `roms/...`) are taken from the app's home folder (normally the checkout; see [Installation and Building](Installation-and-Building#the-folders-the-app-uses)), not from the current directory; absolute paths work too.

### Examples

```
# The chooser
cargo run --release -p mac-desktop

# The configuration used last, at once
cargo run --release -p mac-desktop -- --last

# A Classic from a System 6.0.8 floppy
cargo run --release -p mac-desktop -- --model classic --disk disks/System_6.0.8.dsk

# A Classic from a hard disk, with a CD image at SCSI ID 3
cargo run --release -p mac-desktop -- --model classic --hda disks/System_7.0.1.hda --scsi 3=disks/games.iso

# A Macintosh 512K from a 1984 disk kept in MacBinary
cargo run --release -p mac-desktop -- --model mac512k --disk "disks/System Disk.image.bin"

# A saved Quadra 700 configuration, unthrottled
cargo run --release -p mac-desktop -- --profile quadra700 --speed 0

# A G4 configuration with the software renderer (no GPU)
cargo run --release -p mac-desktop -- --profile g4sawtooth --renderer software
```

Avoid two bootable disks at once unless you mean it: the ROM starts the one the Startup Disk control panel chose, or else the highest SCSI ID with a System on it. The **Drives** page's Start-up Disk setting fixes the choice (see [Disk Images and Drives](Disk-Images-and-Drives)).

## The Anubus Disk Manager (`mac-disk-manager`)

```
mac-disk-manager [LEFT [RIGHT]]
mac-disk-manager extract-rom UPDATE [OUT.rom] [--model NAME] [--force]
mac-disk-manager mark-driver IMAGE [--check]
mac-disk-manager --help
```

### Opening images

`LEFT` and `RIGHT` are disk images or host folders to open in the left and right panes:

```
cargo run --release -p mac-disk-manager -- disks/System_7.0.1.hda disks/
```

With no arguments both panes start empty. See [Disk Manager](Disk-Manager).

### `extract-rom`

Builds a boot ROM from one of Apple's Open Firmware updaters, checks every section, and writes it only when every check passes.

| Argument | Meaning |
|---|---|
| `UPDATE` | The updater as downloaded: a `.smi` in MacBinary or BinHex, a `.smi` with its AppleDouble file, a `.smi.sit`, a decoded disk image, or the firmware file itself. |
| `OUT.rom` | Where to write the ROM. Without it, the ROM is built and described but not written. |
| `--model NAME` | For an updater that holds several machines' ROMs: which one. The G4 Firmware Update 4.2.8 needs `--model Sawtooth` for the Power Mac G4 (AGP Graphics). |
| `--force` | Replace `OUT.rom` if it exists (it is kept otherwise). |

```
cargo run --release -p mac-disk-manager -- extract-rom G3_Firmware_Update_1.1.smi.bin roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom
cargo run --release -p mac-disk-manager -- extract-rom G4_Firmware_Update_4.2.8.smi.sit roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom --model Sawtooth
```

(Use the names your downloaded files actually have.)

It prints the machine, the version, the size, the CRC32 and each section's checksum, and exits with status 1 and a message on any error. The full procedure is on [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates). The Disk Manager's toolbar has the same command as **Extract ROM...**.

### `mark-driver`

Repairs a SCSI hard disk image made by an older Anubus. Such an image has a partition map without a mark that Apple's SCSI driver looks for, and on the Beige G3's SCSI bus and on the Power Macintosh 8500 it mounts only as the start-up disk. Images made now have the mark.

| Argument | Meaning |
|---|---|
| `IMAGE` | The hard disk image (flat or sparse). Close the emulator first if it has the disk attached. |
| `--check` | Only say whether the image has the mark; nothing is written. |

```
cargo run --release -p mac-disk-manager -- mark-driver disks/MyOldDisk.hda --check
cargo run --release -p mac-disk-manager -- mark-driver disks/MyOldDisk.hda
```

Four bytes of the partition map change and nothing else. The image as it was is kept as `IMAGE.bak` beside it, so there must be room for a second copy; if a `.bak` is already there the command stops, and you move it away first. It also stops at a read-only file; `--check` works on one. An image that has the mark, or another maker's driver with its own, is left alone.

## Environment variables

Set these before starting `mac-desktop` (for example `MAC_MIPS=200 cargo run --release -p mac-desktop` in a POSIX shell, or `$env:MAC_MIPS=200` first in PowerShell).

| Variable | Effect |
|---|---|
| `ANUBUS_HOME=folder` | The folder Anubus keeps its files under (`configs/`, `roms/`, `disks/`, `pram/`, ...), in place of the one it finds by itself. See [Installation and Building](Installation-and-Building#the-folders-the-app-uses). |
| `MAC_RENDERER` | `auto`, `gpu` or `software`, as `--renderer` (the flag wins). |
| `MAC_MIPS=n` | On the G3 and G4, hold the emulated processor at `n` million instructions a second (rounded down to a multiple of 50) instead of letting the app raise and lower it with the host's spare time. The rate starts at 100 and never goes above the processor's clock. |
| `PPC_NOJIT` | Any value: run the PowerPC machines on the interpreter, without the JIT. Slower; useful to tell whether a problem is the JIT's. |
| `PPC_JIT_PAGES=n` | The JIT's instruction cache size in 4 KB pages (512 to 16,384), overriding the CPU, ROM & RAM page's setting. |
| `MAC_TIMING` | Any value: print a line a second to standard error with the frames run, the time spent emulating and drawing, and on the G3/G4 the JIT's counters and the instruction rate. |
| `MAC_TIMING_LOG=file` | The same lines to a file (appended to; relative to the current directory). Turns the log on by itself. |
| `MAC_FFMPEG=path` | The `ffmpeg` program to use for video recording, when it is not on the `PATH`. |
| `MAC_RECORD=file.mp4` | Record a video from the first emulated frame until `MAC_CAPTURE_FRAMES` frames have run, without any dialog. |
| `MAC_SCREENSHOT=file.png` | Save a screenshot after `MAC_CAPTURE_FRAMES` frames, without any dialog. |
| `MAC_CAPTURE_FRAMES=n` | When the `MAC_RECORD` recording ends and the `MAC_SCREENSHOT` picture is taken: after `n` emulated frames (default 600, about 10 seconds). |
| `VOODOO2_RASTER` | `compute` or `render`: draw every 3dfx card on the host GPU with that backend, whatever the profile says. |
| `RADEON_3D` | `cpu` or `gpu`: what draws the ATI Rage 128 / Radeon 7500's 3D, whatever the profile says. |
| `ANUBUS_VERIFY_WRITES` | Any value: the G4's ATA drives read back every write and report any difference in the debug console. For tracking down disk corruption; slow. |
| `VK_LOADER_LAYERS_DISABLE=~implicit~` | (Vulkan loader, Linux and Windows) Turn off implicit Vulkan layers such as overlays, if they make the GPU paths crash. See [Troubleshooting and FAQ](Troubleshooting-and-FAQ). |

`ANUBUS_FIXTURES_DIR` and `ANUBUS_REQUIRE_FIXTURES` only concern the test suites: the first names a folder holding ROMs and disks that are missing from `roms/` and `disks/`, the second makes a test with a missing file fail instead of skipping.

## Advanced: headless runners

Each machine family has a small program in its crate's `examples/` folder that runs a ROM without a window and prints where it got to. They are diagnosis tools: they print register states, I/O accesses and similar, and most take many more environment variables than listed here (each file's opening comment documents them). Disk images given to them are read into memory and not written back, except where noted.

| Runner | Command | Main environment variables |
|---|---|---|
| Macintosh 128K/512K | `cargo run --release -p mac-classic --example mac128k -- [frames] [out.png]` | `ROM`, `RAM_KB` (128 or 512), `DISK` (internal drive), `DISK2` (external, inserted at the Finder) |
| Macintosh Plus | `cargo run --release -p mac-classic --example macplus -- [frames] [out.png]` | `ROM`, `RAM_KB` (1024, 2048, 2560, 4096), `HDA` (SCSI ID 0), `FD1`, `KEYS` |
| SE/30, IIx, IIcx (and the IIci, IIsi, Classic II, LC II, LC III boards) | `cargo run --release -p mac-classic --example se30 -- [frames] [out.png]` | `ROM`, `BOARD` (`se30`, `iix`, `iicx`, `iici`, `iisi`, `classic2`, `lc3`, `lc2`), `RAM_MB`, `MONITOR`, `HDA`, `HDA_SPARSE` (written in place), `FD1`, `CARD`, `FDLATE` |
| Classic, scripted | `cargo run --release -p mac-classic --example classic_script` | `SCRIPT` (one command per line: `run N`, `shot NAME`, `click X Y`, `key CODE N`, ...), `OUTDIR`, `HDA`, `FD1`, `FD2` |
| Macintosh IIci | `cargo run --release -p mac-classic --example iici -- [ROM] [frames]` | `RAM_MB`, `HDA`, `IOLOG`, `DUMP` |
| Quadra 700 (and the Quadra 650/800 board) | `cargo run --release -p mac-classic --example quadra700 -- [ROM] [frames]` | `RAM_MB`, `WOMBAT` (`650`, `800`, `c650`, `c610`, `610`), `HDA`, `PPM`, `IOLOG`, `TRACE` |
| LC 580 | `cargo run --release -p mac-classic --example q630 -- [ROM] [frames]` | `RAM_MB`, `HDA` (ATA), `SCSI`, `CD`, `CD2`, `PPM`, `STATE`, `SCRIPT` |
| Power Macintosh 6100/7100/8100 | `cargo run --release -p ppc-pdm --example pdm -- ROM [Minstr]` | `MODEL` (6100, 7100, 8100), `SIMM_MB`, `DISK=0=a.hda,...`, `INTDISK`, `SCREEN`, `AUDIO`, `NOJIT` |
| Power Macintosh 8500 | `cargo run --release -p ppc-tnt --example pm8500 -- ROM [Minstr]` | `RAM_MB`, `VRAM_MB`, `MONITOR`, `DISK`, `EXTDISK`, `CDROM`, `SETENV`, `OF`, `SCREEN`, `AUDIO` |
| Beige G3 | `cargo run --release -p ppc-g3 --example g3 -- ROM [Minstr]` | `CD`, `HD`, `MIPS` (default 266), `KEYS=of` (stop in Open Firmware), `SEND`, `PPM`, `WAV` |
| G4 (Open Firmware prompt) | `cargo run --release -p ppc-g4 --example of_prompt -- [ROM] ["cmd" ...]` | `MIPS`, `RAM_MB`, `HD` (a sparse image is written in place), `HD2`, `CD`, `NVRAMFILE`, `PRESET`, `CRT=WxH`, `ACT`, `STATE` |

Other tools in `mac-core`:

| Command | What it does |
|---|---|
| `cargo run -p mac-core --example sysver -- IMAGE...` | Prints which System or Mac OS version a disk image holds. |
| `cargo run -p mac-core --example mkhda -- --driver DRIVER.bin --blank-mb 40 --out OUT.hda` | Makes a blank partitioned SCSI disk (`--unformatted` to leave the volume uninitialized; `--sparse` for a sparse image up to 4 GB; `--hfs VOLUME.hfv` to wrap an existing volume). |
| `cargo run -p mac-core --example mkhda -- pack HOST_DIR OUT.hda [--name VOLUME] [--driver DRIVER.bin]` | Packs a host folder into a disk image sized to fit (MacBinary `.bin` files are decoded). |

Work on copies of disk images with all of these: a sparse image given to a runner is written in place.
