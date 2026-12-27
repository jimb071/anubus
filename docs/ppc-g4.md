# Power Macintosh G4 "Sawtooth" (`ppc-g4`, desktop model `g4sawtooth`)

`PowerMac3,1`: a PowerPC 7400 on UniNorth and KeyLargo, booted by Apple's Open Firmware 4.2.8f1. Chronological; later sections correct earlier ones. **Status now:**

- Speed: the devices are brought up to date every 80 device cycles (10 only during a PMU handshake); Quake II's demo runs at about 250-280 MIPS headless with the card on a GPU rasteriser since its stores to the card are compiled (the last two sections; 123-129 before 2026-12-08; the host's own speed moves the figure by a tenth).
- Warcraft III under Mac OS X 10.2 on the Radeon 7500 (2026-12-13, the last section): films, the game's view and console draw right; it is short of processor at the app's rates (about 6 frames a second at 150 MIPS, 19 at 300), and the host manages about 290 M instructions a second in it on the GPU backend. About 38% of its instructions convert the game's own texture uploads in libGLImage (guest work, not evictions; the section's end). Since the last section (2026-12-13, night) the Radeon's plain 2D packets run on the host GPU beside its 3D, and the picture is made there too (palette, 555/565, the overlay and the cursor), so only the finished frame comes back from the GPU; about 10% less host time in Warcraft III.
- Open Firmware auto-boots; Mac OS 9.2.2 starts from its CD, and from an installed hard disk, to the Finder on the Rage 128 (PCI ID `524C`), with a USB keyboard and mouse.
- Rage 128: its vertical-blank interrupt (OpenPIC `0x30`), the frame-buffer apertures, the CCE command processor, the 2D engine's packets and its fills by register with the colour compare (selection highlights at thousands and millions of colours; see the last section), blits from host data started through the registers (the `Rage128y` driver's pictures; [ppc-g3.md](ppc-g3.md), 2026-12-07) (including SCALE, which QuickTime's movies use; see the last section), the hardware cursor, and a DDC monitor whose EDID replaces the iMac's that Open Firmware makes up. Monitors offers 640x480 to 1280x1024 in 256, thousands and millions, and switching renders correctly; the vertical blank paces the system at 60 a second, each one acknowledged. 1600x1200 is never offered: the Mac OS driver for `524C` caps the pixel clock, so 1280x1024 at 75 Hz (135 MHz) is the most (see the 2026-12-07 section).
- Sound: the `'awgc'` component binds the Screamer, and the alert sound plays through DBDMA to the desktop, from the CD's system and from the installed one (which programs the codec only once Disk First Aid's notice is dismissed; see the 2026-12-02 night section); on the installed one the Sound control panel plays the alert sound chosen in its list (the 2026-12-07 section). Under Mac OS X 10.2 sound plays whole once the sound DMA's interrupt is delivered once a pass ("Mac OS X's sound", 2026-12-12).
- The AGP Rage 128's 3D engine (2026-12-13; `mac_devices::r128_3d`, written up in [ppc-g3.md](ppc-g3.md), "The Rage 128's 3D engine") draws on the CPU rasteriser or the host GPU: `[slots] radeon_3d` and the F12 "3D drawing" row now apply to the AGP card whichever chip it is, and to a `rage128-pci` card in a slot (`G4::choose_radeon_3d`). Not run under a guest on this machine: the tests are the Blue and White G3's.
- In the desktop as `g4sawtooth`, with four presets (see [desktop-app.md](desktop-app.md)). `[slots] agp_video = false` leaves the AGP Rage 128 out, so that a PCI display card is the only screen (the last section).
- PCI slots `2`, `3`, `4` (devices `0x12`, `0x13`, `0x1A`) take cards; a USB card works in Mac OS 9.2.2, a Rage 128 PCI card with its Mac ROM becomes a second monitor (not shown by the app yet), and a 53C875 SCSI card with ATTO's ExpressPCI ROM runs its disks (Drive Setup initializes one, which then mounts at start-up; its selections, commands and transfers take bus time, and Mac OS 9.2.2 installs onto its disk and starts from it at 97 to 103 MIPS; "The 53C875's commands take time", 2026-12-12). See the last three sections.
- 3dfx cards in a PCI slot: the Voodoo2 (Quake II textured through the 3dfx OpenGL renderer, drawn on the CPU or the host GPU), and the Voodoo4 and Voodoo5 (the Mac OS desktop on the card, its text on the desktop through the 2D engine's glyph cache since 2026-12-07; Quake II textured through MacVoodoo's renderer, its 3D engine the Voodoo2's pipeline drawing into the card's memory, on the CPU or, since 2026-12-07, the host GPU; the Voodoo5's second VSA-100 since 2026-12-08: PCI function 1, set up by MacVoodoo's driver, with scan-line interleaving on all three rasterisers, which Quake II's renderer does not turn on). Both renderers need the test's patch to find their textures under OpenGL 1.2.4. See the last sections.
- The Anubus Virtual Display (`anubus-gfx`, 2026-12-08, the last section and [anubus-display.md](anubus-display.md)): the emulator's own display card with its Mac OS driver built in; a second monitor, or without the AGP Rage 128 the only screen, up to 5120x1440; Monitors switches its sizes and depths.
- Save states (2026-12-08): the whole machine, format `G4SAWTH5` (5 since 2026-12-13, the sound cell's Burgundy fields, the last section; 4 since 2026-12-10 (late night), the OpenPIC's edge latches; 3 the same day, when the FireWire controller joined the state; a state of another format is refused by its header, [anubus-display.md](anubus-display.md), "Save-state formats"), with the cards' memory (a Voodoo5's two chips, 64 MB) and the hard disk images; a 3dfx card's GPU rasteriser is made anew from the loaded memory.
- The crate does not depend on `ppc-g3`: DBDMA, ATA/ATAPI, the Screamer and the PCI functions come from `mac-devices` (where the sections below say `ppc_g3::...` for those, read `mac_devices::...`).
- Open Firmware's NVRAM is the flash at ROM offset `0x4000` (see milestone 2B); writes to the rest of the ROM are ignored.
- The processor's instruction cache is on for code in RAM (`Sawtooth::icache`), and the devices are updated every 4 device cycles; see [ppc-core.md](ppc-core.md) for the measurements (about 29% faster than before on the Mac OS 9.2.2 start-up).
- FireWire (2026-12-10, the last section): UniNorth's OHCI controller at `/pci@f4000000/firewire@e` with an empty bus. Open Firmware's own driver makes the node and Mac OS 9.2.2's takes the controller; nothing can be plugged in.
- Mac OS X 10.2 (2026-12-10, the last section): the install CD starts by itself to the Installer's "Select Language" window (`tests/mac_os_x.rs`). An install in the desktop onto an 8 GB sparse disk completed (after Disk First Aid repaired the new volume; cause not found) and the installed system starts from the disk. A restart used to lose the ATA drives. Disc 2 installs too, and the installed system draws its Setup Assistant through the ATI drivers without safe mode: the Rage 128's copies and scaled copies started by registers (`tests/mac_os_x.rs`, `mac_os_x_10_2_installed_draws_its_setup_assistant_with_the_2d_engine`). Past the Setup Assistant to the Finder headless: menus, a window dragged, System Preferences, 1024x768 in millions, and restarts from the Apple menu with the disk and a CD kept, and Shut Down, which unmounts the volume cleanly and powers off (2026-12-10 overnight and 2026-12-11 sections; `mac_os_x_10_2_setup_assistant_reaches_the_finder_a_window_drags_it_restarts_and_shuts_down`).
- Ethernet: the built-in GMAC, with AppleTalk and TCP/IP (DHCP, a page fetched by Internet Explorer) through the user-mode NAT (see the last sections).
- ATI Radeon 7500 in the AGP slot (2026-12-11, the last two sections; `[slots] gpu = "radeon7500"`): a ROM of Anubus's own gives it its `ATY,Rage6` node, its AGP aperture request and Open Firmware's screen. The command processor (PIO-submitted indirect buffers through UniNorth's GART), the 2D engine and the 3D engine are modelled. Mac OS X 10.2 reaches the Aqua desktop with Quartz Extreme compositing on it (256 MB to 2 GB): window shadows, the genie effect, the Dock and menus, and the switches between resolutions and between millions and thousands were checked (2026-12-12). Mac OS 9.2.2 with ATI's extensions reaches the Finder with the 2D engine drawing it, switches depth and resolution in Monitors, and draws QuickDraw 3D models through ATI's RAVE engine on the 3D engine (2026-12-12), and runs Quake III Arena through ATI's OpenGL and QuickTime movies through ATI's video driver (2026-12-12, later). A Mac OS X state saved and loaded on the Radeon carries on compositing (M10 step 6). Its 3D is drawn on the host GPU by default (`[slots] radeon_3d`, `RADEON_3D`). Warcraft III's campaign screen under Mac OS X draws right since 2026-12-13 (vertex normals, the TCL unit's lighting and texture matrix; the last section), S3TC textures are read on the CPU path, and the video overlay (`OV0`) is composited, the last two seen only in unit tests.
- Not done: 1600x1200 (the driver's pixel-clock cap, not the model; the PCI card's `ATY,Rage128y` driver has no such cap and sets 1600x1200 since 2026-12-13, see [ppc-g3.md](ppc-g3.md), the last section); the Rage 128's 3D engine and the 2D operations the Mac OS driver was not seen to use; devices on the FireWire bus; the PMU's ADB and interrupt.

## Power Macintosh G4 "Sawtooth" (`PowerMac3,1`, Phase 9 milestone 2A; crate `ppc-g4`): Apple's Open Firmware 4.2.8f1 reaches its `ok` prompt on the serial port

ROM: `roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom` (git-ignored, 1 MB, CRC32 `EF98482C`, built from Apple's Power Mac G4 Firmware Update 4.2.8 with the `Sawtooth` configuration record; how, and the firmware file's layout, are under "The boot ROM from the 4.2.8 updater" below), mapped at `0xFFF0_0000`, reset at `0xFFF0_0100`. `mac_core::rom_db` knows it as model `g4sawtooth` by its CRC32 (its first word, `4E800020`, is a `blr`, so the 68k word-sum check is off for that entry). `ppc_g4::Sawtooth` (`new(ram_mb)`, `load_rom`, `run`, `set_clock(unix)`, `serial_send`, `run_until_console`, `of_command`, `console_text`; `G4Bus::mips` is instructions per guest second in millions, 400 by default, 100 in the test) and `G4Bus`.

*Physical map*: RAM from 0; the three UniNorth host bridges (`pci::PciHost`, built on `ppc_g3::pci::PciFunction`, which moved there from `ppc-g3/src/lib.rs` unchanged): AGP at `0xF000_0000` (bridge `106B:0020`), PCI at `0xF200_0000` (bridge `106B:001F`, KeyLargo `106B:0022` at device `0x17` with a 512 KB BAR, two OHCI USB functions `106B:0019` at `0x18`/`0x19` that only answer in configuration space), internal PCI at `0xF400_0000` (bridge `106B:001E` only). Each has its configuration address register at `+0x80_0000` and data window at `+0xC0_0000 + (reg & 7)`, both little-endian; a type 0 address selects the device with a one-hot bit (`1 << dev`), the function in bits 10-8 (Linux's UniNorth encoding; the boot ROM's routines at `0xFFF037A0`/`0xFFF037F0` build it the same way). UniNorth's registers at `0xF800_0000` are big-endian words, stored, and read 0: a non-zero `+0x50` or `+0x70` (HWINIT state) sends the ROM down its wake-from-sleep path, which ends in an `mtmsr` POW loop. The memory controller is at `+0x2000` (stored) and the I2C cell at `0xF800_1000`. KeyLargo (`keylargo.rs`) answers at its BAR: the boot ROM sets `0xF300_0000`, Open Firmware `0x8000_0000`.

## What the boot ROM does, in order

*What the boot ROM does, in order*: reads UniNorth `+0x70` and writes HWINIT state 2; configures the PCI bridge and KeyLargo's BAR; writes KeyLargo's feature control registers (`+0x34`-`+0x44`) and initialises both SCC channels and the VIA (DDRB `0x10`, PCR `0x22`, ACR `0x1C`); checks the programmer's button (KeyLargo `+0x61` bit 1, external-interrupt GPIO 9; 0 = held, which the ROM times as a request for its recovery path; the GPIOs `0x58`-`0x69` read `0x02`, released); verifies the Open Firmware section's Adler-32; programs the Screamer at KeyLargo `+0x14000` and plays the start-up chime through DBDMA channel `0x8800` with the program and samples in the ROM (the G3's `screamer` and `dbdma` models with `run_rom`; about 2.35 s of guest time); reads the DIMMs' SPD EEPROMs on UniNorth's I2C (device `0x56` subaddress `0x80` first, absent; then `0x50` bytes 2, `0x17`, 3, 4, `0x11`, 5, `0x0C`, `0x1D`, `0x1B`, `0x1E`, `0x12`, `0x17`, `0x15`, `0x3D`; slots `0x51`-`0x53` absent) and programs the memory controller (`+0x2070`, `+0x21C0`-`+0x22B0`, `+0x2050`, `+0x20F0`, `+0x2500`); talks to the PMU (`0x39`/`0x31`: 20 bytes of PMU RAM, where it writes `"warm"`; `0xE8 80 02 03`); copies Open Firmware to RAM at `0x07C0_0000` (virtual `0xFF80_0000`) and starts it. Open Firmware then reassigns KeyLargo to `0x8000_0000`, sets the GPIOs, reads all 128 SPD bytes, asks KeyLargo's I2C (`+0x18000`) for devices `0x54` and `0x56` (absent), reads KeyLargo `+0x1A000`-`+0x1A3FF` (two bytes apart, purpose unknown), and finds NVRAM blank ("NVRAM corrupted (init-nvram), cleaning it up..."). With no display it prints its banner on SCC channel A ("Apple PowerMac3,1 4.2.8f1 BootROM built on 10/11/01 at 14:12:47 ... Welcome to Open Firmware, the system time and date is: ... To continue booting, type "mac-boot" ...") and `0 >`, about 760 million instructions in (6 s on the development host at 100 MIPS of guest time).

## Devices

*Devices*: `i2c::Keywest` is Apple's I2C cell: byte registers 16 bytes apart (mode, control, status, ISR, IER, address, subaddress, data; UniNorth's sit at `+3` of each slot); combined mode uses the subaddress as the byte pointer; every acknowledgement of ISR ADDR or DATA moves the transfer on; the read ends after the byte that was waiting when AAK changed (the boot ROM reads one byte with AAK clear and sets it once the byte is there; Open Firmware sets AAK during the address phase, streams, and clears it with the last byte waiting); STOP in the control register, or a device that did not acknowledge its address, ends with ISR STOP. `i2c::spd_pc133(mb)` covers 64-512 MB. `pmu::Pmu` follows the handshake of Linux's `via-pmu.c`: port B bit 4 is TREQ from the Mac and bit 3 TACK from the PMU, both active low; ACR `0x1C` shifts a byte out, `0x0C` in; the PMU answers 16 device cycles after TREQ with TACK low and the shift-register interrupt, and releases TACK when TREQ rises. Packets are the command, a length byte when the send length is variable, and the data; replies carry a length byte when variable (`pmu::LENGTHS`, Linux's table). Commands: READ_RTC/SET_RTC (`0x38`/`0x30`, seconds since 1904, ticking), READ/WRITE_XPRAM (`0x3A`/`0x32`), SET_INTR_MASK, INT_ACK, GET_VERSION (`0x0C`), SHUTDOWN, RESET; everything else gets zeros of the table's length; `history` lists every packet. `mpic::Mpic` is the OpenPIC at KeyLargo `+0x40000`: feature, global configuration with reset, spurious vector, per-source vector/priority and destination, task priority, acknowledge and end of interrupt, level-triggered, 64 sources. Also wired: the SCC (KeyLargo `+0x12000`/`+0x13000`, as on Heathrow) with paced typing on channel A, the VIA, the Screamer and the two sound DBDMA channels. OpenPIC sources from Open Firmware's device tree: `escc/ch-a` `0x16` (DMA `0x05`, `0x06`), `via-pmu` `0x19`, `davbus` `0x18` (DMA `0x09`, `0x0A`).

## Device tree

*Device tree* (`dev / ls`): `/cpus/PowerPC,G4@0` (`cpu-version 000c0209`, `altivec`, `data-streams`, time base `0x017C0F93` Hz), `/memory@0`, `/rom@ff800000/boot-rom@fff00000`, `/rom/macos`, `/nvram@fff04000` (`nvram,flash`, 16 KB, two 8 KB banks), `/uni-n@f8000000/i2c@f8001000`, `/pci@f0000000/uni-north-agp@b`, `/pci@f2000000/mac-io@17` with `interrupt-controller@40000`, `gpio@50` (`extint-gpio1`, `programmer-switch`), `escc-legacy@12000`, `escc@13000`, `davbus@14000/sound`, `timer@15000`, `via-pmu@16000` (`rtc`, `power-mgt`), `i2c@18000`, `ata-4@1f000`, `ata-3@20000`, `ata-3@21000` (each with a `disk`), and an empty `/pci@f4000000`; the packages include `usb-hid-class`, `sbp2-disk`, `ata-disk`, `atapi-disk`, `hfs-plus-files`, `bootinfo-loader` and `elf-loader`.

## Diagnostics and tests

Diagnostics: `cargo run --release -p ppc-g4 --example sawtooth -- [ROM] [Minstr]` (env `IOLOG=n` with `IOFROM=M`, `IOFILTER=lo-hi`, `IOSKIP=pc,..`; `IOCOUNT=1`; `TRACE`, `BREAK`, `PCHIST`; `I2CN`, `PMUN`, `ROMWN`; prints the console, PMU packets, both I2C logs and flash writes) and `--example of_prompt -- [ROM] "cmd" ...` (boots to the prompt and runs commands; `MIPS`, `MAXM`, `PROFILE=M`). Tests: `cargo test -p ppc-g4` (7 unit tests: the bridges' configuration space and KeyLargo's BAR, UniNorth registers and an SPD read through the bus, the I2C cell in the boot ROM's and Open Firmware's styles, SPD sizes, the PMU handshake with clock and XPRAM, OpenPIC priorities) and `cargo test --release -p ppc-g4 --test open_firmware`, which boots to `0 >` with the clock set to 2002 and checks the banner, the date, the SPD and PMU traffic, the device tree nodes, the AltiVec `cpu` node, 128 MB in `/memory`, and `setenv`/`printenv`; it is skipped without the ROM (`G4_ROM` overrides the path) and in debug builds.

## Sawtooth milestone 2B: flash NVRAM, the PMU's environment byte, KeyLargo ATA/ATAPI, and Open Firmware booting the Mac OS 9.2.2 CD's `Mac OS ROM`

*Flash* (`ppc-g4/src/flash.rs`, `G4Bus::flash`): Open Firmware's NVRAM is the 16 KB at ROM offset `0x4000` (`/nvram@fff04000`, two 8 KB blocks). It commits only at `reset-all` and before starting a client program (not at `setenv`), with the Intel/Sharp command set: `0x20` then `0xD0` erases the 8 KB block (the console says "erasing fff06000"), `0x40`/`0x10` then a byte programs it (bits only clear; "flashing fff06000"), then "swapping blocks"; it reads the status register in between (`0x80`, ready) and verifies after `0xFF` (read array); `0x70`, `0x50` and `0x90` (identifier `B0`/`4B`, Sharp-style, not seen used) are accepted. Writes to the rest of the ROM are ignored. The flash answers in the whole window `0xFF00_0000`-`0xFFFF_FFFF`, repeated every 1 MB (`ROM_WINDOW`): the Mac OS reads NVRAM at `0xFF00_4000`. `Sawtooth::nvram_image()`/`load_nvram_image()` carry the 16 KB between sessions; `Sawtooth::reset()` (taken when the PMU gets RESET `0xD0`, e.g. from `reset-all`; `resets` counts them) keeps RAM, the flash, the PMU's clock and RAM, the I2C devices and the console logs. Seen: a `setenv`, then `reset-all`, then a banner without "NVRAM corrupted" and the variable kept; the same with the image loaded into a new machine.

*PMU environment*: "The battery capacity is: 0 percent" came from Open Firmware's power-management package, where `battpower?` is `ac-power? 0=` and `ac-power?` tests bit 2 of a status byte, `(case-closed?)` bit 1; the byte is the reply to PMU command `0xDC` (Linux's PMU_GET_COVER), which Open Firmware polls (294 times to the prompt). `Pmu::environment` is `ENV_AC_POWER` (`0x04`) by default, and the line is gone (with `0x08` set the firmware never reached its prompt).

*ATA* (`ppc-g4/src/ata.rs`, `KeyLargo::ata[3]`): `ata-4@1f000` (cell 0: registers `+0x1F000`, DBDMA `+0x8A00`, OpenPIC `0x13`/`0x0B`; alias `hd` = master, `ultra0/1`), `ata-3@20000` (cell 1: `+0x20000`, `+0x8B00`, `0x14`/`0x0C`; `cd` = master, `zip` = slave, `ide0/1`), `ata-3@21000` (cell 2: `+0x21000`, `+0x8C00`, `0x15`/`0x0D`); all `compatible` `keylargo-ata`, registers 16 bytes apart as on Heathrow, `+0x200` the timing register (`AAPL,pio-timing` in the tree). `AtaCell` wraps `ppc_g3::ata::AtaChannel` and `ppc_g3::dbdma::Channel` with the G3's glue (drive busy `ATA_COMMAND_CYCLES` after a command, the next PIO block's interrupt `ATA_STEP_CYCLES` after the host's access, the DMA interrupt a `DMA_PULSE_CYCLES` pulse); the data register gives as many stream bytes as the access is wide. `Sawtooth::attach_disk(cell, unit, image)`, `attach_sparse_disk`, `attach_cdrom(cell, unit, Option<image>)`. Seen at the prompt: `dir hd:\` on a copy of an installed Mac OS 9.2.2 disk (`disks/G3_9.2.2_Sparse_2047MB_ID0.hda`, HFS+, sparse, used in place) lists its folders; `dir cd:\` and `dir cd:,\System%20Folder` on `macos-922-uni.iso` list the CD (with `Mac OS ROM`, 2,782,462 bytes, 4/17/02); `load hd:3,\FILE` and `load cd:3,\FILE` read files from `hostpack` images, whose directories `dir` does not list (only the volume name; Open Firmware 4's directory walk and `hfs_tree`'s catalog disagree somewhere, not pursued). *`mac-boot` from the CD* (`boot cd:,\\:tbxi`): "load-size=2a74fe adler32=d11afb83", "parsing <CHRP-BOOT>", "evaluating <BOOT-SCRIPT>" (accepts `PowerMac3,1`), "Loading ELF", the NVRAM commit, "DO-QUIESCE finished"; the nanokernel and 68k emulator then run at `0x68xx_xxxx` (68k PC in `r24`), program every OpenPIC source (`+0x50000` onwards: vector/priority words such as `0x0600_0480`, then the destinations), read NVRAM at `0xFF00_4000`, use the VIA/PMU and SCC, read the CD by PIO through ata-3 (about 1.46 million data-register reads), and the 68k start-up then stops in `_SysError` (`0xFFC0_49E0`: registers saved at `$C30`, caller at `$C70`, DSErrCode `$AF0` = 10, `dsLineFErr`) and draws the sad Mac (D7 `0x0000000F`, D6 `0x0000000A`, `bra *` at `0xFFC0_47AE`). The same happens with the processor presented as a 750 (`CPU750=1` in the runner), so the vector unit is not the cause. Runner (`--example of_prompt`): `HD=image` (raw or sparse, ata-4 master; a sparse image is written in place, use a copy), `CD=image` (ata-3@20000 master), `NVRAMFILE=path`, `CPU750=1`, `PROFILE=M` now also prints every device address touched with its count and last value, the final PC (translated), registers, the 68k code at `r24` and the code at the PC and LR, and `DUMPVA=addr:len:file` writes logical memory through the MMU. Escaping: from Git Bash `boot cd:,\\:tbxi` needs `'boot cd:,\\\\:tbxi'` (Windows argument handling halves the backslashes again); in Rust strings `\\` is one backslash. Tests: `cargo test -p ppc-g4` (10 unit tests: the flash's erase/program/status cycle, the flash at `0xFFF0_6000` and `0xFF00_6000` with the rest of the ROM read-only and mirrored, IDENTIFY through ata-4's registers with its interrupt line and the DBDMA window, and the earlier bus, I2C, PMU and OpenPIC tests) and `cargo test --release -p ppc-g4 --test open_firmware` (3 tests, about 40 s: the prompt (now also: "NVRAM corrupted" on a blank flash and no battery line); `nvram_settings_survive_reset_all_and_a_new_machine`; `open_firmware_lists_files_on_the_hd_and_cd_aliases`, which loads a file from an ATA disk and an ATAPI CD built with `mac_core::hostpack`); skipped without the ROM and in debug builds.

## Sawtooth: system error 10 at Mac OS start-up, found and fixed (board identity `0x23C1`, OHCI USB controllers)

*The stop* (Mac OS 9.2.2 from the CD, and from the installed disk): the 68k start-up drew the sad Mac from `_SysError` with DSErrCode 10 (`dsLineFErr`), F-line vector `0x2C` (handler table `0xFFC0_49B0`, one `bsr` per vector, vector 11 at `0xFFC0_49C2`).

*Chain, as traced* (runner `TRAIL68K`, `PPCTRAIL`, `WATCHPA`): the native `USBShim` fragment of the Mac OS ROM (it presents USB keyboards and mice as ADB; imports `ADBReInit`, `GetZone`, `SetZone`, `CallUniversalProc`; code at `0xFFE2_5E74`) saves the ADB poll proc (`[$CF8]+$130`), installs its own handlers in ExpandMem (`[$2B6]`) `+0x290`/`+0x29C` and calls the previous one at `+0x294` through the emulator without a null check; with `+0x294` = 0 the emulator resumes 68k code at PC 0 (`lwz r24,0x3c(r5)` at `0x6806_E1F4` restores it from the context block), which raises the F-line exception. `+0x294` is filled only by the ADB Manager's start-up (`0xFFC2_B6C2`: `btst #2,$2408; beq; move.l #$FFC2BDF0,([$2B6],$294)`), so `$2408` bit 2 was clear: `$2408` comes from `d4` of the boot information block (`movem.l d0-d1/d3-d4,-$5A(a6)` at `0xFFC0_00FE` after the identification routine `0xFFC0_AE82`; the values come from the Mac OS ROM's product data built from the device tree, which it matches against a name/compatible table at RAM `0x17800`: `adb`, `via-pmu`, `pmu-99`, `keylargo-ata`, `usb`, `keyboard`, `mouse`, ...). Our tree had no `usb` nodes, because Open Firmware never probed PCI devices `0x18`/`0x19`.

*Why Open Firmware did not probe USB*: `PROBE-PCI` runs each UniNorth bus node's `probe-slots`, which probes `pci-probe-mask` AND `pci-probe-request`, the mask of the node's `slot-names` and `built-in-names` (`get-my-slots`). Those are set by `build-slot-names`, a `case` on the product family that runs a per-machine routine; for the Sawtooth family (`0x20C0`) `build-sawteeth-slot-names` gives the internal bus `"14,FireWire,15,Ethernet"` and the PCI bus `"23,MAC-IO,24,USB0,25,USB1"` (its `built-in-names`) only when the product is `0x20C4` or the constant `tok_a68` is true (the PCI bus's `slot-names` come only with product `0x20C4`: see "PCI slots" at the end), and `tok_a68` is true only when the raw product ID in the flash's system-configuration record (`0xFFF0_3F00`, signature `C99C`, ID at `+2`) is `0x23C1`, which Open Firmware then reports as product `0x20C1` (`PowerMac3,1`). The updater's `Sawtooth` record holds `0x20C1`, so the PCI bus got no names and USB was never probed. (Read with `scripts/defcode.py ... --raw LEN,8`: this FCode uses 8-bit branch offsets; FCode constants are pushed before their `b5 tok ba` header. Other Sawtooth facts from that code: an `adb` node under `via-pmu` is made only for odd product families (the PowerBooks), `ac-power?` and `(case-closed?)` read PMU `0xDC`.)

*Fix*: `ppc_g4::BOARD_ID` = `0x23C1`; `Sawtooth::load_rom` writes it into a `0x20C1` configuration record and recomputes the record's Adler-32 (last 4 bytes, over the first `0x7C`; `set_board_id`, `adler32`; `load_rom_exact` leaves the image alone, `board_id()` reads it back). The record is per-board data (the updater keeps a board's own when no record matches), so the machine supplies it; a real Sawtooth flash dump was not checked. With it Open Firmware probes and programs both OHCI controllers, so they now exist: `ohci::Ohci` (`G4Bus::usb[2]`, decoded at each function's BAR, Open Firmware assigns `usb@18` `0x8008_1000` and `usb@19` `0x8008_0000`; little-endian registers HcRevision `0x10`, HcControl, HcCommandStatus with self-clearing HCR, HcInterruptStatus/Enable/Disable, HcHCCA, list pointers, HcFmInterval `0x2EDF`, HcFmRemaining, HcFmNumber, HcPeriodicStart, HcLSThreshold, HcRhDescriptorA (2 ports, no power switching), HcRhStatus, HcRhPortStatus (powered, nothing connected); while operational the frame number advances each millisecond into the HCCA (`+0x80`) with the SF interrupt; transfers are not processed). OpenPIC sources from the PCI bus's `interrupt-map`: device `0x18` → `0x1B`, `0x19` → `0x1C` (also `0x12` → `0x34`, `0x13` → `0x35`, `0x1A` → `0x3A`; the bus itself `0x2C`); `built-in-names` `0x0380_0000`.

*Result*: `$2408` = `0x05`, `USBShim` finds the hook, no system error; from the CD the Mac OS runs on through 12 billion instructions and settles in the idle loop (MSR POW) in system code; from the installed disk (`boot hd:,\\:tbxi`) it is still running in native ROM code after 6 billion. Runner additions (`--example of_prompt`): `TRAIL68K=addr` (single-step once the nanokernel runs and print the 68k PCs (`r24`) until it reaches addr), `PPCTRAIL=n` (also the last n PowerPC PCs with `r24`, `r3`, `r5`), `WATCHPA=pa` (+`WATCHFROM=n`: report each change of a RAM word, coarse then per instruction, with the PC, LR and `r24`), `POKE=ea:v` (diagnostic only: OR a byte into low memory after the start-up wrote `$2408`), `DUMPRAM=file`, `DUMPFETCH=1` (DUMPVA through instruction translation), and the final report prints the OpenPIC state (`Mpic::describe`). Tests: `cargo test -p ppc-g4` (13: plus the OHCI frame counter, the board identity in the record, the USB controllers at their BARs), `cargo test --release -p ppc-g4 --test open_firmware` (the prompt test now requires `/usb@18` and `/usb@19`), and `--test mac_os` (`mac_os_9_2_2_starts_from_the_cd_past_the_usb_shim`: boots the 9.2.2 CD (`G4_MACOS_CD` or the `fixtures` path), runs 2.5 billion instructions past the hand-over and requires `$2408` bit 2, no DSErrCode 10 and the 68k PC outside the sad-Mac loop; it fails with `load_rom_exact`; skipped without the ROM or the CD and in debug builds).

## Sawtooth: the "429-tick stall" was a slow heartbeat (KeyLargo's timer), fixed; first Rage 128 display

*Not a stall*: sampled through the boot (runner `SAMPLE=M`), `Ticks` kept rising but only once every 35,704,000 instructions (7 per 250 million instead of about 150), and `Time` likewise; the decrementer itself interrupted at about the right rate, and the interval did not change with the device clock (`MIPS`), so it came from the time base.

*What drives `Ticks` on this machine*: the VBL handler at `0xFFC0_BBB8`/`BBC8` (`addq.l #1,Ticks`, then the VBL queue at `$160`); when `$DD4` bit 6 is set the start-up (`0xFFC0_E51E`) installs it as a Time Manager task (`_InsXTime`) primed with -16,626 µs (60.15 Hz) instead of enabling VIA CA1. The observed period, 17.852 million time-base ticks for 16,626 µs, is 2^30 Hz: the Time Manager had no real time-base frequency.

*Why*: the Mac OS ROM's trampoline measures it (code at RAM `0x20FF2C`): with interrupts off it zeroes KeyLargo's timer (`timer@15000`, `keylargo-timer`, `clock-frequency` 18.432 MHz, interrupt `0x20`; low word `+0x38`, high word `+0x3C`, little-endian), loads DEC with `0xFFFFF`, spins until DEC runs out and reads the timer back; the model's timer read 0, so the measurement failed.

*Fix*: `KeyLargo::timer`, a free-running 64-bit counter at `keylargo::TIMER_HZ` (18,432,000) on the device clock, writable at `TIMER_LO`/`TIMER_HI`. `Ticks` now advances about 62 times per guest second and `Time` once per second, from the CD (sampled to 14.8 billion instructions: Ticks 8,090, Time 148) and from the installed disk (about 930 ticks per 1.5 billion instructions). The Mac OS still reaches no application without a display.

*ATI Rage 128* (`ppc-g4/src/rage128.rs`, `G4Bus::rage`, `attach_rage128()` for the Rage 128 Pro `1002:5046`, `attach_rage128_as(device)`): on the AGP bus at device `0x10` (`DEV_RAGE`; the bus's slot names are `16,SLOT-A,17,SLOT-A1`), BAR0 a 64 MB prefetchable frame-buffer window with 16 MB of video RAM, BAR1 256 bytes of I/O (not decoded), BAR2 16 KB of registers (little-endian): `CLOCK_CNTL_INDEX`/`DATA` reach 64 PLL registers (index bit 7 enables writes; `PPLL_REF_DIV`'s atomic-update bit 15 reads back clear, the update done), `CONFIG_MEMSIZE`, `PALETTE_INDEX`/`DATA` (one `00RRGGBB` word per entry), `GUI_STAT` idle with 64 FIFO slots, `GEN_INT_STATUS` vertical blank bit (write one to clear; `vblank()`, `irq()`), `mode()` from `CRTC_GEN_CNTL` (bit 25 CRTC on, bits 10-8 pixel width), `CRTC_H/V_TOTAL_DISP`, `CRTC_OFFSET`, `CRTC_PITCH` (8-pixel units), and `frame_xrgb()` (8 bits through the palette, 16 as x1r5g5b5, 32 as xRGB); other registers are stored, the drawing engine, DDC and interrupts are not modelled (all three are now: see "Rage 128 modes, DDC, interrupt and 2D engine" below, which also corrects the pixel byte order). Open Firmware's built-in ATI driver files match only `1002:524C` (Rage 128 "RL") and `1002:4C45`/`4C46` (Rage Mobility M3); the AGP Rage 128 Pro (`5046`) brings its FCode in the card's own expansion ROM, which is not available, so with `5046` Open Firmware only makes a generic `pci1002,5046@10` node. Presented as `524C`, its driver programs the memory controller (`+0x140`, `+0x148`, `+0x158`), the palette, the CRTC (800x600, 8 bits, offset `0x8000`, pitch 1024) and the pixel PLL, and Open Firmware draws its banner and `0 >` prompt on the screen instead of the serial port. Runner additions (`--example of_prompt`): `SAMPLE=M` (Ticks, Time, time base, exceptions, MSR, decrementer, OpenPIC and VIA state every M million instructions), `IOSEQ=lo-hi` (device accesses in that range, in order, with the PC), `RAGE=1|hex` (attach the Rage 128 Pro, or that device ID), `PPM=file` (the Rage 128's frame), `NOWAIT=M` (run M million instructions instead of waiting for the serial prompt), `RAGELOG=n` (register writes). Tests: `cargo test -p ppc-g4` (16: plus the KeyLargo timer's rate and the trampoline's calculation, the Rage 128's registers, PLL, palette, mode and vertical blank, and the card on the AGP bus with its BARs), `--test open_firmware` (`open_firmware_draws_its_console_on_a_rage_128`), `--test mac_os` (also requires 500-700 ticks in 10 guest seconds).

## Sawtooth: USB HID, auto-boot, and Mac OS 9.2.2 to the Finder on the Rage 128

Mac OS 9.2.2 now starts from its CD with no key held and reaches the Finder at 800x600 in 256 colours on the Rage 128 (PCI ID `524C`). The virtual USB keyboard and mouse work in Open Firmware and in the Mac OS: the pointer follows the mouse, and typing "Ut" then Command-O in the CD's window opens Utilities. About 4 billion instructions (40 guest seconds) to the desktop; the test takes about 100 s.

*USB.*
- **Transfer engine** (`ohci.rs`, now `mac-devices/src/ohci.rs`; `ppc_g4::ohci` still names it): each 1 ms frame while operational it writes `HccaFrameNumber` and raises SF, then serves:
  - the interrupt list for the frame (HCCA entry `frame % 32`), one TD per endpoint;
  - the control and bulk lists, when enabled and filled (CLF/BLF), as many TDs as the device takes.
- **Descriptors**: OHCI EDs (FA, EN, D, S, K, F, MPS; TailP; HeadP with H and C; NextED) and general TDs (R, DP, DI, T, CC; CBP; NextTD; BE), little-endian in RAM, with the buffer crossing at most one 4 KB page. Data toggles come from the TD or the ED's carry.
- **Completion**: a TD ends when its buffer is used up, after a short IN packet, on a STALL (CC 4, ED halted) or with no device at the address (CC 5, DeviceNotResponding). A short IN packet gives CC 0 with buffer rounding (CBP then points at the next byte) or CC 9 DataUnderrun without (ED halted). A NAK keeps the TD and any progress for the next frame.
- **Done queue**: retired TDs go onto it and are written to `HccaDoneHead` with WDH when the smallest DI runs out; an error completes at once. Isochronous EDs are skipped. `Ohci::log` keeps the last 256 transfers, `completed` counts TDs.
- **Root hub**: `HcRhDescriptorA` NPS set means always powered. Otherwise PSM 0 switches all ports with Set/ClearGlobalPower and PSM 1 each port with Set/ClearPortPower. USBRESET (HCFS 0) removes switched power. A port that gets power with a device shows CCS (+LSDA) with CSC and RHSC; SetPortReset holds PRS for 10 ms, then PES and PRSC.
- **Root-hub finding**: the Mac OS's root-hub driver sets ganged switching (`0x0A001002`), puts the controller in USBRESET, makes it operational, sets global power and enumerates only ports that then report a connect-status change. With always-powered ports it saw `CCS` without `CSC` and ignored both devices.
- **Interrupt pin**: the USB functions need one (`PciFunction::set_interrupt_pin`, INTA#). Without it Open Firmware gives the nodes no `interrupts` property and the Mac OS's OHCI driver never touched the controllers. `PciFunction::write` now keeps Interrupt Pin, Min_Gnt and Max_Lat read-only, in `ppc-g3`.
- **HID devices** (`hid.rs`, now `mac-devices/src/hid.rs`, also as `ppc_g4::hid`; `HidDevice::keyboard()`/`mouse()`): low speed, vendor `0x1209`, products `0x7701`/`0x7702`.
  - Descriptors: device, configuration (one HID interface, class 3, subclass 1 boot, protocol 1 or 2), HID, report (HID 1.11 appendix B), strings, and endpoint 1 IN, interrupt, 8 or 4 bytes, 10 ms.
  - Default pipe: SETUP, data stage in 8-byte packets, status stage. SET_ADDRESS takes effect after the status stage.
  - Requests: GET_STATUS, CLEAR/SET_FEATURE, GET_DESCRIPTOR, GET/SET_CONFIGURATION, GET/SET_INTERFACE, GET_REPORT, GET_IDLE, GET_PROTOCOL, SET_REPORT (the keyboard's LEDs, `leds`), SET_IDLE and SET_PROTOCOL; anything else stalls.
  - Reports are queued one per interrupt transfer. The keyboard sends 8 bytes (modifiers, reserved, six usages) on each change; `type_text` maps US ASCII to usages with Shift. The mouse sends 3 bytes (buttons, dx, dy), with movement split at ±127 and a button change reported after the movement before it.
  - A bus reset re-reports keys still down, since Open Firmware and the Mac OS each reset the bus before looking for held keys.
- **Machine**: `Sawtooth::new` plugs the keyboard into port 1 and the mouse into port 2 of `usb@18` (`attach_usb_hid`), and `reset` keeps them (and the Rage 128, `G4Bus::rage_device`). Methods: `usb_keyboard`, `usb_mouse`, `usb_type`, `usb_key`, `usb_mouse_event`, `hold_open_firmware_keys`/`release_open_firmware_keys` (`OPEN_FIRMWARE_KEYS` = `E3 E2 12 09`, the usages Open Firmware's `_cold-init` compares). Open Firmware's own enumeration: addresses 1 and 2, keyboard configured in the boot protocol with SET_IDLE 0.

*Auto-boot.*
- Open Firmware stopped at "To continue booting, type mac-boot" on every start. `_cold-init` reads the programmer's button, KeyLargo GPIO `0x61`: bit 1 is the level, 0 = held. It read 0, so Open Firmware reset its settings and forced the user interface.
- Cause: Open Firmware writes that register (`0x00`/`0x04`) before reading it, and the model stored the whole byte.
- Fix: the GPIOs' bit 1 is computed from the pin. It reads bit 0 while the output enable (bit 2) is set, otherwise the external level (`KeyLargo::gpio_input`, `set_gpio_input`). Inputs `0x58`-`0x69` idle high, `0x6A`-`0x7F` low.
- The values involved: `(gen-defaults)` ends with `"false" " auto-boot?"` written into `/options` (so `auto-boot? .` printed 0 while `printenv` showed `true`), then `auto-boot? if use-serial?-etc 0= ...` chose "FORCED entry to user-interface".
- With the button released Open Firmware runs `boot-command` `mac-boot` and finds the CD with no `boot-device` change.
- Found with a decompiler for Open Firmware 4's compiled Forth (headers `link`, `80bX`+token, count + name, then PowerPC code calling words with `bl`; `b<">` inline strings, `b<lit>` literals, `?branch` returning to a `b` that skips the true part), run on a RAM dump. That script is not in the repository.

*After the hand-over to the Mac OS.*
- **L2 cache alert** ("The built-in memory test has detected a problem with cache memory"):
  - The boot ROM reads the processor card's serial EEPROM on UniNorth's I2C at `0x56` (or the flash config record `0x3F40` when byte `0x40` is 1).
  - The bytes it uses: `0x80` = `0xC9` (present), `0x9C` 1 (L2 fitted), `0x9D` log2 of the size (`0x12`-`0x15`, decoded through the table `01 02 03 00` into L2SIZ), `0x9F` the clock ratio (nibbles, through `00 00 01 02 04 05 06 03 07` into L2CLK), `0xA0` the SRAM type (low nibble ≤ 4, table of L2RAM/L2DF words), output hold (bits 5-4) and write-through (bit 6).
  - From these it programs `L2CR` (`0xFFF85264`) and runs its L2 test (`0xFFF81524`, test mode `0x80440000`, patterns, then global invalidate). Without the EEPROM it recorded failure 0x646 in the `post` property of `/diagnostics` (`post-results` 0x40), which the System's start-up turns into that alert.
  - Fix: `i2c::cpu_card_eeprom()` (1 MB pipelined-burst, ÷2: `0x14`, `0x21`, `0x01`). Now `post-results` is 0 and Open Firmware makes `/cpus/PowerPC,G4@0/l2-cache` (1 MB unified, 64-byte lines).
  - In `ppc-core`, the 7400's `L2CR` drops L2I (bit 10), L2HWF (bit 20) and L2IP on write: the ROM polls them until clear. The 750 is unchanged.
- **Thermal assist unit**: after the extension icons began, the Mac OS sat with interrupts off at `0x00370390` polling THRM1 (SPR 1020) for TIV. `ppc-core` now models the 7400's THRM1/THRM2/THRM3: with THRM3[E] and V set, TIV reads set and TIN compares `JUNCTION_TEMP_C` (40) with the threshold, or the other way with TID. No thermal interrupt is raised; 750 unchanged.
- **USB**: the interrupt pin and root-hub power switching above.

*Rage 128 under the Mac OS.*
- The ATI driver keeps Open Firmware's 800x600x8 mode. About 900 register writes, mostly the palette through `PALETTE_DATA`; also the CRTC, `CRTC_EXT_CNTL`, `DAC_CNTL` (`0x58`) and a few engine registers.
- Monitor sense: the driver reads Apple's three sense lines on `GPIO_MONID` (`0x68`: mask bits 26-24, drive bits 18-16, undriven then each driven in turn). That register is only stored, so it reads what was written. No DDC was seen.
- Not modelled: the drawing engine (`GUI_STAT` idle), the vertical-blank interrupt (the card has no interrupt pin; the cursor runs from the Mac OS's own timer), DDC, other modes.
- The processor's `clock-frequency` shows 900 MHz (Open Firmware derives it; HID1's PLL bits read 0), not a real Sawtooth's 400-500 MHz.

*Runner* (`--example of_prompt`):
- Command-Option-O-F is now held until the prompt appears, unless `NOWAIT=M` (then Open Firmware auto-boots) or `USBHOLD=e3,..` (usages of one's choosing); `NOUSB=1` unplugs both devices.
- `ACT="m:dx,dy;d;u;t:text;kd:hex;ku:hex;w:M;s:file.ppm"` moves the mouse, presses and releases its button, types, holds and releases a key, waits M million instructions and saves the Rage 128 frame. `USBTYPE`/`USBRUN` type after the start. `USBLOG=n` prints the last n transfers, and the report lists each controller, port and device (address, configuration, protocol, LEDs, reports delivered, requests seen).
- `BREAKPC=pc,..` (+`BREAKM`, `BREAKN`, `BREAKSTR=1` to print Open Firmware string arguments) single-steps and prints registers and the Forth data stack (top in r20, the rest from r31) at each arrival.

*Tests*:
- `cargo test -p ppc-g4`: 31 unit tests.
  - `hid::tests` (5): descriptors, the default pipe, address and configuration, keyboard and mouse reports.
  - `ohci::tests` (7): connect and port reset, switched power after a bus reset, enumeration through SETUP/IN/OUT TDs including a stall and DeviceNotResponding, interrupt TDs with the done queue and DataUnderrun, mouse reports with buffer rounding.
  - Elsewhere: the GPIO level, the processor card EEPROM, the read-only interrupt pin, held keys after a bus reset.
- `ppc-core`: `the_7400_thermal_unit_and_l2cr_self_clearing_bits`.
- `cargo test --release -p ppc-g4 --test open_firmware` (5): the prompt test holds Command-Option-O-F and checks `/keyboard@1`, `/mouse@2`, `/l2-cache`, `post-results 0` and the keyboard's boot protocol. New: `open_firmware_starts_the_mac_os_when_no_key_is_held`.
- `--test mac_os`: `mac_os_9_2_2_starts_from_the_cd_to_the_finder_with_usb_input` boots the CD with no key held and the Rage 128 until the menu bar's rule is drawn, then checks:
  - nothing was printed at an Open Firmware prompt;
  - `$2408` bit 2 is set and there was no system error 10;
  - about 600 ticks pass in 10 guest seconds;
  - the Mac OS enumerated both devices itself;
  - the mouse moves the pointer;
  - "Ut" plus Command-O opens a window.

*Not done*:
- Rage 128: DDC/EDID and resolutions other than 800x600x8, the 2D engine, the card's interrupt (done since: see the last section).
- The hard-disk boot with the display (only the CD was run; done since).
- The second USB controller has nothing plugged in; there are no USB hubs, no isochronous transfers, and remote wake-up is not modelled.
- FireWire, GMAC, the PMU's ADB and interrupt, save states, the desktop.

## Sawtooth: Rage 128 modes, DDC, interrupt and 2D engine; sound on the CD's system

**Why the Mac OS offered one mode.** The ATI driver that the Mac OS 9.2.2 CD loads for `ATY,Rage128k` installs an interrupt handler for the card's node (`interrupts` = `0x30` from the AGP bridge's `interrupt-map`). With the card's PCI interrupt pin at 0 it fell back to a single "VGA Display" mode (800x600 in 256 colours). With INTA# (`PciFunction::set_interrupt_pin(1)`; `G4Bus::advance` drives OpenPIC source `rage128::IRQ` = `0x30` from `Rage128::irq()`) it initialises fully. Its interrupt routine reads `GEN_INT_CNTL` `0x40`, `GEN_INT_STATUS` `0x44`, `0x908`, `0x90C`, `0xC4C` and `0xC50`, and acknowledges by writing the status bit back. The vertical blank (`GEN_INT_STATUS` bit 0, `CRTC_STATUS` `0x5C` bit 0 latched and bit 1 live) now comes from device time: `Rage128::advance` gives one every `FRAME_CYCLES` (7,833,600 / 60). `step_frame` no longer raises it. `CRTC_VLINE_CRNT_VLINE` `0x210` gives the current line.

**Apertures** (they crashed the first depth switch): BAR0's 64 MB window holds two 32 MB apertures (`APERTURE`) of the same 16 MB of video RAM. `CONFIG_CNTL` `0xE0` bits 1-0 (aperture 0) and 3-2 (aperture 1) choose the byte swapping: 0 none, 1 within 16-bit pixels, 2 within 32-bit pixels. `CONFIG_APER_0_BASE` `0x100`, `CONFIG_APER_1_BASE` `0x104`, `CONFIG_APER_SIZE` `0x108`, `CONFIG_REG_1_BASE` `0x10C` report the BARs the bus assigned (`Rage128::bars`). *Corrected 2026-12-07 ([ppc-g3.md](ppc-g3.md), "Monitors draws in full"):* `CONFIG_REG_APER_SIZE` `0x110` reads `0x2000`, the 8 KB register file, which the 16 KB register BAR holds twice; ATI's driver for `ATY,Rage128y` writes its command bursts and host data to the second copy, at the base plus this value. It had read `0x4000`, which put that copy past the BAR. The driver draws thousands and millions through aperture 1 with swapping on. When `CONFIG_APER_1_BASE` read 0, it painted its grey screen over low memory. **Video RAM holds pixels little-endian, as the chip reads them** (corrects the earlier section): `frame_xrgb` reads 1-5-5-5 (`CRTC_PIX_WIDTH` 3), 5-6-5 (4), B-G-R (24 bits) and B-G-R-x (32 bits) in that order. `fb_read`/`fb_write` apply the swap.

**The command processor (CCE).** The driver uploads microcode (`0x7D4` address, `0x7DC`/`0x7E0` data, stored), sets `PM4_BUFFER_CNTL` `0x704` mode 7 (PIO FIFO plus indirect buffers), and polls `PM4_STAT` `0x7B8` for free FIFO slots (it hung while that read 0; it now reads 192). Packets come through the PIO FIFO at `0x1000`/`0x1004`, or as indirect buffers: `PM4_IW_INDOFF` `0x738` and `PM4_IW_INDSIZE` `0x73C` are fetched through the PCI GART, whose table is at `PCI_GART_PAGE` `0x17C` (little-endian entries and dwords; `G4Bus::rage_indirect_buffers`). Type 0 writes registers (count in bits 29-16, register dword index in bits 14-0, bit 15 the same register); type 1 writes two; type 2 is filler; type 3 is an operation (op in bits 15-8). The driver fences with `GUI_SCRATCH_REG0`/`1` (`0x15E0`/`0x15E4`) through type-0 writes, which is what it waited on before.

**The 2D engine** (`ppc-g4/src/r128_engine.rs`; operations seen from the Mac OS driver, from the Finder, menus, Monitors and window drags):
- **The GMC dword** (`DP_GUI_MASTER_CNTL`) leads each operation. Its optional dwords follow in this order: source pitch/offset (bit 0), destination pitch/offset (bit 1), source scissor (bit 2), destination scissor top-left and bottom-right (bit 3, y<<16|x, inclusive), then the brush. Brush types (bits 7-4): 13 a solid colour (one dword); 15 none; 0 an 8x8 one-bit pattern with background and foreground; 1 the same with a foreground only, clear bits leaving the destination alone. **Bit 31 (`GMC_LD_BRUSH_Y_X`) adds one dword after the brush, the pattern's origin.** The drag outline sets it, and missing it shifted every field and left the screen striped.
- **GMC fields**: bits 11-8 destination format (2: 8 bits, 3: 1-5-5-5, 4: 5-6-5, 6: 32), bits 13-12 source (3 colour, 0/1 one bit a pixel), bit 14 one-bit order, bits 23-16 the ROP3. Without the optional dwords the engine uses `DEFAULT_OFFSET` `0x16E0`, `DEFAULT_PITCH` `0x16E4` (8-pixel units) and `DEFAULT_SC_BOTTOM_RIGHT` `0x16E8`.
- **PAINT** `0x91`: y1<<16|x1, y2<<16|x2, exclusive (a vertical edge at x 693 of an 800-wide screen settled the order).
- **PAINT_MULTI** `0x9A`: pairs x<<16|y, w<<16|h.
- **BITBLT** `0x92`: xs<<16|ys, xd<<16|yd, w<<16|h. Read the other way, a window dragged by (260, 310) landed at (310, 260). BITBLT_MULTI `0x9B` is taken in the same order and was not seen.
- **HOSTDATA_BLT** `0x94`: foreground, background, y<<16|x, h<<16|w, a dword count, then the pixels with the first in the low bits. With `DP_DATATYPE` bit 29 (`HOST_BIG_ENDIAN_EN`; the driver sets it once the desktop is up, and it is 0 earlier in the start-up) colour pixels come big-endian, each swapped within its own size: `FFFFFF00` is white at 32 bits, and white at 16 bits arrives as `FF7F`. Missing either swap showed white as yellow or pink. One-bit data is not swapped.
- **Overlaps**: copies read the whole source before writing.

ROP3 is evaluated bit by bit; the drag outline is pattern `AA55AA55` with ROP `0x55` (invert), drawn twice. Not modelled: the 3D engine, source scissors, the source colour compare, and the pattern's bit order beyond the symmetric grey (taken least significant first; unverified).

**Hardware cursor**, drawn by `frame_xrgb` over the picture while `CRTC_GEN_CNTL` bit 16 is set:
- 64x64 pixels at `CUR_OFFSET` `0x260`. Each row is 8 bytes of AND mask, then 8 of XOR, most significant bit first. AND 0 shows `CUR_CLR0` `0x26C` (XOR 0) or `CUR_CLR1` `0x270` (XOR 1); AND 1 leaves the screen (XOR 0) or inverts it (XOR 1).
- `CUR_HORZ_VERT_POSN` `0x264` is x<<16|y. `CUR_HORZ_VERT_OFF` `0x268` skips columns and rows at the top-left edge.
- `CUR_OFFSET`'s low four bits are not used (2026-12-10; see the Mac OS X sections at the end).

`Sawtooth::pointer` now reads the `Mouse` global through the processor's translation with data translation forced on: physical `$830` is exception code on this machine.

**Modes and DDC.**
- **What Open Firmware does**: its built-in driver for `524C` (`ATY,Rage128k`, written for the iMac) never touches `GPIO_MONID` (`0x68`). It gives the node an `EDID` property of the iMac's display (Apple `0610:9D03`: 640x480 at 117 Hz, 800x600 at 95 Hz, 1024x768 at 75 Hz). The Mac OS driver does not read DDC either: Monitors called the display "iMac" and offered those three modes.
- **The replacement**: `Rage128::ddc` is now a `mac_devices::ddc::Eeprom` holding `ddc::edid()` (the EDID module moved from `ppc-g3` to `mac-devices`; the G3 re-exports it). While a monitor with an EDID is attached and before the Mac OS driver enables the card's interrupt, `G4Bus::advance` asks `Rage128::firmware_edid_due` ten times a guest second. When it is due, `replace_firmware_edid` overwrites every iMac EDID block in the last 8 MB of RAM (Open Firmware's memory) with the monitor's. Monitors then calls the display "Emulated DDC" and offers 640x480 and 800x600 at 60 Hz, 800x600 at 95 Hz, 1024x768 at 60 Hz, 1152x870 at 75 Hz and 1280x1024 at 60 Hz in 256, thousands and millions ("All" adds 640x480 at 117 Hz).
- **What renders**: switching to 1024x768 in thousands, to millions, and to 1280x1024 in millions renders correctly, and the desktop follows the size (`G4Machine::refresh` takes it from every frame).
- **1600x1200** is in the EDID's standard and detailed timings, but this driver does not offer it. (Why, found 2026-12-07: the driver caps the pixel clock between 135 and 157.5 MHz; see that section.)
- **`GPIO_MONID` as modelled**: pins 3 (SCL) and 0 (SDA) are open-drain DDC lines to the EEPROM, the XFree86 `r128` wiring. Pins 1, 2 and 0 are Apple's sense lines A, B and C, with the monitor's sense code (`Rage128::monitor`, default `Monitor::VGA`). Nothing in the Mac OS or Open Firmware was seen to read either.

**Sound.**
- **The CD's system**: the `'awgc'` components (`thng` -20489/-20490/-20493 in the System file, as on the Beige G3) load at about 3.6 billion instructions, programme the Screamer (about 220 codec commands, 44,100 Hz) and run both DBDMA channels once. The alert sound plays when the guest beeps.
- **The test trigger**: Command-Delete on an item of the locked CD brings up a stop alert, which has no sound of its own; a click outside it beeps. That beep is about 10,750 frames through `+0x8800`, peaking at about 5,900, with the codec's mute ramp before it.
- **The quad fix**: DBDMA LOAD_QUAD/STORE_QUAD to the cell's registers used to answer only at Heathrow's `0xF301_4000`. `Screamer::quad_base` now holds KeyLargo's address, set by the bus on every KeyLargo write; the field is skipped in save states and defaults to Heathrow's.
- **The installed system** on `disks/G4_9.2.2_Sparse_2047MB_ID0.hda` sets sound up exactly as the CD does, but only once Disk First Aid's notice ("did not shut down properly") is dismissed; the earlier reading of "5 codec writes, never" came from runs whose Return reached the machine before the notice was up. Corrected in the last section.
- **Ruled out for the CD's silence**: the alert's volume. A blank XPRAM (all zeros in the flash's `APL,MacOS75` partition) beeps as loud as one with volume 7, and the sense bits made no difference.

**Tests.**
- `cargo test -p ppc-g4` unit tests, new:
  - `r128_engine`: PAINT and PAINT_MULTI with clipping and ROPs; the drag outline undoing itself; scissors; host data at 32 and 16 bits, big- and little-endian, and one bit a pixel; BITBLT and overlapping BITBLT_MULTI; ROP3.
  - `rage128`: the hardware cursor; Open Firmware's EDID giving way.
  - `tests`: `keylargos_screamer_plays_a_dbdma_program_and_interrupts`, covering codec commands, a DBDMA program in RAM at 44,100 Hz, the OpenPIC source and the FRAME_COUNT stamp at KeyLargo's address.
- `--test mac_os`: the CD test now also requires the codec set up and an alert sound with both channels above 2,000.
- `--test mac_os_hd` (new; `G4_MACOS922_HD`, default the disk above, used on a copy): Monitors, the monitor's EDID in RAM, thousands at 1024x768, a window drag (the moved window identical to at least 97%), millions, and 1280x1024. Its clicks follow that installation's menus. (Rewritten 2026-12-07 to work from any starting resolution, with the vertical blank and the alert sound added; see that section.)

**Runner additions** (`of_prompt`):
- `MONITOR`, `SENSE` (the codec's sense bits), `FINDSTR=a,b` (strings in RAM), `DUMPPA=addr,len` (physical RAM to `dumppa.bin`), `WAV=file` (what played during `ACT`).
- `PPCFIND=frags` with `NOWAIT`: follows native fragments as in the `g3` example, with the PC translated first. `PPCFINDCOARSE`; the `ACT` step `pf:M` follows them for M million instructions.
- `ACT` steps: `ws:M` (prints the output channel's state and the peak level each million instructions), `vram:file`, `rlog:file`, `p:`/`c:`/`dr:`.
- The end report: the cursor image, the EDID blocks in RAM, GPIO accesses, CCE packets, GART and engine statistics, and the XPRAM traffic.

## 2026-12-02, night: the installed system's sound, the 2D engine's untested paths, two device costs

**Sound on the installed system: not a fault.**
- **What happens**: the codec is programmed by code in the `Apple Audio Extension`'s data fork (the same file, byte for byte, on the 9.2.2 CD and on the installed disk; the codec writes are a `stwbrx` loop at MacBinary offset 71,700, a mute/attenuation ramp). From the CD it runs at about 3,561 million instructions; on the installed disk the fragment is already in RAM by 7,000 million, but its set-up runs only after Disk First Aid's notice ("did not shut down properly") is dismissed: Return at 9,000 M, then 83 codec writes at 9,574 M and the same sequence as from the CD (5 -> 88 -> ... -> 221, then 249 at 14,131 M).
- **Why it looked broken**: the earlier runs (and the first ones tonight) typed Return at 7,000 M, before the notice was up, and then waited with the notice on the screen; the start-up does not get as far as the sound set-up while it waits. The disk is not shut down cleanly whenever it was last used by a runner or test that stopped at an arbitrary point, so the notice comes up every time.
- **Ruled out on the way** (each on a copy, booted to 7,000 M and compared to the CD): the `Sound Manager` extension (`INIT`/`sad `, present on the installed disk, absent from the CD's Extensions folder; its type changed to `INIX` in the catalog: no change); the `Sound Preferences` file (its `iwgc`/`owgc`/`phdl` resources, named "GC AWACS Input/Output Preferences", renamed in the resource map: no change); the desktop's NVRAM and the `g4-sawtooth-450` preset (no change). The `'awgc'`/"GC AWACS" names are the same component that drives the Screamer from the CD, not a Beige G3 leftover.
- **Method** (scratch, not committed): a runner that counts `Screamer::codec_writes` a million instructions at a time, single-steps the million where it moves and walks the stack's back chain (saved LR at `sp + 8`) at the first write; the code bytes before each return address, searched for in physical RAM, show which caller fragments are loaded. On the CD the chain is ten frames in the extension's fragments (`0x004A..`-`0x004C..`), two at `0x00CC....`, then the ROM's mixed-mode switch (`0xFFCE_CAA0`).
- **Verified**: `tests/mac_os_hd.rs` now also requires more than 50 codec commands once the desktop is up (the test presses Return until the menu bar is drawn). Not verified: an alert sound on the installed system (the codec set-up is the same as the CD's, whose alert sound the CD test checks). (Verified 2026-12-07: the Sound control panel's alert sound plays through the Screamer; see that section.)

**The 2D engine.**
- `r128_engine::setup` now refuses brush types it does not model (2-12, 14: the 1x8, 32x1 and 32x32 one-bit brushes and the colour ones, whose data are of other sizes) instead of reading the packet with the wrong layout; the packet is then counted as not drawn (`cce_unknown`). Modelled: 0 and 1 (8x8 one-bit), 13 (solid), 15 (none).
- **Pattern bit order** (unit test `brush_pattern_bits_run_lsb_first_from_row_zero`): row 0 is the low byte of the first pattern dword, rows 4-7 the second dword, and bit 0 of each row is the leftmost pixel; the pattern repeats every 8 pixels from the brush origin. This is the order of the XFree86 `r128` driver (least significant bit first; recalled, not checked against a document), and nothing in the Mac OS contradicts it: the driver sends only one pattern, which is symmetric.
- **What the Mac OS driver sends** (`Rage128::brushes`, a new diagnostic counting drawing packets by brush type and pattern, printed by `of_prompt` and by `mac_os_hd`): over the whole `mac_os_hd` session (start-up, Monitors, depth and size changes, a window drag) brush type 1 with `AA55AA55 AA55AA55` (3,116 packets: the drag outline), type 13 (10,495) and type 15 (1,790); no packet was left undrawn. So no asymmetric pattern and no colour brush was seen.
- **BITBLT_MULTI** (`bitblt_multi_runs_every_triple_and_clips_each`): several rectangles in one packet, each clipped on its own, a trailing incomplete triple ignored, and the same at 16 bits a pixel. Still never seen from the driver.

**Device costs.** `OpenPic::best` and `Rage128::replace_firmware_edid` were 5% and 4% of the Mac OS 9.2.2 start-up; both are cheap now (see [ppc-core.md](ppc-core.md), "Pre-decoded dispatch").

**Test disks.** A desktop session writes to `disks/G4_9.2.2_Sparse_2047MB_ID0.hda` in place while it runs. A `mac_os_hd` run that copied the disk at such a moment failed its first check (the start-up screen was not 800 wide); on a copy taken while nothing wrote to it, the test passed. Run that test with `G4_MACOS922_HD` pointing at a quiet copy, or with the desktop closed. (Corrected 2026-12-03: the same check fails on a quiet copy once the system on the disk has been set to another resolution, which Monitors keeps on the disk; on 2026-12-03 the test disk started at 1280x1024, with the committed code and the new alike. The test's clicks are placed for 800x600, so it now skips with that reason instead of failing.) (Corrected again 2026-12-07: the test now opens control panels by name and finds the Monitors window on the screen, so it runs whatever resolution the disk starts at and no longer skips.)
## 2026-12-03: Alpha Centauri, QuickTime movies through the 2D engine's SCALE, the frame buffer's direct path

**The workload.** Alpha Centauri (Mac, Westlake/Firaxis) on the installed 9.2.2 disk, its `Games` disk on `ata-4` as the slave and the game's CD in the drive, in the `g4-sawtooth-500-max` preset: `HD2=` was added to `of_prompt` for the second disk. Return at 9,000 M (Disk First Aid's notice), a double-click on the game's icon at 14,000 M; the Firaxis and Westlake logos follow, then the intro movie from about +6,000 M to +20,000 M, and the main menu (1024x768, 256 colours) from about +22,000 M.

**The intro movie was black: QuickTime draws through SCALE (`0x96`), which the engine did not model.** During the movie the ATI video driver writes each decoded frame (about 0.58 M frame-buffer word writes a guest second) into video RAM at `0xFC0000`, far below the visible screen, and then, 15 times a second, sends a type-3 packet `C00F9600` with sixteen dwords, after programming `SCALE_3D_CNTL` (`0x1A00`) and the 3D engine's texture registers (`0x1C80`-`0x1D44`, which the 2D path ignores):
- the GMC `52CC33FB` (source and destination pitch/offset, destination scissor, no brush, destination format 3 (1-5-5-5), ROP `CC`, source in memory), source `0807E000` (offset `0xFC0000`, pitch 512 pixels), destination `0E000400` (the screen at `0x8000`, pitch 896), scissor rows 108-491 and columns 0-799;
- then `0x100`, `0x100`, `0` (not decoded), the source format `0xC`, its offset `0xFC0000`, its pitch `0x40` (units of 8 pixels: 1,024 bytes), `0` (taken as the accumulators' start), the horizontal and vertical steps `0x7FAD` and `0x7F54` (16.16: 399/800 and 191/384, a 400x192 source; `0x1C8C` holds `00BF018F`, 191 and 399), the destination x<<16|y `(0, 108)` and h<<16|w `384x800`.
- **The source format**: the buffer dumped from video RAM and decoded offline every way showed the picture only as 4:2:2 YUV with the chroma in the even bytes, and with natural colours only as U, Y0, V, Y1. That is ATI's format 12, `YVYU422`, read most significant byte first in a little-endian dword. Format 11 (`VYUY422`) is taken as Y0, U, Y1, V by the same reading; it was not seen.
- `Canvas::scale` (`r128_engine.rs`) now draws it: nearest sampling (the chip filters; not modelled), BT.601 video-range conversion, the packet's scissor and ROP, destinations 3, 4 and 6, sources 3, 4, 6, 11 and 12 (others refuse the packet, which is then logged as not drawn). Unit test `scale_converts_yuv_and_doubles_the_picture_with_clipping`. In the game the movie now plays letterboxed at 800x384, as laid out; drawing it costs about 3% of the host's time. The frames show combing on movement, in the decoded source buffer itself (interlaced footage, presumably), not from the scaling.
- **Not verified**: the words not decoded (`0x100`, `0x100`, `0`, and the accumulators), filtering, and SCALE with other source formats or a non-zero start; other QuickTime movies (the same driver path is expected for any movie QuickTime plays through the ATI video acceleration).

**The frame buffer's direct path.** A load or store in the Rage 128's frame-buffer window went through the whole device chain (the bridges' configuration windows, UniNorth, KeyLargo, the BAR lookups, the access log): 11.6 ns a store and 15.3 a load, against 1.2 and 0.9 for RAM. `G4Bus` now checks the window right after RAM (`fb_offset`, using BAR 0 as `rage_window` last decoded it; a configuration write re-decodes it at once, so a moved BAR is never missed) and `fb_read`/`fb_write` move an aligned word in one step through the aperture's byte swap: 4.4 and 3.9 ns. With `log_io` on, the accesses still go the long way so the log has them all. Tests: `word_accesses_match_byte_accesses_in_every_aperture_mode` (every `CONFIG_CNTL` swap, both apertures, the last word of video RAM, past its end), `the_frame_buffer_direct_path_follows_its_bar_and_the_log`.

**The picture's conversion.** `Rage128::render_xrgb` converts the displayed frame into a buffer the caller keeps (the desktop now does, and shows its words as bytes in place): per-depth row loops, a 256-entry palette of finished pixels, tables for the 5- and 6-bit components. 800x600: 0.68 -> 0.12 ms at 8 bits, 1.42 -> 0.36 at 15/16, 0.76 -> 0.05 at 32 (`--profile fast`). The desktop's whole per-frame refresh at 800x600 in thousands went from 1.55 to 0.36 ms; at the game's 1024x768 in 256 colours about 2 ms became about 0.2, on a frame of 16.7 ms that the emulation already nearly fills.

**Speed in the game** (WSL profiling harness, LTO release, not committed): about 131 MIPS during the intro movie and 121 at the main menu (the desktop asks for 100). The profile is the interpreter's (dispatch 25-29%, fetch 12-16%, data translation 7-9%, per-instruction bookkeeping 8-9%) with the devices' time-keeping about 10%; no single device stands out. The desktop app reported 86% of real time and 91% load at the menu before these changes, which is about 103 MIPS while busy, the old 2 ms conversion included.

## 2026-12-03: Special > Shut Down powers off (the 7400's L1 flush bit; the PMU's packet lengths)

Shut Down left a black screen with the machine running, and the desktop never saw a power-off. Two faults, found headlessly (`of_prompt` with `ACT` clicks on Special > Shut Down at 1280x1024, new actions `pcs:N` (processor samples), `words:va,n`, `io`/`iodump` (device accesses in order), and `PMULOG=1` (the PMU's last packets and its new `Pmu::raw`, the last 256 bytes received)):
- **The L1 data cache flush.** With interrupts off, the Mac OS sets `MSSCR0` (SPR 1014) bit `0x0080_0000` (DL1HWF, the 7400's hardware flush of its L1 data cache) and polls it until it clears; the processor kept it set and the Mac spun at `0x0032FE60` for ever. The bit is now done at once on the 7400 (`write_spr`, as L2CR's L2I and L2HWF already were); the 750 keeps what is written. Test: `the_7400_thermal_unit_and_l2cr_self_clearing_bits`.
- **The PMU's packet lengths.** The Mac OS then sends `39`, `31 'cold'...`, `21` and `7E 'M' 'A' 'T' 'T'` (shut down), then sleeps the processor (`MSR[POW]`, its sleep path, the wake vector at physical `0x80`). None reached the PMU model: its length table had sent it out of step long before, at the Finder. `0x8F` (power events) takes a length byte (it was taken without one, so its length byte was read as a command), and `0x82` takes none (it was taken with one, so the next command, `0xDC`, was read as a length of 220, swallowing everything after). The raw stream at the Finder: `8F 03 04 00 08 EA E2 E2 8F 03 02 00 02 8E 05 00 FF FF FF FF 8E 01 02 80 00 00 69 79 82 DC 8F 03 04 00 01 DF 02 02 00`. The table now has `0x82` none, `0x88` `{0,5}`, `0x89`-`0x8F` and `0x7A`-`0x7D` a length byte each way, and `0x7E`/`0x7F` four bytes (`'MATT'`) with a length-byte reply (the Mac reads one byte back). The PMU powers off only for `'MATT'`. With these, packet #398 is the shut-down and `Pmu::shutdown` is set; Restart (`0xD0`) resets the machine. Tests: `the_pmu_powers_off_for_shutdown_with_its_signature`.
- **Not verified**: the reply lengths of `0x82` and `0x7E`/`0x7F` (none and a length byte are guesses that fit what the Mac reads); rows `0x18`-`0x1F` and `0x28`-`0x2F`, which differ from Linux's `via-pmu.c` as recalled but were not seen in use; Sleep (`0x7F`) and waking from it.

## 2026-12-03: GMAC Ethernet (AppleTalk and TCP/IP through the NAT); the serial ports' DBDMA

The installed system's AppleTalk is set to Ethernet; with no Ethernet it said "An error occurred while trying to start up your AppleTalk connection. The built-in LocalTalk port will be used instead." Now `ppc-g4/src/gmac.rs` models the GMAC and the desktop always attaches it (`G4Bus::attach_gmac`); `[network] ethernet` connects it to the same user-mode NAT as the G3 (`Sawtooth::nat`, `pump_network` every sixtieth of a guest second, `slirp::Nat`).

- **The node**: with a `106B:0021` function at device `0x0F` of UniNorth's internal bus (bridge 2), Open Firmware's own driver builds `/pci@f4000000/ethernet@f` (`compatible gmac`, BAR 0 of 128 KB at `0x10`, an expansion ROM BAR at `0x30`) with an `ethernet-phy` child; the bus's `interrupt-map` sends device `0x0F` to OpenPIC `0x29`. Its words name the registers (`see txdmakick` ...), which are Linux's `sungem.h` layout: status `0x000C` (events clear on read, transmit completion in bits 31-19), mask `0x0010`, reset `0x1010`, transmit DMA `0x2000`-`0x2100`, receive DMA `0x4000`-`0x4104`, MAC `0x6000`-`0x6128` (station address `0x6080`-`0x6088`), MIF `0x620C` (frame), `0x6210` (configuration), `0x6214` (mask), `0x6218` (status), PCS `0x9000`; 16-byte little-endian descriptors (control: receive bit 31 owned by the chip and bits 30-16 the length, FCS included unless the receive MAC strips it; transmit bits 14-0 the length, 31 start, 30 end; high word bit 0 interrupt when done).
- **The Ethernet address** (`MAC_ADDRESS`, `set_mac_address`): Open Firmware's `platform-mac-address` is `config-block + 0x81`, its copy of the flash at `0x3F81`, erased (`FF`) in the dumped ROM; then the node had no `local-mac-address` and the Mac OS driver did not start. The machine puts `00:05:02:09:08:07` there when the slot is blank (the address Open Firmware falls back to in `my-enet-ha`, an Apple prefix).
- **What the Mac OS driver needs** (Apple Enet's `uprGMACLib`, matched to the node; found by logging every register access):
  1. `MIF_CFG` bit 8 (MDI0, a PHY on the first MDIO port): reading 0 there, the driver took the chip to have no PHY and stopped after its reset.
  2. The PHY: a Broadcom 5201 (ID `0040:6212`, one Open Firmware knows; status `0x782D`, link up and autonegotiated, 100 Mb/s full duplex in register `0x18`), at every MIF address. Open Firmware's `finish-ethernet` powers it down (register `0x1E` = `0x0008`, super-isolate) and the driver clears that.
  3. The link interrupt: the driver enables the Broadcom's interrupt (register `0x1A` = `0x4000`), sets the MIF polling it (`MIF_CFG` = `0x1D2`: poll on, register `0x1A`), unmasks the change bits (`MIF_MASK` = `0xFFF1`) and the status's MIF bit (`0x2_0000`), then waits for the link to be reported. Enabling the PHY's interrupt now latches "link changed", the poll reports it in `MIF_STATUS` (polled value in bits 31-16, changed bits below, cleared when read) and raises the interrupt.
  4. Transmit interrupts only every tenth descriptor (its high word's bit 0), with the others reclaimed then.
- **The start-up hang that followed**: with Ethernet up, AppleTalk closes LocalTalk, which it had opened on the serial port early in the start-up; the LocalTalk driver flushes the second port's receive DBDMA (`0x8000_8700`, `ChannelControl` `0x2000_2000`) and waits for the INPUT descriptor's status word to show ACTIVE. KeyLargo's serial channels were plain storage, so the start-up stopped on its first progress-bar step for ever. `KeyLargo::scc_dma` (four channels at `SCC_DMA_BASE` `0x8400`, as on Heathrow) now runs them with no data behind them; FLUSH writes the descriptor's status (`mac_devices::dbdma`).
- **Seen** (the installed 9.2.2 disk, headless): AppleTalk on Ethernet (AARP probes, ZIP GetNetInfo and NBP lookups to `09:00:07:FF:FF:FF`), no AppleTalk alert, the desktop as before; TCP/IP's DHCP at start-up (DISCOVER, OFFER, REQUEST, ACK, then ARP probes for 10.0.2.15); and Internet Explorer 5 fetching a page from a server on the host (`tests/mac_os_hd.rs` `mac_os_9_2_2_fetches_a_page_from_the_host_over_ethernet`, host-only NAT: DHCP, DNS, the `GET` with `MSIE 5.0; Mac_PowerPC`, the reply). Unit tests: `gmac::tests` (the PHY, a frame out through the ring with its interrupt, a frame in with the FCS and the first-byte offset, a full ring), `the_gmac_answers_on_the_internal_bus_and_interrupts`, `a_blank_ethernet_address_in_the_flash_is_filled_in`, `a_flushed_serial_dma_channel_writes_its_descriptor_status`.
- **Runner**: `GMAC=1` (`NAT=1`, `NATLOG=1`, `GMACLOG=1` for the first 512 register accesses, `GMACRING=1` for the descriptors), the report's GMAC line, and `pcs:N` now prints `r3`, `r28`, `r29`, `r31`.
- **Not verified**: AppleTalk between two emulators (the NAT answers no AppleTalk), throughput, the receive checksum and hash fields, multicast filtering (all multicast frames are taken), gigabit PHYs, the serial channels' interrupts and real serial DMA (no LocalTalk peer).

## 2026-12-03: the flash window in the instruction cache

`Sawtooth::run` now declares the flash's whole window (`ROM_WINDOW` `0xFF00_0000` to the top, 16 MB: the 1 MB flash repeated) to the processor's instruction cache with RAM; before, only RAM was cached, because a read of the flash depends on its command state. The cache only serves instruction fetches: data reads still go to the flash model, and code does not run from the NVRAM sectors being programmed (a real flash in a command answers status for every read, so Open Firmware programs it from RAM). Open Firmware runs from the flash (`0xFF80_xxxx`, `0xFFF0_xxxx`); uncached, each of its instructions was translated and read from the flash, and the JIT could not compile it. The Mac OS 9.2.2 CD's first 3,000 million instructions: interpreter 26.2 s to 22.4 s, JIT 24.2 s to 14.0 s (see [ppc-core.md](ppc-core.md), "The JIT"). The compiled and interpreted machines stay identical for 6,000 million instructions (`examples/jitcheck.rs`), and the boot and installed-disk tests pass with it.

## 2026-12-03: devices every 1.25 microseconds

(Since 2026-12-08 that is only while a byte moves between the Mac and the PMU; otherwise every 10 microseconds. See the last section.)

`Sawtooth::run` gives the processor chunks of `mips * 5 / 4` instructions (16 to 512; 125 at the desktop's 100 MIPS) between device updates, about 10 device cycles, instead of `mips / 2` (50, 4 cycles). The PMU's handshake, the shortest timing here, is 16 device cycles. The narrower chunks held the JIT to runs of 50 instructions, each started from Rust; with these the Alpha Centauri intro runs at 198 MIPS compiled (147 before) and 123 interpreted. Every G4 test passes, and compiled and interpreted machines stay identical (4,000 M instructions from the CD).

## 2026-12-03 (night): the instruction rate can change while the Mac OS runs

`Sawtooth::set_mips(n)` sets `G4Bus::mips` to `n` rounded down to a multiple of `TIME_BASE_MHZ` (50), and the processor's time-base divider (`Cpu::tb_div`) to `n / 50`. The time base then stays at 50 MHz of device time at any rate: two instructions a tick at 100, as `new` sets it, and nine at 450. The Mac OS ROM's trampoline measures the time base once, against KeyLargo's 18.432 MHz timer, which counts device time. So the rate can change at any moment without the clock, the decrementer's interrupts or the 60 Hz frame drifting, and the guest just computes faster. The desktop uses it to follow the host's spare time (see [desktop-app.md](desktop-app.md), "The Power Macs' instruction rate follows the host"). The JIT reads `tb_div` at run time (`until_decrementer`, `account`), so compiled code needs nothing. The test runners still set `bus.mips` alone, with the divider at 2.

Also: `rage_window` no longer overflows on a register window at the top of the address space (it panicked in debug builds: the unit test of the Rage 128 on the AGP bus failed there; release builds wrapped).

## 2026-12-04: selection highlights at thousands and millions of colours (fills by register, colour compare)

**The fault.** Drive Setup showed no highlight on the selected row of its list (1280x1024, millions). From the Mac OS 9.2.2 CD at 256 colours the same row is highlighted, and at millions the Finder's name field is too (QuickDraw draws those itself). Reproduced on a copy of the test disk.

**What the driver does.** For a highlight at 32 bits the ATI driver sends no drawing packet. It writes the engine's registers through type-0 packets and starts each fill by writing `DST_HEIGHT_WIDTH` (`0x143C`, height<<16 | width) after `DST_Y_X` (`0x1438`, y<<16 | x). One click on a row is four such fills of the row's rectangle (captured with the runner's new `pk` / `pkdump:file` steps):

| Fill | `DP_GUI_MASTER_CNTL` `0x146C` | `CLR_CMP_CNTL` `0x15C0` | `CLR_CMP_CLR_DST` `0x15C8` | `CLR_CMP_MASK` `0x15CC` | `DP_BRUSH_FRGD_CLR` `0x147C` | `DP_WRITE_MASK` `0x16CC` | Effect |
|---|---|---|---|---|---|---|---|
| 1 | `72F036D0` | `0x500` | `00CCCCFF` | `FF000000` | `00000000` | `FF000000` | the top byte cleared wherever it is not clear |
| 2 | `72F036D0` | `0x400` | `00FFFFFF` | `00FFFFFF` | `80CCCCFF` | not written | background pixels become the highlight colour, marked `80` in the top byte |
| 3 | `72F036D0` | `0x400` | `00CCCCFF` | not written | `00FFFFFF` | `00FFFFFF` | pixels that were the highlight colour already (unmarked) become background |
| 4 | `32F036D0` | `0x400` | `80CCCCFF` | not written | `00CCCCFF` | not written | the marked pixels again (no visible change) |

The same four fills take the highlight away: the two colours are swapped, every other pixel (the text) is left alone.

**What that settles** (`rage128.rs`: `master_cntl`, `register_fill`; `r128_engine.rs`: `Compare`, `Setup::write_mask`):
- **`CLR_CMP_CNTL` bits 10-8**, the destination compare: 4 draws where the destination equals `CLR_CMP_CLR_DST` under `CLR_CMP_MASK`, 5 where it differs (0 always, 1 never). Fill 1 only makes sense with 5 as "differs" and fill 2 with 4 as "equals".
- **`DP_GUI_MASTER_CNTL` bit 28** turns the compare off when the word is written: `CLR_CMP_CNTL` 0 and `CLR_CMP_MASK` all ones. **Bit 30** sets `DP_WRITE_MASK` to all ones. Registers written after the word stand. Fill 3 needs the mask reset (it writes no mask and must tell marked pixels from unmarked ones), and fill 2 needs the write mask reset (it writes none and must write the top byte). Every drawing packet seen has both bits set, so packets draw as before; the control word at the head of a packet is applied the same way.
- **`DP_WRITE_MASK`** limits the destination bits written.
- **A fill by register** uses the brush as a packet's would be read (solid colour from `DP_BRUSH_FRGD_CLR`; the one-bit patterns from `0x1478`-`0x1484`), the default pitch, offset and scissor unless the control word's bits 1 and 3 ask for `0x142C`, `0x16EC` and `0x16F0`. Only operations whose ROP leaves the source out are drawn; anything else goes to `cce_unknown` (the debug drawer's dropped packets). `Rage128::register_fills` counts them.

**Verified.** Unit tests: `the_drivers_highlight_swaps_background_and_highlight_colour` replays the four fills twice (highlight on, text kept, then off again); `the_colour_compare_and_the_write_mask_limit_a_fill`. On a copy of the test disk (1280x1024, millions): Drive Setup's selected row is highlighted, the highlight moves to another row and goes away on a click in the empty list, with the text intact; a selection in SimpleText is highlighted. `cargo test --release -p ppc-g4` passes.

**Not verified:** thousands of colours (the 16-bit form of the same fills); a fill by register with a pattern brush or a ROP that reads the source (none seen); the source colour compare (`CLR_CMP_CNTL` bits 2-0 with bit 24; not modelled, not seen).

**Runner** (`of_prompt`): `ACT` steps `pk` (start keeping the Rage 128's command packets) and `pkdump:file` (write them, one a line in hex).

## 2026-12-04: PCI slots and their interrupts, as Open Firmware 4.2.8f1 probes them (Phase 0 of PCI expansion cards)

Found at the `ok` prompt with `see` (this firmware keeps its words' names; no detokenizing needed) and with configuration spaces that have nothing behind them put on the buses (runner `PCIDUMMY`).

**Which devices are probed.** `probe-pci` runs `try-probe-slots` on `pci1` (the PCI bus, `0xF200_0000`), then `pci2` (internal) and `pci0` (AGP); each bus's `probe-slots` calls `?probe-slot` for devices `0x0B` to `0x1F`. A device is probed only when its bit is set in `pci-probe-request` (and in the NVRAM variable `pci-probe-mask`, all ones by default) and not yet in `pci-probe-history`. `pci-probe-request` comes from `get-my-slots`: the OR of the bus's `slot-names` and `built-in-names` masks. A device whose bit is not there gets no configuration cycle at all, and no node.

**`build-sawteeth-slot-names`** (`see`), by bus:

| Bus | product `0x20C4` | other products |
|---|---|---|
| AGP (case 0) | slots `16,SLOT-1,17,SLOT-1A`; built-in `11,UNI-N` | slots `16,SLOT-A,17,SLOT-A1`; built-in `11,UNI-N` |
| PCI (case 1) | slots `18,SLOT-3,19,SLOT-4,20,SLOT-5,21,SLOT-2`; built-in `23,MAC-IO,24,USB0,25,USB1` | **no slot names**; built-in `23,MAC-IO,24,USB0,25,USB1` only when `tok_a68` (raw ID `0x23C1`) |
| internal (case 2) | built-in `14,FireWire,15,Ethernet` | the same |
| behind a bridge (case -1) | slots `2,SLOT-B,3,SLOT-C,4,SLOT-D` | the same |

The numbers are decimal (`build-slot-names` sets `base` to 10).
- **Measured values:** with this emulator's board identity (`BOARD_ID` `0x23C1`), `product-id` is `0x20C1` and `product-group` `0x20C0`. The constant compared with `product-id` is `0x20C4`, and `tok_a68` is true.
- **What that leaves the PCI bus with:** `built-in-names` `0x03800000` and no `slot-names`. `pci-probe-request` after the probe is `0x03000000`: USB0 and USB1, with MAC-IO handled separately.
- **Product `0x20C4` is not the Sawtooth.** With raw ID `0x20C4` (runner `BOARDID=20C4`) the root node's `model` is `PowerMac3,4`, the Digital Audio G4 with four PCI slots. Raw ID `0x23C4` does not reach the prompt.

**Probed or not, measured** (dummy `1234:5678`, class `0x118000`, BAR 0 of 4 KB, INTA#):

| Board | AGP `0x11` | PCI `0x0D` | PCI `0x12` | PCI `0x13` | PCI `0x14` | PCI `0x15` | PCI `0x1A` | internal `0x10` |
|---|---|---|---|---|---|---|---|---|
| `0x23C1` (this emulator's Sawtooth) | node | - | - | - | - | - | - | - |
| `0x20C4` (`PowerMac3,4`) | node | (not tried) | node | node | node | node | - | (not tried) |
| `0x23C1` with the `nvramrc` below | node | (not tried) | node | node | (not tried) | (not tried) | node | (not tried) |

So **as the machine is now, a card in a Sawtooth PCI slot is never seen**. Mac OS 9 does not scan the bus either. Started from the 9.2.2 CD with dummies at `0x12` and `0x1A` and without the `nvramrc`, neither got one configuration access from the firmware or the Mac OS. With it, each got 50.

**Interrupts** (the PCI bus's `interrupt-map`, mask `0xF800`; a node's own `interrupts` is just its pin, 1):

| Device | `0x23C1` / `0x20C1` | `0x20C4` |
|---|---|---|
| `0x12` | OpenPIC `0x34` | `0x34` (SLOT-3) |
| `0x13` | `0x35` | `0x35` (SLOT-4) |
| `0x14` | - | `0x36` (SLOT-5) |
| `0x15` | - | `0x3A` (SLOT-2) |
| `0x1A` | `0x3A` | `0x3F` |
| `0x18`, `0x19` (USB) | `0x1B`, `0x1C` | the same |

The AGP bus maps device `0x10` to `0x30` and has no entry for `0x11` (its `SLOT-A1`). The internal bus maps `0x0E` to `0x28` and `0x0F` (GMAC) to `0x29`.

**Reading of this (not verified on a real machine):** the Sawtooth's three PCI slots are devices `0x12`, `0x13` and `0x1A` with OpenPIC `0x34`, `0x35` and `0x3A`. (2026-12-14: `ppc-g4 --test anubus` puts the Anubus Virtual Display in all three, `2` (`/pci@f2000000/@12`, OpenPIC `0x34`), `3` (`@13`, `0x35`) and `4` (`@1A`); in each, Open Firmware lists the node with both windows assigned (frame buffer `82000000`, registers `80082000`), the bus's `interrupt-map` names that OpenPIC source, 1,000 fills through the version 2 command ring complete, and the card's vertical-blank interrupt raises the source.) The `0x20C1` interrupt-map lists exactly three devices besides USB, the Sawtooth has three PCI slots, and the Digital Audio's four (`0x12`-`0x15`) are mapped differently. How a real Sawtooth gets those devices probed is open: its flash's configuration record was never read (see "Why Open Firmware did not probe USB": `0x23C1` was chosen here so that USB is probed). The record, or another product ID that names these slots, would be the clean answer.

**A way that works without changing the machine's identity: `nvramrc`.**
- With `use-nvramrc?` true, the script runs before `probe-pci` (its output comes before the banner).
- `dev /pci@f2000000 h# 40c0000 pci-probe-request or to pci-probe-request device-end` (bits `0x12`, `0x13`, `0x1A`) makes the firmware probe all three. The model stays `PowerMac3,1`.
- Mac OS 9.2.2 then starts from its CD to the Finder with dummies at `0x12` and `0x1A`.
- `setenv` alone does not reach the flash: `sync-nvram` writes it ("swapping blocks").
- The nodes get no `AAPL,slot-name`, since there are no slot names.

**What the firmware does with a function it probes** (both slots and AGP, from the configuration log):
1. Reads the IDs, class, header type and pin.
2. Writes the cache-line size and latency (`0x0C` <- `0x00001008`) and the command register (`0x04` <- `0x9C`).
3. Clears the BARs.
4. **Tries an expansion ROM: writes `0x30` with `0xFFFFF800`, then sizes it with all ones.** `PciFunction` reads 0 there, so no ROM is found and the node is generic:
   - name `pci1234,5678`;
   - `compatible` `pci1234,5678`, `pciclass,118000`;
   - `vendor-id`, `device-id`, `class-code`, `interrupts`, `reg`;
   - `assigned-addresses` (BAR 0 placed at `0x8008_3000`).

   A card that answers at `0x30` with a ROM image would have its FCode run.
5. Sizes BARs 0-5 and assigns them.

**A USB card needs no driver of its own in the firmware.** A class `0x0C0310` dummy in a slot became `usb@15`: the firmware's OHCI support claimed it, as it does KeyLargo's two controllers.

**Runner additions** (`of_prompt`):
- `PCIDUMMY=bridge:dev[:vendor:device:class],...` (bridge 0 AGP, 1 PCI, 2 internal);
- `PCILOG=1`: `PciHost::log`, the configuration accesses to the dummies, printed once the prompt is there;
- `BOARDID=hex`: another raw board identity in the flash record.

`see` and `(see)` work at the prompt. `sync-nvram` stores variables set with `setenv`, and `NVRAMFILE` keeps them between runs.

**Not verified:** a real Sawtooth's board record and slot names; the Mac OS using a probed card (nothing answers behind the dummies); `0x0D` and the internal bus with the `nvramrc`; the AGP bus's `0x11`, which has a node but no `interrupt-map` entry.

## 2026-12-04: PCI cards in the slots (Phase 1); a USB card in Mac OS 9.2.2

**The shared parts** (`mac-devices`):
- `pci::PciFunction` gained the expansion ROM register: `set_rom(len)` gives a window of the next power of two (at least 2 KB); `0x30` keeps the bits above the size and the enable bit, and reads 0 without a ROM, as before. `memory_window(n)` and `rom_window()` give what software assigned.
- `pci::PciCard` is what a card does: its configuration space, word reads and masked writes in its memory windows (little-endian, as on the bus), an optional expansion ROM image, `advance` with guest RAM as a bus master, its INTA# line, `reset` (power-on state, keeping what is plugged in) and the RAM it wrote, for the instruction cache.
- `pci::Card` lists the cards by profile name (`Card::NAMES`, `Card::by_name`); serializable for the G3's save states. One so far: `usb`.
- `pci::PciSlots` holds a machine's cards with each slot's device number and interrupt input (`SlotInfo`). It answers type 0 configuration cycles for those devices, decodes the memory windows and the enabled expansion ROM window in PCI memory space (the processor's physical addresses on both machines), turns loads and stores (bytes in address order) into the card's little-endian words, and gives each slot's interrupt level. I/O windows are kept in configuration space but not decoded.
- `usb_card::UsbCard`: an OHCI controller with two ports presented as the OPTi 82C861 (`1045:C861`, class `0C0310`, revision `0x10`, 4 KB window, INTA#, no ROM).
- `ohci.rs` and `hid.rs` moved here from `ppc-g4` (both now serializable; `ppc_g4::{ohci, hid}` re-export them). `Ohci::write_masked` holds the narrow-store handling of the write-one-to-clear registers that the G4 bus did itself; `Ohci::power_on` resets a controller keeping its devices.

**On the G4.**
- `ppc_g4::PCI_SLOTS`: `2` = device `0x12` (OpenPIC `0x34`), `3` = `0x13` (`0x35`), `4` = `0x1A` (`0x3A`). The names follow the device numbers; which connector is which on a real board was not checked.
- `PciHost::slots` on the PCI bridge answers after the built-in functions. `G4Bus` decodes the cards' windows after its other devices, advances the cards with the device clock, drives their OpenPIC sources, and hands what they wrote to the instruction cache. A reset keeps the cards in their power-on state.
- `Sawtooth::insert_pci_card(slot, card)`, `pci_card(slot)`. `usb_controllers()` lists KeyLargo's two and the cards' controllers, and `usb_keyboard()`/`usb_mouse()` now find the devices on any of them.

**The `nvramrc` the machine stores** (`ppc_g4::nvram`, `Sawtooth::sync_slot_probe`). The flash NVRAM's layout, read from what `sync-nvram` wrote:
- Two 8 KB banks; the current one is the valid one with the higher generation.
- A bank is CHRP partitions with 16-byte headers (signature, checksum, length in 16-byte units, 12-byte name):
  - `nvram` (`0x5A`, 32 bytes): the Adler-32 of the rest of the bank (`0x14` to the end) at `0x10` and the generation at `0x14`;
  - `system` (`0x5F`, `0x1E0` bytes of zeros);
  - `common` (`0x70`, `0x1010` bytes): the variables as `name=value` strings, each ending in a zero byte;
  - a free partition (`0x7F`, `wwwwwwwwwwww`) to the end.
- A `common` with only `use-nvramrc?` and `nvramrc` works: the other variables keep their defaults (`printenv` shows them) and the script runs.

`sync_slot_probe` adds `nvram::PROBE_SCRIPT` (the Phase 0 line) as a line of `nvramrc` and sets `use-nvramrc?` true while any card is in. Without cards it takes the line out again; an `nvramrc` left empty is removed along with `use-nvramrc?`. Other lines in the script stay. It writes the current bank in place, and a blank flash gets a bank laid out as the firmware lays one. The unit tests check the headers byte for byte against the firmware's (`0x82`, `0x25`, `0xFD`, `0xF8`).

**Seen** (runner `PCICARD=2:usb`):
- Open Firmware builds `/pci@f2000000/usb@12`: `compatible` `pci1045,c861` and `pciclass,0c0310`, `device_type usb`, `interrupts 1` (as KeyLargo's `usb@18` has; the bus's `interrupt-map` resolves it), BAR 0 assigned at `0x8008_2000`.
- No `AAPL,slot-name`, since the bus has no slot names.

**Mac OS 9.2.2 drives the card.** `--test mac_os` `a_usb_mouse_on_a_pci_card_moves_the_pointer`, about 17 s:
- The card is in slot `2`, with the `nvramrc` written into a blank NVRAM, and the USB mouse is moved from `usb@18` onto the card's first port.
- The CD starts to the Finder (4,000 M instructions, as without the card).
- The Mac OS runs the card's controller: 36,443 frames and 127 TDs by the end. It enumerates and configures the mouse there, and the pointer follows the mouse.
- The keyboard on `usb@18` still works.

The driver is the CD's `Mac OS ROM` USB family with the OHCI UIM. Its match name is `pciclass,0c0310`, which this firmware puts in `compatible`.

**Runner** (`of_prompt`):
- `PCICARD=slot:card,...` also runs `sync_slot_probe`, so without `PCICARD` the line is taken out of an `NVRAMFILE` image.
- `USBMOUSE=slot` moves the mouse onto the card.

**Not verified:** a real Sawtooth's slot-to-connector mapping and its flash record; cards other than USB; an expansion ROM with FCode (the register works; no card has an image yet); the card on the installed hard disk's system; the desktop window with a card (built and checked by `mac-desktop`'s tests only).

## 2026-12-04: expansion ROMs, ROM-backed cards, a 53C875 SCSI card, and a second monitor (Phase 2)

**Option ROMs** (`mac_core::pci_rom`). The parser reads:
- the image chain: `55 AA`, then the `PCIR` structure through the word at `+0x18`, with the vendor, device, class, image length in 512-byte units, code type (1 is Open Firmware) and the last-image bit;
- in an Open Firmware image, the FCode header at the word at `+2`: start token, format, 16-bit checksum, length.

`problems()` reports images or FCode that run past the end of the file, and FCode checksums that don't match. `scan(dir)` checks every `.rom`/`.bin` in a folder; `EXPANSION_DIR` is `PowerPC/expansion` under `roms/`. The system ROM scan (`rom_db::scan_tree`) now leaves out every option ROM, and every file in a folder named `expansion`. Before, the Rage 128 dump there was listed as a corrupt Mac ROM, and `rom_db::tests::real_roms_are_verified_when_present` failed.

**The ROM in a slot** (`mac_devices::pci`).
- `Plugged::rom` holds the image. `PciSlots::insert_with_rom` sizes the card's ROM register from the larger of the file and what the image headers describe. A partial dump reads `FF` past its end, as erased flash would. A reset of the card keeps its ROM.
- `CARDS` lists each card's name, description, vendor, the device IDs a ROM may name, and whether it needs a ROM. `CardInfo::rom_fits` (an Open Firmware image for one of its IDs), `find_rom(dir)` and `load_rom(path)`.
- `PciCard::write` now gets guest RAM, for a register write that starts work (the 53C875's SCRIPTS).
- `Plugged::rom_reads`/`rom_top` count reads of the ROM window (diagnostics).
- `Sawtooth::insert_pci_card_with_rom(slot, card, rom)`.
- `Sawtooth::set_of_variables(&[(name, value)])` writes Open Firmware variables into the flash NVRAM (`nvram::set_variables`). Example: `output-device` `ttya` keeps the console on serial when a display card is in.

**The ROM fixture: `roms/PowerPC/expansion/rage-128-pci-mac-6a496d313fec8451228008.ROM`** (ATI Rage 128 GL PCI, Mac edition, FCode `1.65`; theretroweb.com lists it under "ATI RAGE 128 GL PCI", and the copy there is byte-identical):
- one Open Firmware image for `1002:5245`, class `030000`;
- the FCode starts at `0x40` and its header says 75,286 bytes;
- the Mac OS driver (PEF, `Joy!peffpwpc`, 3 sections) is carried as `b(")` strings of 252 bytes, each followed by `encode-bytes encode+`, from `0x37D2`.

**The dump is partial.** The file is 32 KB of an image whose header says 74 KB (`0x94` units). The 72nd driver string runs past the end, so the FCode's checksum does not match and the driver ends at about 18 KB of its 75 KB. theretroweb lists no larger Mac dump of this card. Its other Rage 128 file ("rage128-53008-pci-29mhz") holds only an x86 image.

**Open Firmware 4.2.8f1 with the card in slot 2** (runner `PCICARD=2:rage128-pci:roms/PowerPC/expansion/...`, `PCILOG=1`):
1. It writes `0x30` with `FFFFF800` and reads `FFFE0000`: a 128 KB window, from the 74 KB the header describes.
2. It enables the window at `0x8FFE_0000` and reads 75,800 bytes (up to offset `0x127FF`): the whole image the header describes.
3. It runs the FCode, which sizes and assigns the card's BARs.
4. It builds `/pci@f2000000/ATY,Rage128y@12`:
   - `name` `ATY,Rage128y`, `model` `ATY,Rage128`;
   - `ATY,Rom#` `113-57407-204`, `ATY,Card#` `109-57400-00`, `ATY,Fcode` `1.65`, `ATY,Flags`, `ATY,Status`, `fcode-rom-offset` 0;
   - `device_type display`, width 640, height 480, depth 8, linebytes 640;
   - `reg` with the ROM's window (`02009030`, 128 KB), a 64 MB prefetchable frame buffer and the 16 KB registers;
   - and the `screen` alias.
5. There is no `driver,AAPL,MacOS,PowerPC`: the property's bytes are beyond the cut.
6. The FCode leaves "Stack grew by 4 while probing 9000": the cut tokens read as `FF`.

**The console then moves to the card.** Without `output-device` `ttya` in the NVRAM, the firmware draws its banner and "Release keys to continue!" on the PCI card's own screen. The FCode sets 640x480, 8 bits a pixel, and turns the CRTC on. The serial port stays quiet, so a runner waiting for the prompt there seems to hang.

**`rage128-pci`** (`mac_devices::rage128_pci::Rage128Pci`) is the card's bus side:
- configuration space `1002:5245`, BAR 0 a 64 MB prefetchable frame buffer, BAR 1 256 bytes of I/O, BAR 2 16 KB of registers, INTA#;
- a register file that keeps what is written, with these reads answered: `CONFIG_MEMSIZE` 32 MB, the aperture registers, the 64 PLL registers (`PPLL_REF_DIV`'s update done at once), `CRTC_STATUS` toggling, `GUI_STAT` idle, `PM4_STAT` empty;
- video RAM taken from the host only when written;
- `picture()` gives what the CRTC shows (8 bits a pixel as grey; 15, 16 and 32 bits big-endian) and `depth()` the pixel size.

**A second monitor in Mac OS 9.2.2.** With the AGP Rage 128 as the main screen and this card in slot 4, the CD's `ATI Driver Update` drives the card: it lists `ATY,Rage128y` among its names, so it matches the node and the card's own cut-off driver isn't needed. About 78,000 register reads and 13,500 writes. The desktop extends onto the card at 640x480 in millions of colours, with the CD's desktop picture and rounded corners, and the cursor parked there. The main screen reaches the Finder at the usual 4,000 M instructions. `--test mac_os` `the_mac_os_extends_its_desktop_onto_a_pci_rage_128` (18 s).

**What a second screen needs in the app** (exploratory, nothing built):
1. `Mac` would give the secondary pictures (`Rage128Pci::picture` per card) beside `framebuffer()`.
2. `main.rs` has one winit `Window` with one softbuffer surface or wgpu path (`window`, `surface`, `draw.rs`). A second display needs a second `Window` and surface, redraws routed by `WindowId`, its own scaling, and closing it hiding it rather than quitting.
3. Input stays in the main window. The USB mouse is relative, and the Mac OS moves the pointer across monitors itself (Monitors control panel arrangement), so the second window only shows.
4. On the card:
   - the palette (`PALETTE_INDEX`/`PALETTE_DATA`, for 8 bits a pixel; not kept now);
   - the hardware cursor drawn over the picture (`CUR_OFFSET`, `CUR_HORZ_VERT_POSN`, `CUR_CLR0`/`1`, which the driver programs);
   - the 2D engine and the vertical-blank interrupt, if the driver uses them. It drew without them here, but this was a short session.

   The G4's AGP `rage128.rs` has all of these and could move to `mac-devices` behind `PciCard` (it already takes RAM for its bus-master reads).
5. The Beige G3 with the card under the Mac OS was not tried.

**`scsi-53c875`** (`mac_devices::sym53c875::Sym53c875`): the Symbios 53C875 with the chip's operating registers, the SCRIPTS processor and its 4 KB SCRIPTS RAM (see the module doc for the registers and instructions). Its SCSI bus reaches the crate's disk and CD-ROM targets through `Ncr5380::host_begin`/`host_supply`/`host_status`.
- `SELECT` (with or without ATN, direct or from a table at `DSA`) connects.
- MESSAGE OUT, then COMMAND, DATA IN/OUT, STATUS, then MESSAGE IN with COMMAND COMPLETE.
- SDTR or WDTR gets MESSAGE REJECT: transfers stay asynchronous and narrow.
- A move in the wrong phase, or longer than the phase, stops with a phase mismatch (`SIST0` MA, `DBC` the bytes left, `DSP` past the move). An absent ID gives a selection timeout (`SIST1` STO).
- `WAIT RESELECT` ends only by SIGP. There is no disconnection.
- Unit tests:
  - INQUIRY, READ(10) and WRITE(10) on a disk through SCRIPTS;
  - the timeout and the phase mismatch;
  - SDTR rejected;
  - WAIT RESELECT with SIGP;
  - LOAD/STORE, register arithmetic, conditional JUMP, CALL/RETURN, memory move, INTFLY, table-indirect MOVE;
  - SCRIPTS run from the SCRIPTS RAM through the slot's windows.
- The card needs its Mac expansion ROM (FCode with the Mac OS driver); the Mac OS has no driver of its own for the chip. theretroweb.com has no 53C8xx Mac card with a ROM (searched for 53C875, Symbios, ATTO, LSI, NCR, Mac SCSI and every SCSI page; the Adaptec AHA-2930C there has no file). *Superseded:* ATTO's ExpressPCI 1.66 flash, extracted from ATTO's updater, drives the card under Mac OS 9.2.2; see "ATTO's ExpressPCI ROM drives the 53C875" below, which also corrects several register behaviours described here.
- Release tests skip with "no expansion ROM for the scsi-53c875 card in roms/PowerPC/expansion" without a ROM there:
  - `--test open_firmware` `open_firmware_builds_a_scsi_cards_node_from_its_rom`;
  - `--test mac_os` `mac_os_mounts_a_disk_on_a_pci_scsi_card` (rewritten in the section below).

**Release tests that run:** `--test open_firmware` `open_firmware_runs_a_pci_cards_expansion_rom` covers the ROM window read, `ATY,Rage128y@12` with the ROM's properties and the `screen` alias, and the banner on the card's screen without the console variables.

**Runner** (`of_prompt`):
- `PCICARD=slot:card[:ROM file]` (a path without a drive letter, since `:` separates);
- `OFVARS="name=value;..."`;
- `CARDPPM=file` (the Rage 128 card's picture);
- the configuration log now covers cards (`PCILOG=1`), with the ROM bytes read and the Rage 128 card's last register accesses.

**Not verified:**
- ~~any 53C875 Mac ROM and driver~~ (done with ATTO's ROM, below);
- a full Rage 128 Mac dump (with its own driver);
- the second screen in the desktop app;
- the Rage 128 card under the Mac OS on the G3;
- 8-bit modes on the second screen (no palette).

## 2026-12-04: ATTO's ExpressPCI ROM drives the 53C875 under Mac OS 9.2.2

**The ROM.** `roms/PowerPC/expansion/atto-expresspci-1.66-sym53c875.ROM` (git-ignored, 262,144 bytes) is the whole flash of an ATTO ExpressPCI card, version 01.66 (`FlashImageSYM.1.5.2`, © ATTO 2002). It came out of ATTO's `ExpressPCI_DC_Firmware_Driver_v1.66.hqx`:
- BinHex 4 gives `epci166.sea`, a StuffIt 5 self-extractor holding one file, "ExpressPCI Pro Updater 1.6.6".
- Both of the updater's forks are in StuffIt's "Arsenic" compression (method 15: arithmetic coding, BWT, move-to-front, run lengths); both decoded with their CRCs matching.
- The flash is the updater's `'firm'` resource 128 (`'flen'`/`'flsh'` `0x40000`, `'plen'` `0x200`).
- In it: an x86 image (`1000:000F`, class `010000`, 41 KB) at `0`, an Open Firmware image at `0xA400` (86.5 KB; FCode offset word `0x0040`, little-endian; FCode 88,018 bytes, checksum `2E94` matching), and ATTO's PC setup utility in the rest of the flash. The FCode carries `driver,AAPL,MacOS,PowerPC` (at file offset `0x1DDCB`).
- The unpacking scripts (BinHex, StuffIt 5 with Arsenic, resource forks) are kept with the 3dfx files in `disks/Macintosh/Drivers/3dfx/unpack-tools/`.

**Open Firmware** runs the FCode on both machines (G4: `open_firmware_builds_a_scsi_cards_node_from_its_rom`; G3: see [ppc-g3.md](ppc-g3.md)): the node is `ATTO,ExpressPCIPro` with an `sd` child.

**The stall, and what it took.** With the card and a disk, the 9.2.2 start-up stopped at a grey screen with the pointer, in the 68k code's fatal-error loop (`BRA.S *` at `FFC047AC`, reached through the ROM's `LEA (pc),A6; BRA.L` calls; D0 = the error). The chain, traced with the slot's accesses, the driver's code (disassembled through the TOC at `r2`) and watchpoints:
1. ATTO's driver resets the chip (ISTAT SRST) and runs four self-tests (`0x7AE90` in the driver as loaded at `0x70000`), setting a bit for each; without all four (`0x40000000`) it skips the whole bus set-up.
   - A table of {expected, mask, register} entries (the common table plus one per chip variant; the 53C875, device `000F`, uses the plain one): `SCNTL0` `C0`, `SCID` 0, `DSTAT` `80`, `SSTAT2` bit 1 (LDSC), `GPCNTL` `0F`, `CTEST1` `F0`, `CTEST2` bit 0 (DACK), `MACNTL` low bits 0, and zero elsewhere. The model had `SCNTL0` 0, `SCID` 7, `SSTAT2` 0, `GPCNTL` 0, `CTEST1` 0, `CTEST2` 0.
   - The chip type: `MACNTL` bits 7-4 must be `0111`, `1101` or `1111` (the model read 0).
   - SCRATCHA and SCRATCHB walking ones and zeros (passed).
   - The DMA FIFO: 20 bytes written through `CTEST6` into the lanes `CTEST4`'s FBL2-0 select, then read back in order. The model kept only the last byte, and a byte load read the whole word with every byte's side effects, so reading `CTEST4` (`0x21`) also popped `CTEST6` (`0x23`).
2. With the bus skipped, its per-bus structure kept zeros: the driver answered Bus Inquiry with `scsiMaxTarget` 0 and `scsiInitiatorID` 0. The ROM's scan then went through target IDs from 255 down (the ID below the initiator's, wrapped), and the driver refused each request with -7871 (its ID check, `0x76F9C`).
3. Each refusal completed through the SCSI Manager's `MakeCallback` (`FFDC5F74`, called by the driver's `0x731C4` between `ExitingSIM` and `EnteringSIM`), whose completion routine issued the next request at once: a recursion through Mixed Mode 1 KB a level, until a native routine saving its registers below its stack pointer (`stmw` in the red zone, `FFCEE0B4`) overwrote a live frame's saved return address with `0x00008000`, and the jump there took the start-up into the fatal-error loop.

Fixed in `mac_devices::sym53c875` (and `pci`):
- The reset values above; `MACNTL` reads `0x70` with the type bits fixed; `CTEST2` reads DACK and the SIGP copy; `SSTAT2` LDSC while the bus is free.
- The DMA FIFO: four lanes, `CTEST6` in and out, `CTEST1` empty/full bits, `DFIFO` the byte count, `DSTAT` DFE only when empty, `CTEST3` CLF empties it, a software reset too.
- `PciCard::read_byte` (default: the byte of the word read); `PciSlots::read` uses it, and the 53C875 reads only the register asked for.

The driver then set the bus up and ran SCRIPTS, and two more things showed in the SCRIPTS trace:
- SCRIPTS register operations read the stored byte, not the register: `MOVE SSTAT1 TO SFBR` gave 0 instead of the phase, so the driver's script took STATUS for a data phase and restarted the move forever; `MOVE CTEST2 TO SFBR` did not clear SIGP. A register operation now reads and writes as the host does.
- The driver sends IDENTIFY with SDTR; the target rejects it (MESSAGE REJECT), and the driver raises ATN and lets ACK go, expecting MESSAGE OUT. The target went on to COMMAND, and the driver's message move stopped with a phase mismatch. Now ACK let go with ATN raised sends the target to MESSAGE OUT, then on to the phase it was heading for.

**Disks on the card.** The scan then found the disk at ID 0 (IDs 1-15: selection timeout), and the start-up reached the Finder. A disk needs a SCSI Manager 4.3 driver on it to mount on a SIM's bus:
- The test's packed disk had a driver partition of zeros, which the ROM loaded and called: system error 10 at the same fatal-error loop.
- Apple's old SCSI driver (`disks/apple_scsi_driver.bin`, `.SCSI00A`, from HD SC Setup) loads but does not mount the volume (no 4.3 entry; the Finder starts without it).
- Drive Setup (9.2.2 CD) listed the disk as "<not supported>": it supports the drives its `'fSCR'` resources name by vendor and product (`QUANTUM,FIREBALL*`, `SEAGATE,*`, `IBM*`, `Apple,SCSI_HD`, ...), and the disks answered `APPLE`/`EMULATED DISK`. `Ncr5380::disk_identity` now sets a bus's disk INQUIRY vendor and product (default `scsi::DISK_IDENTITY`, unchanged for the 68k Macs); the 53C875 card's targets answer `QUANTUM`/`FIREBALL1080S` (`scsi::QUANTUM_FIREBALL`).
- Drive Setup then initializes a blank disk on the card ("Initialization was successful", `Apple_Driver43` and `Apple_HFS` written, "untitled" mounted), and a new start with that disk loads Apple's driver from it and mounts the volume.
- Drive Setup's own driver is its resource `'MDVR'` 48 `AppleDriver` (18,142 bytes). Put by `hda::build_hda` into an `Apple_Driver43` partition (status bits, DDM type 1 and no `ptDR` signature, unlike Drive Setup's map), it was loaded and crashed the start-up: the partition fields Drive Setup writes matter. Not pursued.

**Tests.**
- Unit (`mac-devices`): `a_reset_chip_reads_as_the_drivers_table_expects`, `the_dma_fifo_lanes_fill_and_empty_through_ctest6`, `a_byte_load_has_only_its_own_registers_side_effects`, `scripts_see_the_phase_and_clear_sigp_through_register_moves`, `atn_raised_before_ack_is_let_go_brings_message_out`, `its_disks_answer_as_a_drive_drive_setup_supports`.
- Release: `--test mac_os` `mac_os_mounts_a_disk_on_a_pci_scsi_card` (about 60 s): a blank 200 MB sparse disk at ID 0 on the card in slot 3; at the Finder the File Manager's volumes (the VCB queue from `$358`, names at offset 44) are the CD's only; Drive Setup (Utilities, typed "Drive Setup", Command-O, the disk's row at (310,178), Initialize..., Initialize) writes 7,821 blocks over 360 commands, and "untitled" is mounted; the image holds `Apple_Driver43` and `Apple_HFS`; a new machine with the same image mounts "untitled" at start-up (124 commands, 3,482 blocks read). Both Open Firmware SCSI tests run with the ROM.

**Not verified:** a disk installed with a system and started from the card (the CD was the start-up disk every time); CD-ROM drives on the card; more than one disk on it; disconnection and reselection (the bus has neither); synchronous and wide transfers (rejected); the card under the Mac OS on the G3; ATTO's own ExpressPro-Tools; a disk made by `hda::build_hda` with Drive Setup's driver.

## 2026-12-04: 3dfx files kept for later (no card yet)

The archive `roms/PowerPC/expansion/3dfx.sit` (StuffIt 5, Arsenic) holds the Voodoo2 beta 5 Mac drivers (`3dfx GlideLib2.x`, `3Dfx GlideLib3.x`, `3dfx OpenGL Renderer`, `3dfx Rave`; "any PCI based 3dfx Voodoo2", Mac OS 8.1 or later), GlideHack, a Glide plug-in, `3Dfx_2D3D_Swap`, and `MacVoodoo.smi`, whose data fork is a plain HFS volume (the MacVoodoo installer: Glide, OpenGL, RAVE, `3dfx Graphics Accelerator`, and the flasher `3dfx MacTools`).
- `3dfx MacTools` carries two complete Mac option ROMs for `121A:0009`, both FCode with `driver,AAPL,MacOS,PowerPC` and their checksums matching: `voodoo5-macvoodoo.ROM` (`3dfx,Voodoo5`, FCode 59,923 bytes, image `0xEC00`) and `voodoo4-macvoodoo.ROM` (`3dfx,Voodoo4`, 51,728 bytes, image `0xCC00`), now in `roms/PowerPC/expansion/`.
- No Voodoo3 ROM is there. A Voodoo2 (`121A:0002`) has no Mac ROM: it is a 3D-only card beside a display card, found by its PCI ID by the Glide libraries.
- The unpacked files are in `disks/Macintosh/Drivers/3dfx/` (git-ignored): `3dfx.sit unpacked/`, `MacVoodoo.smi volume/` (MacBinary), `unpack-tools/`.
- `rom_db` leaves the `expansion` folder out of the system ROM scan (`real_roms_are_verified_when_present` passes with them there); no card in `mac_devices::pci::CARDS` takes `121A`, so the automatic ROM lookup never picks them.
- Not done: any 3dfx card model (a VSA-100 for the Voodoo4/5 ROMs, the Voodoo2's 3D engine).

## 2026-12-05: Mac OS 9.2.2 starts from a disk on the 53C875 card

**Open Firmware and the card's disk.** With the card in slot 3, ATTO's FCode builds `/pci@f2000000/ATTO,ExpressPCIPro@13/sd@0` with the block-device words (`open`, `read-blocks`, `#blocks`, `block-size`, `load`, a deblocker and disk label). `dir .../sd@0:,\` lists an HFS Plus volume on a disk Drive Setup initialized (the "SCSI Test" disk, through the card's SCRIPTS), and `dir ...:,\\` the blessed System Folder. `boot-device` set to `/pci@f2000000/ATTO,ExpressPCIPro@13/sd@0:,\\:tbxi` (NVRAM, `Sawtooth::set_of_variables`) starts the Mac OS from it with no CD. Typing that path at the prompt through the runner loses one of the two backslashes (the keyboard path), so `boot ...:,\\:tbxi` typed there says "can't OPEN"; through the NVRAM it works. No emulation change was needed for the cold start.
- From the "SCSI Test" disk (Drive Setup on the card, a system copied from an installed disk in the desktop app): the Finder with "SCSI Test" as the only volume (10,566 commands, 202,383 blocks read).

**What the test makes.** A copy of the CD's System Folder (dragged in the Finder; 133,249 blocks) is blessed and loads, but the system stops at the "Welcome to Mac OS" screen with "The system software on the startup disk only functions on the original media, not if copied to another drive." So the test installs: Mac OS Install from the CD onto the card's disk (Return through Welcome, Select Destination with "untitled" chosen, Important Information and the license; Agree clicked at (530,366); Start), 681,505 blocks written, then Quit and Put Away (Command-Y, OK at (544,209)) so the volume is written out.

**Tests** (`--test mac_os`):
- `mac_os_starts_from_a_disk_on_a_pci_scsi_card` (about 220 s, 120 billion instructions): a blank 1,000 MB sparse disk on the card, Drive Setup, Mac OS Install, Put Away; then a new G4 with no CD and `boot-device` on the card: the Finder with "untitled" as its only volume (9,738 commands, 171,470 blocks read). `G4_SCSI_SYSTEM_DISK=image` starts a given system disk instead (through a copy).
- `mac_os_mounts_a_disk_on_a_pci_scsi_card` shares the Drive Setup steps (`drive_setup_initializes_the_card_disk`).

**Runner** (`of_prompt`): `PCIDISK=id:image,...` puts sparse disks (in place) on the bus of the SCSI card `PCICARD` inserts.

**Not verified:** choosing the card's disk in the Startup Disk control panel (the test writes `boot-device` itself); the desktop app's start from a card disk (its profile has no boot-device setting; Open Firmware keeps the NVRAM's); a disk larger than 1 GB as the start-up disk; the Beige G3 starting from the card (see [ppc-g3.md](ppc-g3.md)).

## 2026-12-05: the start-up disk setting; the PCI Rage 128 as a second screen

**`boot-device` paths.** `ppc_g4::BOOT_HD` (`hd:,\:tbxi`), `BOOT_CD` (`cd:,\:tbxi`) and `scsi_card_boot_path(slot, id)`: a disk on a SCSI card by unit addresses alone, `/pci@f2000000/@<dev>/@<id>:,\:tbxi` (slot 3, ID 0: `/pci@f2000000/@13/@0:,\:tbxi`). Open Firmware resolves `@13` and `@0` without the node names (checked with `dir` through ATTO's FCode), so the path does not depend on what a card's FCode calls its nodes; the Mac OS starts from it to the Finder (the test disk, the same counts as through the named path). The cold-start test uses it. The desktop's start-up disk setting writes these (see [desktop-app.md](desktop-app.md)).

**One Rage 128 model.** `rage128.rs` and `r128_engine.rs` moved from `ppc-g4` to `mac-devices` (re-exported as `ppc_g4::rage128`, `ppc_g4::r128_engine`); `rage128-pci` (`mac_devices::rage128_pci::Rage128Pci`) is now the PCI side around that chip (`chip: Box<Rage128>`): the registers and PLL, the palette, the hardware cursor, the 2D engine with its command processor (indirect buffers through the PCI GART from guest RAM, as on the G4), the vertical-blank interrupt on INTA#, the DDC monitor, and the byte-swapping apertures. Its video RAM is the chip's 16 MB (the earlier register file said 32). `Rage128` is serializable (registers, PLL, palette, timing; not the video RAM, the EDID or the diagnostics), for the G3's save states.
- `PciSlots::read`: an aligned word load is one word read of the card (a Rage register read once); smaller loads read byte by byte as before (the 53C875's registers keep their per-byte side effects).
- Under Mac OS 9.2.2 (`the_mac_os_extends_its_desktop_onto_a_pci_rage_128`): 640x480 at 32 bits as before, the desktop drawn; moved right past the main screen's edge (the second screen is to its right, at x 800-1439 of the global desktop), the pointer lands on the second screen, where the Mac OS puts it in the card's hardware cursor (`CRTC_GEN_CNTL` bit 16, `CUR_HORZ_VERT_POSN` following); the card's picture shows it. `G4_SHOTS=dir` saves both pictures.
- `PciSlots::display_card` gives the first display card (the desktop's second window).
- Unit tests: `rage128_pci::tests` (an 8-bit mode through the palette with the hardware cursor over it; the vertical blank on INTA# and a saved card restored with its palette and registers; the PLL and memory size).

**Not verified:** 8-bit and 16-bit modes chosen in the Mac OS for the second screen (the CD's driver picked 32 bits; the model renders every depth, as on the AGP card); the 2D engine's use by the second screen's driver (the counters were not looked at); a monitor arrangement other than the default.

## 2026-12-05: 3dfx cards: the Voodoo2, and the Voodoo4 4500 and Voodoo5 5500

**Voodoo2** (`voodoo2`, `mac_devices::voodoo2::Voodoo2`, `121A:0002`, class `040000`, no expansion ROM). Written from the Voodoo2 register interface; see the module doc for the whole list. In short:
- BAR 0, 16 MB: registers `000000-3FFFFF` (index in bits 9-2, chip mask in bits 13-10, bit 20 byte-swaps the data, bit 21 the command FIFO when `fbiInit7` bit 8 enables it), the linear frame buffer `400000-7FFFFF`, texture memory `800000-FFFFFF` (the TMU by number in bits 22-21, corrected below). PCI `initEnable` (`0x40`): bit 0 unlocks `fbiInit0-7`, bit 2 shows the last DAC read in `fbiInit2`, bits 19-12 read-only (below); a DAC with the PLL answers start-up code expects (`dacData` reads of register 5 by register 7's value).
- Memory: three 1024x1024 RGB565 colour buffers and a 16-bit auxiliary buffer (depth or alpha), 4 MB of texture memory a TMU (two TMUs).
- Drawing: the gradient registers (`triangleCMD`, `ftriangleCMD` with the floating-point set) and the setup unit (`sSetupMode`, `sVx`..`sT/Wtmu1`, `sBeginTriCMD`, `sDrawTriCMD`; strips, fans, culling); an edge-function rasterizer at pixel centres with a top-left rule; Gouraud colour; both TMUs (perspective, mipmap level from the screen-space rate with `tLOD`'s limits and bias, bilinear, clamp or wrap, the 8- and 16-bit formats including P8/AP88 through the palette loaded by `nccTable` writes with bit 31, and NCC/YIQ); the TMU and FBI colour and alpha combine units; chroma key; alpha test; Z or W depth (the chip's 16-bit W float), bias, the eight functions; fog (table, iterated alpha, Z or W, constant); alpha blending with every factor; clipping; the Y origin; `fastfillCMD`; `swapbufferCMD` (at once; see below for the FIFO's pairing); the linear frame buffer in the 16- and 32-bit formats, through the pixel pipeline or not; command FIFO packets 0 (jumps), 1, 3, 4, 5 (type 2, the 2D unit's, skipped); ordered dither, the 2D engine's SGRAM fill and the rest added below.
- Unit tests (9): the init registers and DAC, fast fill and buffer swap, the linear frame buffer, a Gouraud triangle (the top-left rule covers a square split along its diagonal exactly once), the depth test, a textured triangle (a checker through TMU0, written through the texture window), a palette entry and alpha blending, the command FIFO (types 1, 3, 5), fog from the table with the Y origin flipped.
- Open Firmware builds its generic node `pci121a,2@1a` (compatible `pci121a,2`, `pciclass,040000`) in slot 4 (`open_firmware_makes_a_node_for_a_voodoo2`).
- Mac OS 9.2.2 with the Voodoo2 beta 5 extensions (`--test voodoo` `mac_os_starts_with_a_voodoo2_and_its_extensions`): the Finder after 8.5 billion instructions; at start-up the extensions probe the card twice (read `fbiInit1` three times, write it `0x1000`, read `status`, read and write `fbiInit5`). That is Glide's `sst1InitMapBoard` (blanking the video, `SST_VIDEO_BLANK_EN`); it never sets `initEnable`, so the writes are dropped, as on the chip. Why Glide then let the board go: below.
- The pass-through: while `fbiInit0` bit 0 is set with a size in `videoDimensions`, `PciSlots::passthrough` gives the front buffer, and the desktop shows it in the main window instead of the display card's picture (see desktop-app.md).

**Voodoo4 4500 / Voodoo5 5500** (`voodoo4`, `voodoo5`, `mac_devices::vsa100::Vsa100`, `121A:0009`, class `030000`; one VSA-100 with 32 MB, or two with 64 MB modelled as one memory). The display side only (see the module doc): BAR 0 32 MB (I/O registers, command FIFO, 2D, 3D), BAR 1 the frame buffer, BAR 2 256 bytes of I/O; `status`, the init/PLL/DRAM registers, the 512-entry colour table through `dacAddr`/`dacData` and the VGA DAC ports, `vidProcCfg`, the screen size, desktop start and stride, the hardware cursor (two 64x64 planes, AND/XOR or two-colour), `miscInit0`'s host byte and half swizzles, the VGA index/data pairs, the vertical sync interrupt (`intrCtrl` in the 3D registers); a 2D engine (rectangle fill, screen-to-screen blit, ROP3; since 2026-12-07 also host-to-screen blits, monochrome sources with transparent 0s, and the clip rectangles: see "2026-12-07 (late night)") launched by `command` bit 8 or `dstXY`; the command FIFOs report themselves drained; the 3D registers are kept, nothing draws.
- The ROMs: MacVoodoo's (`voodoo4-macvoodoo.ROM`, `voodoo5-macvoodoo.ROM`); a card picks the ROM whose file name has its name (the two have the same PCI IDs).
- Open Firmware (`open_firmware_runs_the_voodoo4_and_voodoo5_roms`): the FCode builds `3dfx,Voodoo4@13` / `3dfx,Voodoo5@13` (`device_type` display, `model`, `driver,AAPL,MacOS,PowerPC`, width 640, height 480, depth 8, linebytes 640) and programs the card: `vidScreenSize` `1E0280`, stride 640, `vidProcCfg` `81`, `vgaInit0` `1344` (8-bit DAC), PLL and DRAM values, then clears the screen to colour index F6 (its colour table is never loaded: Open Firmware's console stays on the main screen). Its `reg` property gives 256 MB for BAR 0 and BAR 1, and the firmware assigns `A0000000` and `90000000`; the model decodes 32 MB (and the card's memory) of them.
- Mac OS 9.2.2 started from a disk with MacVoodoo's extensions (`3dfx Graphics Accelerator`, Glide 2.x/3.x, the OpenGL renderer, RAVE): at first the Finder after about 8.5 billion instructions with the card showing the FCode's mode, the driver giving up after a write of 1 to I/O register `38` and a read of it. Corrected below: the driver needs bit 22 of that read; with it the driver opens (`mac_os_opens_the_voodoo4_and_voodoo5_driver`).
- Unit tests (5, now 6): the desktop through the colour table with the cursor; the VGA DAC; deep desktops and the swizzle; the 2D fill and copy; the vertical sync interrupt (now both edges, below); register `38`.

**The test disk** (`--test voodoo`): the System Folder of an installed 9.2.2 (`G4_SYSTEM_DISK`, default `disks/G4_9.2.2_Sparse_2047MB_ID0.hda`, read only), exported, with the extensions added (MacBinary files from `MacVoodoo.smi volume/parts`, or data and `.rsrc` forks with their types for the Voodoo2 set), packed by `hfs_tree` into a new HFS volume whose System Folder is now blessed, with the source volume's boot blocks copied in (without them the Mac OS shows the flashing question-mark disk; Open Firmware itself found the blessed folder either way), behind the source disk's ATA driver partitions. About 50 s a card.

**Not done / not verified:** (Quake II on the Voodoo2 and the Voodoo4/5 driver: see the next section.)
- The Voodoo2's interrupts, its 2D unit (CMDFIFO type 2; the 2D engine's other commands), triple-buffer timing, the swap interval.
- *Done 2026-12-08 (last section):* the Voodoo5's second chip and SLI. (Its 3D engine, host-to-screen blits and command FIFO packets were done later: see "the Voodoo4/5's 3D engine".)

## 2026-12-05: Quake II on the Voodoo2; the Voodoo4/5 driver's handshake

**Quake II** (Macintosh, 1999; `--test voodoo` `quake2_draws_through_the_voodoo2`). The game's BIN/CUE data track (191,514 sectors of MODE1/2352) is now `Quake2.iso` (2048-byte sectors, an Apple-partitioned HFS CD) beside it. The CD's `Quake 2™ Installer` is a StuffIt InstallerMaker archive (classic StuffIt, signature `ST60`, method 14 "installer" compression, which XADMaster's `SIT_14` decodes); `unpack-tools/sit14.py` and `sitx.py` (in `disks/Macintosh/Drivers/3dfx/`) unpack it into `Quake2-Mac-1999/unpacked/` (MacBinary: the application, `gameppc.lib`, `ref_gl.lib`, `ref_soft.lib`, `baseq2` with `config.cfg`, `maps.lst`, the player models). The archive closes `baseq2` at once and puts its files at the top level; the paks stay on the CD. The test puts Quake II in Startup Items (the libraries invisible so the Finder starts only the application), the CD's three paks in `baseq2`, `config.cfg` with `vid_ref gl` (`Q2_REF` overrides) and `logfile 2`, and an `autoexec.cfg` that makes the start-up demo loop `demo1.dm2` (the loop's first item is a cinematic left on the CD). With `Q2_REF=soft` Quake II plays the demo (base2) on the Rage 128 at 640x480.

- **Choosing the renderer.** Quake II's `ref_gl` uses DrawSprocket for the full screen and AGL with a window on it. With ATI's renderer installed, AGL picks "Rage 128 OpenGL Engine" for the Rage 128 (and the game stalls, white, in the Rage 128's 3D path: not this branch's subject); the test leaves `OpenGLRendererATI` out. Then AGL picked Apple's "Generic" software renderer (which works: the demo drawn, filtered) until Glide accepted the card; then `GL_RENDERER: 3dfx Voodoo 3` (the beta 5 renderer, `1.1_3dfx_1.0b11`, names itself so for any card). The read-me says Voodoo2 OpenGL is full-screen only and that Quake II and III work.
- **Why Glide dropped the board**: `_grSstDetectResources` keeps a board only with `fbiRevision >= 4`, read from `initEnable` bits 15-12 (the "chuck" revision; bits 19-16 the manufacturing ID; the PCI revision ID still says 2). The model reported 0. Now those bits are read-only, revision 4 (`PciFunction::set_read_only`).
- Then Glide's device probe (`sst1InitFillDeviceInfo`, from 3dfx's released source, `glide3x/cvg/init/info.c`) needed, in turn:
  - **Ordered dither** (`fbzMode` bit 8, bit 11 the 2x2 matrix): `initSumTables` draws each of 256 grey levels dithered and needs each 4x4 block's read-back sums unique; it reads the TMUs' configuration the same way. The 4x4 and 2x2 matrices and the rounding are MAME's; every level's sums differ.
  - **The TMUs' configuration** (`trexInit1` bit 18): TMU0's output becomes `0x51` (TMU revision 1, which Glide makes 4; bit 6 a second TMU).
  - **Texture memory sizing** (`sense`): words at 2, 1 and 0 MB read back through a rendered texel; 4 MB a TMU.
  - **`siProcess`** (configuration `0x54`): Glide starts the ring oscillator count with bit 28 and polls the PCI counter (bits 27-16) down to 0; it now finishes at once with a count of 5,500 (`PciFunction::set_instant_measurement`). Without it Glide spun for ever.
  - **The beam** (`hvRetrace`): monitor detection waits for the beam inside the picture both ways, horizontal in bits 26-16; the model gave only the line. Now the position comes from `hSync`/`vSync` (sync plus the rest of the line or frame).
- Then the demo, through the command FIFO:
  - **The FIFO as a ring.** Glide's FIFO is 8 KB at 2 MB in frame memory; near its end Glide writes a JMP back to the start holding the start's frame-memory word address (`fifoOffset << 4`, past bit 23), then polls `cmdFifoRdPtr` (a frame-memory byte address) to reuse space. The model took jump targets as indices and the read pointer as the highest word written; now: read and write indices in a ring, words pending counted (not positions: after a jump the old lap's words are still there), jump targets less the FIFO's base.
  - **Packet 5's spaces** (bits 31-30): 0 frame memory, 2 the 3D LFB, **3 the texture port** (the model had 2 for textures). Glide downloads textures that way.
  - **Texture port addressing**: bits 20-19 of the word address are the TMU's number (Glide writes TMU n at `n << 19` words), not a mask with 0 for both.
  - **Packet 3's header** carries `sSetupMode`'s parameter mask (bits 17-10) and fan, cull, cull sign and ping-pong (bits 25-22, the mode's 19-16); command 0 is independent triangles (begin, draw, draw), 1 a new strip or fan, 2 more of it. A strip's triangles alternate in winding and culling counts them the other way unless bit 19; the model culled every other triangle of Quake's quads.
  - **Clears by the 2D engine**: `grBufferClear` (built with `GLIDE_BLIT_CLEAR`) fills whole memory pages with the 2D engine's SGRAM fill (`bltCommand` 3 with bit 31, `bltDstXY`'s Y the first page, `bltSize`'s height the count less one, `bltColor`); fast fill only for the rows left over. A page is 64x32 pixels (two 32x32 tiles), a row of pages half `fbiInit1`'s tiles across, a buffer `fbiInit2`'s buffer offset in pages, the depth buffer after the colour buffers. Without it the depth buffer was never cleared and every fragment failed `LEQUAL`.
  - **The swap beside the FIFO**: with the FIFO on, `grBufferSwap` writes `swapbufferCMD` straight to the register (to keep `status`'s swaps-pending count, bits 30-28) and again into the FIFO; only the FIFO's copy swaps. The model swapped twice a frame, showing the previous frame's buffer.
- **Now**: the demo runs on the Voodoo2 at about 100 swaps a second of guest time (some 1,700 triangles a frame), and the pass-through shows the 3D view: the level, the monsters, the weapon and the status bar's shapes. Unit tests for each fix (19 Voodoo2 tests).
- **Not yet: textures.** Every triangle Quake II sends has the parameter mask `007` or `00F` (colour, alpha, Z, sometimes W), never S/T, and `fbzColorPath` without texturing; about 24 KB of textures reach TMU0. So the renderer has decided not to texture, and each polygon is one colour (its vertices' light and texture average). (Found later: see "Quake II textured" below.) Why was not found then (the renderer's texture memory accounting from what Glide reports, `grGet`'s answers, or a texture download it thinks failed); Quake's console log stops after the renderer's start-up lines (the Mac's file cache), and a `voodoo2.var` beside the application (Glide's settings, as the read-me describes for gamma) gave no `SSTV2_INITDEBUG` log. Where Quake II draws nothing (the sky), earlier frames remain, since it does not clear the colour buffer. (Corrected below: it was the walls, culled by the wrong sign.)
- Not verified: the vertical retrace's timing against the real chip, the 2D engine's other commands, Glide's later texture paths (`grTexDownloadMipMap` straight to the texture window), fog and alpha in the game.

**Voodoo4/5: register `38`** (`mac_os_opens_the_voodoo4_and_voodoo5_driver`). The ROM's `driver,AAPL,MacOS,PowerPC` is stored in the FCode as `b(")` chunks of 252 bytes joined by `encode-bytes encode+` (`01 15 01 12 12 fc`); reassembled it is a 47,258-byte PEF (code 37,072 bytes, its register accesses `addi r0,rBase,off` then `lwbrx`/`stwbrx`). The handshake, at code offset `3a24`: after programming the desktop it writes 1 to I/O `38`, reads it back and tests bit 22 (`rlwinm. r0,r0,0,9,9`, mask `00400000`); clear, the routine returns -42 and the driver gives up. The model now reads `38` with bit 22 set (`vsa100::io::REG_38_READY`); what the bit reports on the VSA-100 is not known (Banshee and Voodoo3 list `38` as reserved). With it the driver opens: it sets the desktop (`vidProcCfg` `81`, size `1E0280`, stride 640), loads the colour table, all 512 entries with each write read back, from its own copy, and asks for the vertical sync's **falling** edge (`intrCtrl` `80000008`, then `80000028`), acknowledging each interrupt. The model raised only the rising edge (bit 2 enabling, bit 8 status); now both edges (bit 3 enabling the falling one, bit 9 its status) pull the interrupt pin, bit 31 active low, which software writes back to 1 (MAME's Banshee does the same).
- **Not yet: a picture.** The Mac OS makes the card its main screen (the Rage 128 shows the desktop without the menu bar) and the CPU then idles at `000816e0` (the same three instructions in every sample). The card's colour table is all black, loaded by the driver's fill-everything routine (`7018`) with 0, and `vidProcCfg` ends at `1` (the desktop off): the driver has blanked the display. A helper at `6fd4` clears bits 29 and 18 of `vidSerialParallelPort` (`78`), waits, and returns bits 22-21 of it (the DDC lines' inputs in the Banshee layout), stored as one byte by its caller (`4740`, by its shape `cscGetSenseLines`); the model returns 0 there. Whether the driver blanks for want of a monitor (sense lines or DDC/EDID), for power management, or because of a gamma fade the Mac OS left at black was not found; the next step is the Display Manager's calls into the driver (its control and status codes) after open.

## 2026-12-05 (later): Quake II's textures (not found); the Voodoo4/5 finds its monitor

**Quake II without textures, what is known.** Every triangle the 3dfx OpenGL renderer sends through the command FIFO is a type 3 packet whose parameter mask is `007` or `00F` (colour, alpha, Z, sometimes W): no S/T or W for either TMU, with `fbzColorPath` never enabling texturing; the packet parser is not dropping them (the header's mask is what decides the words, and the strip/fan and texture-download packets have unit tests). Few textures reach the card: 23,697 words to TMU0 (about 95 KB) and 17 to TMU1 (Glide's memory sizing) in a run of the demo, where Quake II loads megabytes. So the renderer has decided not to texture, or its textures failed before reaching the hardware: a decision inside Apple's OpenGL and the beta 5 renderer, upstream of the card. Ruled out in the model: TMU1's memory sizing through TMU0 (unit test `glide_sizes_tmu1_memory_through_tmu0`; 4 MB each). An attempt to trace the renderer's calls into Glide (Glide 3's 98 exports from its PEF, matched in RAM at `0B656760`, the processor stepped one instruction at a time) did not give believable calls (no `grGlideInit`/`grSstWinOpen`/`grGet`; `grSstVidMode` 381 times): the export-to-address mapping is in doubt, and the tool was removed. Next: the renderer's own PEF (141,914 bytes), around its texture upload and its `gldChoosePixelFormat`/`gldGetRendererInfo`, or Glide's answers to `grGet(GR_MEMORY_TMU)` and `grTexMinAddress`/`grTexMaxAddress` read at their return. The trails are where Quake II draws nothing it can draw without textures (the sky): not looked into apart from that. (Both corrected below: the renderer's texture lookup, and the setup unit's cull sign.)

**The Voodoo4/5's monitor and its I/O space.** The hang after the vertical-sync fix was MacVoodoo's monitor detection (driver code `70cc`, test `708c`): it reads the VGA input status registers through the card's **PCI I/O window** (BAR 2, 256 bytes), waiting on input status 1 (`3DA`) bit 0, the display blank, to rise and fall, then reads input status 0 (`3C2`) bit 4, the DAC's sense comparator, while sweeping the whole colour table through red then green levels (filling it with one colour each time, `7018`). The PCI slots decoded only memory windows: I/O space on the G4 (`/pci@f2000000` at `F2000000`) reached no card, the read gave `FF`, and the wait for the blank bit to fall never ended (the CPU in that three-instruction loop at `816e0`, the driver loaded at `7A64C`; the black colour table was the sweep's first fill). Now:
- `PciSlots::io_base` (the G4 `F2000000`, the G3 `FE000000`) and `PciFunction::io_window`: cards' I/O base address registers are decoded for the cards that ask (`PciCard::io_space`; the VSA-100) (unit test `a_cards_io_registers_answer_in_the_buses_io_space`). The PCI Rage 128 answers in its I/O window too (the registers' first 256 bytes, as on the chip; test `the_io_window_reaches_the_first_registers`) but is not given I/O space: with it, its Mac OS driver left the second screen at 8 bits instead of 32 (`the_mac_os_extends_its_desktop_onto_a_pci_rage_128`), not looked into.
- The VSA-100's VGA input status 1 bit 0 is set in each line's last quarter and in the vertical retrace; input status 0 bit 4 is the comparator with a monitor's load: set while the colour sent (entry 0) is under level `80`, clear from it up. The driver counts a colour monitor when red and green both trip at `60` or above (its result 2; 1 or 0 otherwise); unit test `the_dac_sense_finds_a_monitor_the_way_macvoodoo_looks`. The real comparator's level was not known; `80` is a choice that passes the driver's test.
- After a mode change (`5b94`) the driver turns the desktop off and arms the vertical-sync interrupt by the VGA miscellaneous output's sync polarity (`3CC` bit 7: `intrCtrl` `80000028` or `80000024`); the desktop comes on again when the Mac OS switches mode (`4a60`, then `7cac` with the desktop bit).
- **Now**: Mac OS 9.2.2 reaches the Finder on the Rage 128 with the Voodoo4/5 as a second screen: desktop on (`vidProcCfg` `000C0081`, 32 bits a pixel), 640x480 at `2D4000`, stride `A00`, the colour table loaded (286 entries). `mac_os_opens_the_voodoo4_and_voodoo5_driver` checks the desktop bit and the Finder.
- **Not yet: a picture on it.** The desktop's memory stays empty: QuickDraw (MacVoodoo's accelerator) draws through command FIFO 0, set up in bump mode in the card's memory (`cmdBaseAddr0` 1, a 4 KB page in; `cmdBaseSize0` `53F`: 64 pages, enabled; `cmdRdPtrL0` `1000`): 530 writes to the FIFO registers against 21 straight to the 2D registers. The model keeps those registers and runs nothing: the VSA-100's command FIFO (its packets, 2D register writes among them) is the next step.

## 2026-12-05 (evening): the Voodoo4/5 shows the Mac OS desktop; where Quake II's textures are decided

**The Voodoo4/5's picture.** Two things were missing, both found from what the Mac OS sent:
- **The frame buffer's byte-swapped view.** QuickDraw draws straight into the card's memory through BAR 1 at offset `4000000` and up (`942D4000` with the window at `90000000`: the desktop at `2D4000`), which the model did not decode (BAR 1 was the memory's size). From 64 MB up the window is now the same memory with each word's bytes reversed (a big-endian store of `00RRGGBB` leaves the little-endian pixel the display reads); BAR 1 is 128 MB (`LFB_WINDOW`, `LFB_SWAPPED`). Which bytes the real chip swaps there (whole words, as here, or by the pixel size) was not checked; `miscInit0` stays 0 or 2 in this driver.
- **Command FIFO 0.** MacVoodoo's accelerator sets FIFO 0 at page 1 (4 KB in), 64 pages, enabled with hole counting off (`cmdBaseSize0` `53F`), its read pointer at `1000`, and bumps it (`cmdBump0` 7, then 1: a packet and a NOP). Packets seen: type 2 (2D registers by mask: header bit n writes 2D register n - 1; dstBaseAddr, dstFormat, colorFore, dstSize, dstXY, command), all ending in `command` with the start bit. The model now runs FIFO 0 on each bump: types 0 (NOP; jumps 3 and 4 to a word address), 1 and 4 (register writes, address bit 11 the 2D registers), 2, 5 (memory writes, space 0), 3 passed over by its length; the read pointer wraps at the FIFO's end, `cmdFifoDepth0` the words left.
- **The 2D engine:** rectangle fills take colorFore as their source as well as their pattern (the driver fills with ROP `CC`, SRCCOPY); host-to-screen blits (command 3) take their pixels through the launch area (one a word at 32 bits; 16 and 8 bits packed; 1 bit to colorFore/colorBack, most significant bit first in each byte, not seen yet). The desktop is a 128x128 tile drawn by host blits at `41000` (32 bits, stride `200`) and copied across the screen (screen-to-screen, 165), with 202 fills (the icons' details) and 6 host blits by the Finder's start.
- **The Voodoo5's two chips.** On the Voodoo5 the driver writes the command FIFO's words at 32 MB + `1000` (the window's second half) while the FIFO's base says page 1, and some 175 writes go to BAR 0 + 32 MB (`A2000004`, `A2000014`, `A2200000/4`: the second chip's registers, by their offsets; not decoded, BAR 0 being 32 MB). A Voodoo5 5500 has 32 MB on each VSA-100; the model keeps one chip's 32 MB (`CHIP_MEMORY`) and both halves of the window reach it. The second chip itself (SLI, its registers) is not modelled. (*Modelled since 2026-12-08, last section: those 175 writes are the driver setting up PCI function 1.*)
- **Now**: Mac OS 9.2.2's desktop (the purple Mac OS pattern) on the Voodoo4/5's screen at 640x480 in 32 bits, the Finder on the Rage 128 (`mac_os_opens_the_voodoo4_and_voodoo5_driver` checks the purple on the card; `captures/voodoo4-mac-os-desktop.png`). Unit tests: `the_upper_frame_buffer_view_is_byte_swapped`, `the_command_fifo_runs_macvoodoos_fills`, `a_host_blit_places_its_pixels`. Not verified: windows, text and icons on the card (nothing was moved onto it), FIFO 1, the 2D engine's other commands (lines, polygons, pattern fills with the pattern registers), 3D.

**Quake II's textures: where the decision is.** Nothing the renderer sends is lost: no unclaimed access touches the Voodoo2's window during the demo (the bus's record of unclaimed accesses). Glide 3 is loaded twice in Quake II's start (CFM): at `0B656760` while AGL looks at the renderers (`grGlideSetState`, `grFogTable`, `grGlideShutdown`, `grSstSelect`, `grSstVidMode` 512 times, `grBufferSwap`, `grBufferClear`: 21 calls), unloaded, then at `0B9BEF70` for the game, where no exported function is called at all in 3.2 billion instructions of the demo (the export offsets, checked, are function entries). (Wrong, corrected below: the trace compared the processor's logical `pc` with physical addresses; the Mac OS runs code mapped elsewhere.) The 3dfx OpenGL renderer imports Glide's state functions only (`grGlideInit`, `grSstWinOpen`, `grFogMode`, `grCullMode`, `grTexFilterMode`, `grTexClampMode`, `grTexMipMapMode`, `grDepthBufferMode`, ...) and writes the command FIFO itself (its `glrVARender_GL_*` routines), so it never asks Glide for a texture source or download: not texturing is the renderer's own choice. (Partly wrong: it does call `grTexSource`, `grTexDownloadMipMapLevel`, `grVertexLayout`, `grDrawTriangle`; see below.) Next: its PEF (141,914 bytes), around its texture upload and where it builds the packet 3 parameter mask. Not done: the sky trails (they go with the textures).

## 2026-12-05 (night): Quake II textured; the setup unit's cull sign

**Tracing the renderer.** The trace that follows the 3dfx OpenGL Renderer (beta 5, `1.1_3dfx_1.0b11`) now watches its own code: the code section (file offset 2368, 137,216 bytes) found in RAM by a 64-byte signature (CFM loads it twice too: at `0B9CD9E0`, gone, then at `0B9F90C0`), its 67 import glue stubs (`lwz r12,X(r2)` ... `bctr`, each bound to a Glide or OpenGL Memory import through the loader's relocations) and its `gld*` exports, matched against `pc` translated to a physical address (`Cpu::translate_peek` with `Access::Fetch`): the Mac OS runs this code at logical addresses, which is what made the earlier Glide trace see nothing. It calls Glide as Glide 3 is meant to be called: `grGlideInit`, `grSstWinOpen`, `grGet`, `grVertexLayout` (four times a state change: ST0/W0 at `28`/`30`, ST1/W1 at `34`/`3C`, on or off), `grTexCombine`, `grColorCombine`, `grDrawTriangle`, `grBufferSwap`, and `grTexSource`/`grTexDownloadMipMapLevel` once (a 256x256 ARGB4444 picture, without mipmaps) in 6.8 billion instructions while Quake II made 1,619 `gldCreateTexture` calls.

**Why nothing is textured.** The renderer's routine at code offset `6A4C`, called before each batch, looks up the texture bound to each unit (`ctx+928` for GL_TEXTURE_2D on unit 0, with the enable bytes in the GL state at `ctx+110`, `+27C`/`+27D` and `+294`/`+295`) in its own hash table (512 chains at `ctx+124`, linked through `+78`) keyed by the GL name it reads from the engine's texture object (the plug-in record's `+1C`, then `+20`). With no texture found it turns the TMU coordinates off (`grVertexLayout(GR_PARAM_ST0, 28, off)`) and uses the iterated colour. Quake II's names (`481`, `485`, `580`, ...) were never in the table. Mac OS 9.2.2's OpenGLEngine 1.2.4 (the caller's code is at offset 225,428 of that file, not in "NVIDIA OpenGL", the disk's other `gli1`) lays its texture object out as wrap S, wrap T, min and mag filters, the border colour, 1.0 at `+20`, the name at `+24`, 1.0, width, height, ...; it also passes the name as `gldCreateTexture`'s fourth argument (`lwz r6,0x24(r29)`), which ATI's renderer from the same disk (`OpenGLRendererATI` 1.3.2) uses. The 3dfx renderer reads `+20`: every texture is filed under `3F800000` (1.0), each new one replaces the last (the `glmFree` calls), and none is found when drawing. MacVoodoo's renderer (1.1.3, 2000) reads `+20` as well; both report plug-in version 2.1 (`gldGetVersion`: 2, 1, `1200`; ATI's `1000`). So this is how the beta 5 renderer behaves with OpenGL 1.2.4 on any Power Mac, not the model. **Not verified:** that an older Apple OpenGL (1.1.x, 1.2.1) kept the name at `+20` (none is in `fixtures`), and that real hardware with this software draws Quake II untextured.

**The workaround, for the test.** `Q2_PATCH_RENDERER` patches the renderer copied onto the test's disk: the twelve loads of the name (`RENDERER_NAME_LOADS` in `tests/voodoo.rs`, each `lwz rD,0x20(rA)` after the load from `+1C`) read `+24`. With it the textures come through (packet 3 masks `03F`: colour, alpha, Z, W, W0, S0/T0). The source disk and `fixtures` are not changed.

**The trails: the cull sign.** With textures, Quake II's walls were still missing and earlier frames showed through. The walls come as fans, one vertex a packet (command 1, then 2), setup mode 7 (fan, cull on, sign bit 18 set). The model culled the triangles whose area was positive when bit 18 was set, the reverse of the chip: Glide calls bit 18 `SST_SETUP_CULL_NEGATIVE`, and MAME culls when the area's sign (negative) matches the bit. Only slivers whose area came out negative by rounding were drawn (collinear vertices, no pixels). The models were drawn either way. Fixed; the unit test `a_culled_strip_draws_both_triangles_of_a_quad` had been written to the wrong rule (its quad now culls negative areas), and `fan_culling_goes_by_the_sign_of_the_area` sends a fan as the renderer does, both signs.

**Now:** with the stock renderer, Quake II's demo draws the whole world (untextured: white walls, the models in their light) with no trails. With `Q2_PATCH_RENDERER`, Quake II textured and lightmapped on the Voodoo2: walls, floors, the HUD, the models (`captures/quake2-voodoo2-textured.png`, `-2.png`). `quake2_draws_through_the_voodoo2` passes both ways. **Not verified:** the sky (not in the frames seen), multitexture (the renderer's TMU1 path: the walls came twice here, the second time blended without depth writes, which looks like Quake II's separate lightmap pass), and Quake II in the app with the patched renderer (the test profile's disk has the stock one).

## 2026-12-05 (late): where Quake II's time goes on the Voodoo2

A live run of the textured profile in the app: correct (menu, world, damage blend), but very slow (about 45% speed on the status bar). Timed headless with temporary `Instant` counters (`quake2_draws_through_the_voodoo2`, `Q2_PATCH_RENDERER`, release, Ryzen 9 7900X), per round of 500 M guest instructions (5 s of guest time at 100 MIPS):

| | Before the demo (rounds 3-6) | Demo (rounds 8-18, typical) |
|---|---|---|
| Wall time | 2.1-2.4 s | 16.5-20.7 s (one 28.8 s) |
| PowerPC (`cpu.run` less the card) | 1.75-2.1 s | 3.0-3.2 s |
| Voodoo2 triangles (`draw`) | 0 | 13-17 s, 80-85% of the wall |
| of which blended (lightmap pass) / opaque | | about 47% / 53% |
| Register/FIFO decoding outside `draw` | | 0.2-0.3 s |
| Fills, texture downloads, LFB, status reads | | under 30 ms together |
| `bus.advance` + the rest of `run` | 0.33 s | 0.35 s |
| Pass-through `frame()` (640x480) | | 0.09 ms a call |

- Each demo round draws 200,000-250,000 triangles and 65-95 million pixels (about 80-100 swaps, so roughly 850,000 pixels a frame: 2.8 times the screen, the lightmap pass included). That is about 160 ns a pixel opaque and 200 ns blended, all in `draw`/`shade`/`texture`/`pixel_out`.
- The PowerPC side is 3 s per 5 guest seconds: with the card free the demo would run faster than real time at the 100 MIPS setting. The JIT is warm (a few thousand blocks compiled a round, 94% of instructions in blocks, the instruction cache missing almost never).
- Presenting is not it: the pass-through conversion is 0.1 ms a frame (the app's own upload and draw were not timed).
- Within the rasteriser: split and optimised in the next section.

## 2026-12-05 (late): the rasteriser's time, and making it faster without changing a pixel

**How it was measured.** A temporary recorder kept every BAR 0 write to the card (offset, value, mask, and `initEnable` at the time) through the textured run: 64 million writes, 1,143 swaps. Replayed into a fresh `Voodoo2`, it gave the same triangles, pixels and swaps and the same final image as the live run, so the card's state depends on those writes alone. Over swaps 100-200 (250,096 triangles, 82.5 million pixels written), stages were switched off one at a time:

| Left out | Time | So the stage costs |
|---|---|---|
| nothing | 16.7 s | |
| shading (edge walk only) | 1.4 s | edge walk, setup, FIFO: 1.4 s |
| textures | 4.0 s | texturing: 12.7 s (76%) |
| TMU1 | 13.3 s | TMU1: 3.4 s, and every frame identical without it |
| bilinear filtering | 13.9 s | 2.7 s |
| the level of detail's rate | 16.4 s | 0.3 s |
| `pixel_out` | 15.6 s | 1.1 s |

**What changed** (each step checked on the replay: the same hash of every frame):
- TMU1 is sampled only when TMU0's combine unit reads "other" (colour or alpha not zeroed, or a factor of other's alpha) and TMU0 is not sending its configuration (`TexUnit::uses_other`). Quake II's renderer leaves TMU1 unread.
- Each TMU's registers are decoded once a triangle (`TexUnit`): the format, the LOD limits and bias, the base, and each level's offset and size, instead of a loop over the levels per texel. Wrapping is a mask (level sizes are powers of two).
- When tLOD's limits hold the level to one (`lodmax <= lodmin`) and magnified and minified texels are filtered alike, the rate (two more S/T/W evaluations, four divides and a `log2`) is not worked out: the level is `lodmin`'s. Quake II's lightmaps are drawn so.
- With no chroma key and no alpha test, nothing before the depth test can drop the pixel and the depth test does not read the texel: a pixel that fails it is counted (pixels in, depth failures) and dropped before the TMUs. With either test on, the old order stands (`a_pixel_behind_counts_as_the_first_test_it_fails`).
- The edge functions' terms in y are worked out once a row, with the same arithmetic in the same order; along a row each edge's test changes at most once (its value is monotonic in x, rounding included), so a row stops at the end of its run (`the_pixels_of_a_triangle_are_those_its_edge_functions_cover` checks 300 triangles against the rule pixel by pixel).
- Tried and dropped: replacing `floor`/`round` with integer casts (slower both with branches and without), and the combine units without function pointers (no change).

**After.** The replay window 16.7 s to 8.9 s (about 108 ns a written pixel against 202); all 1,143 frames 190.7 s to 111.5 s, same hashes. Live, `quake2_draws_through_the_voodoo2` with `Q2_PATCH_RENDERER`: the card's time per round of 500 M instructions from 14.0-16.8 s to 6.8-9.0 s (rounds 16-18), wall from 17.4-20.2 s to 10.1-12.2 s, and the final frame identical to the run before. The PowerPC (about 3 s a round) is now about a third of the time.

**Where the rest goes** (after the changes, same window): texturing about 4.9 s (bilinear filtering 2.35 s of it, the texel fetches and decoding about 0.8 s), shading and pixel output without textures about 2.8 s, the edge walk and setup 1.2 s. What is left needs arithmetic that would not give the same pixels (incremental plane stepping, `f32`, fixed point, a reciprocal of W), so it was not done. **Not verified:** the speed in the app's window.

## 2026-12-05 (late): the Voodoo2 drawn on the host GPU

**The interface** (`mac-devices/src/voodoo2/raster.rs`). The card's front end (registers, command FIFO, setup unit and culling, swaps, the counters the guest reads) is unchanged; what makes pixels is a `RasterBackend`: `Cpu` (the model's own pipeline in `voodoo2.rs`, the default and the reference), `GpuRender` or `GpuCompute` (feature `gpu`, `voodoo2/gpu.rs`). A GPU backend implements `Voodoo2Rasterizer`: `triangle` (vertices and planes in `f32`, the clipped box, and a 176-word snapshot of the state: fbzColorPath, fbzMode, alphaMode, fogMode and colour, color0/1, chroma key, zaColor, the draw buffer, the Y origin, the fog table, both TMUs' 64 registers), `fill` (fastfillCMD and the 2D engine's SGRAM fills, as rectangles), `texture` and `palette` (the bytes the host wrote since the last triangle, sent before it), `read` and `replace` of a buffer, and `swap`. Commands queue in the guest's order and go to the GPU at a swap, before a texture or palette upload, or when a buffer is read. The buffers stay on the GPU: `frame` (the display), `pixel`/`depth` and linear frame buffer reads fetch the one they need (cached until the next drawing); a linear frame buffer write pulls all four into the host copy once, changes it there, and the changed ones go back before the GPU draws again. The card picks its backend from `VOODOO2_RASTER` (`cpu`, `render`, `compute`) when made, or `Voodoo2::set_raster_backend`; with no adapter, or without the feature, it stays on the CPU and says why in `raster_note`. Both GPU backends share `common.wgsl`, the model's shading ported to WGSL (texel formats including NCC and the palettes, LOD and bilinear, both TMU combine units, the FBI combine, chroma key, depth as Z or the W float with bias, fog with the table, the blend factors, the dither).

- **GpuRender** (`render.wgsl`): the host's rasteriser covers each triangle (vertices placed through the Y flip), the fragment shader shades, alpha-tests, fogs and writes the depth value, and a pipeline per state (cached) does the depth test and write in a `Depth16Unorm` buffer and the blending into an `Rgba8Unorm` colour buffer (factors mapped to wgpu's, alpha never written so the destination's stays 255). Unblended pixels are dithered to RGB565 in the shader; blended ones are blended at 8 bits a channel, undithered.
- **GpuCompute** (`compute.wgsl`): RGB565 colour and 16-bit depth in storage buffers, a pixel to a `u32`. A dispatch covers a run of triangles' destination box, and each invocation walks the run's triangles in order for its own pixel (no atomics, overlaps in the chip's order), with the CPU's edge functions and top-left rule, then all of `pixel_out`: alpha test, depth functions, fog, blending against the RGB565 destination, dither, writes.

**Not on the GPU:** the pixel counters (`fbiPixelsIn`, `fbiChromaFail`, `fbiZfuncFail`, `fbiAfuncFail`, `fbiPixelsOut`) and the card's `pixels` count stay as the CPU leaves them; Quake II and Glide ran the same (the same swaps, round by round) without them. The render backend also lacks alpha planes (the auxiliary buffer as alpha) and zaColor as the depth test's source (it tests what it writes). A save state holds no rasteriser (nor the card's buffers): the Beige G3's `load_state` gives each loaded Voodoo2 what the card in the same slot drew with (`PciSlots::adopt_rasterisers`; the G4 has no save states yet). wgpu's DX12 backend does not build in this workspace (two `windows` crate versions through `gpu-allocator`), so Windows uses Vulkan, as the app does.

**Benchmarks** (Ryzen 9 7900X; AMD Radeon RX 7900 XT through Vulkan; release). A recording of every BAR 0 write of the textured Quake II run (1,143 frames), replayed into a card on each backend and timed from outside, the front buffer read back at every swap as a display would ("readback" includes waiting for the GPU to finish the frame's work):

| Backend | Queueing / drawing | Readback | Total | A frame | Frames a second |
|---|---|---|---|---|---|
| Cpu | 84.3 s | 0.13 s | 84.5 s | 73.9 ms | 14 |
| GpuCompute | 2.6 s | 3.6 s | 6.2 s | 5.4 ms | 185 |
| GpuRender | 3.8 s | 1.5 s | 5.3 s | 4.6 ms | 216 |

Live, `quake2_draws_through_the_voodoo2` with `Q2_PATCH_RENDERER`, wall time per round of 500 M instructions (5 s of guest time at 100 MIPS; the run is not throttled, so the speed can pass 100%):

| Backend | Before the demo (rounds 3-6) | Demo (rounds 8-18) | Speed in the demo | Whole test |
|---|---|---|---|---|
| Cpu | 1.7 s | 7.4-11.1 s (one 15.8 s) | 45-68% | 161 s |
| GpuCompute | 1.7 s | 2.60-2.72 s | about 190% | 80 s |
| GpuRender | 1.7 s | 2.55-2.73 s | about 190% | 81 s |

The live test reads the picture back once a round; the app does at every host frame, which the replay's per-swap readback stands for. With the GPU drawing, the PowerPC is most of what is left (the rounds before the demo are 1.7 s with no drawing at all).

**Fidelity**, against the CPU's frames at the same swaps (swaps 50 to 1,143, 307,200 pixels a frame):
- GpuCompute: 6-45 pixels a frame differ, at most 17 levels in a channel, none by more than 32. The edge test, dither, depth and blending are the CPU's; the differences come from `f32` against `f64` in the planes and texture coordinates. The live run's final frame: 25 pixels, at most 9.
- GpuRender: about half the pixels differ (155,000-230,000 a frame), mean 1.8-3.2 levels, 82-98% within 8 levels, at most 2 a frame by more than 32 (edges: the host's coverage rule). The differences are spread over the blended, lightmapped surfaces (no dither and 8-bit destinations between Quake II's two passes, and the blender's `f/255` against the chip's `(f+1)>>8`); the models and the weapon, drawn unblended, match. No seams or missing surfaces in frame 600, the one looked at side by side.
- Pictures: `captures/quake2-voodoo2-cpu-reference.png`, `-gpu-compute.png`, `-gpu-render.png` (the live run's last frame each), `-gpu-render-diff-x4.png` (frame 600, the difference times four).
- The Voodoo2 unit tests (28) pass on all three backends with `VOODOO2_RASTER` set (`the_rasteriser_asked_for_is_used_or_explained` fails a run that fell back for any reason but a missing adapter or feature); the pixel-counter checks run on the CPU only. The edge-coverage test (300 triangles on a 1/64 grid against the rule) passes on both GPU backends.

**Not verified:** the app's window on a GPU backend (the profile's `voodoo2_raster`, see below, or `VOODOO2_RASTER`); Linux and CachyOS's Vulkan, Metal, other GPUs; a GPU without the adapter limits asked for (WebGPU's defaults: 8 storage buffers a stage); the stock (untextured) renderer on the GPU; a guest that reads the pixel counters.

## 2026-12-05 (late night): the rasteriser chosen in the profile and the F12 window

- `[slots] voodoo2_raster` (`compute`, `render`; empty or unknown: the CPU, the default) picks the rasteriser of every Voodoo2 the desktop app makes (`builder::pci_cards` calls `Voodoo2::choose_raster`). `VOODOO2_RASTER` in the environment wins over it: the card applies the variable itself when it is made, and the app then leaves it. Changed on the Expansion Slots page and applied while the Mac runs, the running cards switch at once (`Mac::set_voodoo2_raster`; a live edit, no restart): the buffers, texture memory and palettes carry over (`set_raster_backend` pulls the GPU's buffers first and marks everything for upload).
- `Voodoo2::choose_raster` is `set_raster_backend` that keeps why it failed in `raster_note` and then draws on the CPU, so that the note and what draws agree; choosing again retries, and the CPU clears the note. An unknown `VOODOO2_RASTER` name now leaves a note too.
- Save states: a rasteriser is not serialized, and a loaded card would draw on the CPU whatever was chosen. `BeigeG3::load_state` calls `PciSlots::adopt_rasterisers` with the slots it replaces: each loaded Voodoo2 takes what the card in the same slot drew with (the profile's choice, or the environment's), with its note when that was the CPU by fallback. The G4 has no save states yet.
- Tests: `a_loaded_card_draws_with_what_the_card_before_it_drew_with` (mac-devices: a postcard round trip of the slots loads on the CPU, adoption gives back the backend and note; with and without the feature `gpu`); in mac-desktop, `a_voodoo2_takes_the_main_screen_while_its_output_is_on` now runs on each backend the profile can choose, then switched to the CPU while running (the front buffer's red reaches the main window through the GPU's readback; G4 ROM needed); `the_voodoo2_rasteriser_round_trips_and_defaults_to_the_cpu`; the live-edit test.
- **Not verified:** the app's window on a GPU backend with a real guest (Quake II); a G3 save state with a Voodoo2 loaded in the app.
## 2026-12-05 (late night): the Voodoo4/5's 3D engine; Quake II textured on the VSA-100

**The test disk** (`--test voodoo`, `quake2_macvoodoo_disk`): the installed 9.2.2 System Folder with MacVoodoo's extensions (`3dfx Graphics Accelerator`, Glide 2.x and 3.x, its "3dfx OpenGL Renderer" 1.1.3, RAVE; MacBinary from `MacVoodoo.smi volume/parts`), without ATI's `OpenGLRendererATI`, Quake II in Startup Items as for the Voodoo2. `VOODOO_DISK_OUT` writes it out; `disks/Test_Quake2_Voodoo4_Textured.hda` was made that way for the app's test profile `configs/test-quake2-voodoo4-textured.toml` (git-ignored).

**The renderer's texture names.** MacVoodoo's renderer has the beta 5 renderer's fault: it files and looks up textures by the word at +0x20 of the engine's texture object, where Mac OS 9.2.2's OpenGLEngine 1.2.4 keeps 1.0 (the name is at +0x24). It reads +0x24 nowhere. Its loads, found by following each register loaded from +0x1C to its +0x20 accesses until the register is written again (the beta 5 renderer's 12 come out the same way), at code-section offsets (the section at 2480 in the file): `6EB8` (the lookup, one function at `6EA4`, called with `GL_TEXTURE_1D`/`2D` and the name, where beta 5 had four copies inline and a fifth for the default texture), `19CF8` (the chain walk when a texture is deleted), `19E8C`, `1A208`, `1A24C` (names passed on). The test patches the five to +0x24 on its disk's copy (`MACVOODOO_NAME_LOADS`); `fixtures` is not changed.

**Which display.** With the AGP Rage 128 and the card both there, Quake II's DrawSprocket shows "Please select a display" and waits. Without the Rage 128 (`g4_boot_on(.., false)`; the G4 starts fine with the card alone, Open Firmware's console and the Mac OS desktop on it) the card is the main screen and AGL picks MacVoodoo's renderer: `GL_RENDERER: 3dfx Voodoo 3`, `GL_VERSION: 1.1_3dfx_1.0b11` (the same name strings as the beta 5 renderer). The tests run that way (`Q2_RAGE` keeps the Rage 128). In the app the G4 always has its Rage 128: pick the small display (the card) in that dialog.

**Command FIFO 0 by hole counting.** Glide sets FIFO 0 with hole counting on (`cmdBaseSize0` bit 10 clear) and writes its words straight into the FIFO's memory through the frame buffer window; the model ran a FIFO only on bumps, so nothing ran and Glide waited (its writes stopped after start-up). Now a write into an enabled FIFO's area in that mode makes one more word to run (the host writes in order: no holes are kept track of), and FIFO 1 (registers at `50`) works as FIFO 0 does. Packets are run as soon as their last word is in, reading only the header until then.

**What the renderer sends** (one demo run on the Voodoo4: 3.4 million packets 3, 4.0 million packets 5 (textures, to the card's memory, space 0), 3.4 million packets 0, 0.9 million packets 1, 0.29 million packets 4; 247 million words written into the FIFO). The 3D registers are the Voodoo2's at the same offsets (from `0200000`; chip field in address bits 13-10, or 14-11 of a FIFO packet's register field: 1 the FBI, 2 TMU0, 4 TMU1, 0 all) up to `1DC`, then the VSA-100's (Glide 3's `h3regs.h` for the h5 family):

| Offset | Register | Quake II's values |
|---|---|---|
| `1E0` | renderMode: bits 1-0 the pixel format (0 RGB565, 1 RGB555, 2 ARGB8888), bit 2 Y origin select, 14-3 the Y origin's top | `00BE0005`: 15 bits a pixel |
| `1EC`/`1F0` | colBufferAddr / colBufferStride (byte address; stride bits 13-0 bytes, or bit 15 tiled with bits 6-0 tiles a row of 128 bytes by 32 lines) | `23C000`, `2D2000`, ... / `800A` (tiled, 10 tiles: 640 pixels at 2 bytes) |
| `1F4`/`1F8` | auxBufferAddr / auxBufferStride | `369000` / `800A` |
| `208` | combineMode (the extended combine; per TMU with its chip bit) | FBI `80950831`; TMU0 `80810802` (walls), `80820804` (lightmaps) |
| `214` | chipMask | `FFFFFFFF` |
| `250` | leftOverlayBuf: the buffer the next swap shows | `2D2000`, ... |
| TMU `934`/`938` | the TMU's chromaKey / chromaRange (its constant colours) | 0 |
| TMU `B00`-`B18` | textureMode, tLOD, tDetail, texBaseAddr (a byte address, bits 24-4, bit 1 address bit 25), 1, 2, 38 | ARGB4444 `0C09` and RGB565 `3CA0F`; bases `107000`-`117000` |

**The 3D engine** (`Voodoo2::vsa100_engine`, owned by `Vsa100`): the Voodoo2's registers, setup unit (packet 3), edge-function rasteriser and pixel pipeline, in a mode where:
- the colour and auxiliary buffers are in the card's memory at `colBufferAddr`/`auxBufferAddr`, linear or tiled, RGB565, RGB555 or ARGB8888 (`renderMode`; at 32 bits the auxiliary buffer is 24-bit depth (Z with 8 fraction bits, or W's float moved up 8) and an 8-bit stencil kept as it was);
- textures are read from the card's memory at `texBaseAddr` (a byte address), with ARGB8888 texels (format 15), up to 2048 a side with `tLOD` bit 30 (levels 0-11), and per-level bases with `tLOD` bit 24 (`texBaseAddr` 1, 2 and 38); compressed formats (`textureMode` bit 31: FXT1, DXT) give black;
- the extended combine (`combineMode` bit 31) runs for the FBI and each TMU: `(A + B) * C + D`, A and B the inputs `combineMode` selects, transformed by its invert codes (x, -x, 1-x, x-1/2; for B the first two swapped, its default subtracts), C the classic unit's factor (with `combineMode`'s "mselect 7" choices), D its add, then the output shift (1x, 2x, 4x) and the classic zero, reverse and invert bits; the TMUs' own `combineMode`, `chromaKey` and `chromaRange` are kept per TMU (written with their chip bit), and writes from `104` to `2FC` without the FBI's chip bit no longer reach the FBI's copies;
- the VSA-100's registers at `1E0`-`25C` are only kept (on the Voodoo2 those offsets are its FIFO, init and video registers);
- clip fields are 12 bits; buffers can be 2048 a side.
`Vsa100` lends its memory to the engine for each 3D register write and packet 3 (a move, not a copy). A swap (`swapbufferCMD` without bit 9) makes `leftOverlayBuf` the overlay's buffer; the display shows the overlay when it is on and the desktop off (`vidProcCfg` `02110101` in the game: overlay on, RGB1555 (overlay format 0), tiled (bit 25), the overlay's stride in tiles in bits 22-16 of `vidDesktopOverlayStride`), and tiled desktops (bit 24) too. The Voodoo2 itself is unchanged: its 29 unit tests pass and the textured Quake II run ends on the same frame as before (below).

**Now** (`quake2_draws_through_the_voodoo4`, `quake2_draws_through_the_voodoo5`, release, without the Rage 128): Quake II's first demo textured and lightmapped on the card's screen (`captures/quake2-voodoo4-textured.png`): walls, floors, the player models, the weapon, the HUD's numbers and icons, the console over the Quake II logo at the demo's end; about 2 million triangles and 900 swaps in 20 rounds of 500 M instructions on the Voodoo4. The tests check that most triangles were drawn textured, the picture lit and shaded.

**Not done / not verified:**
- *Done 2026-12-07 (last section):* the host GPU. (Was: the engine drew on the CPU only.)
- *Done 2026-12-08 (last section):* the second VSA-100 of the Voodoo5. (Was: not decoded; one engine draws the whole picture. Quake II's renderer still draws with the master alone.)
- 32 bits a pixel and ARGB8888 textures from a guest (unit tests only), stencil, `renderMode`'s write masks and alpha modes, 2048 textures, per-level bases, compressed textures, trilinear (`LOD_ODD`), the detail and LOD-fraction factors (0 here), the FBI's "LFB" inputs (0), and two values guessed for the extended combine: the TMU colour factor that selects "mselect 7" (6 or 7 taken) and the FBI alpha factors 5 and 6 (iterated alpha and color1's).
- (Quake II in the app's window on the Voodoo4, through the display dialog: seen working in a live run, 2026-12-06.)

## 2026-12-07: the Rage 128's vertical blank, the modes the driver offers, and the alert sound on the installed system

**The vertical blank.** `Rage128::vblank_acks` (diagnostics, not saved) counts the driver's acknowledgements: a write to `GEN_INT_STATUS` that clears a pending `VBLANK_INT`. Writing the bit again with nothing pending does not count (unit test in `rage128::tests`). On the installed 9.2.2 disk, over 3 guest seconds at 100 million instructions a second: 180 vertical blanks, each one taken through the OpenPIC and acknowledged by the driver's handler, and `Ticks` (`$16A`) advances by 180 too. The card's interrupt paces the system at 60 a second.

**The modes the driver offers, and why 1600x1200 is not among them.**
- The monitor's EDID (`ddc::edid()`) lists 1280x1024 at 85 Hz and 1600x1200 at 60 Hz. The Mac OS driver never offers either, under "Show: All" too, in every depth, and with the EDID varied (`EDIDFILE`, below). The most it offers is 1280x1024 at 75 Hz, a 135 MHz pixel clock.
- The cause is the built-in ATI driver, not the model. It recognises the card as the iMac-class Rage 128 VR (`524C`, `ATY,Rage128k`) and refuses modes above a pixel-clock limit that falls between 135 MHz (1280x1024 at 75, offered) and 157.5 MHz (1280x1024 at 85, refused). 1600x1200 at 60 Hz needs 162 MHz.
- ~~Not tried: presenting the card as another Rage 128.~~ *Tried 2026-12-07 (below):* the AGP chip as the Pro (`5046`) gets only a generic node from Open Firmware, so that is a dead end. The PCI card, a non-iMac identity (`ATY,Rage128y`) with its own driver, reaches 1280x1024 at 75 Hz (135 MHz) and no higher mode was reached. Patching the compressed Open Firmware stays ruled out.

**The alert sound on the installed system.** With the Sound control panel open, choosing another alert sound in its list (the up arrow; the list has the keyboard focus) makes the system play it. Codec register 1 goes from `0x790` to `0x710`: bit 7, the speaker mute in Linux's `awacs_defs.h`, is cleared. Then the sound (SimpleBeep, then Glass) plays through DBDMA channel `+0x8800`. In the test: at least 5,000 frames, at least 20 descriptors, both channels peaking above 2,000.

**`--test mac_os_hd`, rewritten** to be independent of the disk's resolution and of where windows open:
- Control panels are opened by name: Apple menu > Control Panels (the sixth item) opens the folder, the name is typed and Command-O opens it.
- The Monitors window is found as the longest run of changed columns between two frames, then dragged to a fixed place (the drag still checks the XOR outline and the blit, the moved window at least 97% identical). Its clicks are relative to the window.
- It checks the vertical blank (above) and the monitor's EDID in RAM. Then thousands at 1024x768, millions at 1280x1024, and 256 colours at 1280x1024 and 800x600: the CRTC and the frame follow each change.
- `menu_bar` now also needs row 2 light grey across the screen as well as the rule at row 19, so a wrong pitch, pixel format or palette (in 256 colours) fails it.
- Then the alert sound (above). About 25 billion instructions.

**Runner** (`of_prompt`): `EDIDFILE=path` loads a 128-byte EDID into the monitor's DDC EEPROM (and so into what replaces Open Firmware's iMac EDID); `EDIDDUMP=path` writes the monitor's EDID out, to make variants from.

**Not verified:** the pixel-clock limit's exact value (only the modes either side of it were seen); a sound other than the alert sounds. (Whether another identity lifts the limit: next section.)

## 2026-12-07: another Rage 128 identity; the PCI card's monitor

**The AGP chip as another Rage 128: a dead end.** Open Firmware 4.2.8f1's built-in ATI drivers match only `524C` and `4C45`/`4C46`. As `5046` (the Pro, `attach_rage128_as`), the chip gets a generic `pci1002,5046` node: no display properties and no console. The Mac OS driver has nothing to attach to. The Pro's own FCode would come from its card's ROM, which is not available.

**The PCI card is the non-iMac identity.** Its FCode names it `ATY,Rage128y`, and `ATI Driver Update` (container 15, `.Display_Rage128`) drives it. Neither its node nor the AGP `524C` node has `ATY,MEM`, `ATY,DAC` or `ATY,memsize`. The card's ROM is partial (32 KB of its 74 KB image), so whatever its FCode defines past that is missing (see [ppc-g3.md](ppc-g3.md), 2026-12-07).

**Changes for the card (`mac_devices::rage128`, both machines):**
- The DAC's load comparator (`DAC_CNTL` bit 7 while bit 3 is set, a test colour in `0x230`, and a monitor attached). On the G3, where Open Firmware does not open the card, the driver's cold start needs it to see a monitor at all.
- The card's DDC on `GPIO_MONID` pins 2 and 1 (`rage128_pci::DDC_PINS`; the AGP boards' pins 3 and 0 stay the default).
- No sense links on the card's connector (`Monitor::NONE`), only the EDID.
- `Rage128::pixel_clock`.

**On the G4** (card in slot 4 beside the AGP chip, the installed disk):
- The driver takes its warm path (Open Firmware opened the card) and reads the EDID in full on the new pins.
- Its engine runs through the PCI GART: 2,991 indirect buffers by the time Monitors is open, no packet left undrawn. This answers the 2026-12-05 section's open question on the engine.
- Monitors' window for the card shows only its highlighted rows. At first this was read as "640x480 at 60 Hz only". On the G3 the same window turned out to hold more modes whose rows are simply not drawn: clicking them switches the card to 800x600 at 72 Hz and 1280x1024 at 75 Hz (135 MHz). *Solved later the same day on the G3 ([ppc-g3.md](ppc-g3.md), "Monitors draws in full"): the rows were drawn through a second copy of the registers that the model placed past the register BAR. Not seen again on the G4.*

`the_mac_os_extends_its_desktop_onto_a_pci_rage_128` (from the CD) still passes with the card's new monitor and pins.

**Not verified:** clicking through the card's modes on the G4 (done on the G3 only). ~~Whether the `Rage128y` driver offers 1600x1200 at all.~~ *Answered on the G3: it does not. With the list readable, it offers 640x480 at 60, 800x600 at 72 and 1280x1024 at 75 Hz, and "Show:" has no "All" item, so nothing more. The non-iMac identity does not lift the 135 MHz ceiling.* **Corrected 2026-12-13:** that list came from the driver's EDID read; it offers eight modes up to 1600x1200 and 1920x1080, and as a second screen here the card starts at 1600x1200 in millions ([ppc-g3.md](ppc-g3.md), the last section).

## 2026-12-07 (later): the 53C875's transfers take time

**The failure.** With the Rage 128's `CONFIG_REG_APER_SIZE` answer changed from `0x4000` to `0x2000` ([ppc-g3.md](ppc-g3.md), 2026-12-07 (later)), `mac_os_starts_from_a_disk_on_a_pci_scsi_card` failed. Mac OS Install, from the CD onto the card's disk, stopped after 231,059 blocks (a full install writes about 681,500) with "Problems were encountered reading the source file "Big System Morsels". Installation cannot continue." The disk it left could not start up, so the second half of the test waited in Open Firmware. The installer's log (`Documents/Installer Logs` on that disk) gives the same sentence and no error code.

**Not the Rage 128.** The `524C` driver reads `0x110` once and touches the same 66 registers with either answer, none past `0x2000`. Changing the instruction rate instead gave the same coin toss. Of eight runs (100, 101, 102 and 103 MIPS, each with both answers), four failed: 100 with `0x2000`, 101 with `0x4000`, and 102 with either. All four stopped at about 231,000 blocks.

**Ruled out, each by a run of the failing case:**
- The JIT: the interpreter alone fails at the same block.
- The instruction cache: with it off as well, the same.
- The CD's data: every ATAPI read moved exactly its blocks, to the descriptors' addresses (some odd: the File Manager reads straight into the caller's buffer). The bytes match the ISO. The drive reports no errors beyond the five at start-up, and the packets (`A8`, `00`, `1E` and the start-up set) are the same kinds in passing runs.
- The disk's data: every block read back through the 53C875 matched what was last written there (a hash of each block). There were no CHECK CONDITIONs.
- Interrupt and timeout gaps: the CD's packets show no gap beyond the driver's once-a-second media poll before the failure.

Passing and failing runs read the same CD blocks in the same order for the first 4,608 reads. After that only the chunking of read-ahead differs, as asynchronous I/O does when completions move.

**The cause.** The 53C875 model ran a whole command synchronously: selection, the command, the data (40 KB moves in the installer's copy), STATUS and COMMAND COMPLETE. All of it ran inside the processor's register write that started the SCRIPTS, so the completion interrupt was up before ATTO's driver had returned from starting the command. On a real bus the data takes milliseconds. With every transfer instant, the guest's I/O completions arrive in an order no real machine produces, and the installer's copy failed for about half of all timings. Which guest code mishandles that order was not found. *(Corrected 2026-12-12: the stop is the Installer running out of its own application heap, `ResErr` -108, and it also happens with no SCSI card in the machine. Transfer time changed how often, not whether. See "The 53C875's commands take time", 2026-12-12.)*

**The fix (`mac_devices::sym53c875`).** A DATA IN or DATA OUT move leaves the chip busy for `transfer_cycles(bytes)` device cycles: about 5 MB/s, the asynchronous narrow rate the bus stays at, since SDTR and WDTR are rejected. The SCRIPTS wait until then, and only then go on to STATUS, the message and the interrupt. `advance` counts the time down. `busy` is saved (default 0), and a chip reset clears it.

**Tests.** The same eight runs all pass now, writing 679,764 to 682,291 blocks. *(Later, 2026-12-12: the test stayed timing-dependent after this change; the causes are in "The 53C875's commands take time", 2026-12-12.)* `scripts_run_an_inquiry_and_a_read_from_a_disk` checks that the command is still running, with no interrupt, until its data's time has passed.

**Not verified.**
- ~~Which guest code (ATTO's driver, the SCSI Manager, the File Manager or the installer) depends on the completion coming later. The error code the installer got was not caught.~~ The Installer, and the code is `memFullErr`; see "The 53C875's commands take time", 2026-12-12.
- The real chip's transfer rate with ATTO's driver (it would negotiate synchronous transfers on hardware).
- ~~Command overhead (selection, a disk's seek): it is still instant.~~ Selection and the command take time since 2026-12-12.

## 2026-12-07 (night): DrawSprocket's display question; a G4 without the AGP Rage 128

**The report.** In the app, with the AGP Rage 128 and a Voodoo4 in slot 4, Quake II shows DrawSprocket's "Please select a display" with no pointer anywhere.

**Seen headless** (the Voodoo4 test disk, with `Q2_RAGE`):
- At the dialog, `CrsrState` (`$8D0`) is -1 and `CrsrVis` (`$8CC`) is 0: one `HideCursor` is outstanding. Quake II hid the pointer before DrawSprocket asked. The Rage 128's hardware cursor is enabled, but the driver has parked it at (2047, 2047) (`CUR_HORZ_VERT_POSN` `0x07FF07FF`).
- It is the same with `CONFIG_REG_APER_SIZE` at `0x2000` or `0x4000`: not the register mirror.
- The mouse still works. USB deltas move `Mouse` (`$830`), and to the left it goes negative, onto the Voodoo4's screen (the card is placed left of the main screen).
- A click on the dialog's small rectangle selects it (the frame moves to it), and a click on the large one moves the selection back. So the dialog works; only the pointer is invisible.

**Not verified:**
- Whether a real G4 also shows this dialog with the pointer hidden. It is guest code, and the emulator only follows it.
- (Settled 2026-12-09: with the small display chosen Quake II still draws on the Mac OS's main screen, with Apple's software renderer, and nothing reaches the 3dfx card; the main screen is the display card in the lowest slot. See [anubus-display.md](anubus-display.md), "With a Voodoo4 or Voodoo5".)

**The way round.** A G4 can now be built without the AGP Rage 128: `G4Preset::agp_video`, which every preset has on. `build` attaches the chip only when it is on, and the desktop's `[slots] agp_video = false` turns it off ([desktop-app.md](desktop-app.md), 2026-12-07). A Voodoo4/5 or PCI Rage 128 card is then the only display and the Mac OS's main screen, as in the headless 3dfx tests (`g4_boot_on(.., false)`), and DrawSprocket asks nothing. Test: `presets::tests::a_preset_without_agp_video_has_no_rage_128`.

## 2026-12-07 (late night): the Voodoo4's text on the desktop

**The report.** With the Voodoo4 as the only display (`agp_video = false`), the desktop icons' names drew as black boxes with no text. The CD's name was coloured noise. Text in windows was fine.

**What MacVoodoo's driver does** (every 2D command logged at `run_2d`, on a copy of the Quake II Voodoo4 disk). It accelerates the Finder's text on the desktop with a glyph cache in card memory, here at `0x2D1F80`: a one-bit bitmap 176 pixels wide (`dstFormat` stride 22, eight-bit format).
- A fill with colorFore 0 clears the cache (`CC000105`, 22 bytes by 192 lines).
- Each glyph is loaded by an eight-bit host-to-screen blit with ROP `EE` (source OR destination), its width in bytes at the glyph's byte column. `srcFormat` is `00110004`: format 1 (eight bits), bit 20 the byte swizzle, stride 4. One word is sent a line, and only the first one or two bytes count. After the swizzle, the word's top byte is the leftmost. `srcXY` is left over from earlier commands, so it is not a start offset here.
- A name is drawn by expanding glyphs from the cache, one screen-to-screen blit each: `command` `CC810101`, `srcFormat` 0 (one bit a pixel) with stride 22, and `srcXY`'s x a bit index (the first pixel is a byte's top bit). colorFore is the text colour, colorBack is left at 0, and `clip1Min`/`clip1Max` (`4C`/`50`) bound the name.
- Bit 16 leaves the source's 0s alone. Bit 23 selects clip rectangle 1.
- Before the text, a fill draws the box behind the name: light for a name, black for a selected icon's (white text).

**What was wrong in the model.**
- `srcFormat` 1 was taken for one bit a pixel (it is eight; 0 is one bit, 3, 4 and 5 are 16, 24 and 32). One word then covered a whole glyph, and its other lines were dropped, so the cache stayed almost empty.
- A screen-to-screen blit read a monochrome source as destination-sized pixels.
- Bit 16 was ignored: colorBack (0) filled every 0, which made the black boxes.
- The clip rectangles were not applied.
- A host blit only took data once `dstXY` or a launch had started it, and MacVoodoo's packets write `dstXY` before `command`.
- The CD's icon (32-bit host data, a line of `srcFormat` stride each) was drawn with no line padding, which made the noise.

**The fix (`mac_devices::vsa100`).**
- Host data is read in the source format, after `srcFormat`'s byte (bit 20) and half (bit 21) swizzles. Each line takes the stride's bytes (packing 0) or is packed to a byte, 16-bit or 32-bit word (1-3).
- Monochrome sources, in host data or in card memory, expand to colorFore/colorBack. With bit 16 set, a 0 draws nothing.
- Every 2D write is clipped by clip 0 or clip 1 (bit 23), maximum outside. At reset both maxima are the whole space. That is an assumption, made so a command sent before the driver sets the clips is not lost.
- A `command` write of a host-to-screen blit starts it, with or without bit 8.
- `host` now counts the bytes of data taken (it counted pixels). The saved field keeps its place.

**Seen after the fix.** The same profile reaches a desktop that matches the AGP Rage 128's on the same disk: "QUAKE2" and "Trash" in black on light boxes, the selected "Voodoo Test" in white on black, and the CD's icon whole.

The screen goes black about 1,500 frames after the Finder starts. That is Quake II starting from the startup items and taking the Voodoo4. On the Rage 128 the same moment brings DrawSprocket's display question.

**Tests.** New: `vsa100::tests::a_glyph_loaded_by_host_blit_draws_transparent_text`. It loads a glyph by eight-bit host blit, checks that the line padding is skipped, and expands it transparently with clip 1; without bit 16 the 0s come out as colorBack. `a_host_blit_places_its_pixels` now gives the source a stride of one line.

**Not verified.**
- Command bit 16 with a colour source: the model ignores it. One 32-bit host blit and one 16-bit host blit with bit 16 were seen, each 32x32 at an icon's place.
- Monochrome patterns: bit 13 with `pattern0Alias`/`pattern1Alias` (`44`/`48`, `55AA55AA`) in `A5` fills, probably the dotted outline of a drag. Fills still use a solid colorFore, so that outline is not drawn.
- `srcXY` as a host blit's start offset, and a 24-bit pixel split between two words (dropped).
- Text drawn this way at other depths.

## 2026-12-07 (overnight): the VSA-100's 3D engine on the host GPU

The Voodoo4/5's 3D engine draws on the same three rasterisers as the Voodoo2: the CPU (the reference, still the default), GPU compute and GPU render, chosen by `[slots] voodoo2_raster`, the Expansion Slots page or `VOODOO2_RASTER` (desktop-app.md, same date).

**How the card's memory is shared** (`voodoo2::raster::VsaMirror`). Everything the engine draws into or reads from is in the card's memory (32 MB a chip): the colour and auxiliary buffers at any address, linear or tiled, and the textures. A GPU backend keeps a copy of all of it in one storage buffer, uploaded whole when the backend is chosen (`set_vsa_raster`; the backend being left is read back first). After that only 4 KB pages move, tracked by two bitsets:
- The host's changes go up. `Vsa100::mem_write` and packet 5 mark their pages, except writes into an enabled command FIFO's area (the FIFO is the card's own traffic and is never drawn from). Before the GPU draws, the marked pages are uploaded in runs, after the queued work is sent (it was drawn from the memory as it was).
- The GPU's drawing comes down. A triangle marks the pages its rectangle can write in the colour buffer (`fbzMode` bit 9) and the auxiliary buffer (bit 10); whole tile rows when tiled, and two ranges when the buffer wraps past the end of memory. A host read or write of a page the GPU has drawn into pulls that page first (`mem_read`, `mem_write`, packet 5). The 2D engine pulls all of memory before a command (`run_2d`, `host_data`) and marks what it plots. The shown buffer is pulled after each swap and at each displayed frame (`pull_shown`), because `frame(&self)` reads the host's copy.
- Queued work is sent at a swap, before a palette changes, before pages go up and before a download.

**The compute backend** (`voodoo2/vsa.wgsl`, `vsa_raster`): one invocation per destination pixel walks a run of triangles in order and runs `pixel_out` against the memory itself, using the card's addressing (`vsa_common.wgsl`: `vsa_addr`, the 565/1555/8888 words, 16-bit or 24-bit depth with the stencil byte kept). Two pixels can share a 32-bit word, so it is written with atomics (`atomicAnd`/`atomicOr` on the half or the bytes, `atomicStore` for an aligned word); any base or stride alignment works. A run is broken where the target changes (`renderMode`'s format, either buffer's address or stride), so a triangle cannot sample a texture that another triangle of the same dispatch is drawing. `vsa_fill` is `fastfillCMD` (color1 undithered; at 32 bits zaColor whole, stencil included).

**The render backend** (`voodoo2/vsa_render.wgsl`; since 2026-12-08 the targets are kept from run to run and written back only when needed, see the last section): each run gets a render pass into a 2048x2048 RGBA8 colour target and a Depth32Float depth target. `fs_unpack` first copies the run's rectangle of the card's buffers in. Depth goes in as depth/2^16 or /2^24, exact in `f32`, so the depth test compares the chip's integers. Then the host rasteriser covers each triangle; the fragment shader runs the shading, alpha test and fog and writes the depth; the pipeline's depth test and blender do the rest. At 32 bits the alpha is written and blended with `alphaMode`'s alpha factors; at 16 bits it stays 255, the model's destination alpha. Finally `vsa_pack` (compute) writes the rectangle back only where it differs from memory: a pixel no triangle touched keeps its 555 top bit, and its stencil byte always stays. Fills go through `vsa_fill`.

**The shared shader code** (`common.wgsl`) now covers both chips. Each module declares `const VSA`, `VRAM_BYTES` and `tex_byte`; the Voodoo2's modules declare `VSA = false`, and their shading is the same code as before. On the VSA-100 path:
- textures are read from the card's memory, with ARGB8888 texels (format 15), 2048-texel levels (`tLOD` bit 30, LOD up to 11) and a base per level (`tLOD` bit 24);
- compressed textures give 0, as the CPU model does;
- the FBI's extended combine and its chroma key choice of "other" (`fbi_combine_ext`), and each TMU's (`tmu_combine_ext`, with the TMU's chromaKey and chromaRange; the iterated colour is now passed to `texture`);
- 24-bit depth.
The state record grew to 184 words: `combineMode`, `renderMode`, both buffers' addresses and strides, and each TMU's three VSA words.

**Verified (2026-12-07, Windows, AMD Radeon RX 7900 XT, Vulkan):**
- `vsa100::tests::the_gpu_rasterisers_draw_what_the_cpu_draws`: compute and render against the CPU over twelve scenes:
  - Gouraud with depth (dithered at 16 bits): RGB565 linear and tiled, ARGB1555 linear, ARGB8888 linear and tiled;
  - blended: 565 linear, 8888 tiled;
  - textured from card memory: an ARGB8888 texture through the extended combine (Quake II's `80950831`/`80810802`) into 565 tiled and 8888 linear, and an RGB565 texture through the Voodoo2's combine into 1555 tiled;
  - Y-flipped: 565, 8888 tiled.
  All but 0.5% of pixels are within one step of the format (within 4 for render's blended scenes), depth is within 3 (16-bit) or 600 (24-bit), and the stencil is exact. The first run of the test found its own fault: a 32-bit colour buffer ran over the texture, so the CPU and compute drew a different picture from the same inputs; the texture moved to 8 MB.
- The other 45 Voodoo2 and VSA-100 unit tests pass with `VOODOO2_RASTER=compute` and `=render`. These include the FIFO packets, the swap and overlay, and the 2D engine's text, so the page pulls and pushes are exercised. Tests that read memory directly now pull first.
- `quake2_draws_through_the_voodoo4` and `_voodoo5` on all three rasterisers, 20 rounds each (release; captures `captures/quake2-<card>-textured-<rasteriser>.ppm`, the round in a comment):

| Card | Rasteriser | Time | Against the CPU at round 10 (307,200 pixels) |
|---|---|---|---|
| Voodoo4 | cpu | 160 s | |
| Voodoo4 | gpu-compute | 89 s | 44 pixels differ, at most 9 levels |
| Voodoo4 | gpu-render | 89 s | 83% differ; 62% within 8 levels, all within 24, at most 17 |
| Voodoo5 | cpu | 160 s | |
| Voodoo5 | gpu-compute | 87 s | 44 pixels differ, at most 9 levels |
| Voodoo5 | gpu-render | 88 s | 60% differ; 91% within 8, all but 2 within 24, at most 50 |

  The render differences come from Quake II's lightmap pass. It is blended at 8 bits a channel without dither and narrowed to 15 bits once at the end of a run; the chip dithers and narrows after every triangle. The Voodoo2's render backend has the same property. One 1555 step is 8 levels. The test now asserts that compute is within 8 levels at 99% of pixels and render within 24, with at most 1% beyond 32.
- `mac-devices` without the `gpu` feature builds, passes clippy and its tests; asking for a GPU rasteriser leaves the card on the CPU with the note "built without the `gpu` feature".

**Not verified:**
- The stencil test and stencil operations (the model has none: the stencil byte is only kept, by both GPU backends too).
- 2048x2048 textures and buffers, and per-level texture bases, from a guest (the shader paths exist; no test draws them).
- Compressed textures (both give black).
- *Done 2026-12-08 (next section):* the Voodoo5's second chip and SLI.
- Alpha planes (`fbzMode` bit 18) and the depth source from zaColor (bit 20) on the render backend: written like the Voodoo2's render backend, which ignores them. The compute backend has both.
- A run drawing into memory that a later triangle of the same run samples as a texture, through the same buffers: no example seen.
- Other GPUs and APIs (only the RX 7900 XT on Vulkan was run), and the GPU's memory limits: the card's memory needs one storage binding of 32 MB a chip; an adapter that cannot hold it gets a note and the CPU.
- The app's window on a GPU rasteriser with a Voodoo4/5, and the speed there. The desktop test builds the cards on each backend and switches them live, but does not run a game.

## 2026-12-08: the Voodoo5's second VSA-100 and scan-line interleaving (SLI)

**The audit.** Sources: what MacVoodoo's ROM and driver do to the card (traced), and Glide 3's h5 sources (`h3regs.h`, `h3defs.h`, `minihwc/dos_mode.c`'s `hwcSetSLIAAMode`, `mapSlavePhysical` and `initSlave`, `gsst.c`'s `_grEnableSliCtrl`; the sezero/glide repository on GitHub). The VSA-100 has no `fbiInit5`-`7`, `sliBroadcast` or separate `sliEnable` register: those names are not in the h5 headers. What it has:
- **Each chip is a PCI function of the one device.** The master is function 0, the second chip function 1. Each has its own configuration space. A slave's register window is placed 32 MB above the master's, its frame buffer window after the master's, and it shares the master's I/O window: software turns the two functions' I/O decoding (command bit 0) on one at a time.
- **Snooping, not a broadcast register.** A slave takes the writes the bus carries to the master's windows while its `cfgInitEnable` (`40`) says so: bit 11 snooping on, bit 12 the register window, bit 13 the frame buffer window, bits 24-15 the top ten bits of the master's register window, bit 30 the I/O (init) registers too. `cfgPciDecode` (`48`) bits 27-18 hold the top ten bits of the master's frame buffer window. That is how both chips get the same registers, command FIFO words and textures. (Glide's header numbers `cfgInitEnable`'s bits from bit 8 of the register.)
- **`chipMask`** (3D register `214`): bit n lets chip n take what follows. Glide writes a per-chip register by setting `chipMask` to one chip, writing, and setting it back to all.
- **`sliCtrl`** (3D register `20C`): bits 7-0 the render mask, 15-8 the compare value, 23-16 the scan mask (a band's lines less one), 25-24 log2 of the chips, bit 26 on. A chip draws line y of the picture when `y & render == compare`, and keeps only its own lines, one after another: its buffers are half the picture's height. For two chips and 16-line bands Glide writes `050F0010` to chip 0 and `050F1010` to chip 1 (32-line bands from 768 lines up). With the Y origin at the bottom (`fbzMode` bit 17) it swaps the two compare values and sets `renderMode`'s origin to a chip's last row (the picture's height / 2 - 1), the flip coming after the lines are counted.
- **Video.** `cfgVideoCtrl0` (`80`) bit 0 combines the chips' outputs; bits 5-4 choose what the master shows where `cfgVideoCtrl2`'s test holds (2: the other chip's line). `cfgVideoCtrl1` (`84`) bits 7-0 and 15-8 are the mask and value of the lines a chip fetches from its own memory; `cfgVideoCtrl2` (`88`) the same for the lines taken from the other chip. `cfgSliLfbCtrl` (`8C`) interleaves host accesses through the frame buffer window.

**What MacVoodoo does with a Voodoo5** (PCI device 26 on the G4's bus, slot 4):
- It writes the master's `cfgPciDecode` low byte `15` (register window 32 MB, frame buffer window 256 MB).
- It reads function 1's ID, then writes function 1's `cfgInitEnable` `01400700` (init, FIFO and base address writes allowed; the snooped register window `280`, which is `A0000000`; snooping itself off), `cfgPciDecode` `09005445` (the snooped frame buffer window `240`, `90000000`), BAR 0 `A2000000`, BAR 1 `A8000000`, BAR 2 `1000`. (It wrote all of these before the model had a function 1 as well: nothing answered.)
- With function 1's I/O decoding on and the master's off, it sets the second chip up through the shared I/O window: `miscInit0`/`1`, `pllCtrl1` `E721`, `dramInit1` `40240031`, `dramInit0` `001EA9B9`, `dramData`/`dramCommand` (`37`/`10D`, `FFFFFFFF`/`10E`, `0`/`10F`), `vgaInit0` `340`. This is Glide's `initSlave`.
- Through function 1's register window it writes the second chip's `pciInit0` `04001B28`, `intrCtrl` `80000000` and `miscInit1` `00600001`, and from then on reads its status and writes its `intrCtrl` at every vertical blank. Before the model answered there, a read of 0 from that status made the driver wait for ever when the window was decoded; the second chip now reads idle.
- **It never turns interleaving on in Quake II.** Over the whole demo: no write to `sliCtrl` on either chip, `chipMask` written once (`FFFFFFFF`), the slave's snoop bits and both chips' `cfgVideoCtrl0` left at 0. MacVoodoo's OpenGL renderer draws with the master alone. Why was not traced. Glide draws surface (windowed) contexts with one chip (`gsfc.c`: "Can only use one chip in windowed mode"), and on the Mac it takes the chip count from the driver.

**The model.**
- `Vsa100` is one chip; a Voodoo5's master owns the second as `slave` (chip 1). Each has its own registers, command FIFOs, 2D and 3D engines and 32 MB: 64 MB on the card. The Voodoo4 is unchanged.
- `PciCard` has `functions`, `function` and `function_mut`; a card's windows are numbered `8 * function + BAR`. `PciSlots::function_of` reaches a function's configuration space, on the G4's bridges and the G3's. Function 1 has the Voodoo5's subsystem ID (`0003121A`), a 32 MB register window, a 64 MB window on its own memory and the I/O window. The master's header reads multi-function once `cfgInitEnable` bit 28 is set (never by MacVoodoo, so Open Firmware does not make a node for function 1).
- The shared I/O window: function 1 answers while function 0's I/O decoding is off and its own is on (`PciSlots::decode`).
- A write to the master's window goes to the second chip as well while `Vsa100::snoops` holds (the bits and addresses above). Reads are the master's.
- `chipMask` gates 3D register writes, triangles (packet 3) and memory writes (packet 5) by chip.
- `voodoo2::Sli` decodes `sliCtrl` for the 3D engine. On the CPU a triangle's lines that are not the chip's are skipped, the others land on the chip's own row count, then the Y flip. `fastfillCMD` works on the same lines when interleaving is on.
- The GPU backends: the state record carries `sliCtrl` (`S_SLI`, word 183). Compute maps each buffer row back to the picture's line (`src_row` in `vsa_common.wgsl`). Render keeps the picture's lines unflipped in its targets while interleaving is on; unpacking and packing map the chip's lines to its rows (`dst_row`) and leave the others out. Each chip has its own engine, so its own GPU copy of its 32 MB.
- `Vsa100::frame`: with the outputs combined, each line is read from the chip that drew it, at the row that chip keeps it on. Otherwise the master's memory alone is shown, as for the desktop.

**Verified** (2026-12-08, Windows, AMD Radeon RX 7900 XT, Vulkan):
- `vsa100::tests::the_voodoo5s_second_chip_is_function_1_with_its_own_registers_and_memory`: two functions, the subsystem ID, 32 MB each, registers and memory apart, the idle status; a Voodoo4 has one function.
- `vsa100::tests::the_second_chip_snoops_the_masters_windows_when_told_to`: no snooping at reset; none for another window's address; with MacVoodoo's values and the snoop bits both chips take memory and register writes; the I/O registers need bit 30; `chipMask` gives each chip its own `sliCtrl`.
- `pci::tests::a_voodoo5s_second_function_has_its_own_windows_and_shares_the_io_window`: through `PciSlots`, at the addresses MacVoodoo uses.
- `vsa100::tests::two_chips_interleave_their_bands_into_one_picture`, seven scenes (565, 1555 and 8888; linear and tiled; shaded, blended, textured, and flipped as Glide sets it):
  - on the CPU the combined picture equals, pixel for pixel, what one chip draws alone;
  - each chip writes only the first 240 rows of its buffers;
  - compute and render draw each chip's buffers as the CPU does, within the tolerances of the single-chip test, and the combined picture too.
- The Voodoo2 and VSA-100 unit tests pass with `VOODOO2_RASTER=compute` and `=render`.
- `quake2_draws_through_the_voodoo5` on all three rasterisers. The test now asserts that the driver set the second chip up, and reports the interleaving state (off). Times and differences are as before: CPU 163 s; compute 91 s, 61 pixels differ, at most 9 levels; render 89 s, all within 24 levels (at most 25). `quake2_draws_through_the_voodoo4` is unchanged on compute and render.

**Not verified / not done:**
- **Interleaving driven by a guest.** No program was found that turns it on, so "both chips draw Quake II" is not shown: the game's frames come from the master alone. The SLI paths are exercised by the unit tests only, written from Glide's source.
- The order of the SLI line count and the Y flip on real hardware. Glide's own comments doubt it ("the winsim seems to perform the yorigin subtraction BEFORE the SLI munging"); the model follows the Napalm spec as Glide reads it.
- `fastfillCMD` with a partial clip rectangle and the Y origin at the bottom, with interleaving on (the model treats its lines as a triangle's).
- Whether `chipMask` gates packet 5 on the chip (Glide sets it to all chips around texture downloads, so either reading runs Glide the same).
- `cfgSliLfbCtrl`: host reads and writes of an interleaved buffer through the frame buffer window are not interleaved. Snooped writes land at the same address on both chips.
- The slave's command bit gating of its windows, `cfgInitEnable`'s base-address write enable, and `cfgVideoCtrl0`'s other bits: kept, not acted on.
- T-buffer antialiasing (`aaCtrl`, the secondary buffers, `cfgAALfbCtrl`, `cfgAADepthBufferAperture`): not implemented. With it, Glide uses the two chips for two samples instead of two bands.
- The four-chip Voodoo5 6000: not modelled (`sliCtrl`'s chip count is decoded for any power of two; the card has one slave).
- What the second 32 MB of the master's frame buffer window is on the real chip (the model wraps it to the master's memory; MacVoodoo's 2D FIFO words go there).

## 2026-12-08 (later): save states

`Sawtooth::save_state` and `load_state` (`ppc-g4/src/lib.rs`), after the Beige G3's: eight bytes of magic (`G4SAWTH1`: seven of machine, one of format, `mac_core::state::strip_magic` names both in its refusals), a checksum of the ROM, then postcard of the processor, the bus, the reset and frame counts, the NAT's next pump, the flash's NVRAM blocks and the hard disk images.

**In a state.**
- The 7400 (`ppc_core::Cpu`, already serializable for the G3): the general, floating-point and AltiVec registers (`vr`, `vscr`, `vrsave`), the SPRs, BATs and segment registers, the time base and decrementer. Not the translation caches, the instruction cache or the JIT's code: a loaded processor starts with them empty (`flush_tlb`; `run` declares the instruction cache again).
- RAM; UniNorth's registers and I2C cell; the three bridges with their functions and the slots; KeyLargo (the VIA, the PMU with its PRAM and clock, the OpenPIC, the Screamer and its DBDMA channels, the ATA cells and their drives, the serial cell, the timer, the GPIOs); both OHCI controllers with their devices; the GMAC; the flash's command state.
- The AGP Rage 128 with its 16 MB (`Rage128::vram` was skipped until now: the G3 never saved one in a state it could load, see below) and a blit from host data that is under way (`host_blit`, skipped before).
- The cards in the slots: a USB card, a 53C875 with its targets' disks, a Rage 128 card with its memory, a Voodoo2 with its three colour buffers, depth buffer and both TMUs' texture memory, a Voodoo4 or Voodoo5 with each chip's 32 MB, 3D engine, FIFO and registers.
- The flash's NVRAM blocks (`nvram_image`), since the ROM itself is not in the state. The checksum that ties a state to its ROM leaves those blocks out (`rom_sum`, `Flash::covers`): Open Firmware and the Mac OS write them as they run.
- Hard disk images held in memory.

**Not in a state.** The ROM; CD images (the discs in the drives stay; a drive that held one then and is empty now stays empty); disks in sparse image files (their sectors are in the file, so a state loaded after the guest wrote more to such a disk finds the disk as it is now, not as it was); the NAT's connections; diagnostics (logs, counters marked `serde(skip)`); a 3dfx card's rasteriser.

**The 3dfx cards' GPU rasterisers.** A GPU rasteriser holds its own copy of the card's memory (a Voodoo2's buffers and textures; a VSA-100's whole 32 MB per chip, `VsaMirror`), and what it drew is brought down only when something reads it.
- Before saving, `Sawtooth::sync_rasterisers` (`PciSlots::sync_rasterisers`: `Voodoo2::sync_raster`, `Vsa100::sync_raster` for both chips) brings everything down, so the state holds the picture as drawn. `save_state` takes `&self` and does not do it itself: the desktop calls both.
- A loaded card has no rasteriser. `load_state` calls `PciSlots::adopt_rasterisers` with the slots being replaced: each loaded card gets a new rasteriser of the kind the card in its slot had, created from the loaded memory (`set_vsa_raster` uploads the whole of it and the palettes; a Voodoo2 marks its four buffers, both textures and both palettes dirty). The old card's rasteriser, with whatever it held, is dropped with the old machine. Nothing of the GPU's old copy can reach the loaded card.

**Faults found on the way** (all in what the G3 already saved):
- `Vsa100::mem` and its engine were `serde(skip)`: a state with a Voodoo4/5 in a slot loaded a card with no memory at all (every address is taken modulo its length, zero). `Rage128::vram` on a Rage 128 card likewise came back blank, and a Voodoo2 came back with blank buffers and no textures, so a game resumed with white or black surfaces until it loaded a level. All are saved now.
- The second chip and `chipMask` (this morning) had already changed the layout of a state with a VSA-100 without a format change. The G3's format is now 9 (see [ppc-g3.md](ppc-g3.md)).

**Tests.**
- `ppc_g4::tests::a_state_brings_back_the_processor_ram_devices_cards_and_disks` (no ROM needed): AltiVec registers, VSCR, VRSAVE, FPRs, SPRGs, a BAT, the time base, RAM, PRAM, the NVRAM blocks, the AGP Rage 128's memory, a Voodoo5's two memories (64 MB), a Rage 128 card's, a SCSI card's disk and the ATA disk; the state saved again is the same bytes; loaded into a second machine, the two stay in step.
- `a_state_of_another_machine_or_rom_or_a_damaged_one_is_refused`: empty, a G3's, another format, cut short, another ROM; the machine is unchanged after each; other NVRAM contents do not refuse a state.
- `vsa100::tests::a_loaded_state_brings_back_both_chips_memory_and_the_gpus_copy` (CPU, compute, render): a Voodoo5 drawing with both chips interleaved is saved, draws on, and is replaced by the state's card: it shows the saved picture, draws on to exactly what the first card drew, and saves to the same bytes.
- `voodoo2::tests::a_loaded_state_brings_back_the_buffers_and_the_texture_memory` (the same three).
- Release, `mac_os_9_2_2_starts_from_the_cd_to_the_finder_with_usb_input`: with a Finder window open, a state is saved, the window closed, the state loaded: the saved picture is back, the state saves to the same bytes, and closing the window again gives the same picture, time base and AltiVec registers as the first time.
- Release, `quake2_draws_through_the_voodoo5` (and `voodoo4`), `resumes_from_a_state`: with the demo under way a state is saved, the game runs 500 M instructions, the state is loaded and the game runs the same 500 M again. Both runs end on the same picture, pixel for pixel, with the same counts (1,670,006 triangles, 756 swaps), on the CPU (185 s for the whole test), compute (100 s) and render (97 s), each with the rasteriser it had before the load.

**Not verified.**
- Save State, Load State, F5 and F9 in the app's window on a G4 (the desktop's test goes through `G4Machine`, not the event loop), and a state loaded with a 3dfx card on a GPU backend in the app's window.
- A state taken while the Mac OS is in the middle of a network transfer (the NAT's connections are not saved; the guest's side of them is).
- A state with a sparse disk whose file changed since: by design the disk is the file's, and the guest's caches may then disagree with it.
- A state of several hundred megabytes is written uncompressed (RAM, the cards' memory and the disk images as they are).

## 2026-12-08 (night): the VSA-100's GPU copy is read back far less; the render backend keeps its targets

**Report** (the app, Quake II on the Voodoo4, `agp_video = false`): the status bar says 60 fps at 100% (the Mac's own frames) while the game's frame rate is visibly lower on `render` than on `compute`; the suspicion was that `render` copies its targets back into the card's memory for every batch.

**What was found.** Two things, the second the larger:
- `render` did unpack the run's rectangle of both buffers into its targets and pack it back for every run it sent, and a run is sent whenever the host changes any byte of the card's memory between two triangles: 19,934 runs in the Quake II test (20 rounds, 700 swaps), so 19,934 unpacks and 19,934 packs, most of them of the whole 640x480.
- Behind that, on both GPU backends: MacVoodoo's renderer loads its textures (and Quake II its lightmaps, several times a frame) with the **2D engine's host blits**, and `Vsa100::run_2d` and `host_data` began with `pull_for_2d`, which brings up *everything* the GPU drew. So each texture load waited for the GPU and read the drawn pages of the colour and depth buffers back to the host, for nothing: the blit goes into texture memory.

**Changed.**
- `Vsa100::pull_2d` (`vsa100.rs`): a 2D command brings up only the bytes it reads or writes: the destination rectangle's span (`Dst::span`, before clipping), and for a screen-to-screen copy the source's (bits when it is a bit a pixel). `pull_for_2d` remains for `sync_raster` and the tests.
- `VsaGpu` on render (`voodoo2/vsa_gpu.rs`: `Live`, `Step`, `plan`, `submit`, `resolve`, `covers`): the targets stay ahead of the memory from one run to the next while the runs draw into the same pair of buffers. A run inside the rectangle the targets hold draws at once; a run reaching outside it writes the targets back and unpacks the larger rectangle. The targets are written back (`vsa_pack`) only:
  - when the buffers change (another address, stride or format: a draw into the front buffer, a texture buffer);
  - before a fill (`vsa_fill` writes the memory), after which the targets are no longer kept;
  - before the host's copy of bytes under the rectangle goes up (a linear frame buffer write, a 2D command there): written back, then dropped, so the host's pixels win;
  - before a download of bytes under the rectangle (the picture shown, a host read, a save state); a download of other memory leaves them alone.
  With scan-line interleaving on (a Voodoo5 driven that way) nothing is kept: each run is unpacked and packed as before.
- A swap still only sends what is queued. The picture shown is another buffer than the one being drawn, and its pull writes the targets back when they cover it.
- The mirror and the trait gained `copies()` (rectangles unpacked, packed, runs drawn; `Voodoo2::raster_copies`), which the Quake II test reports.

**The trade-off that remains.** What needs the memory current still forces a write-back, and has to:
- a texture sampled from the buffers being drawn is read from the memory, so it sees them as of the last write-back, not the triangles since. The CPU and compute see every earlier triangle. No program on the test disks does this (drawing into a buffer while texturing from it); a texture buffer drawn first and sampled afterwards is written back when the target changes. **Not handled, not verified.**
- between write-backs the colour is at 8 bits a channel and is narrowed to the buffer's format once, where it used to be narrowed at the end of every run; depth is the chip's integer throughout (`depth_unit`). Blended surfaces therefore differ from the CPU's a little differently than before, within the same bounds (below).

**Verified (2026-12-08, Windows, AMD Radeon RX 7900 XT, Vulkan).**
- `vsa100::tests::the_render_backend_copies_its_targets_back_only_when_needed` (skips without a GPU): four triangles with a host write and a 2D fill elsewhere in memory before each: one unpack, no pack until a pixel is read; every point read then equals the CPU card's, colour and depth. A host write of two pixels inside the rectangle, and a 2D fill there, are kept, with the triangles before and after them.
- `the_gpu_rasterisers_draw_what_the_cpu_draws` (twelve scenes, both backends) and the other device tests pass on the CPU, compute and render (`VOODOO2_RASTER`), the 2D engine's included.
- `quake2_draws_through_the_voodoo4` with `VOODOO2_RASTER=render`: 19,934 runs, **2,462 unpacks and 2,461 packs** (about 3.5 a swap; each was 19,934 before). Against the CPU at round 10: 67.4% of pixels differ, 62.7% within 8 levels, all within 24, at most 17 (before: 83%, 62%, all within 24, at most 17). The state resume still ends on the same picture. With `=compute`: 44 pixels differ, at most 9, as before.
- The test's wall time is the PowerPC's: 90 s on either backend (render 100 s before). It does not measure the game's frame rate.

**Not verified.**
- The game's frame rate in the app's window, on either backend: the gain there is expected (no GPU round trip for each texture load on both backends; a tenth of the copies on render) but was not measured.
- Other titles, and anything that writes the linear frame buffer while drawing: each such write still costs a write-back and an unpack of the rectangle.
- "no GPU adapter" came up now and then when several GPU test programs ran at once or right after one another (Vulkan would not load); the same test run again found the adapter. The tests skip then, they do not fail.

## 2026-12-08 (last): where Quake II's time goes; devices every 10 microseconds while the PMU is idle

**The question** (from a live run on `7a68b54`): Quake II's `demo1.dm2` gives the same 11.3 frames a second on the `compute` and `render` rasterisers, at 1x (100 MIPS, 66-77 % of a host core) and Unthrottled (127 %). The frame rate is the guest's at 100 MIPS; it only rises when the desktop can raise the instruction rate, in steps of 50 (`set_mips`), and the step to 150 needs the machine to manage about 187 MIPS (80 % of a frame at 150).

**Measured first** (`Q2_BENCH=1` on `tests/voodoo.rs`'s Quake II test prints each 500 M round's host time and the JIT's counters; a sampling profile in WSL from a state saved as the demo starts, the card's samples set aside since the software rasteriser is all there is there):
- The demo ran at 123-129 MIPS with the card on `compute` (3.9-4.1 s a round); the Finder before it at 222-266.
- **Block chaining was already there and working** ([ppc-core.md](ppc-core.md), "Links through a table"): of 4.17 M returns from compiled code to Rust a round, 3.99 M were the end of a device slice. Unlinked links, stale blocks and indirect misses were each under 100,000.
- The processor's side of the profile: compiled code 49 %, the dispatcher (`run_jit`) 8.5 %, and the rest spread thinly: the device update itself, the instructions interpreted at each slice's end (37 M a round, about nine a slice), and the interpreter's path for stores the JIT cannot do inline. Glide writes the card's command FIFO with `stfs` and `stvx`: about 18 M stores a round, every one through the interpreter and then past every built-in device's window (`keylargo_base`, the Rage 128's, both USB controllers', the GMAC's, each a configuration-register lookup) before the slot cards were asked.
- So the cost was the 125-instruction slice, 4 M times a round, not the links.

**What changed.**
- *Slices* (`Sawtooth::run`, `Sawtooth::slice`, `Pmu::busy`): the devices are brought up to date every 10 device cycles only while a byte moves between the Mac and the PMU (TREQ held, or TACK not yet released: the handshake's 16 cycles are the only timing here that needs it), and every 80 cycles otherwise: 1,000 instructions at 100 MIPS in place of 125. The choice is a function of the devices' saved state, so a machine resumed from a state takes the same steps (`resumes_from_a_state` still gets the same triangles and pixels). The first byte of a PMU packet can wait up to 80 cycles for its acknowledge; the rest of the packet runs as before.
- *The interrupt line* (`ppc_core::Bus::external_interrupt`, `G4Bus`: the OpenPIC's output now): the processor's line is set at each device update, so it could stay up for the rest of a slice after the guest had acknowledged the interrupt, and the interrupt was then taken again as soon as interrupts were enabled (the OpenPIC answers such an acknowledge with its spurious vector). That was already possible within 125 instructions; with 1,000 it would have been common. The processor now asks the bus as it is about to take an external interrupt and drops the line when the controller no longer asserts it. An interrupt a device raises is still seen at the next update: up to 10 microseconds late, 1.25 before. The G3 keeps the default (the line as its machine set it).
- *Slot cards first when they were last* (`G4Bus::slot_window`, `mac_devices::pci::Window`, `PciSlots::window`/`read_in`/`write_in`): the window the last slot access fell in is remembered and tried first; forgotten at any configuration write through a bridge and at the start of each `run`.

**Measured after** (the same test and host, one run each; rounds of 500 M instructions):

| | Before (`2e315c8`) | Long slices | And the other two |
|---|---|---|---|
| Quake II demo, card on `compute` | 3.89-4.08 s, 123-129 MIPS | 2.73-3.05 s, 164-183 | 2.56-2.85 s, 175-195 |
| The Finder, last round before the game | 1.97 s, 254 MIPS | 1.31 s, 383 | 1.42 s, 352 |
| Returns to Rust at a slice's end, a round | 3.99 M | 0.50 M | 0.50 M |
| Instructions interpreted at slice ends | 37 M | 4.7 M | 4.7 M |
| Runs of compiled code entered | 4.17 M | 0.69 M | 0.69 M |

In the WSL profile (software rasteriser, 1,500 M instructions of the demo) the processor's side went from 2,540 samples to 1,562, and compiled code is now 63 % of it.

**Checked.** Every `ppc-core`, `ppc-g3` and `ppc-g4` test in release, none skipped: the boots from CD and hard disk, `mac_os_starts_from_a_disk_on_a_pci_scsi_card`, the state tests, Quake II on the Voodoo2, Voodoo4 and Voodoo5 with the resume from a state. `examples/jitcheck`: compiled and interpreted machines identical (processor and RAM) for 2,500 M instructions from the Mac OS 9.2.2 CD. New unit tests: `the_devices_are_stepped_finely_only_while_the_pmu_talks`, `a_slot_cards_window_is_remembered_until_a_configuration_write`, `the_interrupt_line_is_asked_of_the_openpic_when_the_interrupt_is_taken`, and in `ppc-core` `an_external_interrupt_whose_line_went_away_is_not_taken` (interpreted and compiled).

**Not done, and why.**
- *Patched direct jumps between blocks*: a link is two loads and an indirect jump through the table, and a block's entry three compares; with blocks of five or six instructions that is a few per cent of the compiled code's time at most, and patching needs memory written while executable or two protection changes a link (measured at 5 µs, see ppc-core.md).
- *Guest registers in host registers across instructions*: what would make the compiled half faster; a redesign of `emit.rs`, not a low-risk change.
- *A lean path for FIFO stores* (`stfs`, `stvx` to a device straight from compiled code): they still go through the interpreter, about a sixth of the processor's side in the profile after the changes. (The device's side of those stores was trimmed later the same day, the next section; the processor's side after that, the last section. The `stvx` named here was a misreading: see there.)
- ~~*The G3*: its slices are unchanged (Cuda's byte timing and its interrupt pulses need them).~~ Done the same day: the G3 takes the long step unless a device is in a timed exchange, asks Heathrow for the line and remembers slot windows ([ppc-g3.md](ppc-g3.md), the last section).

**Not verified.**
- The desktop app: whether the pacing now reaches 150 MIPS in the game (the headless demo's 175-195 MIPS is around the 187 it needs, so it may hold 150 in lighter scenes only), the frame rate there, the host's share at 100 MIPS.
- Other guests' feel with interrupts up to 10 microseconds late (the tests boot Mac OS 9.2.2 from CD, hard disk and the SCSI card, play the alert sound, switch modes and run Quake II; nothing else was tried).
- The compiled-against-interpreted comparison was run on the CD start-up only, not in the game.

## 2026-12-08 (last, later): what a FIFO store costs on the card's side

Quake II on the Voodoo4 makes about 18.7 M stores a round of 500 M instructions into the card (`Q2_BENCH=1`), nearly all of them words of Glide's command FIFO written through the frame-buffer window (window 1) by hole counting, and about 0.9 M packets come of them.

**Measured first** (timers around three layers, their own cost taken off; `compute` rasteriser, a round of 2.25 s):

| Layer | A round |
|---|---|
| The bus to the card (`G4Bus::dev_write` to `PciCard::write`) | about 0.14 s (7 ns a store) |
| The card for each word (`Vsa100::write`, `mem_write`, `fifo_area_write`, `run_cmd_fifo` finding the packet incomplete) | about 0.22 s (12 ns) |
| Running the packets (triangle setup, register writes, handing work to the rasteriser) | about 0.30 s |

So the card's side of the stores is a little over a quarter of a round on a GPU rasteriser, and less than half of that was per-word overhead. On the CPU rasteriser a round is 8 to 21 s of drawing and none of this shows.

**Changed** (no behaviour changed; every count below is the same as before):

- `PciSlots::write_at`: an aligned word goes to the card as `v.swap_bytes()` with a full mask, without the byte loop.
- `Vsa100::mem_word`: a word wholly inside the memory is one read (it was four, each with a remainder).
- `Vsa100::mem_write`: no division to wrap the address when the memory's size is a power of two (`in_mem`); a full mask is not swizzled; a whole word is one copy.
- `Vsa100::fifo_area_write`: `run_cmd_fifo` remembers the packet it stopped at for want of words (`fifo_wait`: where its header is, the header, the words it needs). A later word that still leaves it short is only counted (pending, `cmdAMax`, the depth register), provided the header still reads the same: the header is read again each time, so nothing has to be assumed about what else writes the card's memory. Any write to the FIFOs' registers forgets it.
- `Vsa100::run_cmd_fifo` and `Voodoo2::run_fifo`: a packet's words go into a buffer kept from one packet to the next (`packet_words`); a packet 3 no longer copies them a second time. The Voodoo2's FIFO index is wrapped without a division.

Command order, the 2D and 3D engines' synchronisation and the GPU mirrors' dirty pages are untouched: `mem_write` still pulls and marks exactly as before, and the remembered packet only replaces a read that came to "not yet".

**Result.** Quake II's demo on `compute`, headless: 217-227 MIPS before, 230-243 after on a quiet host (2.25 s a round to about 2.12); with the old and new test binaries run alternately later, on a slower and noisier host, 2.54-2.82 s against 2.46-2.53. About 4 to 6 %. The per-word part is mostly gone; what remains on the card's side is the packets themselves.

**Checked.**
- Quake II on the Voodoo4 on `cpu`, `compute` and `render`, 16 rounds each: the same figures as before the change on all three (192,992,483 writes, 9,379,806 packets, 1,565,650 triangles, 708 swaps; 576,075,224 pixels on the CPU), and the test's comparison of round 11's picture with the CPU's passes (compute: 19 pixels of 307,200 apart, at most 9 levels; render: all within 24 levels, at most 17). Round 11's picture from the test binary built before the change and from the one after it is the same file byte for byte, on the CPU and on `compute` (render was not compared this way).
- `cargo test --release -p mac-devices --features gpu` with `VOODOO2_RASTER` unset, `compute` and `render`: 288 passed each, none skipped.
- New test `vsa100::tests::a_waiting_packet_is_read_again_when_its_header_or_the_fifo_changes`.

**Where the rest of a store's time is.** On the processor's side: Glide writes the FIFO with `stfs` and `stvx`, which compiled code hands to the interpreter one instruction at a time (per round: about 9 M floating-point loads and stores and 7 M AltiVec instructions interpreted, against 0.5 M slice ends). Compiling those stores is work in `ppc-core`'s JIT and was not done here. (Done the same day, and this reading corrected: the next section.)

**Not verified.**
- The desktop app's frame rate.
- The Voodoo2's and Voodoo5's Quake II runs were not timed before and after (their tests pass in the full run); the Voodoo5's second chip takes the same path per chip.
- A FIFO in a card memory whose size is not a power of two (the cards have 32 MB a chip; the division is kept for it).

## 2026-12-08 (last, last): stores to the card from compiled code

The section above left the processor's side of a FIFO store as "`stfs` and `stvx` interpreted one at a time". Looked at by instruction, that was half right ([ppc-core.md](ppc-core.md), "Stores to devices from compiled code", has the detail):
- Both were compiled already, for RAM. The `stfs` went to the interpreter because the FIFO is a device, as every store to a device did.
- The 7 M AltiVec instructions a round were not stores: `vmsumshs`, `vsumsws`, `vpkswss`, `vsraw` and others, with 1.1 M `fsel`. Glide's FIFO words in Quake II are `stfs` (9.2 M a round) with few integer stores beside them; `stvx` did not show among the thirty most frequent interpreted instructions (under 60,000 a round, if any).

**Changed, all in `ppc-core`:** compiled code hands a store outside RAM to the bus itself when the translation cache has its page (`Cpu::jit_device_store`; the same `write32` on `G4Bus`, in the same order, as the interpreter made); `fsel`, `vmsumshs`, `vsumsws`, `vsum2sws`, `vpkswss`, the word shifts, `vsldoi` and the floating compares are compiled, the saturating ones for the case in which nothing saturates. Nothing in `ppc-g4` or `mac-devices` changed.

**Measured** (`Q2_BENCH=1`, the Voodoo4 on `compute`, rounds 10 to 15, old and new binaries alternately, twice each): 230-240 MIPS before, 262-280 after, a round of 500 M instructions in 1.79-1.91 s against 2.08-2.17 s. With the stores alone, 248-266. `device stores` 9.6 M a round; `fp-load-store` and `indexed-load-store` under 0.1 M (9.2 M and 0.9 M), `altivec` 1.7 M (6.9 M), `fp-arithmetic` 0.17 M (2.3 M). The card saw the same 188,688,367 FIFO writes, the same packets by type, 1,565,650 triangles and 708 swaps, and the state saved mid-demo replays to the same counts.

**Checked.** (Corrected: the `jitcheck` run first reported here was the G3's program, which builds to the same file name; the Sawtooth's was run with the next section's code and is reported there.)

**Not verified.** The desktop app's frame rate. The Voodoo2 and Voodoo5 runs were not timed. Loads from devices still went through the interpreter (status reads, the idle desktop's polling); done in the next section.

## 2026-12-08 (evening): loads from devices and the rest of the hot instructions, compiled

All in `ppc-core` again ([ppc-core.md](ppc-core.md), "Loads from devices"): compiled code asks the bus itself for a load outside RAM (`Cpu::jit_device_load`: the same `read8`/`read16`/`read32` on `G4Bus`, in the same order); `lmw` and `stmw` are inline for RAM; `vcmpbfp`, the record forms of the compiled compares, `vrefp`, `vrsqrtefp`, `mfvscr`, `mtvscr` and the element stores are compiled.

**Measured** (`Q2_BENCH=1`, the Voodoo4 on `compute`, four alternating pairs of the old and the new test binary on a host about a tenth slower than in the morning): the 16 rounds together 28.7-29.8 s before and 27.4-28.7 s after, about 4 %; 233-250 MIPS against 244-267 in rounds 10 to 15 of a quiet pair. Per round, interpreted `altivec` 1.7 M to 0.2 M and `lmw-stmw-string` 0.84 M to under 0.1 M. The demo itself hardly reads the card (`device loads` under 0.1 M a round). The rest of the test, from power-on to the demo and the replay from the saved state, went from about 41 s to 30 s; not broken down. Same FIFO writes (188,688,367), packets, triangles (1,565,650) and swaps (708) on `cpu`, `compute` and `render`, and 576,075,224 pixels on the CPU.

**Checked.** `jitcheck` (this crate's, from the Mac OS 9.2.2 CD): the compiled and the interpreted Sawtooth identical, processor and RAM, for 3,000 M instructions. Every device register read and write of the start-up takes the new paths in one of them and the interpreter in the other.

**Not verified.** The desktop app's frame rate; the Voodoo2 and Voodoo5 runs untimed.

## 2026-12-08 (night): the end of a slice runs compiled

In `ppc-core` ([ppc-core.md](ppc-core.md), "The end of a slice, compiled"): a block is entered with any budget, and a second copy of it with a test before each instruction runs when the slice ends inside it, so Rust no longer interprets the last instructions of each slice (4.7 M of a 500 M round of Quake II, now 8,000). `vcfux`, `vcfsx`, `mffs`, `mtfsf`, `mtfsb0` and `mtfsb1` are compiled.

**Measured** (`Q2_BENCH=1`, the Voodoo4 on `compute`, three alternating pairs): the demo's rounds are not measurably faster (rounds 10 to 15, median 1.75-1.87 s before, 1.77-1.81 s after); the whole test went from 59-60 s to 52.2-52.6 s, the gain being outside the rounds (the start-up and the replay; not broken down, but slices are 10 cycles during PMU handshakes). The card's counts (triangles, swaps, FIFO writes, packets) are unchanged on `cpu`, `compute` and `render`.

**Checked.** `jitcheck` (this crate's, from the Mac OS 9.2.2 CD): identical for 3,000 M instructions.

**Not done.** Host register allocation in the JIT (see the section in ppc-core.md for why). **Not verified.** The desktop app's frame rate.

## 2026-12-08 (late): the Anubus Virtual Display in a slot

A display card of the emulator's own (`anubus-gfx`) goes in a PCI slot; everything about it is in [anubus-display.md](anubus-display.md). What it showed about the G4 and Mac OS 9.2.2:

- **Open Firmware 3.x takes a node from FCode that only sets properties.** `device-name`, `device-type`, `reg` and `driver,AAPL,MacOS,PowerPC` are enough for the Mac OS to load and open a display driver; no display methods are needed (Open Firmware then draws nothing there).
- **The Mac OS runs without the AGP Rage 128 on a card that has no Open Firmware console.** With the card alone the system starts to the Finder at 1920x1080; nothing is shown until the driver opens.
- **The pointer belongs to the main screen's blanking tasks.** A display driver that never calls `VSLDoInterruptService` works as a second monitor, but as the main screen the pointer stays at (15, 15).
- **A display the Mac OS has no settings for is switched to the driver's `kModeDefault` mode** right after it is opened.
- **`ioCommandKind`** is 1 (synchronous), 2 (asynchronous) or 4 (immediate); calling `IOCommandIsComplete` for an immediate `kInitializeCommand` makes the Mac OS finalize the driver at once.
- **PCI memory is mapped one to one** for a driver: the frame buffer's bus address from BAR 0 is the base address QuickDraw draws at.

Tests: `crates/ppc-g4/tests/anubus.rs` (three boots from a disk made of the installed system's System Folder; `G4_SHOTS=dir` saves the screens).

## 2026-12-10: the OpenPIC for a driver that follows the specification (Mac OS X audit)

Part of the audit in [ppc-core.md](ppc-core.md) (its last section). **No Mac OS X was started** (no disc among the fixtures); this is the controller read against OpenPIC and against what a driver written to it does, with a unit test.

- *The processor's own registers.* Task priority, interrupt acknowledge and end of interrupt answered only at `0x20080`, `0x200A0`, `0x200B0` (processor 0 by number). OpenPIC also gives the processor that asks its own registers at `0x80`, `0xA0`, `0xB0`; those now reach the same three.
- *Reset state.* The vector/priority words of the four interprocessor interrupts (`0x10A0`-`0x10D0`) and the four timers (`0x1120`, `0x1160`, `0x11A0`, `0x11E0`) read masked (`0x8000_0000`) until written, like the sources'; a reset through the global configuration register now also forgets every other stored register. Neither kind is ever delivered: one processor, and the timers do not count.
- *Found right:* the feature word (64 sources, one processor, version 2), the reset bit reading back clear at once, a masked source never delivered and an acknowledge then giving the spurious vector without putting anything in service, the activity bit, delivery strictly above the task priority and above the source in service, an end of interrupt with nothing in service doing nothing, and a source masked by its handler, ended, and unmasked after its line dropped not being delivered twice.

Test: `the_openpic_resets_masked_and_serves_a_driver_that_masks_while_it_handles`.

**Not verified / open for Mac OS X:** UniNorth's version word (`0xF800_0000`) reads 0, or 7 once the FireWire controller is attached (the last section: Open Firmware chooses by it), where a real Sawtooth's reads its revision (a driver may choose its behaviour by it); KeyLargo's registers beyond the ones the boot ROM, Open Firmware and Mac OS 9 use are plain storage; the PMU raises no interrupt of its own and has no ADB. Whether BootX gets from `\\:tbxi` to the kernel is not known.

## 2026-12-10: the built-in FireWire controller (`firewire@e`), and the device tree Mac OS X reads

**What there is.** `ppc-g4/src/firewire.rs` and `G4Bus::attach_firewire`: UniNorth's FireWire cell, PCI `106B:0018`, class `0C0010` (OHCI-1394), device 14 on the internal bus (`/pci@f4000000`), one 4 KB memory window (Open Firmware puts it at `F5000000`), interrupt pin A, which the bridge's `interrupt-map` (`00007000 ... 00000028 00000001`) makes OpenPIC source `0x28`. Nothing is on its cable. The desktop attaches it always, next to the GMAC; a bare `Sawtooth::new` has neither. The state format became `G4SAWTH3` with it.

Modelled: the identification registers, the set/clear pairs (`HCControl`, the interrupt event and mask registers, `LinkControl`, the request filters, each context's `ContextControl`), a soft reset, the PHY's sixteen registers through `PhyControl`, a bus reset (PHY register 1's IBR, register 5's ISBR), and the two asynchronous transmit contexts. A bus reset ends at once: this node is node 0 and the root, its one self-ID packet goes to the buffer `SelfIDBuffer` names, `SelfIDCount` has the generation and 12 bytes, and `busReset` and `selfIDComplete` are raised. A transmit context that is run takes each packet of its program (`OUTPUT_LAST`, immediate or not, after any `OUTPUT_MORE`), writes the status to the last descriptor and raises `reqTxComplete` or `respTxComplete` as the descriptor's `i` bits ask: `ack_complete` (`0x11`) for a PHY packet or a broadcast, `evt_missing_ack` (`0x03`) for a packet to any node. Nothing is received, the isochronous contexts never run, the cycle timer moves only when read, and `CSRControl`'s compare-and-swap is not done (`csrDone` never reads set).

**Two things about this controller that are not in the OHCI specification**, both needed before Open Firmware would reach its prompt with the controller present:

- *The GUID registers are empty and written once.* There is no serial ROM: Open Firmware reads `GUIDHi` (`0x24`), and when it is 0 writes `000502FF` and `FE` with the low three bytes of the machine's Ethernet address (`FE090807` here) to `0x24` and `0x28`. Later writes are ignored, and a soft reset keeps the value. The node's `local-guid` property is that value.
- *Self-ID quadlets are big-endian in memory.* Every other OHCI controller stores them little-endian, and this one's own descriptors and transmit headers are little-endian; Linux has `QUIRK_BE_HEADERS` for it. Written little-endian, the firmware took the node number from the wrong byte, counted nodes that had sent no self-ID, printed `forcing RESET` and reset the bus for ever.

**Open Firmware decides by UniNorth's revision whether the node exists.** The node is not made by the PCI probe's defaults but by the firmware's driver for class `0C0010` (`byte-load-file` in `probe-pci-device`; the driver is FCode with its word names, 16 KB, in the firmware's decompressed image). Read by detokenising it out of the machine's RAM while it ran (`m.bus.ram`, the image around physical `0x25C800`) and with `see` at the prompt:

- At probe time it clears `noByteSwapData`, soft-resets, writes 0 to register `0x880`, sets LPS, and writes the GUID as above. `elegant?` is true for `106B:0018`. Then `bad-node?`: when `uni-n-revision` is below a constant the node is bad; otherwise the PHY is tested by writing 5 and then 2 to its register 7 and reading each back. A bad node gets no `name`, so `finish-device` drops it; the driver soft-resets the controller and clears bit 2 of UniNorth's clock register (`0xF800_0020`: 7 before the probe, 3 after).
- Measured: with the version register reading 0 (as it did) or 3, no node; with 7, `firewire@e`. The constant itself was not decoded: it is above 3 and at most 7. Linux's names for the revisions are 3 = 1.0.7, 7 = 1.0.10, `0x11` = 1.5, `0x24` = 2.0. `attach_firewire` therefore sets the version register to 7 (`UNI_N_REV_FIREWIRE`), and the register no longer takes writes. Without the controller the register reads 0 as before.
- With the node, `probe-fw` opens the driver during start-up to look for a disk in target mode. It sets up the self-ID buffer and the receive contexts, enables the link, resets the bus (PHY register 1 with IBR), waits for `selfIDComplete`, reads the self-IDs, sends the PHY packet `003C0000` through the request context and waits up to 100 ms for `reqTxComplete`, then wants every node up to the highest to have sent a self-ID and, if this node is the highest, the root bit in `NodeID`. When a check fails it prints `forcing RESET`, resets the bus and begins again, with no limit: before the transmit contexts were modelled, and while the self-IDs were little-endian, it never reached its prompt.

**Mac OS 9.2.2 with the controller.** From the installed disk its FireWire driver takes the controller: it writes the configuration ROM header and `BusOptions`, enables the link, resets the bus, sets the request filters, asks for the bus manager's CSR (reads `CSRControl` twice and goes on without `csrDone`), turns on the interrupts (`IntMask` `87EB033F`) and makes itself cycle master. The start-ups from the CD, from the installed disk and from the 53C875 card run as before with it (`mac_os_9_2_2_starts_from_the_cd_to_the_finder_with_usb_input` and `mac_os_9_2_2_fetches_a_page_from_the_host_over_ethernet` now attach it, and the second checks the driver's traces; the three Anubus display boots in `anubus.rs` build the machine with the GMAC and FireWire, as the desktop does).

**The tree as tested** (`open_firmware.rs`, `the_tree_mac_os_x_reads_has_the_model_firewire_the_display_and_chosen`, with the Rage 128 as `524C`, the GMAC, FireWire and an empty CD drive):

- The banner `Apple PowerMac3,1 4.2.8f1 BootROM`; `/` with `model` `PowerMac3,1` and `compatible` `PowerMac3,1`, `MacRISC2`, `MacRISC`, `Power Macintosh`; `/openprom` `model` `OpenFirmware 3`.
- `/pci@f4000000/firewire@e`: `name` `firewire`, `device_type` `ieee1394`, `vendor-id` `106b`, `device-id` `18`, `class-code` `c0010`, `compatible` `pci106b,18`, `assigned-addresses` `82007010 0 f5000000 0 1000`, `local-guid` equal to the controller's registers; the alias `fw`.
- The display: `screen` is `/pci@f0000000/ATY,Rage128k@10`. That name is the firmware's built-in driver's for device ID `524C`. With the default ID `5046` (a Rage 128 Pro) and no card ROM the node is the generic `pci1002,5046@10` and there is no `screen`. A name like `ATY,Rage128Pd` or `ATY,Rage128Ps` comes from the FCode ROM of the real AGP card, which is not among the fixtures, so no such node exists here.
- `/chosen`: `stdin`, `stdout`, `memory`, `mmu`, `cpu`, `nvram`, `pmu`, `bootpath`, `bootargs` (both empty at the prompt), `interrupt-controller`. `/memory` `reg` `0 08000000` for 128 MB. `/options` `boot-device` `hd:,\\:tbxi`.

**A test that was fragile.** `monitors_switches_the_rage_128_between_modes_and_depths` compares `Ticks` (`0x16A`, read with `read_logical`) three seconds apart. That read gives zeros at an instant when the processor is in the nanokernel's own address space (now and then: a few samples in a hundred during start-up), and with the controller attached the start value fell on one: "5241 ticks". `Ticks` itself keeps the same pace with and without the controller (sampled every 100 frames through the start-up). The test's read now tries again a frame later.

**Not verified.** No Mac OS X was started. Nothing was ever plugged in, so no packet was received and no request acknowledged. The compare-and-swap of the bus manager's CSR, the cycle timer's events (`cycle64Seconds`, `cycleLost`) and register `0x880` do nothing. Revision 7 was chosen for the firmware's sake; that Mac OS 9.2.2 behaves the same on it rests on the boot tests alone. Whether a real Sawtooth of the first revisions (UniNorth 1.0.7) shows a `firewire` node was not checked against one: this firmware would not make it.

## 2026-12-10: Mac OS X 10.2 starts its Installer from the CD

The CD is `disks/Apple Mac OS X 10.2.0 (Build 6C115)/disk1.iso` (the first of two). In the desktop it showed the grey screen with the prohibitory sign and the spinner. With `-v` (BootX reads it from the NVRAM variable `boot-args`, not from the `boot` command's arguments) the kernel printed `Still waiting for root device` for ever, after `From path: "/pci@f2000000/mac-io@17/ata-3@20000/disk@0:9,\mach_kernel"` and its `IOPathMatch` on `ata-3@20000/@0:9`. The prohibitory sign is that wait as it looks without `-v`: BootX had loaded the kernel. Two causes, both fixed:

**The ATA cell's interrupt register at `+0x300`.** The kernel's KeyLargo ATA driver (`.../KeyLargo/ata-3@20000/KeyLargoATA`) sent IDENTIFY PACKET DEVICE (`A1`), took the drive's interrupt (OpenPIC `0x14`), read `+0x300`, then the status (`58`, data ready), and never read the data: it waited for the command's time-out, reset the bus and tried again, so no ATAPI device was published. `+0x300` read as the timing register's value. It is now an interrupt register, read as a little-endian word: bit 30 the drive's interrupt line as the cell passes it on, bit 31 the DMA channel's pulse (the bits Linux's `ide-pmac` gives `IDE_INTR_REG` on Apple's later cells). With it the driver reads the IDENTIFY data and the drive appears. Writes to `+0x300` (and to anything from `+0x210` up) are ignored; they used to overwrite the timing register. Not known: whether a real KeyLargo cell's register has more bits, whether writing it clears anything, and whether the 10.2 driver depends on bit 31 (not seen to). Whether Mac OS 9.2.2 or Open Firmware read it was not checked; their boot tests pass with it.

**`dcba`.** Then the kernel found `Mac_OS_X@9` (`BSD root: disk0s0s9`), mounted devfs, and printed nothing more. The processor was in `trap()` calling `sprintf` over and over: that is where XNU writes the init task's failure into `init_task_failure_data` (`0x30AC00` in this kernel), and it read `Exception Code = 0x2` (`EXC_BAD_INSTRUCTION`), subcode `0x9007518C`: `dcba r0,r12` in libSystem's `_bcopy_initialize`. The core now treats `dcba` as a no-op ([ppc-core.md](ppc-core.md), the audit's list).

Then the Installer starts: the Apple logo and spinner without `-v`, then the "Select Language" window at 1280x1024 on the Rage 128 (`524C`) with the Installer's menu bar, after about 7.75 billion instructions at 256 MB. The kernel idles there (`machine_idle`). `tests/mac_os_x.rs` boots it with Open Firmware's default boot (no key held, the CD the only disk) and checks the screen's colours and that `init` wrote no failure.

How it was found, for next time: `of_prompt` with `RAGE=524C CD=...` and `ACT` typing at the prompt on the screen (`t:setenv boot-args -v\r`, then `t:boot cd:,\\:tbxi\r`, with each backslash doubled again for the shell); `io`/`iodump` for the ATA accesses; the new `bt:N`, which samples the processor with the return addresses along r1's back chain; `mach_kernel` and `libSystem.B.dylib` copied off the CD with `mac-core`'s `hfs` example (`export IMAGE DEST mach_kernel`), and their Mach-O symbol tables read for names.

Seen on the way and left alone: `Warning: AppleMacIO self test fails` (the driver's DBDMA self-test at start-up; the boot goes on); `SAM Multimedia: READ or WRITE failed, ASC = 0x24`, and MODE SENSE (6) for page `0x1A` (power conditions) refused with ILLEGAL REQUEST, invalid field in CDB; `WARNING: preposterous time in Real Time Clock` (the clock starts at 1904).

**Not verified.** Nothing past the language window: no click on Continue, no install onto a disk, the second CD, or Mac OS X started from a hard disk. The desktop app was not run with the CD after the fixes, only the headless runner and the test.

## 2026-12-10 (later): installing Mac OS X 10.2, and the restart that lost the disks

The install was done in the desktop (`G4_OSX_8GB`: 512 MB, an 8 GB sparse image `disks/G4_OSX_8GB_ID0.hda` on `ata-4` as `hd`, the 10.2 CD on `ata-3`). Disk Utility erased the disk as `OS_X`. The Installer then refused it (`NSGenericException: Couldn't prepare volume for installation`), and its check said `Volume Header needs minor repair`, then `Volume Bit Map needs minor repair` and a free-block count of 2093821 against 2094077. Repair Disk, run several times, cleared them and the install went on. After the Installer's restart the machine showed the question-mark folder, and the CD drive looked empty.

**The question mark: `Sawtooth::reset` dropped the ATA drives.** The reset, run by the PMU's reset command (a restart the Mac OS asks for) and by the desktop's Reset, builds a new `G4Bus`. It carried over the video card, the GMAC, FireWire, the PCI cards and the USB devices, but not KeyLargo's three ATA cells. So after any restart there was no hard disk and no CD drive: Open Firmware found nothing to start, whatever `boot-device` said. (The G3's reset keeps its channels in place and was not affected.) The drives now move to the new cells, through `Drive::power_on`: the medium, the `dirty` flag and the counters stay, while the sense data, a pending unit attention, the removal lock and the SET FEATURES and SET MULTIPLE modes are forgotten. The cells' `verify_writes` stays too. Test: `tests.rs`, `a_reset_keeps_the_ata_drives_and_their_media`.

The installed disk itself was sound. From a copy, with a fresh NVRAM (`boot-device` `hd:,\\:tbxi`) or with the desktop's own saved NVRAM (`pram/nvram-g4sawtooth.bin`, where the Installer's `bless` had written `boot-device=mac-io/ata-4@1f000/@0:2,\\:tbxi`), Open Firmware lists `hd:2,\System\Library\CoreServices` (BootX, 153,778 bytes) and starts Mac OS X from it: the Apple logo, the spinner, then the blue screen. With `of_prompt`: `HD=copy NVRAMFILE=copy-of-nvram CD=none NOWAIT=1500` (`CD=none` is new: the drive with no disc). The volume: an HFS wrapper around HFS Plus (`H+` version 4, 4 KB blocks, 2,096,959 of them, 81,097 catalog entries, cleanly unmounted, blessed folder 3500). The allocation bitmap counts 1,801,821 free blocks, the header's count. The `APL,OSXPanic` NVRAM partition is empty.

**The write path, checked.** The errors after the erase suggested lost or misplaced writes. Read against the code, the ATA side decodes as it should: count 0 is 256 sectors (65,536 in 48-bit commands), the 48-bit registers keep their previous values for the high bytes, PIO, WRITE MULTIPLE and DMA writes store once the command's last byte arrives, and a DBDMA program started before the command (as Mac OS X's driver does it) waits for the drive and does not finish its descriptor empty. `SparseImage::write_at` writes the chunk table entry before the data, and reads go through the same handle. A cloned `Drive` with a sparse backing would be a second handle with its own copy of the chunk table: two of them writing would hand out the same new slot. Nothing clones a drive outside a test. Two tests in `ata.rs` now drive the G4 cell as the guest does (task file, DBDMA program in RAM, the drive's busy time and interrupt): 300 random writes each, by PIO, WRITE MULTIPLE and DMA, 28- and 48-bit, counts up to 300 sectors (count 0 included), descriptors cut at random sizes, clustered so that they overlap and cross 1 MB chunks, the 2^24 and 2^28 sector marks and the end of the disk. Each write is read back by PIO or DMA against a copy, on a disk in memory and on a 16 GB sparse image, which is then opened afresh and compared sector by sector. Both pass. Each was seen to fail when the code was broken on purpose (count 0 taken as 255; DMA writes one sector late).

**What did cause the volume errors was not found.** No corruption was reproduced, and the run that produced them was not repeated. Open possibilities: something in the guest's own sequence (10.2's `newfs_hfs` on a wrapped 8 GB volume, followed by its `fsck_hfs`), a host-side write failure (a sparse write that fails returns an error to the guest as ABRT, which the desktop's console would have shown as `ATA channel 0 drive 0: command .. aborted`), or a path not covered by the tests: a transfer split over more than one DBDMA program with a WAKE between them, or a write stopped part way.

**For next time: the drive can check every write.** `AtaChannel::verify_writes` reads each write back from the image and compares. A difference is counted in `write_mismatches` and noted as an error with sense key `0xFF`, which the desktop's console shows as `ATA channel N drive U: a write (command XX) read back different from the disk image`. The desktop turns it on for the G4's cells when the environment variable `ANUBUS_VERIFY_WRITES` is set. `AtaChannel::write_log` keeps the last 256 writes stored (drive, first sector, sectors).

**Not verified.** The restart after an install, in the desktop or headless (the unit test resets the machine directly; the PMU's reset command was not driven from a guest). (Since done for restarts from the running systems, Mac OS X 10.2 and 9.2.2: the 2026-12-10 overnight section.) A second install with `ANUBUS_VERIFY_WRITES`.

## 2026-12-10 (later still): after the restart, the blank blue screen: disc 2, and the ATI drivers' drawing

With the drives kept across the restart, the installed system starts to a blue screen with the pointer and nothing else, and stays there.

**Disc 2.** The kernel's process list (`allproc` at `0x31240C` in this kernel; `of_prompt`'s new `chain:` step walks it while the processor is in the kernel, and the name is at byte 195 of each `proc`) has `MultiCDInstaller`: the 10.2 install goes on from Install Disc 2 after the first restart. With `disk2.iso` in the drive an `installer` process appears, the image grows from 1.24 to 2.16 GB, `Library/Receipts` gains the second disc's packages (the catalog from 81,140 to 122,821 entries), and then the Setup Assistant's music plays (the Screamer's output DMA, 22 million frames in one run). None of it is drawn: the screen stays blue throughout.

**The drawing goes through the Rage 128's engine.** The installed system loads `ATIRage128.kext`, and the WindowServer loads `ATIRage128GA.plugin` (the 2D accelerator). The CD has no ATI drivers at all, which is why its Installer drew. With them, the windows are drawn by the card: 8,171 indirect buffers in one run, CCE packets PAINT_MULTI (`0x9A`) and BITBLT_MULTI (`0x9B`, the first time a driver was seen to send it), and thousands of register writes the model does nothing with: `0x1428`/`0x142C`, `0x1590`-`0x1598`, `0x15E0`, `0x171C`/`0x1720`/`0x1748`, `0x1800`-`0x1A20` (the 3D engine's setup and texture registers) and `0x1C80`-`0x1CB0`. What those operations are is in the next section. Safe boot (`boot-args=-x`) leaves the ATI drivers out: no indirect buffers, the WindowServer draws into the frame buffer itself, and the Setup Assistant's Welcome window (country list, Continue) appears.

**The black square around the pointer** (the hardware cursor at the top edge). There Mac OS X's driver sets `CUR_HORZ_VERT_OFF` to the rows hidden (4) and adds 2 bytes per row to `CUR_OFFSET` (`0x40` became `0x48`), not 16 per row as XFree86's r128 driver does. Taken as an address, the AND mask came from the XOR plane (all zeros), and the whole 64x64 square showed `CUR_CLR0`, black. The low four bits of `CUR_OFFSET` are now ignored (a row is 16 bytes), which works for both drivers; under Mac OS X the arrow then shows a few rows low at the very top edge. That the chip ignores those bits is inferred from the driver working on real hardware, not from a manual. Test: `rage128.rs`, `the_hardware_cursor_is_drawn_over_the_picture`.

New `of_prompt` steps for this: `regs:o1,o2` (the Rage 128's registers as they stand), `curimg` (its cursor image), `chain:va,n,len` (a linked list in guest memory), and `CD=none`.

**Not done** then (done in the next section): the ATI drivers' acceleration. Until it was, Mac OS X on the G4 was usable only in safe mode (`boot-args` `-x`). Not verified: whether `MultiCDInstaller` shows a window asking for disc 2 (if it does, it is drawn the same way and does not appear), and anything after the Setup Assistant's first page.

## 2026-12-10 (night): the Rage 128 operations Mac OS X's ATI drivers use; the Setup Assistant without safe mode

A packet trace (`of_prompt`'s `pk`/`pkdump`, armed at 13,000 M instructions, about when the WindowServer starts, and dumped at 30,000 M) of the installed 10.2 system starting to its Setup Assistant held 38,348 packets: 28,050 of type 0, 10,204 type-2 fillers, and only 94 of type 3 (4 PAINT_MULTI, 90 BITBLT_MULTI). `ATIRage128.kext` and `ATIRage128GA.plugin` drive the engine with register writes in indirect buffers, not with drawing packets. Each buffer comes from a type-0 write of `PM4_IW_INDOFF`/`PM4_IW_INDSIZE` (`0x738`/`0x73C`) and ends with a write of a counter to the scratch register `0x15E0`. The operations:

- **Copies**, one per window or rectangle put on the screen: `0x0218` (`CRTC_GUI_TRIG_VLINE`), `0x1720` = 8, the GMC through its `_C` copy `0x1C84` (`52CC33FB`: copy ROP `CC`, 1-5-5-5, both pitch/offsets and the scissor from the registers, no brush), `SRC_PITCH_OFFSET`/`DST_PITCH_OFFSET` (`0x1428`/`0x142C`), the scissor through `0x1C88`/`0x1C8C`, then `SRC_X_Y`, `DST_X_Y` (each x<<16 | y) and `DST_WIDTH_HEIGHT` (`0x1598`, w<<16 | h), whose write starts the copy. Then `0x1C80` (`DST_PITCH_OFFSET_C`), `0x1748` = 3 and `0x171C` = 0 (a cache flush and its status, by the look of it; nothing is read back from them that the driver waits on). The source is the window's surface in video RAM: pitch/offset `08008A40` is 512 pixels at `0x114800`. The destination is the screen: `0E000400` is 896 pixels at `0x8000`, which is `CRTC_OFFSET`/`CRTC_PITCH` at 800x600 in thousands. The pitch/offset layout is the packets' (pitch in 8-pixel units in bits 31-21, offset in 32-byte units below).
- **Scaled copies** through the scaler registers: `SCALE_SRC_HEIGHT_WIDTH` `0x1994`, `SCALE_OFFSET_0` `0x1998`, `SCALE_PITCH` `0x199C` (8-pixel units), `SCALE_X_INC`/`Y_INC` `0x19A0`/`0x19A4` (16.16), the accumulators `0x19A8`/`0x19AC`, `SCALE_DST_X_Y` `0x19B0` and `SCALE_DST_HEIGHT_WIDTH` `0x19B4`, whose write starts it. The source format is in `SCALE_3D_DATATYPE` `0x1A20`, and the 3D state comes with it (`SCALE_3D_CNTL` `0x1A00`, `0x1800`, `0x1A08`, `TEX_CNTL_C` `0x1C9C`, `PRIM_TEX_CNTL_C` `0x1CB0`, `MISC_3D_STATE_CNTL_REG` `0x1CA0`). Two kinds were seen:
  - The Setup Assistant's film, the moving blue on the left: a 400x300 `VYUY422` frame (format 11) at `0x114800` drawn at 800x600 into a back buffer (`0C80A80C`: 800 pixels at `0x150180`), then copied to the screen.
  - A 32x32 `ARGB4444` picture (format 15) at `(1, 3)`, blended over the screen with `MISC_3D_STATE_CNTL_REG` = `00540100` (source factor 4, `SRCALPHA`; destination 5, `INVSRCALPHA`) and `SCALE_3D_CNTL` `C0000002`. A BITBLT_MULTI saves what is under it first, so this is a colour pointer drawn in software.
- **Fills**: the four PAINT_MULTI packets (GMC `72F033D0`, brush colour `21B5`), followed by `0x0184` = `0x33`.

Modelled now (`rage128.rs`): a write to `DST_WIDTH_HEIGHT` runs the BITBLT the registers describe, or a PAINT_MULTI when the ROP leaves the source out (`register_copy`). A write to `SCALE_DST_HEIGHT_WIDTH` runs the SCALE packet they describe (`register_scale`). Writes to the `_C` registers `0x1C80`-`0x1C8C` set `DST_PITCH_OFFSET`, `DP_GUI_MASTER_CNTL` (with its side effects), `SC_TOP_LEFT` and `SC_BOTTOM_RIGHT`. The register-built packet head now takes `SRC_PITCH_OFFSET` and `SRC_SC_BOTTOM_RIGHT` instead of zeros. The scaler reads `ARGB4444` and blends by the source's alpha when `MISC_3D_STATE_CNTL_REG` asks for `SRCALPHA`/`INVSRCALPHA`. The rest of the 3D state is stored and not acted on.

`GUI_STAT` already read idle and `PM4_STAT` an empty FIFO, which was enough: the driver did not stall before or after. `0x15E0` reads back what was written.

The installed system now starts to the Setup Assistant's Welcome page without `-x`, with the film moving on the left. At about 21,500 M instructions, one run had 457 register-started copies and 383 scaled copies. Nested indirect buffers were not seen. The `0x738`/`0x73C` writes come from the PIO stream, and a buffer that asked for another would have it run after its own end (the machine fetches pending buffers after `execute_buffer` returns).

Tests:
- `rage128.rs`: `a_copy_started_through_dst_width_height_moves_a_window_surface_to_the_screen` (the traced sequence in an indirect buffer, clipped by the `_C` scissor; then a fill), and `the_scaler_started_through_its_registers_converts_and_blends` (`VYUY422` doubled; `ARGB4444` half-transparent, clear and opaque over blue).
- `tests/mac_os_x.rs`: `mac_os_x_10_2_installed_draws_its_setup_assistant_with_the_2d_engine` starts a copy of `disks/G4_OSX_10.2_Setup.hda` (`G4_OSX_HD`). That fixture is the 8 GB sparse disk after both discs installed, before the Setup Assistant ran (2.16 GB). The test waits for the Welcome page: the white page, the blue film strip and the title's black text. It passes after about 21,500 M instructions (a minute). With `register_copy` disabled it fails, the screen stays blue.

**Not verified.** That `0x1A20` is the scaler's source format, rather than another field that happens to match, and that format 11's byte order (Y0 U Y1 V) is the one this film uses (its blues look right; a swapped order would tint it). Neither the scaler's filtering nor `SCALE_3D_CNTL` is modelled. Nothing after the Welcome page was run: the Finder, window dragging (the `0x9B` path) or other depths and sizes (since run, and the byte order settled: the 2026-12-10 overnight section). The cause of the Disk First Aid repairs during the first install was not found. The ATA write tests (PIO and DMA, transfers split across descriptors of random sizes, 28- and 48-bit, sparse images) and `ANUBUS_VERIFY_WRITES` found no corruption; a transfer split across separate DBDMA programs with `WAKE`, and a write interrupted by a reset, are still untested (since tested: the 2026-12-10 overnight section).

## 2026-12-10 (night, later): the mode Mac OS 9.2.2 starts a new monitor in

Mac OS 9.2.2's ATI driver for the AGP Rage 128 does not use the EDID's preferred timing for a monitor it has not seen. It picks the mode whose density on the monitor's image size (EDID bytes 21-22 and the detailed timings' millimetres) is nearest 72 dpi. With monitors of 0.28 mm a pixel it chose 832x624 on a 1024x768 one, 1152x870 on 1280x1024 (with 1280x1024 at 75 Hz established and preferred) and 1280x1024 on 1600x1200. Sized at 72 dpi it chose the monitor's own size (1024x768, 1280x1024). Found for the desktop's Desktop (CRT) monitor ([desktop-app.md](desktop-app.md), last section; `ddc::edid_for`), with `of_prompt`'s new `CRT=WxH` on the installed 9.2.2 disk. The rule is inferred from these five starts. Mac OS X 10.2's Setup Assistant runs at 800x600 whatever the monitor.

## 2026-12-10 (late night): the Installer stuck at "Writing files": a lost DMA interrupt (OpenPIC edges)

Installing disc 2 in the desktop stopped near the end of "Additional Software" ("Processing Additional Applications, Writing files"). The disk image was not written again, though the machine ran on. The same install run headless finished. The live run's save state, loaded headless (`of_prompt`'s new `STATE=file`, with the same disk and disc), showed:
- The processor was almost always in the kernel's idle loop (`_machine_idle`, MSR `POW` set), only now and then in the Installer's frameworks.
- The new `ata` step showed the CD cell's DBDMA channel with RUN set and its program at its end (status `00008000`), and the drive idle (status `50`, ATAPI interrupt reason 3, its interrupt down).
- The hard disk cell was idle with its channel stopped.

The driver had never been told that the CD transfer ended.

**Cause.** Mac OS X programs the OpenPIC's DBDMA sources as edge-sensitive (`0x0B`, `0x0C` with vector/priority `0008000B`/`0008000C`: bit 22, the sense, clear) and the drives' sources as level-sensitive (`00480013`, `00480014`). The model treated every source as level. A DBDMA interrupt is a 1,024-cycle pulse (`DMA_PULSE_CYCLES`), so one that ended before the processor took it was lost: the processor might have had interrupts off, or the source been masked, or a higher-priority one been in service. How often that happens depends on timing, which is why the desktop hit it and the headless run did not.

**Fix** (`mpic.rs`).
- An edge-sensitive source latches its rising edge (`Mpic::pending`), masked or not, until it is acknowledged.
- A DBDMA interrupt that comes while the last one's pulse is still up is an edge too: `AtaCell::dma_edges`, and the sound channels, call `Mpic::edge`.
- ~~An edge source is also pending while its line is high, as every source was before. Pure edge semantics, with one delivery per rising edge, broke Mac OS 9.2.2: `mac_os_mounts_a_disk_on_a_pci_scsi_card` mounted nothing after Drive Setup.~~ *Withdrawn 2026-12-12:* Mac OS 9.2.2 was not broken. The test's volume check read low memory through the processor's translation at a moment the nanokernel had it off, and saw no volumes; with one delivery per edge the check happened to land there. The rule was removed: an edge source is delivered once per rising edge ("The 53C875's commands take time", 2026-12-12).
- Mac OS 9.2.2 also makes source `0x0C`, the CD cell's DMA, edge-sensitive.
- Mac OS 9.2.2's sense settings, seen in that test: `0x0C` and `0x37` edge-sensitive (`00040016`, `00070005`), the rest level-sensitive.
- Level-sensitive sources are unchanged.
- The state format is now `G4SAWTH4`; older states are refused by their header.

Tests: `the_openpic_latches_an_edge_until_it_is_acknowledged`. The test of a driver that masks while it handles now sets source `0x19` level-sensitive, as Mac OS X does (`00480019`). The G4 boot suites pass (Open Firmware, Mac OS 9.2.2 from the CD, the hard disk and the PCI SCSI card, Mac OS X, the Anubus display, the big disk).

**Not verified:** the desktop's disc 2 install run again with the fix; the hang came after about 25 minutes, and only in the window.

Also new: `of_prompt` `STATE=file` (a desktop save state, loaded before `ACT`) and ACT step `ata` (each cell's glue, DBDMA status and task file, and the OpenPIC's state); `AtaCell::describe`, `AtaChannel::describe`. The boot tests that copy a disk image to the temporary folder use `mac_core::fixtures::ScratchDir`, which removes it also when the test fails: 40 copies of failed and interrupted runs (60 GB) had been left there.


## 2026-12-10 (overnight): Mac OS X 10.2 past the Setup Assistant to the Finder; the Rage 128 audit; split and interrupted ATA writes; restarts

**The Finder.** Headless, from `disks/G4_OSX_10.2_Setup.hda` (a copy), the Setup Assistant was walked through at 800x600 with `of_prompt`, a state saved at each page (`ss:file`, below):
1. Welcome, then the keyboard page: Continue at (706, 562).
2. Registration Information: it wants every field. With the form unfilled, Continue brings a sheet ("You haven't provided all of the requested information"); OK at (549, 107). Command-Q then offers Skip / Shut Down / Cancel ("You have not finished setting up Mac OS X"); Skip at (317, 248) goes to the account.
3. Create Your Account: the name came from the registration form; a password typed twice (Tab between them).
4. Select Time Zone, the date and time, then "Don't Forget to Register": Done at (472, 325).

The Finder came up about 12,000 M instructions after Done: its window, the Dock and the disk on the desktop. Then:
- The File menu opened, translucent over the window.
- The window was dragged by its title, with its shadow.
- System Preferences was launched from the Dock.
- In Displays, 1024x768 was chosen, then millions of colours: the mode switches, and the screen redraws at 32 bits.

Everything drew right. The monitor of the run's default DDC is called "iMac" in Displays and offers 640x480 to 1024x768 (95 Hz at 800x600, 75 at 1024x768). The desktop's monitor (`edid_for`) is another matter.

**The pointer under Mac OS X.** Mac OS X 10.2 puts its arrow on the Rage 128's hardware cursor:
- `CUR_HORZ_VERT_POSN` `0x264` holds the top left of the cursor's picture, less `CUR_HORZ_VERT_OFF` `0x268`; the arrow's tip is 3 pixels in.
- The I-beam over a text field is the WindowServer's own picture, a 32x32 `ARGB4444` scaled copy blended in at the pointer. The hardware cursor is turned off meanwhile (`CRTC_GEN_CNTL` bit 16) or parked at 2047.
- The 32x32 picture at (1, 3) seen at the Welcome page (the previous section) is that software pointer.

`Sawtooth::pointer` now follows the hardware cursor, or else the last such picture (`Rage128::sw_cursor`), when `Sawtooth::pointer_from_cursor` is set. `of_prompt` sets it with `OSX=1`. Mac OS 9 is unchanged: low memory's `Mouse`. With it, `click_at`, `point_at` and `drag` work under Mac OS X. Mouse acceleration does not matter, because the pointer is read back each step.

**Rage 128 audit.** Packet traces (`pk`/`pkdump`) were taken of the Welcome film, the Setup pages, the Finder starting, the menu and the drag, System Preferences and the mode switch.
- Packets: of type 3, only `PAINT_MULTI` (`0x9A`) and `BITBLT_MULTI` (`0x9B`) appeared (the drag sent 78 `0x9B`). Type 0 carried the register writes; type 2 is filler.
- Registers written: `0x184`, `0x218`, `0x738`/`0x73C`, `0x1428`/`0x142C`, `0x1590`-`0x1598`, `0x15E0`, `0x16E0`/`0x16E4`, `0x171C`/`0x1720`/`0x1748`, the scaler's `0x1800`, `0x1994`-`0x19B4`, `0x1A00`, `0x1A08`, `0x1A20`, and the `_C` registers `0x1C80`-`0x1C8C`, `0x1C9C`, `0x1CA0`, `0x1CB0`.
- At a mode switch, also `0x15A4`, `0x15A8`, `0x1660`, `0x16A0`, `0x16C4`, `0x16CC`, `0x16E8`, `0x1744` (`0x122`) and `0x1BC4`, each once or twice. These are engine and setup state that start nothing.
- `cce_unknown` stayed empty: nothing the driver sent was refused.

Findings:
- **`DP_CNTL` (`0x16C0`) is never written and reads 0.** On the chip that would mean right-to-left and bottom-to-top, with `SRC_X_Y`/`DST_X_Y` naming the far corner. The screens are right only with the coordinates taken as the top left, and with the direction ignored, which the model does. Nothing in the traces copies a region onto itself: windows go from their surfaces (`SRC_PITCH_OFFSET` `0x08008A40` and others) to the screen. The model's copy reads its whole source first, so an overlap would be safe either way.
- **The film is filtered.** `SCALE_3D_CNTL` (`0x1A00`) is 2 for the film's scaled copies. Bit 8 clear is `SCALE_PIX_BLEND`, if Linux's `r128_reg.h` is remembered right (`SCALE_PIX_REPLICATE` is the bit set); not checked against the header itself. The steps are `0x7FD0`/`0x7FC0` (2x), from a 400x300 source (`SCALE_SRC_HEIGHT_WIDTH` `012C0190`). Register-started scaled copies are now bilinear when bit 8 is clear (`Defaults::scale_filter`, with the source's size clamping the edges). The `SCALE` packet (Mac OS 9's QuickTime) stays nearest: its source size is not in the packet. The film is visibly smoother. The pointer's copies (step 1.0) are unchanged.
- **YUV order.** `APPLE_YUV_MODE` (`SCALE_3D_CNTL` bit 10) is clear. ATI's `VYUY422` (11) names the 32-bit word from its top byte, so memory holds Y0 U Y1 V, as modelled (`YVYU422`, 12, holds U Y0 V Y1). That settles the previous section's open question by the format's name, beside the film's colours.
- **Colour temperature.** The GMC of the scaled copies is `52CCB3FB`: bit 15 (`GMC_CONVERSION_TEMP`, 9300 K) is set. The YUV conversion's white point is not modelled.
- **Alpha.** The pointer's `SCALE_3D_CNTL` is `C0000002`: bit 30 (the alpha in the texture). The blend factors are in `MISC_3D_STATE_CNTL_REG` (`00540100`), which is modelled; `SCALE_3D_CNTL`'s own factor bits (23-16) are 0.
- Not modelled, rarely set: the accumulators' start (`SCALE_HACC`/`VACC` `0x19A8`/`0x19AC` were non-zero 1-3 times in 343 copies).

Tests:
- `rage128.rs`: `the_scaler_started_through_its_registers_converts_and_blends` now covers replicate (bit 8 set) and filtered (2: halfway grey between a white and a black texel, the edge clamped).
- `tests/mac_os_x.rs`: `mac_os_x_10_2_setup_assistant_reaches_the_finder_a_window_drags_it_restarts_and_shuts_down` (named `..._and_it_restarts` until the shut-down was added on 2026-12-11) does the walk above headless. It then opens the File menu, drags the Finder's window, and restarts from the Apple menu back to the Finder, with the window where it was left. The key presses are held 30 M instructions: held 100 M, Tab repeated and the password's second copy went astray. The first run is about 22,000 M instructions to the Welcome page, then about 30,000 M of pages and the Finder, then the restart.

**ATA: a write split across DBDMA programs, and a write cut off by a reset** (`ata.rs`; the two cases the previous section left untested). The drive gathers a DMA write's data and writes it to the image once the last byte has come (`AtaChannel::dma_write`). Hence:
- A transfer spread over several DBDMA programs lands once, whole: one entry in the write log, and one `ANUBUS_VERIFY_WRITES` comparison of all of it. `one_dma_write_split_across_dbdma_programs_lands_once_and_whole` stops the first program after 7.5 sectors with an interrupting descriptor and a STOP, then continues in three ways:
  - the STOP overwritten in place, then `WAKE`;
  - a new command pointer with RUN still set, then `WAKE`;
  - RUN cleared, a new pointer, and RUN set again.

  Between the programs, the channel is idle with RUN set and the drive does not interrupt.
- A write cut off by SRST, or by the machine's reset, leaves the disk as it was. There are no torn sectors (a real drive would have written some of them). The drive takes the next command, and the next write is in the sparse file when it is opened again (`a_dma_write_cut_off_by_a_reset_leaves_the_disk_as_it_was`).
- `Sawtooth::reset` used to start the cells' write log and mismatch count afresh. They now carry over, as `verify_writes` did (`a_reset_keeps_the_nvram_and_the_write_log_and_forgets_latched_edges`). The same test shows that the NVRAM is kept, and that an OpenPIC edge latched before the reset is not delivered after it.

**Restarts from the guests.**
- *Mac OS X 10.2:* Apple menu > Restart > Restart, from the Finder at 1024x768 in millions.
  - The PMU's reset, Open Firmware, then the hard disk by its `boot-device`, back to the Finder in the same mode with the same windows. The "Internet Setup" question comes again.
  - With the install CD (disc 1) in the drive, the system still started from the hard disk. The disc mounted, and was mounted again after a second restart.
  - The CD drive, its disc, the disk and the NVRAM survived both.
- *Mac OS 9.2.2:* Special > Restart, from the desktop at 1280x1024 in millions. Back to the desktop in the same mode, with no Disk First Aid notice (`tests/mac_os_hd.rs`, `mac_os_9_2_2_restarts_from_its_special_menu_to_the_same_desktop`, which also checks that the vertical blank is taken again through the OpenPIC).

`of_prompt`:
- ACT step `ss:file`: a save state, and a copy of the sparse `HD` as it stands (`file.hda`), to resume with `STATE=file` and `HD=` a copy of it.
- `ptr`: where the pointer is.
- `info`: restarts, mode and drives.
- `OSX=1`, `FIREWIRE=1`.

**A test that skipped by accident.** The full run of the suites printed `skipped: no installed Mac OS 9.2.2 disk for the system (G4_SYSTEM_DISK)` from `tests/anubus.rs` although the disk was there. Its three tests run at once, and each exported the System Folder to the same `anubus-system-<process>` folder, removing it first and after. One test removed the folder under another's export, whose packing then failed and was reported as a missing disk. The test passes on a skip, so this was not seen before. `mac_core::fixtures::ScratchDir` had the same weakness for two tests with one tag. It now adds a count to the name, and `anubus.rs` uses it. All three ran in the next run.

**Not verified.**
- The bit meanings of `SCALE_3D_CNTL` and `GMC_CONVERSION_TEMP` were taken from memory of Linux's `r128_reg.h`, not from ATI's documentation.
- Bilinear sampling's exact phase (where the chip's first sample falls).
- Windows larger than the 800x600 and 1024x768 screens.
- 256 colours under Mac OS X (done 2026-12-11, below).
- The desktop's Desktop (CRT) monitor under Mac OS X (done 2026-12-11, "evening", below).
- A Finder window scrolled (done 2026-12-11, below).
- The Setup Assistant's network pages; Skip went past them (done 2026-12-11, "late night", below).
- Mac OS X shut down (rather than restarted) (done 2026-12-11, "night", below).

## 2026-12-11: Finder scrolling and views under Mac OS X 10.2; the I-beam's alpha

Run headlessly from the save state at the Finder (1024x768, millions; `of_prompt` with `OSX=1`), as step 1 of the G4 part of the test matrix ([test-matrix.md](test-matrix.md), M08).

**What worked.**
- The OS_X disk's window opened, then Applications (21 items).
- Icon view paged down with a click in the scroll track, and its thumb dragged back to the top. Both redrew completely.
- List view paged down.
- Column view switched, and OS_X > Applications filled its third column.
- The View menu opened and Escape closed it.
- "Chess" was typed into the Search field.
- Scrolling uses copies (`0x1598`, about 25 per page) and the `0x9B` multiple-copy packet. The register-write log (`rclr`/`rsum` in `of_prompt`, below) showed nothing new against the 2026-12-10 audit, and `cce_unknown` stayed empty.

**The fault: the I-beam was a black square.** Over the Search field the hardware cursor is parked (2047) and the WindowServer draws the I-beam itself. It saves the background with a `0x9B` copy, then scales a 16x16 picture onto the screen through the command ring (a type-0 packet of `SCALE_SRC_HEIGHT_WIDTH` to `SCALE_DST_HEIGHT_WIDTH`). The registers it sets:
- `SCALE_3D_DATATYPE` is 6 (`ARGB8888`).
- `MISC_3D_STATE_CNTL` is `0x0054_0100`: alpha blending, source alpha with one minus source alpha.
- `SCALE_3D_CNTL` is `C0000002`.

Last night's pointer pictures were 32x32 `ARGB4444` (format 15), and only format 15 read its alpha. Format 6 read as opaque, so the clear pixels around the I-beam came out as a solid black 16x16 square.

There was a second effect. `Rage128::sw_cursor` only recorded format-15 pictures, so a headless pointer read "parked" over the field and `point_at` could not reach it.

**The fix.**
- `Canvas::scale` takes a format-6 source's alpha from its top byte.
- `sw_cursor` records format 6 as well, with the picture's size, and `Sawtooth::pointer` uses the middle of the picture (the fixed `OSX_SW_HOTSPOT` of (16,16) is gone).
- After the fix the I-beam is drawn clear around its shape, the pointer reaches the field, and a click there focuses it.
- Unit test: `the_scaler_started_through_its_registers_converts_and_blends` now also covers a clear, an opaque and a half-transparent `ARGB8888` texel, and checks the `sw_cursor` it records.

**Thousands.** With "Show modes recommended by display" ticked, Displays greys out 256 colours and the 640x480 and 792x594 modes at 1024x768. That is the panel filtering by the monitor's EDID, not the driver. Unticked, all three depths are offered. Thousands switched the CRTC to 15 bits a pixel, and every page drew correctly.

The first attempt at 256 colours missed the menu item: the pop-up places the checked item under the pointer, so the item positions shift (step 2, next section).

`of_prompt`: ACT steps `rclr` (empty the Rage 128's register-write log, which keeps the first 4096 writes, and `cce_unknown`) and `rsum` (each register written since: count and last value; then the refused packets).

**Not verified.** Scrolling the column view's own columns; the I-beam in a text document (TextEdit).

## 2026-12-11 (later): Mac OS X 10.2 in 256 colours

Step 2 of the G4 part of the test matrix ([test-matrix.md](test-matrix.md), M08), from the Thousands state of the step before. Result: **pass**.

**The switch.** In Displays, with "Show modes recommended by display" unticked, the Colors pop-up offers 256 Colors. With Thousands checked, it sits one row above Thousands. Choosing it sets the CRTC to 1024x768 at 8 bits a pixel, with a pitch of 1024. The register writes are those of the earlier depth changes: `0x30`, `0x50`, `0x200`-`0x22C`, `0x2E0`/`0x2E4`, `0x7DC`/`0x7E0` 256 times, and the engine defaults. The model refused nothing.

**The colour table.** It is the standard Mac 8-bit table, put through Mac OS X's gamma curve:
- The 6x6x6 cube (entries 0-214) runs FF DD B7 8B 58 00, where the table has FF CC 99 66 33 00.
- Then the red, green, blue and grey ramps (215-254). Entry 0 is white and 255 black.
- Red, green and blue are in order, so no channel is swapped.
- The Aqua desktop comes out as cube entry `588BB7` (the table's 336699) dithered with its neighbours. Next to Thousands' `3973AC`-`4A83BD` it looks a little purple.

**Pass checks.** All of these drew correctly: the Finder, Applications in icon and list views, paging with the scroll track, the View menu, "Mail" typed into Search, and a window drag.

**The WindowServer draws everything itself at 8 bits.** From the Finder on, the card received no command packets and no drawing registers: no `0x1598` copies and no scaled copies. The only writes moved and parked the hardware cursor.
- The pointer is drawn into the frame by the processor; the hardware cursor stays parked at 2047.
- This is the driver's choice: it parks the cursor itself, and nothing it asked for was refused. Whether a real Rage 128 under 10.2 does the same at 8 bits was not checked against the hardware.
- The JIT made no difference: the frames are identical with `PPC_NOJIT=1`.

**The I-beam's coloured specks are the system's.** Seven pixels on the I-beam's left edge over the Search field come out yellow (`FFDD58`, entry 10). Every changed pixel's index is 255 minus the index of what was under it: the edge inverts. Entry 245 (`F5F5F5`, the field's dither) becomes 10; `B7DDDD` (79) becomes `5800B7` (176). In this table, inverting a grey-ramp entry lands on a colour ramp, so a real machine with this table would show the same.

**For headless runs.**
- With no hardware or scaled cursor to read at 8 bits, `Sawtooth::pointer` finds the arrow in the frame (`ppc_g4::find_arrow`). The pattern is a black triangle, rows of 1 to 8 pixels from the tip, each followed by a white pixel. Of several matches it picks the one nearest the last position.
- While the pointer is another shape (the I-beam), it reports the last position seen, so `point_at` stops at the edge of a text field, but a click there still lands.
- Unit test: `the_arrow_drawn_into_the_frame_is_found_by_its_tip`.
- `of_prompt` has a new ACT step `pal`, which prints the colour table.

**Not verified.** 256 colours at 800x600 and 640x480; the hardware cursor at 8 bits on a real machine; a full-screen application or game at 8 bits.

## 2026-12-11 (evening): Mac OS X 10.2 on a Desktop (CRT) monitor

Step 3 of the G4 part of the test matrix ([test-matrix.md](test-matrix.md), M08 and M09). Result: **pass, after a fix**.

**The run.** A scratch copy of the installed disk was cold-booted, without `-x`, with `CRT=1024x768` in `of_prompt`. That is the EDID the desktop's Desktop (CRT) scale plugs in with `crt = "1024x768"`, `ddc::edid_for`:
- established timings 640x480@60, 800x600@60, 832x624@75 and 1024x768@60;
- one detailed timing, 1024x768@60;
- range limits 50-85 Hz vertical, 30-94 kHz horizontal and 170 MHz;
- the name "Anubus CRT".

**What was checked.**
- The system came up at 800x600 in thousands: a monitor it had not seen, so the saved 1024x768 millions did not apply.
- Displays names the monitor "Anubus CRT". The resolutions are 640x480 and 792x594 (greyed: not recommended), 800x600, 832x624 and 1024x768. Even with "Show modes recommended by display" unticked, nothing larger is offered.
- These switches all drew correctly, with the pointer moving: 800x600 thousands, then 1024x768 thousands (75 Hz), 1024x768 millions and 832x624 millions.
- Every vertical blank was acknowledged, before and after each switch (600 of 600 frames over a 1,000 M wait). So the card's interrupt reaches the OpenPIC in every mode.
- Nothing was refused.

**Open: 95 Hz.** At start-up the system picked 800x600 at 95 Hz. That rate is not in the EDID and is above its 85 Hz vertical limit, yet Displays shows it as recommended (black), next to 60 Hz. 75, 96 and 117 Hz are greyed, and 75 Hz is inside the limits. So it is not a plain range check: it is the ATI driver's or the system's own classification of its mode table, and why it was made is not known. At 1024x768 it chose 75 Hz, though the EDID declares only 60 Hz there. The refresh rate does not change the emulated frame rate (`FRAME_CYCLES`), so the picture is unaffected.

**The fault: a state load forgot the monitor.**
- `Sawtooth::load_state` took the card from the state, whose EDID is not saved (`#[serde(skip)]`), so the default 1600x1200 "Emulated DDC" monitor came back.
- `Sawtooth::reset` already kept the monitor, and the desktop worked around it in `g4::Mac::load_state`. The headless runner and anything else using the library lost the CRT at every state load.
- The library now keeps the monitor plugged in, as across a reset, and the desktop's workaround is gone. The desktop's `the_crt_size_is_the_monitor_the_rage_128_reads` ("after a state") still passes through the library.
- New unit test: `a_state_load_keeps_the_monitor_on_the_rage_128`.

**The desktop's picture.** The Desktop (CRT) scale shows every mode stretched to fill the window, as a tube fills its screen (`Scale::placement`; unit test `fit_keeps_the_aspect_ratio_and_centres`). It does not centre the picture. The test matrix's M09 text, which said it centred, is corrected.

`of_prompt`: ACT step `edid` (prints the monitor's EDID); `info` also prints the card's frames and acknowledged vertical blanks.

**Not verified.** The desktop app's window with this profile, which a headless run cannot show; 256 colours on the CRT; other CRT sizes under Mac OS X; why the system picks 95 Hz.

## 2026-12-11 (night): Mac OS X 10.2's Shut Down

Step 4 of the G4 part of the test matrix ([test-matrix.md](test-matrix.md), M08). Result: **pass**; nothing needed fixing.

**The run.** From the save state at the Finder (1024x768, millions; a scratch copy of its disk), Apple menu > Shut Down..., then Return in "Are you sure you want to shut down your computer now?". The screen goes to the blue start-up background with the spinner. About 1,000 M instructions after Return (250 M in the test), the PMU has `'MATT'` (`7E`) and `Pmu::shutdown` is set. There was no restart: `resets` is unchanged.

The same works with the "Internet Setup" dialog up, as it is at each start until the network is set up.

**The volume.** Its HFS Plus header (inside the HFS wrapper) has attribute bit 8, "unmounted cleanly", set after the shut-down, and bit 11 (inconsistent) clear. While mounted the system keeps bit 8 clear, so a disk saved with a state, `st_f11.hda`, has it clear.

**Afterwards.** The model keeps executing after the power-off: Mac OS X resends `7E`, the PC moves, and vertical blanks are still acknowledged. Mac OS 9 instead sleeps the processor.
- The desktop app stops at the flag (`main.rs`: it writes the disks and settings out and says it is safe to quit; Hard Cold Reboot starts again).
- A headless run has to look at `Pmu::shutdown` itself. Stopping the processor in the library was not needed.

**The cold start.** The shut-down disk, with the NVRAM the run saved (`NVRAMFILE`), came back to the Finder at 1024x768 in millions in about 9,000 M instructions. The Finder's windows were where they had been left, and there was no repair. That boot did not change the NVRAM.

**The test.** `tests/mac_os_x.rs`, `mac_os_x_10_2_setup_assistant_reaches_the_finder_a_window_drags_it_restarts_and_shuts_down` (it was `..._and_it_restarts`), now ends with Shut Down. It checks:
- the volume says it is in use before Shut Down;
- the PMU powers off within 15,000 M instructions, without a restart;
- the header is marked unmounted cleanly (`hfs_read::Volume::open(...).info.attributes`);
- every write of the shut-down reads back the same: `AtaChannel::verify_writes` is switched on just before, and there were 90 writes, with `write_mismatches` at 0.

The test takes about 260 s.

`of_prompt`: `info` also prints whether the PMU has powered off (`off`).

**Not verified.** The desktop app's notice and Hard Cold Reboot after a Mac OS X shut-down (the code path is the Mac OS 9 one); Sleep from the Apple menu; the shut-down with an unsaved document open.

## 2026-12-11 (late night): the Setup Assistant's registration and network pages, not skipped

Step 5 of the G4 part of the test matrix ([test-matrix.md](test-matrix.md), M08). Result: **pass**; nothing needed fixing.

**The run.** A scratch copy of `disks/G4_OSX_10.2_Setup.hda` (the system before its Setup Assistant), without `-x`, headless (`of_prompt`, `OSX=1`, 800x600 in thousands). It reached the Welcome page in about 28,000 M instructions, after the first start's restart.

The GMAC is attached (`GMAC=1`) but not connected to the NAT. The pages see an Ethernet port, and nothing leaves the host: registration would otherwise go to Apple's servers.

Every page was drawn and used, through to the Finder:
1. Welcome; the keyboard.
2. Registration Information, filled in by clicking each field. The form wants the State (a combo box: typed "CA") and a valid phone number: it refused 5551234, then the 555 exchange; 996-1010 was taken.
3. A Few More Questions (two pop-up menus and a radio button); Thank You.
4. Create Your Account: name and short name from the registration, a password twice.
5. Get Internet Ready ("I'll use my existing Internet service").
6. How Do You Connect?: telephone modem and AirPort greyed (no modem, no AirPort card); Local network (Ethernet) chosen.
7. Your Local Area Network: "obtained automatically from a DHCP server", though no frame was received. "No, change the configuration" led to Your Internet Connection: the TCP/IP pop-up (Manually, Manually using DHCP Router, Using DHCP, Using BootP, PPP), DNS, domain and proxy fields, the PPPoE box.
8. Get .Mac ("I'll set up a .Mac membership later").
9. Now You're Ready to Connect. Continue tried to send the registration: "Your registration could not be sent... (500)" with Try Again and Register Later, after about 100 frames sent and none received; Register Later.
10. Set Up Mail (left empty); Select Time Zone (the scaled world map, Cupertino); the date and time; Don't Forget to Register; Done.
11. The Finder, "Test User's Computer". Unlike after the skipped walk, there was no "Internet Setup" prompt.

**What was watched.**
- In all 20 runs the Rage 128 refused no packet (`cce_unknown` empty); the command packets were only `0x9A`/`0x9B`.
- No processor fault and no unmapped access.
- The pop-up menus (translucent), the sheets, the combo box, the I-beam in the text fields (thousands: the scaler's picture, blended) and the film down the left drew correctly.
- The pages advanced each time, with no stall.

**No new test.** Nothing was found to fix. The walk above is about 70,000 M instructions of pages. Adding it to `tests/mac_os_x.rs` would about double that file's longest test, so it was left as a manual run, with the saved states below.

**Not verified.**
- The same pages with the NAT connected, and registration sent, which would reach the internet. (A DHCP lease through the NAT in the app was seen in a live run later that day: "2026-12-11: a live run in the app", below.)
- Manual TCP/IP settings typed in; PPPoE.
- The telephone-modem pages (no modem is modelled).

## 2026-12-11 (small hours): save, load and reset under Mac OS X 10.2

Step 6 of the G4 part of the test matrix ([test-matrix.md](test-matrix.md), M08). Result: **pass, after a fix**.

**How it was run.** Headless (`of_prompt`), from the Finder after the Setup Assistant (step 5), on a scratch copy of its disk. The format is `G4SAWTH4`. New runner steps:
- `ld:file`: load a state mid-run. As the desktop does, the drives keep the sparse disk file as it stands.
- `reset`.
- `vw`: read back every ATA write from here.
- `wlog`: the write record and mismatches.

**Results.**
- **Round trip.** A state saved straight after loading one is byte-for-byte that state (554 MB, with 512 MB of RAM). This covers:
  - the Rage 128 (mode 800x600 thousands, its engine and cursor registers);
  - the OpenPIC (no pending edge, nothing in service);
  - the three ATA cells and their DBDMA (the same command pointer);
  - the GMAC, the PMU and the NVRAM.
  - Not in the state, by design: the Rage 128's count of acknowledged vertical blanks (a diagnostic, 0 after a load) and the ATA cells' recent-command lists.
- **Reset after a load.** The Mac restarted to the Finder, logged in, in about 20,000 M instructions. The Apple menu opened. The Rage 128 refused no packet, and after the boot every vertical blank was acknowledged.
- **Fault: a load switched off the write checks.** `verify_writes`, `write_log` and `write_mismatches` are `#[serde(skip)]` on `AtaChannel`. A reset carried them over, but `load_state` takes the bus from the state, so after a load nothing was checked (`ANUBUS_VERIFY_WRITES` on the desktop, `vw` in the runner).
  - Fixed: `load_state` keeps them as `reset` does.
  - Test: `a_state_load_keeps_the_write_checks_and_brings_the_states_nvram`. Also checked: the state's NVRAM replaces the session's, and the checks put nothing into the state.
  - After the fix, 256 writes in the restart and 100 in the runs below were read back: no mismatch.

**A state over an in-place disk.** The Mac OS X profiles' disk is sparse, written in place, and a state holds none of its sectors (2026-12-08). So a desktop Load State puts the Mac's RAM, including Mac OS X's cached file-system structures, back to the save, with the disk as it is now. The runner's `ss` copies the disk beside each state for that reason; the desktop app does not. What was tried:
1. Save state H at the Finder. Make a new folder in Home, name it "first" and let it be written (6,000 M instructions).
2. Load H, with the disk file left as it was. Make a new folder there, name it "second". Shut down.
3. Check the volume (a scratch checker over `mac_core::hfs_read`): its header's file and folder counts against the catalog, duplicate and orphaned IDs, IDs past `nextCatalogID`.

Result: consistent and cleanly unmounted. Only "second" exists, under catalog ID 128041, which "first" had, and the counts match the catalog. The second run rewrote the same catalog node, header and bitmap blocks, so nothing of the first was left.

That is one small case, not a guarantee. Writes the abandoned run made that the loaded one never rewrites (a node split, a file's data, a journal) stay on the disk, unknown to the loaded RAM.

The desktop's toast, "State loaded (its disks are not written back to the image files)", is about raw images. A sparse disk goes on being written in place after a load.

**Not verified.**
- The desktop app's window: F5, F9, Reset and the toasts on the G4 under Mac OS X (the live run below does not cover them). This was all headless; the app's G4 path is the same `Sawtooth` calls plus `set_mips` and the PRAM copy, tested in `g4::tests`.
- A load over a disk changed by more than a folder.
- Saving the sparse disk beside a desktop state.

## 2026-12-11: a live run in the app (Mac OS X 10.2, a CRT, the NAT, a second volume)

Seen in `mac-desktop`'s window, on a local profile and disks, and reported; not repeated headless here.
- **Display.** The Desktop (CRT) monitor: Mac OS X named it "Anubus CRT" and ran it at 1280x1024, the window at about 60 to 63 frames a second. The headless CRT step used 1024x768 (2026-12-11, "evening"); this is the first look at it in the app's window.
- **Network.** "Built-in Ethernet", address `00:05:02:09:08:07` (`gmac::DEFAULT_MAC`), took a DHCP lease from the NAT: `10.0.2.15`, mask `255.255.255.0`, router `10.0.2.2` (the Network pane). Name lookups work: in Terminal, `ping google.com` resolved it (`192.178.154.100`) through the NAT's DNS. Its echoes went unanswered, as they should: the NAT answers ICMP for the gateway and name server only, and so did a ping to the host's LAN router. `ping -c 3 10.0.2.2`: 3 of 3 answered, about 5 ms. `curl -I http://example.com`: the server's response headers came back (the status line and its `Date`), so TCP through the NAT works end to end. Names that do not exist get curl's "Couldn't resolve host", correctly. Internet Explorer 5.2 shows no site, because today's sites send plain HTTP on to HTTPS, which it cannot speak (TLS 1.0 at most); that is not the network.
- **Disks.** Several ATA volumes and the CD at once. StuffIt Expander expanded `Q3A.toast_.sit` on a second volume, "Games", without error.
- **No floppy drive.** Removable Media lists only the CD-ROM. That is right: the Sawtooth has no floppy controller (`G4Machine::mount_floppy` refuses).
- Not reported: save states (F5, F9) in that run, and which profile file it was.

## 2026-12-11: 2 GB of memory (four 512 MB DIMMs)

The Sawtooth now takes up to 2 GB, the board's most: four PC133 DIMMs of up to 512 MB, in slots J21-J24, SPD addresses `0x50`-`0x53` on UniNorth's I2C.
- `i2c::dimms(mb)`: up to 512 MB is one DIMM in slot 0 (as before). Over 512 MB it is 512 MB DIMMs from slot 0, with any remainder in the next slot; 768 MB is 512 + 256. `G4Bus::new` gives each its `spd_pc133` EEPROM.
- RAM is `0` to `0x7FFF_FFFF` at 2 GB, ending where the device windows start. Open Firmware moves KeyLargo to `0x8000_0000`. `MAX_RAM_MB`; more is cut to 2 GB. Nothing else changed: the bus decodes RAM by its length, `self.bus.ram.len() as u32` is at most `0x8000_0000`, and the boot ROM and Open Firmware size memory from the SPDs alone, with no memory test that would fail on a linear RAM.

What each layer reports at 2 GB:
- **Open Firmware:** `/memory` `reg` is one `(base, 20000000)` pair per DIMM, end to end from 0 to `0x7FFF_FFFF`. `available` is `00003000 7fbfd000`, with four `slot-names` (`DIMM0/J21` to `DIMM3/J24`) and SDRAM `dimm-types`. POST passes (`post-results 00000000`). The same was checked at 1 GB and 1.5 GB.
- **Mac OS X 10.2** (the installed Setup disk, a copy): the kernel's `mem_size` and `mem_actual` are both `0x8000_0000` (2048 MB) when the Setup Assistant is up, after about 21,750 M instructions, much as at 512 MB. The symbols were found by name in the disk's `/mach_kernel`; the kernel's addresses are physical.
- **Mac OS 9.2.2** (a copy of the 9.2.2 disk): the nanokernel's NKSystemInfo has PhysicalMemorySize `0x7FFF_B000`: all 2 GB, less the pages the nanokernel keeps. Its UsableMemorySize and LogicalMemorySize are `0x5FFF_E000`: 1.5 GB, Mac OS 9's ceiling, the documented limit on a real machine too. NKSystemInfo is pointed to by logical `0x5FFF_EFF0`, read with data translation on. At 512 MB the same record reads `0x1FFF_C000` physical. Low-memory `MemTop` (`0x108`) gives no usable figure under the nanokernel. The desktop came up normally.
- **Save states** (`G4SAWTH4`): the RAM is in the bus's serialised state, so a 2 GB machine's state is a little over 2 GB. A state saved at 1, 1.5 and 2 GB loads into a 128 MB machine, gets the saved size, and has the top word back. No format change was needed.

Tests:
- `ppc-g4` `i2c::tests::memory_over_512_mb_is_512_mb_dimms_in_the_four_slots` (the SPDs add up);
- `tests::one_to_two_gigabytes_are_mapped_described_and_saved` (release only: the top word is RAM, `0x8000_0000` a device, one SPD per DIMM, the state round trip);
- `--test open_firmware` `open_firmware_sees_one_to_two_gigabytes`;
- `--test two_gigabytes`: `mac_os_x_10_2_sees_two_gigabytes` and `mac_os_9_2_2_starts_with_two_gigabytes`, about a minute together.

**Not verified:** a 2 GB machine in the app's window. A real Sawtooth's own figures (Apple listed 1.5 GB as its most; 2 GB with four 512 MB DIMMs is what Mac OS X accepts on these boards). Memory over 512 MB in sizes other than 768 MB, 1, 1.5 and 2 GB.

## 2026-12-11: the test matrix's M07 (Mac OS 9.2.2 through the app)

`mac-desktop` `matrix_tests::m07_...` (test-matrix.md, M07) runs the `matrix-07-g4-9.2.2` profile through the app's builder: 450 MHz, 256 MB, the Rage 128, the NAT. Nothing new failed. It confirms, through the app rather than the `ppc-g4` tests' own machines:
- Monitors' depths and sizes, read back from the CRTC;
- Special > Restart back to the mode it left;
- a page fetched through the GMAC and the NAT;
- a whole-machine state (286 MB at 256 MB of RAM) saved, the app dropped, the profile rebuilt and the state loaded, with an identical picture and the Finder running on.

The 9.2.2 fixture disk has 104 K free.

## 2026-12-11: the Radeon 7500 in the AGP slot (first stage)

`[slots] gpu = "radeon7500"` in a profile, `G4Preset::agp_device`, or `G4Bus::attach_rage128_as(0x5157)` puts an ATI Radeon 7500 (RV200, `1002:5157`) in the AGP slot in place of the Rage 128 (desktop side: [desktop-app.md](desktop-app.md), "the G4's AGP card"). This first stage covers the card's identity, an Open Firmware ROM, the display controller and the system's display drivers. The command processor (CP) and the 2D and 3D engines are in the next section ("the Radeon's command processor, 2D and 3D engines, and AGP"), which also corrects the stops described here.

**The model.** The Radeon is a second chip of `mac_devices::rage128::Rage128` (`Chip::Radeon7500`, `Rage128::radeon7500()`), with these differences from the Rage 128:
- **Memory and register file.** 64 MB of video RAM and a 64 KB register file (the Rage 128's 8 KB file repeats in its BAR).
- **The PCI function.** BAR0 is a 128 MB prefetchable window holding two 64 MB apertures of the same video RAM; BAR1 is 256 bytes of I/O; BAR2 holds the registers. The subsystem is `1002:013A`, read-only at `0x2C` (ATI's own IDs; not checked against a real board). INTA# goes to OpenPIC `0x30`, as the Rage 128's does. An expansion ROM BAR is decoded at `0x30`.
- **Byte swapping.** `SURFACE_CNTL` (`0xB00`) swaps outside any surface: bits 20 and 21 for aperture 0 at 16 and 32 bits a pixel, 22 and 23 for aperture 1. The Rage 128 uses `CONFIG_CNTL`.
- **The frame.** The displayed frame starts at `DISPLAY_BASE_ADDR` (`0x23C`), less where `MC_FB_LOCATION` (`0x148`) puts video RAM in the chip's space, plus `CRTC_OFFSET`.
- **The cursor.** `CUR_OFFSET` counts from that same base. With a cursor mode in `CRTC_GEN_CNTL` bits 22-20, the cursor is 64x64 ARGB words. Mac OS X's driver sets mode 3, read as premultiplied alpha; Mac OS 9's sets mode 3 too with straight colour, so a pixel of alpha 0 is left out in every mode (the night section). What 1 and 2 mean was not checked. Mode 0 is the Rage 128's AND/XOR masks.
- **The palette.** `PALETTE_30_DATA` (`0xB8`) loads it with 10 bits a component (red in 29-20, green 19-10, blue 9-0), the index advancing after each entry. ATI's Mac OS driver loads its colour tables and gamma ramps there. The model keeps the top 8 bits of each component.
- **Answers to reads.**

  | Register | Reads |
  |---|---|
  | `CONFIG_MEMSIZE` | 64 MB |
  | `CONFIG_APER_0_BASE`, `CONFIG_APER_1_BASE` | the apertures' addresses from the BAR |
  | `CONFIG_APER_SIZE` | 64 MB |
  | `CONFIG_REG_APER_SIZE` | 64 KB |
  | `RBBM_STATUS` (`0xE40`) | `0x40`: idle, 64 FIFO entries free |
  | `MC_STATUS` (`0x150`) | `0x07`: both channels powered up and idle |

  ATI's Mac OS 9 driver polls `MC_STATUS` after it programs `MEM_SDRAM_MODE_REG`. With plain storage it polled for ever, about 960 million reads in one run.
- **DDC.** The monitor's EEPROM is on the VGA connector's DDC port `GPIO_VGA_DDC` (`0x60`): SDA is bit 0 and SCL bit 1, their output enables are bits 16 and 17, and the line levels read back in bits 8 and 9. The DVI port `GPIO_DVI_DDC` (`0x64`) has nothing on it. `GPIO_MONID` (`0x68`) is not wired to the EEPROM on the Radeon: ATI's driver writes it between steps of a VGA-port transfer, and when those writes reached the EEPROM it never acknowledged.
- **Save state.** A save state needs no new format. `G4SAWTH4` already carries the registers and video RAM as vectors, and `Sawtooth::load_state` sets the chip from the state's device ID (the chip is not serialised), as `reset` keeps the card through `attach_rage128_as`.

**The Open Firmware ROM** (`mac_devices::radeon_rom`, 8 KB, built at run time; no ATI ROM is used or bundled).

Format and loading:
- It is a PCI expansion ROM (`55AA`, a `PCIR` structure naming `1002:5157`, class `030000`) holding an FCode program.
- `G4Bus` builds it on the first read of the ROM BAR, with the attached monitor's EDID.

The node `/pci@f0000000/ATY,Rage6@10` and its properties:

| Property | Value |
|---|---|
| `name` | `ATY,Rage6` |
| `device_type` | `display` |
| `compatible` | `ATY,Rage6ag`, `ATY,Rage6` |
| `model` | `ATY,RV200` |
| `AAPL,slot-name` | `AGP` |
| `reg` | configuration space, the 128 MB window (`0x42000010`), the 64 KB registers (`0x02000018`) |
| `EDID` | the monitor's EDID |
| `width`, `height`, `linebytes`, `depth` | 640, 480, 640, 8 |
| `ATY,MEM` | the video RAM size |
| `address` | the frame buffer's address, set by `open` |

Methods and words:
- **Display methods.** `open` maps the registers and 16 MB of the frame buffer, sets the CRTC to 640x480 at 8 bits, loads the Mac's 256-colour table, and installs the `fb8` console. The other display methods are `set-colors`, `color!`, `color@`, `fill-rectangle`, `draw-rectangle`, `read-rectangle` and `dimensions`. Open Firmware 4.2.8f1's start-up screen calls the rectangle methods; without them auto-boot stopped with "DEFAULT CATCH".
- **Register stores.** Apple's `rl!` and `rl@` already store and load little-endian, so the program's register words use them directly. An extra byte swap gave reversed registers, for example `63004F00` in `CRTC_H_TOTAL_DISP`.
- **No driver in the ROM.** The ROM carries no Mac OS driver (`driver,AAPL,MacOS,PowerPC`). Both systems bring their own ATI drivers and match them by the node's name and compatible list.

Verified on the node: subsystem `1002/013a`, `address` `98000000`, `assigned-addresses` with BAR0 at `98000000` and BAR2 at `90000000`.

**Open Firmware.** Its banner, console and prompt draw on the Radeon. The console is on the screen, not the serial port, so `of_prompt` commands typed at its serial prompt get no answer with `RAGE=5157`. NVRAM settings were made without the card.

**Mac OS 9.2.2** (a scratch copy of the installed disk, headless, 1024x768 monitor EDID):
- **The drivers.** An ATI driver from the `Mac OS ROM` file takes the card first and sets 640x480 at 15 bits. "ATI Driver Update" replaces it about 5.5 billion instructions in. That driver:
  - initialises the PLL and the memory controller;
  - reads the EDID over the VGA DDC port;
  - switches to the monitor's mode at 32 bits (1024x768, or 1600x1200 with the default EDID);
  - runs its vertical-blank interrupt.

  The "Starting Up" screen and the extension icons draw correctly.
- **The stop (corrected in the next section: the cause was AGP memory, not the command processor).** With ATI's extensions on, the start-up stops at the change to 32 bits. "ATI Resource Manager" (`ATIResManager`, the PEF container at data-fork offset `0xDB60`) loops at its code offset `0x4710` on a queue-server check at `0x11770`, just before `ARMQSSynchronize` (`0x117E0`). The check returns `0x70` (invalid handle `0xB`) because the queue server's initialisation never set up the command processor. Before giving up, the driver:
  - sets the ring base to `0xA000_0000`;
  - loads microcode through `0x7D4`, `0x7DC` and `0x7E0`;
  - writes `CSQ_CNTL` 0;
  - sets `SCRATCH_ADDR` and `SCRATCH_UMSK`;
  - reads `AGP_COMMAND` (`0xF60`).

  Answering `0xF60` with AGP enabled changed nothing. The stop happens at every resolution tried.
- **Extensions off.** With Shift held from power-on, the ROM's ATI driver alone reaches the Finder at 640x480 in thousands of colours: menus, windows and the desktop pattern draw correctly.

**Mac OS X 10.2** (a scratch copy of the installed disk, headless, default monitor):
- **Before the kernel.** BootX draws its grey Apple and the spinning wheel at 640x480 on the frame buffer Open Firmware set up, through the node's `address`, `width`, `height`, `linebytes` and `depth`.
- **In the kernel.** A display driver then switches to 1600x1200 at 32 bits. Which one (`ATIRadeon.kext` or `IONDRVSupport` with ATI's driver) was not identified. ATI's driver programs the command processor:

  | Register | Value |
  |---|---|
  | `CP_RB_BASE` | `0x0400_0000` |
  | `CP_RB_CNTL` | `0x080A_0F00` |
  | `CP_CSQ_CNTL` | `0x7000_0000` (the primary ring and indirect buffers bus-mastered) |
  | `SCRATCH_UMSK` | 1 |
  | `SCRATCH_ADDR` | `0x0400_1000` |
  | `CP_RB_WPTR` | 0 |

  The ring's write pointer is never moved.
- **The stop.** The screen stays an even grey (`0x808080`) up to 31 billion instructions, with the cursor top left. Mac OS X did not reach its desktop on the Radeon in this stage. It does since the next section, through PIO-submitted indirect buffers rather than the ring. Verbose start-up (`boot-args -v`, set in NVRAM without the card) did not show its text on the Radeon's screen; why was not looked into.
- **The cursor.** It drew as a black square until the colour cursor above was added. With it, the arrow draws correctly (black, white outline, soft edge) at the top left of the grey screen.

**Runner.** `of_prompt`:
- `RAGE=5157` attaches the Radeon.
- `RAGEREGS=hex,...` prints more registers.
- `GPIOLOG=file` writes the DDC ports' accesses.
- The `ACT` step `brk:pc[,n]` single-steps to an address and prints the registers.

**Tests.**
- `mac-devices` `rage128::tests`:
  - `the_radeon_reads_the_edid_on_its_vga_ddc_port`;
  - `the_radeon_loads_its_palette_through_the_30_bit_port`;
  - `the_radeon_switches_modes_and_shows_big_endian_pixels` (8, 15 and 32 bits through both apertures);
  - `the_radeon_draws_its_colour_cursor_over_the_picture`;
  - `a_saved_radeon_comes_back_with_its_mode`.
- `radeon_rom::tests`: the ROM's header, its strings, a loop's offsets, the colour table.
- `ppc-g4`:
  - `tests::the_radeon_sits_on_the_agp_bus_with_its_windows_and_rom` (IDs, subsystem, BAR sizes, both apertures, the ROM through its BAR);
  - `tests::a_state_brings_back_the_radeon`;
  - `presets::tests::a_preset_with_the_radeon_has_it_in_the_agp_slot`.
- `mac-desktop`: the tests listed in [desktop-app.md](desktop-app.md).
- No boot test covers the Radeon yet: the systems do not reach a desktop with their ATI drivers on.

**Not done (next stage):**
- the command processor's ring and indirect buffers through AGP;
- the write-back of the read pointer and scratch registers;
- the 2D engine (the Rage 128's `r128_engine` with the Radeon's register offsets) and the 3D engine.

**Not verified:**
- the subsystem ID against a real Mac Edition board;
- cursor modes 1 and 2;
- the colours of 15- and 16-bit modes against a real card;
- 1600x1200 at 32 bits under Mac OS 9 past the start-up screen.

## 2026-12-11 (night): the Radeon's command processor, 2D and 3D engines, and AGP; Mac OS X 10.2 composites its desktop with Quartz Extreme

This section covers the later stages of the Radeon 7500: the command processor, the AGP GART, and the 2D and 3D engines. The register-level details are in the module documentation of `mac_devices::radeon_cp` (command processor, GPU address space, copies from system memory) and `mac_devices::radeon_3d` (3D state, TCL, packets). The rasteriser they draw with is `mac_devices::anubus_gfx::raster3d` ([anubus-display.md](anubus-display.md)).

**Mac OS X 10.2** (the installed disk `G4_OSX_8GB_ID0.hda`, past its Setup Assistant; headless; default monitor) reaches the Aqua desktop at 1600x1200 in millions of colours, drawn by the WindowServer's Quartz Extreme compositor on the Radeon's 3D engine. The menu bar, the Finder's windows with their toolbars and scroll bars, the Dock and the desktop picture are drawn with correct colours, at 256 MB, 1 GB and 2 GB of memory alike. The same 2 billion instructions after the desktop appears: about 340,000 indirect-buffer dwords, 3,600 triangles and 14 million pixels drawn in 3D, and 100 different texture uploads from AGP memory.

What it took, in the order the boot met them:
- **UniNorth's AGP idle bit.** `AppleMacRiscAGP::createAGPSpace` first disables AGP (`setAGPEnable(false)`), which polls UniNorth configuration register `0x98` until bit 0 is set. Read as 0 it waited for ever, and the accelerator (`IOATIR6Accelerator`, which logs "using AGP") never got its aperture. The bridge now reads `0x98` bit 0 set (`agp::STATUS`, `agp::IDLE`). After that the kernel writes `AGP_BASE` (`0x90`) 0, `GART_BASE` (`0x8C`) a table in system memory with an 8 x 4 MB (32 MB) aperture, enables translation (`0x94` = `0x100`, with the invalidate bit pulsed), and sets `AGP_COMMAND` on both ends to `0x07000302`: 8 requests, sideband addressing, AGP enabled, 2x. Fast writes are offered by the Radeon and not by the bridge, so they stay off.
- **The command processor.** The driver puts the ring in AGP space and submits through the PIO port at `0x1000` type-0 packets that write `CP_IB_BASE`/`CP_IB_BUFSZ`: an indirect buffer at an AGP address (`0x0400_0000` up) for each batch, run through the GART.
- **Draws.** The WindowServer's draws are type-3 opcode `0x25` packets with `3D_DRAW_IMMD`'s payload: vertex format `0x8000_4087` (x, y, z, w, a float RGBA colour, s, t, q of unit 0), `VF_CNTL` `0x0006_0334` (a triangle list of 6 vertices, data in the packet, the TCL unit on), two triangles per rectangle.
- **The TCL unit.** With `VF_CNTL` bit 9 the positions go through matrix 4 (vector 16; `SE_TCL_MATRIX_SELECT_1` = `0x3210_DA74`, `MODELPROJECT_0` in bits 3-0): an orthographic projection of the target, for the screen rows `[2/1600, 0, 0, -1]` and `[0, -2/1200, 0, 1]`; the viewport (`SE_VPORT_*`) then takes clip coordinates to pixels. Without the transform the full-screen clear landed off the screen's scissor and covered everything black.
- **Texture coordinates in texels.** `SE_COORD_FMT` is `0x0401_0100`: bit 8, unit 0's coordinates non-parametric. The vertices carry s and t in texels (s = 214 on a 256-wide texture); they are divided by the texture's size.
- **Texture uploads from AGP memory.** Every window's picture is a texture in video RAM (`PP_TXFORMAT` `0x8000_00C6`, ARGB8888 non-power-of-two, or `0x8000_00C0`, A8 for the shadows), filled by a 2D copy the registers start: `SRC_OFFSET` (`0x15AC`) an AGP address and `SRC_PITCH` (`0x15B0`), `DST_OFFSET`/`DST_PITCH` (`0x1404`/`0x1408`) in video RAM, `SRC_Y_X`, `DST_Y_X`, then `DST_HEIGHT_WIDTH` with the source-copy ROP (`DP_GUI_MASTER_CNTL` `0x42CC_36F3`, or `0x42CC_32F3` at 8 bits). Three things were missing:
  - the copy by `DST_HEIGHT_WIDTH` with a ROP that reads the source;
  - the source read from system memory through the GART;
  - the four halves of the pitch/offset registers, whose byte pitches are kept exact: a 103-pixel texture has a 416-byte pitch, which the 64-byte units of `DST_PITCH_OFFSET` round to 384, and the window's right-hand tiles drew as diagonal stripes. (The byte offsets were still rounded down to 1 KB, which broke window shadows; corrected 2026-12-12, next section.)

  Before each upload the driver writes `0x15D4` = 2. The pictures are big-endian ARGB in system memory; read as they are, every pixel had blue at 255. Bits 1-0 of `0x15D4` are taken as the source's byte swap, with `CP_RB_CNTL`'s encoding (2: within 32 bits). This was seen, not found in a document.
- **The screen.** `CRTC_OFFSET` stays `0x8000` (the visible frame at video RAM `0x8000`, pitch 6400). The compositor draws into a full-screen back buffer at `0x75B000` and window surfaces from `0x891000`, and copies the result to the screen with `DST_HEIGHT_WIDTH` copies (`DST_PITCH_OFFSET` `0x1900_0020`). Bit 30 of the pitch/offset words is set on the back buffer and the textures (`0x4400_1D6C`), and `RB3D_COLORPITCH` has bit 16 set: tiling flags. Every surface is kept linear, so they are ignored; the pitch field is bits 29-22.

**Mac OS 9.2.2** with ATI's extensions on reaches the Finder at 1024x768 in millions of colours, drawn by the 2D engine from indirect buffers: windows drag and redraw, menus open, icons and the colour cursor draw. Before that it stopped at the change to millions. What it took:
- **The aperture's size, from the card's FCode.** `ARM_QuerySurface` looped because `ARMQSSynchronize` found no client. The ATI Resource Manager's start-up code (fragment offset `0x4480`) runs `ARMQSInit`, `ARMQSQueryCaps` and `ARMQSRegisterClient` (client `0xB`), then `ARMQSAllocList` for a 32 KB list. That failed (`0x4000`) because `ARM_AllocAGP` (`0x14720`) got -108 (`memFullErr`) from AGPLib's `AGPNewMemory`, and the client was unregistered at once. AGPLib (a Mac OS ROM file fragment) keeps a free list of aperture memory. It seeds the list on first use with a Status call (`csCode` `0x100`) to the `.AGP` driver: the reply's first word is the aperture's size, its third the base. The driver is the ROM file's `uni-north-agp` ndrv. At its initialisation it:
  1. reads `uni-n`'s `device-rev` (it gives up at `0x20`);
  2. finds by `RegistryEntrySearch` the entry with an `AGP_Target` property (the bridge; Open Firmware puts it on `uni-north-agp@b`) and the one with `AGP_Master` (the card), and walks both capability lists for ID 2;
  3. takes the size the card asks for from its `AGP_Address_Block` property (it sets 32 MB there itself for three Rage 128 names; ATI's own FCode sets it on its other cards), capped by a table against the memory's size, rounded down to 256 KB;
  4. allocates a contiguous table of one word per 4 KB page and writes `GART_BASE` (its physical address, with the size in 4 MB units in the low bits) and `AGP_BASE`.
  Our Radeon ROM had no `AGP_Address_Block`, so the size read was zero, the table allocation failed, `GART_BASE` was never written, and the Status reply was all zeros. The ROM now sets `AGP_Address_Block` = 32 MB (`radeon_rom::AGP_ADDRESS_BLOCK`).
- **Host data byte-swapped by `DP_SRC_ENDIAN`.** ATI's driver sends 32-bit pixels for `HOSTDATA_BLT` (`0x94`) little-endian in the packet (white as `FFFFFF00`) with `0x15D4` = 2. Read unswapped, every picture had blue 0: white windows and menu bar were yellow. On the Radeon, `0x15D4` bits 1-0 non-zero now swap host data as `DP_DATATYPE` bit 29 does.
- **`TRANS_BITBLT` (`0x9C`).** Icons on the desktop, in the Apple menu and in notifications come from an off-screen copy with a source colour key: after the GMC and its pitch/offset dwords, `CLR_CMP_CNTL` (`0x0100_0004`: compare the source; 4, left out where equal), the key (0), its mask, then source, destination and size as in `BITBLT`. It was refused, and those icons were missing.
- **The cursor's clear pixels.** The driver writes its 64x64 cursor in mode 3 (bits 22-20 of `CRTC_GEN_CNTL`) with straight colour: clear pixels are `0x00FF_FFFF`, white with alpha 0. Blended as premultiplied (Mac OS X's), the cursor was a white square. A pixel of alpha 0 is now left out in every mode; with Mac OS 9's alphas, 0 and 255, the two rules otherwise agree.

The run: `CP` ring 0 (Mac OS 9 also submits through the PIO port), about 260,000 indirect-buffer dwords from the change of depth to the Finder; type-3 packets `0x91` (PAINT), `0x94`, `0x9A`, `0x9B` and `0x9C`, none refused. `GART_BASE` set and `0x94` = `0x100`.

**Tests.**
- `ppc-g4` `tests/mac_os_x.rs`: `mac_os_x_10_2_composites_its_desktop_on_the_radeon_with_quartz_extreme` (the installed disk, `G4_OSX_FINDER_HD`; the Aqua desktop at 1600x1200, the command processor's indirect buffers, 3D triangles and pixels, uploads from AGP memory, the GART enabled; about 35 seconds).
- `ppc-g4` `tests/mac_os_hd.rs`: `mac_os_9_2_2_draws_its_desktop_with_the_radeons_2d_engine` (the 9.2.2 disk; the Finder in millions with a light grey menu bar, a GART given to UniNorth and enabled, indirect buffers run, no packet refused).
- `ppc-g4` `tests::the_radeon_and_the_agp_bridge_carry_agp_capabilities` (the idle bit); `tests::the_radeon_runs_its_ring_from_agp_memory_and_fills`; `tests::the_agp_gart_maps_aperture_pages_to_system_memory`.
- `mac-devices`:
  - `radeon_cp::tests::a_register_copy_reads_its_source_from_agp_memory` (the pitch/offset halves, an exact pitch, the source through the bus master, video RAM's length back);
  - `radeon_cp::tests::the_queue_reports_free_entries_and_runs_pio_packets`;
  - `radeon_3d::tests::mac_os_x_draws_a_rectangle_of_two_triangles` (opcode `0x25`, format `0x8000_0007`);
  - `radeon_3d::tests::the_tcl_unit_takes_vertices_through_the_selected_matrix` (the vector registers, matrix 4, the viewport, the vector memory in a save state);
  - `rage128::tests::a_register_copy_through_dst_height_width`;
  - `rage128::tests::the_radeons_source_byte_swap_applies_to_host_data`;
  - `rage128::tests::the_radeon_draws_its_colour_cursor_over_the_picture` (now with a clear white pixel);
  - `r128_engine::tests::trans_bitblt_leaves_out_the_source_pixels_of_the_key_colour`;
  - `radeon_rom::tests::the_fcode_names_the_node_and_carries_its_properties` (`AGP_Address_Block`);
  - the `anubus_gfx::raster3d` tests.

**Runner.** `of_prompt` `ACT` steps `cp` (the command processor's counters, pixels per 3D target, textures missing, uploads and textures sampled, the CRTC and memory controller), `tcl` (the TCL registers, the viewport and the matrices), `pk`/`pkdump` (now with the 3D and type-0 packets the Radeon runs); `BREAKFROM=M` (run at full speed before single-stepping to `BREAKPC`) and `BREAKTRACE=n` (the next n instructions after a hit); `PCILOGFILE` is written again with the whole run at the end; `BREAKTOC=1` (the TOC around r2 and the stack frame at each hit); `DUMPRAM` and `DUMPVA` (with `DUMPFETCH`) now also at the end of a run without `PROFILE`.

**Not verified:**
- the tiling flags (bit 30 of the pitch/offset words, `RB3D_COLORPITCH` bit 16) against a real card;
- `0x15D4` as the source's byte swap in any documentation;
- lighting, texture matrices, fog and the other TCL state (Quartz Extreme was not seen to use them);
- any OpenGL application (the 3D path under Mac OS 9 through RAVE was checked 2026-12-12, next section);
- under Mac OS 9: QuickTime video and games on the Radeon (Monitors' depth and resolution switches were checked 2026-12-12);
- the `AGP_Address_Block` value of ATI's own Radeon 7500 FCode (32 MB was chosen), and what `TRANS_BITBLT`'s other compare functions do.

## 2026-12-12: the Radeon 7500 checked under Mac OS X 10.2 and Mac OS 9.2.2

Headless runs (`of_prompt`, `RAGE=5157`) on scratch copies of `G4_OSX_8GB_ID0.hda` and `G4_9.2.2_Sparse_2047MB_ID0.hda`, through the checks the previous section left open. Four faults were found and fixed: two in the 2D engine (byte offsets, the scissor) and two in the 3D engine (the depth clear, the order of float colours).

**Mac OS X 10.2** (512 MB, `OSX=1 FIREWIRE=1`, the desktop at about 15,000 M instructions):
- **Quartz Extreme's status.** 10.2 (build 6C115) has no command-line `system_profiler`: `/usr/sbin/system_profiler` does not exist; it came with 10.3. Its Apple System Profiler lists the card only as "AGP(AGP)" under PCI, without details or a Quartz Extreme line. The I/O Registry shows the accelerator (`ioreg -l` in Terminal). The card's node (`ATY,Rage6`, `model` `ATY,RV200`) has `AGP_Master`, `AGP_Address_Block` `0x02000000` and `IOAGPCommandValue` `0x07000302` (AGP on, 2x, sideband), with an `IOAccelerator` client whose `IOGLBundleName` is `ATIRadeonGLDriver`; the bridge has `AGP_Target`. The WindowServer draws every frame with the 3D engine (`cp`: thousands of triangles every few seconds, none skipped). `dmesg` has "ATIRadeon: using AGP" and no error, hang or timeout.
- **Window shadows: fixed.** A gap about 10 pixels wide broke every window's bottom shadow about 245 pixels from its left edge, where the edge faded out and back in. The shadow is drawn in tiles 256 texels wide, each its own A8 texture (`PP_TXFORMAT` `0x8000_00C0`). Every tile held the first tile's pixels, starting with the left corner's fade. The tiles are uploaded from AGP memory one after the other out of one picture, with the source 256 bytes further each time. The model kept `SRC_OFFSET` and `DST_OFFSET` only in 1 KB units (the offset field of the pitch/offset registers), so every tile started at the first. The byte offsets are now exact: a write to `SRC_PITCH_OFFSET` or `DST_PITCH_OFFSET` (or `DST_PITCH_OFFSET_C`) also sets `SRC_OFFSET`/`SRC_PITCH` or `DST_OFFSET`/`DST_PITCH`, a copy the registers start adds the offsets' part below 1 KB (`r128_engine::Defaults::offset_low`), and the fetch from AGP memory reads that far. The uploads' register writes were not captured; the evidence is the shadows, continuous since.
- **The genie effect.** Command-M on Terminal: the window bends down into the Dock over about 40 M instructions, drawn as a textured mesh, and its miniature in the Dock is a small copy of the window. The same in thousands of colours.
- **Menus and the Dock.** The File menu draws over the windows with its pinstripes; the Dock's bar is translucent over the windows behind it.
- **Displays.** The monitor is "Emulated DDC", offering 640x480 to 1600x1200. Switched 1600x1200 to 1280x960 at 75 Hz, then 1024x768, then millions to thousands (`CRTC_GEN_CNTL` `0x0331_0300`): each mode drew correctly, the compositor drew on in 3D into a 16-bit target (pitch 2048 bytes at 1024 wide), and a window minimised with the genie in thousands.

**Mac OS 9.2.2** (256 MB; this run's NVRAM started it at 1600x1200):
- **Monitors.** The monitor is "Emulated DDC", with 256, Thousands and Millions, and resolutions from 640x480 to 1920x1080. Millions to Thousands at 1600x1200, then 1024x768, then 256 colours (`CRTC_GEN_CNTL` `0x0331_0200`), then Millions (`0x0331_0600`): each mode drew correctly, nothing was refused. In 256 colours the desktop pattern drew as one flat colour; that was not compared with a real machine. After 256 colours to millions, a one-pixel magenta column (`0xFF7FFF`) was left on the inactive Control Panels window's edge; it went when the window redrew and did not come back. Its cause was not found.
- **Stray columns: fixed.** One-pixel columns of wrong colours stood beside the Monitors control panel's buttons, labels and list. ATI's driver sends `HOSTDATA_BLT` pictures in rows padded to four pixels and cuts them with the scissor, its right edge at the picture's end. The scissor's bottom is 768 on a 1024x768 screen, and full-width blits clip at 1024. The Radeon's `SC_BOTTOM_RIGHT` is therefore exclusive (the X.org driver also adds one to both edges); the Rage 128's stays inclusive. Drawn inclusive, the first filler column showed.
- **2D with the 3D engine.** ATI's driver draws the scroll-bar thumb of a list (in Monitors, 16x38 pixels) as a textured rectangle (primitive 8, ARGB8888 textures) on the screen, with the 3D engine. It drew correctly.
- **3D: QuickDraw 3D through RAVE.** The disk has no 3D program, so two 3DMF models were put on a second disk (`HD2FOLDER`, MacBinary files of type `3DMF`, creator `ttxt`) and opened in SimpleText, which shows them with QuickDraw 3D's viewer. Its interactive renderer draws through RAVE, and the RAVE engine is ATI's `ATI Radeon 3D Accelerator`. It draws into an off-screen target (16-bit, pitch 768 bytes) with a 24-bit depth buffer under the test LESS, with HyperZ on (`RB3D_ZSTENCILCNTL` `0xD000_0012`: bits 28 and 31, depth compression and decompression), then copies the target to the window. Two faults:
  - **The depth clear.** The box's 12 triangles drew no pixel. Before drawing, the engine writes `RB3D_DEPTHCLEARVALUE` (`0x1C30` on the R100) = `0x00FF_FFFF`, `RB3D_ZMASKOFFSET` (`0x1C34`) = 0 and `RB3D_ZCACHE_CTLSTAT` (`0x3254`) = 5, then sends `3D_CLEAR_ZMASK` (`0x32`) with first tile 0, count `0x2A0` and a mask. With HyperZ the chip marks the tiles cleared, and they then read as the clear value. The packet did nothing here, so the depth buffer kept old values and the test failed everywhere. It now fills the buffer with the clear value. A unit of the count is two 8x8 tiles side by side (16 pixels of a band of 8 rows): 672 units cover the 384-pixel-wide buffer's 28 bands, 222 rows rounded up. The first of the two packets comes before a depth buffer is set and does nothing. Mac OS X sends none.
  - **The colour order.** The red box (0.9, 0.2, 0.1) drew blue. The vertices (format `0x8000_0006`: x, y, z and a float colour and alpha) carry the colour blue first, and the control word's bit 6 (RGBA order) is clear. The bit now orders float colours as it does packed ones. Mac OS X's float colours are all greys (red equal to blue), so it is unaffected.

  Since then the box draws lit and smoothly shaded in its own colour, and turning it with the viewer's rotate tool draws the visible faces in front: 1,200 triangles over two drags, none skipped.

**Tests.**
- `mac-devices`:
  - `radeon_cp::tests::register_copies_start_at_the_byte_offsets` (a source 256 bytes past a 1 KB boundary in AGP memory, a destination 64 bytes past one; a later `SRC_PITCH_OFFSET` resets `SRC_OFFSET`);
  - `r128_engine::tests::the_radeons_scissor_leaves_out_its_bottom_right_edge` (and the Rage 128's takes it in);
  - `radeon_3d::tests::clear_zmask_clears_the_depth_buffer_to_its_clear_value`;
  - `radeon_3d::tests::float_colours_follow_the_colour_order_bit`;
  - `radeon_3d::tests::mac_os_x_draws_a_rectangle_of_two_triangles` and `the_tcl_unit_takes_vertices_through_the_selected_matrix` now give their orange blue first, as bit 6 clear means.
- The boot tests of the previous section pass unchanged.

**Runner.** `of_prompt` `HD2FOLDER=folder`: the folder packed into an HFS disk (MacBinary files decoded with their types) behind the ATA driver of the boot disk `HD`, as the second disk.

**Not verified:**
- the exact tile walk of `3D_CLEAR_ZMASK` beyond a first tile of 0, and what its mask selects;
- whether bit 6 also orders float specular colours (not modelled: specular is not drawn);
- OpenGL under Mac OS 9 (no OpenGL program on the disk), games and QuickTime video (since checked: Quake III Arena and the QuickTime sample movie, next section);
- the magenta column after 256 colours to millions;
- Mac OS X's save state and load on the Radeon (M10 step 6; since checked, next section).

## 2026-12-12 (later): a saved state under Quartz Extreme; OpenGL and QuickTime under Mac OS 9 on the Radeon

Headless runs (`of_prompt`, `RAGE=5157`, 512 MB) on scratch copies of `G4_OSX_8GB_ID0.hda` and `G4_9.2.2_Sparse_2047MB_ID0.hda`. Four more faults were found and fixed, all in the 3D path.

**Mac OS X: a state saved and loaded (M10 step 6).**
- A state (`ss`, `G4SAWTH4`, about 600 MB with 512 MB of RAM) was saved on the Aqua desktop after 16,000 M instructions, with 4,082 triangles composited and none skipped.
- It was then loaded into a new machine (`STATE`, with the disk copy `ss` makes). After the load, the command processor sat idle until something changed on the screen: an idle desktop is not recomposited, and the pointer is the hardware cursor.
- Command-M minimised a window into the Dock with the genie, the File menu opened, and Command-N opened a window with its shadow. That was 1,457 ring submissions and 3,460 triangles, none skipped or refused, with no stall.
- Loading the same state again inside the run (`ld`, as the app's Load State does) and repeating the actions gave the same counts. The counters of the command processor are not part of a state; they restart from 0.

**Mac OS 9: OpenGL with Quake III Arena 1.30.**
- The Quake3 folder of its CD was put on a second disk (`HD2FOLDER`), and the application opened from the Finder.
- The game switches to 640x480 in thousands, plays id's and its own films as OpenGL textures, and loads `q3dm1` from its console.
- ATI's OpenGL renderer (`OpenGLRendererATI`) draws the world with `3D_RNDR_GEN_INDX_PRIM` (`0x23`): vertex arrays in AGP memory through the GART, as big-endian floats swapped by `SE_CNTL_STATUS` = 2.
  - The format is `0x8000_0188`: x, y, z, a packed colour and two pairs of texture coordinates, the lightmap on the second unit.
  - The vertices pass through the TCL unit with the model-projection matrix in vector memory (`SE_TCL_MATRIX_SELECT_1` = matrix 4); the HUD comes as `3D_DRAW_IMMD` in window coordinates.
  - The depth buffer is 16-bit with HyperZ, cleared each frame by `3D_CLEAR_ZMASK` (`0x960` units for 640x480).
  - The sky is drawn first, with the viewport's z scale 0 and offset 1 (`glDepthRange(1, 1)`).
- Four faults:
  - **`WAIT_FOR_IDLE`** (type-3 `0x26`, one word, `0x1111_1111`) was refused. It is now taken: every packet here is done before the next is read.
  - **ARGB4444 textures** (`PP_TXFORMAT` low bits 5, e.g. `0x8000_8845`: 256x256 with alpha in the map) were not read. The HUD's numbers and the crosshair drew as flat boxes. The rasteriser now has the format (`raster3d::Format::Argb4444`).
  - **No clipping.** The rasteriser took clip coordinates straight to the window, so a wall reaching behind the eye came out inverted across the whole screen with depths below 0, clamped to 0. The depth buffer read 0 almost everywhere (301,296 of 307,200 pixels in a dump), every later triangle failed the test LEQUAL, and the picture froze on a stale frame (Quake does not clear its colour buffer). Triangles in clip coordinates (`State::project` with a viewport) are now cut to -w <= z <= w before the viewport, Sutherland-Hodgman in the vertices' order so the winding and culling hold. Window-coordinate draws are not cut. Since then the level draws as it should: the sky, the arena, the weapon, the HUD and the player's face.
  - **4:2:2 YUV textures:** see QuickTime below.
- Not checked: turning or moving in the game (the runner's mouse and the typed `+right` did not reach it as input: the latter went out as chat), longer play, the frame rate, and Quake III's other renderer settings.

**Mac OS 9: QuickTime.**
- QuickTime Player 5's Sample Movie, after its "Get QuickTime Pro" dialog, plays through ATI's video driver.
- Each frame is uploaded as a texture of format 11 (`PP_TXFORMAT` `0x8B`, non-power-of-two, its size in `PP_TEX_SIZE_0`) and drawn as a rectangle by the 3D engine. The texture offset's low bits are `4` (`PP_TXOFFSET` bit 2, macro tiling in the R100's layout); the picture came out right reading it untiled.
- Formats 10 and 11 were not read, and the movie's rectangle drew white. They are now 4:2:2 video, BT.601 video range:
  - format 11, ATI's `YVYU422`, is U, Y0, V, Y1 in memory, as for the Rage 128's scaler (`raster3d::Format::Uyvy`);
  - format 10 is Y0, U, Y1, V (`Format::Yuyv`; not seen in a guest).
- The QuickTime logo now plays in its colours to the end (0:03).

**Tests.**
- `mac-devices`:
  - `radeon_3d::tests::wait_for_idle_is_taken_and_does_nothing`;
  - `radeon_3d::tests::texture_format_5_is_argb4444`;
  - `raster3d::tests::argb4444_packs_alpha_first`; `textures_in_every_format_and_filter` now includes ARGB4444;
  - `raster3d::tests::triangles_are_cut_at_the_near_and_far_planes`;
  - `raster3d::tests::yuv_pairs_read_as_rgb`.
- The release boot tests `mac_os_x`, `mac_os` and `mac_os_hd` pass with the clipping in place.

**Not verified:**
- the tiled layouts of `PP_TXOFFSET` bits 2-3 (macro and micro tiling): nothing here reads them, and the one tiled-looking texture read correctly untiled;
- clipping against the side planes (x and y): triangles are cut only at the near and far planes, and the scissor and the target's edges trim the rest;
- format 10's byte order, which was not seen in a guest;
- the app's own window for any of this.

## XPRAM lives in the flash NVRAM; Mac OS X's time zone (2026-12-12)

- The Mac OS and Mac OS X keep XPRAM in the flash NVRAM's `APL,MacOS75` partition (signature `0xA0`, `0x510` bytes in the user's NVRAM), whose data starts with XPRAM byte 0 (`NuMc` at `0x0C`). The PMU's 256 bytes of PRAM differed from it in 38 bytes and lacked `NuMc`.
- Mac OS X 10.2 reads the machine location's `gmtDelta` (XPRAM `0xEC`, 4 bytes, the low 24 bits sign-extended) in `ApplePlatformExpert::registerNVRAMController` and subtracts it, with the 1904 epoch, from the PMU clock's local time in `getGMTTimeOfDay`. With 0 there the clock read as UTC.
- `nvram::set_xpram` and `Sawtooth::set_xpram` write into that partition and reseal the bank's Adler-32. The desktop puts the host's time zone there at each build ([desktop-app.md](desktop-app.md), "The guest clock and the host's").

## Return to Castle Wolfenstein under Mac OS X on the Radeon: RGBA8888 textures (2026-12-12)

**The report.** Return to Castle Wolfenstein (the Mac release, `Wolfenstein SP`, a Carbon CFM application run from its CD image) switched the screen to 640x480 and showed a grey letterboxed band, with faint shapes like rows of text in it.

**Reproduced headless** (`of_prompt`, `RAGE=5157 OSX=1 FIREWIRE=1 RAM_MB=512`, a scratch copy of `G4_OSX_8GB_ID0.hda` and the user's NVRAM, the game's ISO as `CD`). After the desktop, the game was opened with Go to Folder (`/Volumes/Wolfenstein/Wolfenstein`), its name typed, then Command-O. The frame then matched the user's screenshot. The command processor ran about 2.3 million indirect-buffer dwords and 29,000 triangles, with nothing refused or skipped. Its counters listed three textures it could not read, about 3,380 draws each:
- `PP_TXFORMAT` `0x8000_8947`: 512x256, the film's frame;
- `0x8000_4447` (16x16) and `0x8000_3347` (8x8).

All three are format 7 with bit 6 (alpha in the map): the R100's `RGBA8888`, a 32-bit word `0xRRGGBBAA`. `Wolfenstein SP` uses them for its films and menus. Their `PP_TXOFFSET` values end in `C`, so bits 2-3 (macro and micro tiling) are set. As with Mac OS X's other tiled surfaces, the model's 2D engine uploads every surface linearly, so the texture is also read linearly.

**Fix.** `raster3d::Format::Rgba8888`, which `radeon_3d` maps from format 7.

**Tests.**
- `raster3d::tests::rgba8888_packs_alpha_last`, and the format added to `textures_in_every_format_and_filter`;
- `radeon_3d::tests::texture_formats_5_and_7_are_argb4444_and_rgba8888`, with the film frame's offset with its tiling bits; DXT1 (12) is still not read.

**Since the fix**, resumed from a state saved in the grey screen:
- the intro film plays (letterboxed). Its sound was not heard: the codec's output had about 1.1 s above a peak of 300 in some 150 s; see the next section;
- after about 15,000 M instructions, the main menu draws with its title, its pictures and the options from PLAY to QUIT.
- The command processor drew 5.7 million triangles; no texture was missing, nothing was skipped or refused.

**Not verified:** playing a level, input in the game, its frame rate, and the app's own window.

## Return to Castle Wolfenstein's sound: the game is short of processor, and the software 3D takes the host's time (2026-12-12)

**The report.** No sound in the game (in a level). System Preferences' alert sounds played, "delayed and slow".

*(Superseded by "Mac OS X's sound: the DMA interrupt was delivered about 80 times a pass", below: the sound path did not work under Mac OS X.)* **The sound path works.** Headless runs from a state saved in the level (`of_prompt`, the profile's settings, `ws:N` logging the codec's output) were used. The Screamer's DBDMA output ran and the codec was not muted. `reg1` was `0x600` (headphones muted, speaker on, gain 27571). In the game's console, `s_info` reported 22,050 Hz stereo, unmuted, with `sound/music/l_briefing_1.wav` as the background track. What reached the codec depended on the guest's instruction rate. `/play sound/music/l_briefing_1.wav` gave:
- **at 100 MIPS:** a peak of 2,364, with 663 samples above 300 in 800 M instructions;
- **at 450 MIPS:** a peak of 24,006, with 11,013 samples above 300.

*Correction (2026-12-12, night):* these runs did not run at the rates named. `of_prompt` set `MIPS` before loading the state, and the state's own rate (`bus.mips`, 100, as the app saved it) replaced it. It is now applied after the load. The runs differed in length, not in rate, and neither result shows the music playing: 11,013 samples above 300 is under 1% of the output. With the rate applied, from the app's newest state, `/play` of the same file over 16 guest seconds gave:

| Rate | Peak | Samples above 300 |
|---|---|---|
| 100 MIPS | 6,414 | 2,145 |
| 200 MIPS | 747 | 802 |
| 300 MIPS | 675 | 340 |

The game's console confirmed the file was loaded ("is a stereo wav file"). The music stays almost silent at every rate, so the processor's rate is not the cause, and the conclusions below that depend on it are withdrawn. *The cause, found later:* the sound DMA's interrupt was delivered about 80 times per pass through the ring (see "Mac OS X's sound" below).

`/s_mixahead 1` at 100 MIPS raised the peak to 5,782. The game mixes ahead (`s_mixahead`, 0.2 s) once a game frame. When a frame takes longer than that in guest time, the DMA position passes what was mixed and the output is mostly silence. Nothing in the emulated hardware drops the sound.

**The host cannot give the game that rate.** (The figures in this paragraph are instructions run against host time, which stand; the guest rate was 100 MIPS throughout, see the correction above.) Six guest seconds in the level at 100 MIPS (600 M instructions) took 13.5 s on the development host, against 45 s for 2,700 M at 450 MIPS. That is about 55-60 M instructions a second either way, while this machine's JIT runs other software at 150-280. The time goes to the Radeon's 3D: with the triangles not drawn (a temporary switch), the same run took 4.7 s.

In those six seconds the game drew 518,000 triangles. The edge test ran on 151 M pixels and 137 M of them were inside: 25 M failed the depth test, 0.9 M the alpha test, and 111 M were stored, all on the 640x480 screen. That cost about 65 ns a fragment, of which:
- texturing and combining (bilinear, two textures) took 4.9 s;
- blending and storing took 1.9 s;
- edges, interpolation and depth took the remaining 3.3 s.

The app's `Pace` brings the rate down to 100 MIPS, its floor, when frames run over. At that rate the game itself mixes too little, and the guest still runs below real time. The app's audio queue then plays its 50 ms prebuffer and runs dry, again and again. That is the "delayed and slow" sound of the alerts as well.

**Made faster (exact):** `raster3d`, the CPU rasteriser shared with the Anubus display's compositing.
- Channel values are unpacked through tables, not divisions.
- A power-of-two repeat wraps with a mask.
- `floor` is done in integers, since baseline x86-64 calls the library for it.
- Bilinear sampling wraps each axis once, not each of its four texels.
- `combine` fetches only the inputs its operation reads.
- The perspective weights take one division, not three.
- Each row is tested only across the span its edges allow, ending at the first pixel out (`row_span`). Each edge's test is monotonic along a row, and a cut is kept only when the pixel beyond it is out by that edge's own test.

The level's frame came out identical except 12 bytes off by 1 (the perspective weights' rounding). The depth weights keep their three divisions: a reciprocal changed 500,000 depth decisions in six seconds between coplanar surfaces. The 3D time went from 8.9 s to 7.9 s.

**What would make the game playable** is the Radeon's 3D on the host GPU: the VSA-100's design (`voodoo2::vsa_gpu`, a GPU copy of the card's memory kept in step with the host's) applied to the Radeon. Without the drawing, the processor alone would keep real time at about 200 MIPS. *Done (next section):* with the GPU the host runs the level at 200 MIPS faster than real time. That did not bring the music back (see the correction above).

**Tests:** `raster3d::tests::row_spans_leave_out_no_covered_pixel` (3,000 triangles, slivers and ones reaching off the target, against the edge test over every pixel; it fails when a span is cut at the crossing). The rasteriser's existing tests pass unchanged.

**Not verified:** sound in the app's own window at any setting. (The GPU path: next section.)

## The Radeon's 3D on the host GPU (2026-12-12)

The Radeon 7500's 3D engine can draw on the host's GPU through wgpu (`mac_devices::radeon_raster`, the mirror and the choice of backend; `radeon_gpu`, the wgpu backend, under the `gpu` feature; shaders `radeon.wgsl`, `radeon_draw.wgsl`, `radeon_pack.wgsl`). The CPU rasteriser (`anubus_gfx::raster3d`) stays the reference and the fallback. The desktop app uses the GPU unless the profile says `[slots] radeon_3d = "cpu"`. The setting is on the Expansion Slots page under the AGP card, and is taken while the Mac runs. `RADEON_3D=cpu|gpu` in the environment wins over it. Without a usable adapter the card draws on the CPU, and the page and the start-up warnings say why.

**Design (the VSA-100's, `voodoo2::vsa_gpu`).**
- The GPU holds a copy of the card's 64 MB of video RAM in a storage buffer.
- Two dirty sets of 4 KB pages keep the copies in step. Pages the host changed go up before the next GPU draw. Pages the GPU drew come down before the host reads or writes them.
- A draw renders into an RGBA8 colour texture and a Depth32Float texture (2048 pixels a side, the R100's limit). The target's rectangle is unpacked from the buffer into them before the first draw and packed back by a compute pass when something else needs the memory: another target, a texture read from the drawn area, a fill over it, or a read by the host.
- Consecutive draws to one target share a render pass.
- Depth is kept as `zi * 2^-bits`, which is exact in f32. The depth buffer's stencil byte is kept through a pack.

**What stays on the CPU.**
- Clipping, culling, the viewport and the triangles' bounds come from `raster3d::window_triangles`, the same code the CPU path runs, so both backends cover the same triangles.
- The GPU interpolates `attr*q` and `q` linearly and divides per fragment, which gives `raster3d`'s perspective weights.
- Draws `radeon_raster::gpu_takes` refuses fall back to the CPU, over memory brought down first: an L8 target, a write mask covering part of a channel, a target wider than 2048, more than three combiner stages, or a misaligned surface. The rows they drew go up before the next GPU draw.

**Coherence.** Every other path to video RAM goes through the mirror:
- the frame-buffer aperture (`fb_read` and `fb_write`, eight bytes at a time);
- the 2D engine (each packet brings everything down first and marks the bytes it wrote: `r128_engine::packet_written`);
- the command processor's register writes into video RAM, and AGP copies sourced from it;
- `3D_CLEAR_ZMASK` (a compute fill on the GPU);
- the display (`Rage128::sync_display`, before each frame is shown: the shown frame and the cursor's image);
- save states: `Sawtooth::sync_rasterisers` before a save; `adopt_3d` after a load or a reset hands the GPU to the new card and uploads its memory whole.

`fb_peek` reads without syncing, for the debugger. The PCI Radeon is not wired to the GPU; only the AGP card is.

**Measured** (`of_prompt`, a state the app saved in a Return to Castle Wolfenstein level at 640x480). The run's own start-up, about 1.3 s, is taken out of the times below.
- **CPU against GPU, for the same 600 M instructions** (six guest seconds at the state's 100 MIPS): 11.2 s on the CPU, 5.0 s on the GPU. 5,920 draws went to the GPU and none to the CPU.
- **The guest rate on the GPU** (`MIPS` applied after the load, from the app's newest state, 16 guest seconds):

  | Rate | Host time | Against real time |
  |---|---|---|
  | 100 MIPS | 6.9 s | 2.3 times as fast |
  | 200 MIPS | 12.3 s | 1.3 times as fast |
  | 300 MIPS | 19.9 s | 0.8 times |

  The host's cost grows more slowly than the rate: the GPU's work follows the game's frames, not its instructions.
- **Frame against the CPU's:** of 307,200 pixels, 553 differ by more than 3 levels in a channel, and 2 by more than 64. They are at triangle edges, where the two rasterisers can disagree on a pixel centre.
- **Sound:** no better at any rate (see the correction in the section before; the cause was the sound DMA's interrupt, "Mac OS X's sound" below).
- **Mac OS X 10.2's desktop at 1280x1024** (Quartz Extreme, from the same state after `/quit`), two windows minimised into the Dock with the genie effect, 800 M instructions (at the state's 100 MIPS):
  - 1,973 draws on the GPU;
  - the frames identical to the CPU's (0 pixels differ);
  - 3.45 s on the GPU against 3.43 s on the CPU. The desktop's 3D is light, so the backend makes no difference there.

**Tests:**
- `radeon_gpu::tests`:
  - `the_gpu_draws_what_the_cpu_draws_in_argb8888` and `..._in_rgb565`: shaded, depth-tested and perspective-textured triangles, a depth-equal second pass with two textures, a `DstColor`/`SrcAlpha` blend and an alpha test, and alpha blending, against `raster3d`. Fewer than 2% of pixels differ, depth is within 4 units of 24 bits, and the stencil byte is kept.
  - `a_fill_after_draws_clears_what_they_drew`.
  - `the_card_keeps_video_ram_coherent_around_the_gpu`: through `Rage128`, a host write before a draw, a 2D `PAINT` between draws, a state saved and loaded between draws, and a switch back to the CPU.
- `radeon_raster::tests`: the mirror moves only the pages each side changed, a renewed mirror uploads whole, what `gpu_takes` refuses, and the state words where the shaders read them.
- `mac-desktop`: the setting's round trip and its live edit.
- The GPU tests skip, saying so, only on a host without an adapter. Any other wgpu error fails them.

**Not modelled, on either backend:** the stencil test (the CPU reference has none either). **Not verified:** the app's own window with the GPU path in a long session; other games; the PCI Radeon.

## Mac OS X's sound: the DMA interrupt was delivered about 80 times a pass (2026-12-12)

**The report.** Under Mac OS X 10.2, Return to Castle Wolfenstein was almost silent: under 1% of output samples above 300, at any processor rate. Alert sounds played, but late and slowly.

**Not the game.** `osascript -e 'say "the quick brown fox jumps over the lazy dog"'` in Terminal, from a fresh boot, played its first 0.3 s in three fragments and then nothing, with the output channel still running. All Mac OS X sound was affected.

**What the guest did** (`of_prompt`'s `sd` and `sm` steps):
- **The output program** (AppleDBDMAAudio) is a ring of 512 `OUTPUT_MORE` descriptors of 128 bytes (32 frames each; 16,384 frames, 0.37 s at 44.1 kHz) over two pages. The last descriptor interrupts and branches back to the first (command `0x003C`).
- **The ring map.** Mac OS X wrote the speech just ahead of the channel for 0.2 s. Then its writes ran ahead of the hardware: gaps, chunks written up to a quarter of the ring ahead, two chunks written out of order. After the first pass, nothing was written at all.
- **The engine's status block** (`IOAudioEngineStatus`: version 2, loop count, last loop time, erase head; at physical `02EAF008` in that run, found by searching RAM for the time base of the last pass). Its loop count went 0, 76, 160, 244 at successive passes, not 0, 1, 2, 3.

**The cause.**
- The driver's interrupt filter calls `takeTimeStamp` at every interrupt, which counts one pass of the ring.
- The model held the source's line high for `DMA_PULSE_CYCLES` (1,024 device cycles, about 13,000 instructions at 100 MIPS) after the descriptor's interrupt.
- `Mpic` delivers an edge-sensitive source again if its line is still high after the end of interrupt. That rule was kept for Mac OS 9.2.2's CD driver (ATA source `0x0C`).
- Mac OS X makes sources `0x09` and `0x0A` edge-sensitive, and its handler is short, so it ran about 80 times within one pulse.
- CoreAudio's position for the stream (loop count times the ring, plus the time since the last pass) therefore ran far ahead of the channel. Clients' samples were mixed where the hardware was not, or judged late and dropped.
- Short alerts fall mostly within the first pass, so they partly played.

**The fix** (`KeyLargo::advance`): while a sound channel's source is edge-sensitive, the descriptor's interrupt is only the latched edge (`Mpic::edge`), and no line is driven, so it is delivered once. While the source is level-sensitive, the line is held for the pulse as before. `Mpic::is_level_sensitive` was added for this. The ATA cells' pulses are unchanged.

**Checked** (headless):
- **Speech:** with the fix, the loop count goes up by 1 a pass, the writes stay just ahead of the channel, and the sentence plays whole: 2.93 s with only the pauses between words, 206,902 samples above 300 against 18,490 before.
- **Return to Castle Wolfenstein**, from a state saved before the fix: Mac OS X's audio engine recovers once the count moves by 1 a pass. `/play sound/music/l_briefing_1.wav` plays continuously, with 81% of samples above 300 and a peak of 15,429. The level's own sound plays continuously (peak 10,073), and two shots reach 24,873.

**Ruled out on the way:**
- **The time base.** Open Firmware's `timebase-frequency` is 24.9 MHz: a quarter of the 99.63 MHz bus frequency in the configuration record (`CONFIG_RECORD + 0x14`; it is not measured, and a 200 MHz value there stops Open Firmware before its prompt). The model's time base runs at 50 MHz. Mac OS X's clock nevertheless keeps guest time (`date +%s` moved 10 in 10 guest seconds), so it does not take its rate from that property. Booting with the time base at 25 MHz changed nothing in the sound.
- **The processor's rate:** see the correction in the section on the game's sound.

**Tests:** `tests::a_sound_ring_interrupts_once_a_pass_on_an_edge_sensitive_source` runs a looping ring like Mac OS X's and ends each interrupt as soon as it arrives. Edge-sensitive, it requires one delivery a pass and no held line; level-sensitive, a held line. With the line held regardless of sense, as before, it fails.

**Mac OS 9.2.2.** Mac OS 9 also leaves sources `0x09` and `0x0A` edge-sensitive, so the change reaches it too. The alert sound tests (`--test mac_os_hd`) and the CD's start-up (`--test mac_os`) pass. With this change `mac_os_starts_from_a_disk_on_a_pci_scsi_card` failed at its own timing (Mac OS Install stopped at 231,071 blocks), and it failed at 99 and 101 MIPS with or without the change. Neither failure comes from the sound interrupt: the causes and the fixes are in the next section, which replaces the table of transfer-rate factors that stood here.

**Runner:** `of_prompt` now applies `MIPS` after `STATE` (a state's own rate had replaced it, so earlier "rates" from states were all the state's 100 MIPS). `ACT` gains `sd:M` (the output channel's descriptors, their buffers' contents and interrupt times) and `sm:M` (the ring map; `SMSTATUS=hex` adds the status block).

**Not verified:**
- the app's own window and speakers;
- the Beige G3, whose Heathrow interrupt model and DMA pulses are separate and were not looked at (it is not documented as running Mac OS X);
- sound input under Mac OS X (source `0x0A` has the same change, but no recording was made).

## The 53C875's commands take time; an OpenPIC edge is delivered once; the Installer's heap (2026-12-12)

`mac_os_starts_from_a_disk_on_a_pci_scsi_card` failed in two ways that depended on timing: before the Installer started at 99 and 101 MIPS, and with "Problems were encountered reading the source file "Big System Morsels"" at about 231,071 blocks. Three separate things were found. Two were faults of the emulator or the test and are fixed. The third is in the guest and is not.

**1. The test's volume check (a test fault).** `volumes()` reads the File Manager's VCB queue (`$358`) through the processor's current address translation. When the run stopped inside the nanokernel (MSR `0x1000`, `DR` clear, PC `00F12C68`), the same addresses were physical and the queue read as empty. This is what made one delivery per OpenPIC edge look as if it "broke Mac OS 9.2.2" on 2026-12-10: screenshots under both rules show Drive Setup's "Initialization was successful" and the volume on the desktop. `volumes()` now runs the machine on, 100 instructions at a time, until `MSR[DR]` is set (the G4's and the G3's tests).

**2. The 53C875 finished work inside the register write that started it (the 99 and 101 MIPS failure).** Since 2026-12-07 a data phase takes bus time, but anything without one was still instant. A `SELECT` of an ID with no target raised the selection time-out (`SIST1` STO) before the write of `ISTAT` SIGP or `DSP` returned, and a command with no data (TEST UNIT READY) raised its completion the same way.
- ATTO's driver starts a command from task level by setting SIGP while the SCRIPTS sit in `WAIT RESELECT`. With the interrupt up inside that write, it arrived before the driver had finished recording the request it had just started.
- At 100 MIPS the device slice happened to end elsewhere. At 99 and 101 MIPS, during the bus scan at start-up, the interrupt landed inside that window: the driver took it and never issued another command. The screen stayed grey and the machine idled from about 2.73 billion instructions on.
- The driver sets `STIME0` to `0x0C` (204.8 ms), so on hardware a scan of an empty ID takes that long.

*The fix (`mac_devices::sym53c875`).* Nothing completes inside the write that starts it:
- a `SELECT` of a present target takes `SELECT_CYCLES` (392 device cycles, 50 µs);
- a `SELECT` of an absent one waits `selection_timeout_cycles(STIME0)`: 100 µs doubled SEL - 1 times, so 204.8 ms as ATTO sets it (250 ms with the timer off, where the real chip waits for ever), and only then raises STO; `ISTAT` ABRT or a reset cancels the wait (`selecting`, saved, default false);
- a command takes `COMMAND_CYCLES` (the ATA drives' 0.5 ms) before its data or status;
- data keeps `transfer_cycles` (5 MB/s), unchanged;
- `advance` spends the cycles it is given phase by phase, so time left over when one wait ends counts towards the next.

**3. The OpenPIC delivered one edge several times (found while tracing the CD).** `Mpic::asserted` treated an edge-sensitive source as pending while its line was high as well as while its edge was latched. A DBDMA interrupt holds its line for 1,024 device cycles (about 13,000 instructions), so Mac OS 9.2.2 took each CD transfer's interrupt on source `0x0C` about five times, and the drive's own interrupt (`0x14`) waited behind the repeats. The rule had been kept only because of the test fault in 1. Now an edge-sensitive source is pending only while its latched edge is (`Mpic::asserted`); a line still high after the end of interrupt is not delivered again. Level-sensitive sources are unchanged, and so is the sound channels' handling ("Mac OS X's sound").

**What was checked and was not at fault.**
- *DMA completion against the interrupt.* The card's data is in guest RAM before the status phase and the interrupt, and the ATA cells' likewise. The new unit test asserts it for the card.
- *Clear-on-read registers.* The driver reads `DSTAT` and `SIST0`/`SIST1` once per interrupt and handles `ISTAT` INTF. No interrupt condition was lost: no aborts, no CHECK CONDITIONs, and 11 phase mismatches, all expected ones.
- *The CD and the card together.* Passing and failing runs read the same CD blocks with the same data, and the ATAPI sense sequence is the same.

**4. The "Big System Morsels" stop is the Installer running out of its own heap (not fixed).** At the stop the Installer's application zone (`ApplZone` at `$2AA`, about 800 KB) has 23,904 bytes free and `ResErr` (`$A60`) is -108, `memFullErr`, followed by -61. Runs that finish go as low as about 13,000 bytes free without an error. The two kinds of run read identical data. They differ in the sizes the Installer chooses for its buffers, which follow how its asynchronous reads and writes happen to interleave: after a flush a failing run re-acquired a 207,344-byte buffer where a passing one took 89,616, and the error followed a 12,400-byte allocation a little later.

(2026-12-26: traced to the allocation, the last section. It is the Installer engine's heap, as said here, and not the fault that stopped Mac OS 8.5's Installer on the Beige G3 with the same words.)

It does not depend on the card or on either fix:

| Changed for the run | Stops |
|---|---|
| The card's rate 40 MB/s instead of 5 | 1 of 7 |
| The CD's rate 3.6 MB/s | 0 of 7 |
| Both | 1 of 7 |
| 256 MB of memory (the stop moves to about 226,620 blocks) | 3 of 14 |
| 50 to 400 MIPS | 1 of 14 (70 MIPS) |
| No SCSI card: the same install onto a disk on KeyLargo's ATA cell, 20 instruction rates | 1 of 20 (109 MIPS, 231,220 blocks) |
| One delivery per edge, or the old rule | both, at different timings |

Earlier sessions ruled out the JIT and the instruction cache. So the 2026-12-07 conclusion that instant transfers caused the stop was too strong: transfer time changed how often it happened.

**Results.** With the three changes, ten runs of the test: the transfer time scaled by 7/8, 1 (the model's), 9/8 and 10/8 at 100 MIPS, and 97, 98, 99, 101, 102 and 103 MIPS at the model's rate (the scaling and the rate were read from the environment for these runs only). All ten install in full (681,709 to 682,293 blocks) and start from the card. Before, the model's own configuration stopped in the Installer, 10/8 left a disk that did not start, and 99 and 101 MIPS never reached the CD's desktop.

The test can still meet the Installer's stop at some timing, as the table shows. It now says so itself: after the install it requires more than 600,000 blocks written ("Mac OS Install stopped early"), not a failed start-up from the disk left behind.

**Tests.**
- `mac_devices::sym53c875::tests::nothing_completes_inside_the_write_that_starts_it`: a selection of an absent ID started by SIGP raises STO only after `783 << 11` cycles; TEST UNIT READY's completion comes only after the selection and command times; a READ's data is in RAM before its interrupt; ABRT cancels a waiting selection.
- `ppc_g4::tests::the_openpic_latches_an_edge_until_it_is_acknowledged`: a pulse still high after the end of interrupt is not delivered again.
- The boot tests that copy disks (`mac_os_mounts_a_disk_on_a_pci_scsi_card`, `mac_os_starts_from_a_disk_on_a_pci_scsi_card`, the G3's and the desktop's SCSI card tests) hold their folder in `mac_core::fixtures::ScratchDir`, removed when the test ends or panics. Folders still left behind come from runs killed from outside.

**Not verified.**
- Whether Mac OS Install 9.2.2 has the same heap limit on a real G4 with a fast CD drive, or whether an emulator fault (in the Memory Manager's or File Manager's path, not the devices') feeds it. The allocation that fails was not caught, only the state just after it.
- The real chip's selection and command overheads; 50 µs and 0.5 ms are the ATA model's figures.
- `STIME0` values other than `0x0C`, and the timer off.
- ~~The G4's `anubus` suite with the OpenPIC change (it needs `G4_SYSTEM_DISK`, not set here).~~ Run 2026-12-13 with `G4_SYSTEM_DISK` set to `disks/G4_9.2.2_Sparse_2047MB_ID0.hda` (the suite's default; the fixture collection under `ANUBUS_FIXTURES_DIR` holds no G4 disk) and `--nocapture`: no `skipped` line, and all three tests pass (`mac_os_opens_the_anubus_display`, `mac_os_starts_on_the_anubus_display_alone`, `monitors_switches_the_size_and_the_depth`; 35 s). The earlier full run of the suite had also run them, in 55 s; the remark that it skipped was wrong.

## 2026-12-13: what the Blue and White G3 changed here

The Blue and White G3 (docs/ppc-g3.md, the last section) is built in `ppc-g3`, not here, but it shares code with this machine:

- **The sound cell** (`mac_devices::screamer::Screamer`) gained the Burgundy codec's registers (`burgundy`, off on this machine). The fields are in the saved state, and a state's layout has no field names, so **the format is now `G4SAWTH5`**; a format 4 state is refused by its header. Tests: `ppc-g4/src/tests.rs` (formats 1 to 4 refused) and `mac-desktop/src/g4.rs`.
- **Nothing else of this machine changed.** The Blue and White does not use UniNorth, KeyLargo, the PMU or the OpenPIC. Its New World pieces are its own: the variables are CHRP partitions in a plain 8 KB NVRAM (`ppc_g3::nvram_chrp`), without this machine's leading `nvram` partition, generations and Adler-32 (`ppc_g4::nvram`); its bridge is a DEC 21154 (`mac_devices::pci_bridge`), which this machine has no use for.
- **The two firmware updaters differ.** This machine's ROM is a binary image behind the updater's script ("The boot ROM from the 4.2.8 updater"). The Blue and White's `G3 Firmware` file is all script: Forth that builds the image from base-85 text (`mac_core::fw_update`).
- **The `anubus` suite** was run on 2026-12-13 with `G4_SYSTEM_DISK` set: its three tests pass (the note at the end of the section before this one).

Run after the change (release, with the fixtures): the unit tests (65), `open_firmware` (12), `mac_os` (5), `mac_os_hd` (4) and `anubus` (3) pass. `big_disk` (1), `mac_os_x` (4) and `two_gigabytes` (2) were run later the same day, after the G3's Cuda and time-base changes, and pass.

## 2026-12-13 (later): Warcraft III on the Radeon under Mac OS X: normals, lighting, the texture matrix; S3TC; the video overlay

Found from a state saved in the app at Warcraft III's campaign screen (Mac OS X 10.2, the Radeon 7500, 512 MB): the terrain and models were drawn in rainbow colours or as black shapes, and there was no pointer. Three things were missing in `mac_devices::radeon_3d`, none of them in the host-GPU backend: the software rasteriser drew the same picture.

**The vertex's normal.** Every draw of the game is immediate (packet `0x25`) with vertex format `0x8004_4087`: x, y, z, w, **a normal of three floats (bit 18, `VF_N0`)**, a float colour r, g, b, a, then s, t, q. The decoder did not know bit 18, so the normal was read as the colour (the rainbow) and everything after it was three floats out. A vertex's order is now: position, w, blend weights (their count in bits 17-15; skipped), the normal, the colours, fog, the texture coordinates (`decode_lit_vertex`).

**The TCL unit's lighting** (`Rage128::tcl_lighting`, `Lighting::shade`). `SE_TCL_LIGHT_MODEL_CTL` (`0x226C`) bit 0 turns it on (the game writes `0x141`, and `0x00C0_0140` for what it draws unlit), bit 3 normalises normals, bits 17-16, 19-18 and 21-20 are the sources of the emissive, ambient and diffuse colours: 0 "already in the lights", 1 the material registers, 2 the vertex's colour, 3 its specular. Apple's OpenGL driver uses source 0 throughout: it loads each light's colours already multiplied by the material and adds the emissive colour into the scene's ambient light. Where things are:

| What | Where |
|---|---|
| Light `i`'s ambient, diffuse, specular colour | vectors `64 + i`, `72 + i`, `80 + i` of the vector memory |
| Its position in eye space, or direction to it | vector `88 + i` |
| Its spot direction or half vector | vector `96 + i` |
| Its attenuation: quadratic, linear, constant | vector `104 + i` |
| The scene's ambient light; fog; the eye | vectors 122, 123, 124 |
| A light's control, 16 bits a light, two a register | `SE_TCL_PER_LIGHT_CTL_0`-`3` (`0x2270`): bit 0 on, bit 3 local (a position), bit 6 range attenuation (`0x49` for the game's lights) |
| The model-view matrix, the matrix for normals | `SE_TCL_MATRIX_SELECT_0` (`0x225C`) bits 3-0 and 19-16 |
| The material | `0x2210` emissive, `0x2220` ambient, `0x2230` diffuse, `0x2240` specular (four floats each), `0x2250` shininess |

A lit vertex's colour is the emissive colour, the scene's ambient light and, for each light on, its attenuated ambient and N.L times its diffuse colour. Its alpha is the material's diffuse alpha unless the vertex's colour is the diffuse source. (Taking the vertex's alpha with source 0 was tried: the orc, the panels and the logo vanished, their vertices carry 0 there.) **Not modelled:** specular light, spot lights, the range cut-off, two-sided lighting, fog (`PP_CNTL` bit 22). The register and vector layout is as the open-source driver for this chip has it and as this one game uses it; nothing else has exercised it.

**The texture matrix, and where the pointer was.** The game hides the hardware cursor (`CUR_HORZ_VERT_POSN` `0x7FF0_7FFF`, parked off the screen, with the cursor still enabled in `CRTC_GEN_CNTL`) and draws its own pointer as a textured quad whose texture is a sheet of pointers; a texture matrix picks the cell (Apple's driver loaded rows `[1, 0, 0, -0.1247]`, `[0, 1, 0, 0.0009]`, `[0, 0, 0, 1]`, `[0, 0, 1, 0]`). Without the matrix the quad showed an empty corner of the sheet. A unit's coordinates now go through its matrix (`SE_TCL_MATRIX_SELECT_1`, `0x2260`, bits 19-16 for unit 0 and 23-20 for unit 1) when `SE_TCL_OUTPUT_VTX_SEL` (`0x2258`) has bit 3 of the unit's field set (the fields from bit 16, four bits a unit; `0x0218_0003` at the pointer's draws) and `SE_TCL_TEXTURE_PROC_CTL` (`0x2268`) has bit 4 + n: rows 0, 1 and 2 applied to (s, t, 0, 1) give s, t and q. Generated coordinates (sphere map, eye linear) are not modelled. So the missing pointer was never the hardware cursor, which is composited over a 3D picture as over any other (`render_xrgb`; unit test `the_radeon_draws_its_colour_cursor_over_the_picture`, and the overlay test below draws it over video).

After the three changes the campaign screen is right on both backends (the lit orc, the terrain, the panels, the logo, the game's hand pointer following the mouse). Headless: `STATE=<the state> RAGE=5157 OSX=1 FIREWIRE=1 RAM_MB=512 HD=.. HD2=.. CD=<Warcraft III.toast> RADEON_3D=cpu|gpu ACT="w:300;m:60,40;s:out.ppm;cp;tcl" cargo run --release -p ppc-g4 --example of_prompt` on copies of the state's disks; `cp` prints the kinds of draw seen (`CpState::draw_kinds`: opcode, vertex format, control, `PP_CNTL` and the light model), `tcl` the TCL registers and matrices.

**S3TC textures.** `PP_TXFORMAT` formats 12, 14 and 15 are DXT1, DXT2/3 and DXT4/5 (`raster3d::Format::Dxt1`/`Dxt3`/`Dxt5`, four-texel blocks of 8 or 16 bytes, decoded texel by texel in `Surface::read`; a level's pitch is its width in blocks times the block's size). A draw with a compressed texture is made on the CPU even with the GPU backend chosen (`gpu_takes`). **No guest has sent one**: the Warcraft III state uses formats 3, 4 and 5 only, so the format numbers and the bytes' order within a block are from the published register definitions and untested against a driver.

**The video overlay** (`Rage128::overlay`, `draw_overlay`; registers in `rage128::ov0`). With `OV0_SCALE_CNTL` (`0x420`) bit 30, the overlay's picture replaces the frame inside its window where the colour key allows: window from `OV0_Y_X_START`/`END` (`0x400`/`0x404`; x counts from 8 left of the picture on this chip), source format in bits 11-8 (3, 4, 6 RGB; 10 planar 4:2:0; 11 Y0 U Y1 V; 12 U Y0 V Y1), the source's planes at `OV0_VID_BUF0`-`2_BASE_ADRS` (`0x440`; 1 taken as U and 2 as V), pitches at `0x460`/`0x464`, the source's left and right in `OV0_P1_X_START_END` (`0x494`), vertical step `OV0_V_INC` (`0x424`, a 20-bit fraction), the key in `OV0_GRPH_KEY_CLR_LOW`/`HIGH` (`0x4EC`/`0x4F0`) with `OV0_KEY_CNTL` (`0x4F4`: graphics key function in bits 6-4, 0 never, 1 always, 4 inside the range, 5 outside), compared in the bits the display's depth has. It is drawn after the frame and before the cursor; with the GPU backend the source planes are fetched from the GPU's copy of video memory first. **Not verified against a guest:** no movie was played on it. QuickTime's movies under Mac OS 9 on this card already showed before this (the 2026-12-12 section), so they do not depend on it; whether any guest here (Mac OS X's QuickTime, DVD Player, a game's intro movie) turns the overlay on was not seen, and the horizontal scale is taken from the window and source widths, not from `OV0_H_INC`.

**Textures in AGP memory: the game's films** (later the same day). Starting the campaign, the film's sound played over a white picture. The film is not on the overlay: each frame is a 4:2:2 rectangle texture (`PP_TXFORMAT` `0x8B`: format 11 with the rectangle bit, 800x368 from `PP_TEX_SIZE` `0x0170_0320`, pitch `0x660` + 32) whose `PP_TXOFFSET` is `0x0406_9000`, in AGP space (`MC_AGP_LOCATION` `0x05FF_0400`): Apple's OpenGL leaves the frames in the application's memory and the card reads them through AGP. `texture_unit` only knew textures in video RAM, so the unit had none and the quad (packet `0x29`, vertex format `0x80`, nine a film frame) came out white; `CpState::textures_missing` named it. Now `Rage128::fetch_agp_textures` reads such a texture through the bus master before a draw, bytes in memory order, into a stretch past the end of video RAM (as `radeon_agp_source` does for the 2D copies), `texture_unit` reads it there, and video RAM is cut back after the packet. Such a draw is made on the CPU even with the GPU backend (the GPU's copy of video RAM does not hold it); both backends give the same picture of the film's frame from the user's state. The texture is fetched whole at every draw that uses it (about 600 KB a frame here). **Not verified:** the film from start to end in the app; the `PP_TXOFFSET` endian bits for AGP textures (0 here); other formats there.

**The TCL unit clips to the viewport** (the same evening). In a game the console's panels showed the world through their openings, the minimap showed terrain, and a black polygon lay over the bottom left of the view. The panels' textures (ARGB1555 tiles) really have transparent openings: on a real card nothing is behind them, because the world is drawn in a viewport of its own (`SE_VPORT` scale 319.98, -180.49, offset 320, 196.5: rows 16 to 377 of 640x480) and each portrait in another (scale 36.5, -34, offset 201.5, 422: 73x68 pixels at (165, 388)), and the TCL unit clips what it draws to the view volume. The portrait's backdrop is a quad far larger than its window (bounds 54,305 to 270,480 unclipped: the black polygon). `radeon_draw` now cuts the scissor to the viewport's rectangle (offset plus and minus the scale, rounded) for a draw through the TCL unit when `SE_CNTL` bit 24 applies the viewport; vertices already in pixels are held to the scissor alone, as before. Both rasterisers take the scissor, so both are right (checked from the user's state). The near and far planes are still not clipped (the depth test and `w` do what they did). *A trap while looking:* the runner's `w:20` (20 M instructions) is less than one game frame at the state's 150 MIPS, so a screenshot after it shows the frame the state was saved with whatever the code does; `w:300` shows a new one.

**Why the game answers slowly, and one cost removed.** Measured from the same state (`of_prompt`, the new `jit` step: counters, wall time and instructions since the last one; `MIPS` set after the load; eight guest seconds each, the GPU backend):

| Guest rate | Draws | Frames a second (about 690 draws a frame) |
|---|---|---|
| 100 MIPS | 10,206 | 2 |
| 150 MIPS (the state's) | 32,103 | 6 |
| 300 MIPS | 105,203 | 19 |
| 450 MIPS | 181,178 | 33 |

The game is short of processor, as Return to Castle Wolfenstein was: its frame rate follows the instruction rate more than in proportion, and the pointer is drawn by the game, so at 150 MIPS everything on the screen answers six times a second. Nothing in the devices holds it back (no wait on the card was found; the draws all go to the GPU, none to the CPU). Of the processor's time at 100 MIPS, 38 % is in Mac OS X's `libGLImage.dylib` (`0x90E2_0000`), called from the ATI driver (`0x041C_3B4C`) under the game's `glDrawElements` (`0x004E_BFDC`): about 23 textures of 32x32 with their smaller levels, and one of 512x512, are converted again every frame (about 51,500 instructions for a 16x16 level) and then copied into video RAM from AGP memory by the 2D engine. Whether the game really respecifies them every frame, or the driver believes they were lost, was not found.

On the host, 1,800 M instructions at 300 MIPS took 7.35 s with the GPU backend (245 M a second), 2.59 s of it in the card: and 1.24 s of that was 2,756 blocking read-backs of everything the GPU had drawn. Each of those texture copies ran `radeon_agp_source` and `Rage128::engine_packet`, which brought all of video RAM down before the 2D engine touched it. Now `r128_engine::touches` says before a packet runs which bytes it may read or write (the destination's rows inside the clip as one span, a copy's source; `None` for the scaler and for coordinates below zero, which still bring down everything), and only those pages come down; `radeon_agp_source` brings down only source words that lie in video RAM. The same run takes 6.28 s (287 M a second), with 161 read-backs left: the copy of the finished frame, once a frame. The CPU rasteriser takes 18.2 s for the same run (13.3 s in the card), so it cannot keep this game at real time at any rate. The pictures on the GPU and on the CPU after the run differ in 24,862 pixels of 307,200 by more than 3 levels and in 1,016 by more than 64, all in the world's view (filtering and edges; not compared before this change).

**Not verified:** the frame rate in the app's window and the rate its pacing settles at (it saved the state at 150 MIPS; the headless figure suggests 200 to 250 now); Return to Castle Wolfenstein with these changes; where the other 1.7 s in the card goes in detail (about 0.4 s in 6,478 submissions to the GPU, 0.8 s in the 3D packets: vertex fetches, lighting, triangle set-up); the processor's own share (about 370 M instructions a second here).

**Playing it: the selection box, the right button, the wheel, the sound** (from the user's state `G4_OSX_8GB 2026-12-13 17.58.03_warcraft3_4.state`, a base with units).
- *The box drawn while dragging was missing* (the units were still selected). It is a line strip (`SE_VTX_FMT` primitive 3, ten vertices, green); so is the minimap's white view rectangle (five vertices, its alpha fading). `draw_prims` skipped primitives 2 (line list) and 3 (line strip) as `draws_skipped`. Now each segment is drawn as a quad one pixel wide reaching half a pixel past its ends (`line_quad`: the offsets are made in window pixels and taken back through the viewport and `w`), never culled. Both rasterisers draw the box and the minimap's rectangle (CPU and GPU frames differ in 117 pixels by more than 64). The width registers are not read: every line is one pixel. A line exactly on a pixel boundary lands on one of the two rows.
- *The right button did nothing*: the app sent the G4 only the left one. `Sawtooth::usb_mouse_button(n, down)` presses one button of the USB mouse and keeps the others; the desktop sends the host's right and middle buttons (see [desktop-app.md](desktop-app.md)). The report descriptor always had three buttons, so this works in a state saved before it.
- *The wheel*: the USB mouse's report descriptor has a wheel now (usage `0x38`, the report's fourth byte), sent in the report protocol only; a host that set the boot protocol (Open Firmware, Mac OS 9's start-up) still gets three bytes. Mac OS X reads the descriptor when it finds the mouse, so the wheel works after a restart, not in a state saved before.
- *Edge scrolling "scooted by"*: Mac OS X keeps its own time from the time base, which follows the guest rate, so the game sees no jumps in time. At about 6 frames a second the game notices late that the pointer has left the edge, so the view overshoots. Not measured; the cure is the frame rate. *A trap for the runner:* `of_prompt`'s `p:`/`c:` find the pointer from the hardware cursor; in the game the cursor is the game's own, `pointer()` answers (32755, 32769), and `point_at` pushes the mouse into the edge for 1,200 frames, which scrolls the view off the map (black). Use relative `m:` moves in games.
- *The Quartz Extreme test* (`mac_os_x_10_2_composites_its_desktop_on_the_radeon_with_quartz_extreme`) stopped at Mac OS X's login window: the user's disk no longer logs in by itself. Its one account has no password, so the test clicks the user (at (769, 647) of 1600x1200, with the pointer taken from the hardware cursor) and presses Return when it sees the login window (a light panel in the middle, no menu bar).
- *The sound was scratchy in the app*: eight guest seconds recorded headless (`WAV=`) at 150 and at 300 MIPS have no silent 10 ms stretch and no jump between samples over 8,000. The game's mixer keeps up, so the scratches come from the app's queue running dry when the emulator's frames arrive unevenly (see [desktop-app.md](desktop-app.md), the queue's reserve).

**Tests** (`mac-devices`): `radeon_3d::tests::{a_texture_in_agp_memory_is_fetched_for_the_draw, the_tcl_unit_clips_to_the_viewport, a_line_strip_is_drawn_a_pixel_wide}`, `r128_engine::tests::a_packets_reach_is_known_before_it_runs`, `hid::tests::the_mouse_reports_its_wheel_in_the_report_protocol_only`; `ppc-g4`: `tests::the_usb_mouse_reports_its_right_button_apart_from_the_left`; `radeon_3d::tests::{a_vertex_holds_its_normal_before_its_colours, the_tcl_unit_lights_a_vertex_by_its_normal, the_tcl_unit_moves_texture_coordinates_by_the_texture_matrix}`, `raster3d::tests::s3tc_blocks_are_read_texel_by_texel`, `rage128::tests::the_radeon_shows_its_video_overlay_where_the_key_colour_is`. There is no test that loads the Warcraft III state: it needs the user's two disks and the game's CD.


**Texture conversion in Warcraft III: the game's own uploads, not evictions** (2026-12-13, last). A profile of the game at play (the `of_prompt` runner's `hits` step) put about 38% of the guest's instructions in libGLImage's pixel conversion (loaded at `0x90E20000`), called from the ATIRadeon GL driver (bundle text at `0x04058000`, size `0x16F000`; the call at `0x041C3B4C`, from `_gldModifyTextureLevel` at `0x0405E1BC`). The backtrace (`bt:0`) leads through GLEngine (stripped, at `0x02670000`) to the game's own `glTexSubImage2D` at `0x004EF610`. Per 50 M instructions the game replaces 21 16x16 textures and 2 of 256x256. Mac OS X's GL keeps a copy of each texture in the format the card takes. The Radeon has no 32-bit format GLEngine pairs with the game's source here, so the copy is ARGB4444. libGLImage's generic path converts each component through floating point (integer to float by the `0x4330` constant, a switch per component), about 228 instructions a texel: 19.9 M for a 256x256 texture with its mipmaps, about 52 K for a 16x16 one.

Nothing in the card's model leads there: the conversions follow the game's `glTexSubImage2D` calls, so they are the game's own uploads and not textures evicted for want of VRAM or AGP space and loaded again. There is no register or device-tree change to make, and no regression test was added; the cost is the guest's own work, and only a faster guest rate lowers it. Not checked: whether a texture is ever evicted later in a longer game.

New `of_prompt` steps: `jit` also prints the exact counts in parentheses; `hits:M:pc,pc,...` single-steps M million instructions and prints how often each listed address was arrived at, most first; `bt:N` samples the processor N times a million instructions apart (`bt:0`: once, where it is now), printing the pc, the link register and up to twelve return addresses from the stack's back chain.

## 2026-12-13 (night): the Radeon's 2D and its picture on the host GPU; the Anubus card's command ring from a guest

Before this, the GPU backend for the Radeon's 3D (`radeon_gpu`, the section "The Radeon's 3D on the host GPU") kept a copy of video memory on the GPU, but any 2D packet made it send its queue and bring its targets down, so the host could run the packet on its own copy. Every picture was also made on the CPU from that copy. Both are now done on the GPU.

**2D packets on the GPU.** `r128_engine::gpu_plan` decides whether a packet is plain enough for the GPU:
- the colour compare is off;
- the write mask is full;
- the brush is solid;
- pixels are 1, 2 or 4 bytes;
- the ROP is `F0`, `00` or `FF` for a fill, `CC` for a BITBLT, or `CC` for HOSTDATA (colour, or mono with a background).

Such a packet becomes `GpuOp::Fill`, `Copy` or `Put` (the host's pixels uploaded), clipped by the scissor as the CPU engine clips. `RadeonMirror::engine_packet` queues the ops beside the triangles, and anything else takes the old path: send the queue, bring the targets down, run on the CPU.

A copy goes through a scratch buffer, out and then in, so overlapping rectangles copy as the engine does. 2D no longer forces a send, so the queue could now grow without bound: Warcraft III's state panicked with "Buffer binding 2 range 268435456 exceeds max binding size". The queue is now sent when it holds 16 MB of data or 65,536 ops (`send_if_large`).

**The picture on the GPU.** `Rage128::present_xrgb` makes the 32-bit frame the window shows. When the GPU holds any of the shown frame, it runs `radeon_present.wgsl`: one compute pass over the frame, then a copy down of the finished picture. Otherwise the host makes the picture as before (`sync_display`, `render_xrgb`).

The shader does in integers what the host's code does:
- the frame at 8 bits through the palette, at 15 and 16 bits (555 and 565), and at 24 and 32;
- the `OV0` overlay in its formats 3, 4, 6, 10, 11 and 12, scaled, with its colour and chroma keys, as `draw_overlay` does;
- the mono and ARGB hardware cursor, as `draw_cursor` does.

Its parameters (`Rage128::present_words`) are the mode in words 0-4, the overlay's registers in 5-21, the cursor in 22-30 and the palette in 32-287. The desktop's G4 (`g4.rs`) and a Rage 128 or Radeon in a PCI slot (`pci.rs`, `nth_screen_update`) present through it.

**Checked:**
- `radeon_gpu::tests::the_gpu_presents_the_picture_the_host_makes`: 5 depths, 7 overlay settings and 4 cursors (140 pictures), identical to the host's to the pixel.
- (2026-12-14) `the_2d_engine_on_the_gpu_draws_what_the_cpu_draws_at_every_depth`: at CLUT8, 1-5-5-5, 5-6-5, 24 and 32 bits, one card drawing on the GPU and one on the CPU from the same random video RAM run 17 packets (solid and ROP fills, PAINT_MULTI past the edges, BITBLT overlapping in four directions and by one pixel along a row, cut at the edges, BITBLT_MULTI, colour and one-bit HOSTDATA at odd widths, a packet scissor, a pattern brush and an XOR copy that the host draws, then a copy over them); after each packet the GPU's presented picture equals the host's bit for bit, and at the end 512 KB of video RAM matches. 14 of the packets run on the GPU at 8, 16 and 32 bits, none at 24 (the host draws 24-bit).
- (2026-12-14) `the_gpu_presents_overlays_and_cursors_at_the_edges`: 5 depths, 8 overlay settings (hanging off the left, right and bottom edges, scaled down and up, odd first column, odd source and window widths in 4:2:0 and both 4:2:2 orders, RGB formats, keying outside and video AND graphics) and 9 cursors (mono and ARGB modes 1-3 off the right and bottom edges, 63 columns or rows hidden, entirely off screen): 360 pictures, identical to the host's.
- `the_card_keeps_video_ram_coherent_around_the_gpu`, extended: an overlapping BITBLT and host-data colour and mono blits, run on the GPU and read back by the CPU.
- `r128_engine::tests::plain_fills_and_copies_are_planned_for_the_gpu`: seven planned cases and the refused ones.
- The tests ran on an AMD RX 7900 XT under Vulkan (`cargo test --release -p mac-devices --features gpu`). A deliberately broken shader failed them.

**In Warcraft III** (`states/G4_OSX_8GB 2026-12-13 13.55.07_Warcraft3.state`, a film playing through the overlay, and `warcraft3_4`, the game's view):
- The `of_prompt` runner's `s` step now makes the picture both ways and compares them. Both states gave 0 pixels different, and both pictures look right.
- Before it times anything, the step drains the GPU's queue, so the timing is the picture's own. At 640x480 the GPU made it in 0.32-0.48 ms and the host in 0.53-0.73 ms, the host's time including bringing the frame down. The first picture takes about 1.5 ms, for set-up.
- The last line of the runner's `radeon 3d` report adds the 2D packets run on the GPU and the pictures made there.
- Warcraft3_3 at 300 MIPS, 1,800 M instructions headless, with 2D on the GPU: 6.30, 6.44 and 6.47 s. With 2D on the CPU (a switch since removed): 7.28 and 6.99 s. That is about 10% less host time.

**The Anubus card's command ring from a guest** ([anubus-display.md](anubus-display.md), "The command ring"). The test is `tests/anubus.rs`, `a_guest_draws_through_the_command_ring_and_through_the_radeon`, with the console on the serial port, because Open Firmware with two display cards otherwise keeps no prompt there. It puts the card in slot 4 beside a Radeon 7500, reaches the prompt and finds the card's node (`@1a`). It then runs PowerPC code in RAM in real mode: the code fills rectangles through the ring, then through the Radeon's registers. The payloads are `mac_devices::anubus_gfx::payload`, shared with the G3's test.

The code is written into RAM after the JIT may have compiled those addresses for an earlier payload, so the test calls `cpu.invalidate_code` first; without it, the second payload ran the first one's code. It also steps in 256-instruction runs to the final `b .`, because with 1 M steps every count came out at exactly 250 a fill.

At 100 MIPS:

| | Ring | Radeon registers |
|---|---|---|
| 64x64 fills | 10.0-10.7 us and 11.2 guest instructions a fill | 18.5 us and 8.1 |
| 8x8 fills | 0.2-0.3 us | 0.6 us |

**Not verified:**
- the 2D ops on other GPUs or backends (only Vulkan on one AMD card);
- 2D packets with a ROP other than those above, or with the compare on (they take the CPU path, as before);
- the picture at sizes other than the states' 640x480 and the unit tests' small frames;
- the Mac OS 9 desktop through the GPU present (it goes to the host path unless 3D has drawn).

## 2026-12-13: a black screen after quitting Warcraft III (2D blits from AGP memory)

Quitting Warcraft III under Mac OS X (from `warcraft3_4.state`) left the screen black, and it stayed black. The cause is in `RadeonMirror::engine_packet` (`radeon_raster.rs`). A blit whose source is in AGP memory reads it from a stretch the host stages past the end of video RAM (`radeon_agp_source`), in the host's copy only: the GPU's mirror covers video RAM alone. The check that every op of a packet planned for the GPU lies within memory measured against the host's buffer, staged stretch included (`self.vram.len()`). So the window server's blits of the desktop from AGP memory after the game went to the GPU, which copied from memory it did not have (black). The check now measures against the mirror (`ops_fit(ops, m.len())`), and such a blit takes the CPU path.

Test: `radeon_gpu::tests::the_card_keeps_video_ram_coherent_around_the_gpu` now also blits from a source staged past the end of video RAM and reads the result back. It passes with the fix and fails without it (`cargo test --release -p mac-devices --features gpu`, on the AMD RX 7900 XT under Vulkan).

**Not verified:** the fix in the app's window with the user's state.

## 2026-12-14: the Radeon's draws allocate nothing; the boot ROM from the updater with `extract-rom`

**Draws without allocation.** The Quake II profile ([ppc-core.md](ppc-core.md), "Quake II on the G4, profiled") put the Radeon's draw path in `mac-devices` as the largest cost outside compiled code, much of it in allocations: every draw packet built new lists of vertices, lit vertices, triangles and texture stages, and every ring packet and indirect buffer a new list of dwords. These lists now live in the command processor's state (`radeon_cp::CpState`, not saved): `draw_buffers` (`radeon_3d::DrawBuffers`: the decoded vertices with their normals, the transformed vertices, the triangles, the texture stages, and for the Rage 128's indexed draws the indices and the primitives kept), `gpu_wins` (the triangles in window coordinates for the host GPU), `packet` and `ib_lists` (one list for each level of indirect-buffer chaining). A draw takes `draw_buffers` out of the state, clears and fills the lists, and puts them back, so once they have grown to the largest draw nothing is allocated. The host GPU's planning (`radeon_gpu`: the passes, their parameter blocks and the runs of triangles of one pipeline) fills lists kept from one submission to the next in the same way.

Tests: `radeon_3d::tests::repeated_draws_reuse_their_lists` (the lists' capacities do not change over repeated draws) and `radeon_cp::tests::ring_and_indirect_packets_reuse_their_lists`. The pictures are unchanged: the Radeon and Rage 128 3D tests pass as before. **Not measured:** the gain in a game; the profile was not repeated.

**The boot ROM from the 4.2.8 updater.** The G4's firmware file is not a Forth script like the Blue and White G3's but a binary (type `fw99`, in an NDIF image inside the updater's StuffIt archive). Its layout, as read from the file (and written up in `mac_core::fw_update`'s module doc):

- The Forth loader comes first; the binary header starts at the offset whose 32-bit word equals the file's length. It gives the ROM's size in 64 KB units, the header's length (20 bytes and 24 per section), the build, the date and the fill byte; the section count is the header's last byte.
- Each 24-byte section gives a type, flags (`0x80` present, `0x01` summed, `0x02` per-model records, `0x04` kept from the old flash), the position in the file, the offset in the ROM, the size, the stored length and an Adler-32. The Adler-32 covers the section as placed in the ROM (after the fill), less its last word, and is stored in that last word.
- The per-model section holds 0x90-byte records: a length, a product number, a 12-byte name, and a 128-byte configuration record whose last word is the Adler-32 of its first 0x7C bytes. The updater carries 26 models' records; the ROM is built with one of them.
- The file's last word is the Adler-32 of everything before it.

`fw_update::binary_rom(file, Some("Sawtooth"))` builds the ROM and checks every sum; with the `Sawtooth` record the result is the known 4.2.8f1 image byte for byte (CRC32 `EF98482C`). `fw_update::firmware_in_update` finds the firmware file in a MacBinary or NDIF image, a StuffIt archive holding one, or a plain volume, and says when a `.smi`/`.img`/`.dmg` was copied without its resource fork. The command line is `mac-disk-manager extract-rom UPDATE [OUT.rom] [--model NAME] [--force]`: with no model on a file that has several, it lists them; it names the ROM from `rom_db` only when the CRC matches (the other models' images share the build but not the bytes) and never writes over a file without `--force`. Fixture test: `fw_update::tests::the_g4_update_gives_the_sawtooth_boot_rom`. **Not done:** the same action in the disk manager's window.

## 2026-12-26: the ATA cells' interrupts in order; the "Big System Morsels" stop traced

**The ATA cells.** They had the Beige G3's fault ([ppc-g3.md](ppc-g3.md), "Mac OS 8.5 installs"): a command that ended with a DMA transfer was done in the same instant as its last byte, so the drive's interrupt came with the channel's. They also let a channel started while the drive was still working on its command move the data at once. Now (`ppc-g4` `ata.rs`):
- the channel's interrupt is out with the last byte, and the drive's comes `ATA_STATUS_CYCLES` (0.5 ms) later (`AtaCell::data_moved`);
- a channel started while the drive is busy waits for it (`mac_devices::ata::BusyDrive`, moved there from `ppc-g3`).

The G3's other half, an acknowledge that did not take the line down, has no counterpart here. Heathrow has a clear register; the OpenPIC takes the channel's interrupt as one edge and forgets it when the processor acknowledges it (`Mpic::acknowledge`, and `the_openpic_latches_an_edge_until_it_is_acknowledged`).

**It does not cure "Big System Morsels".** Mac OS Install 9.2.2 from its CD onto a blank disk on the ATA cell, 128 MB, 20 instruction rates from 60 to 400 MIPS:

| | Installed | Stopped |
|---|---|---|
| Before | 18 | 2 (60 and 400 MIPS) |
| With the change | 18 | 2 (80 and 100 MIPS) |

So the change only moves which rates stop. It stays because it is the order a real drive and channel have, and the one 8.5's driver needs.

**What the stop is.** Traced from a state just before it (80 MIPS), every negative result up to the engine's error 2232, the one that shows this alert:
1. The engine ("Installer Engine", its own program with a 2,048,000-byte partition) reads the source ahead into handles and queues them, up to 250, for writing. It asks for one more and gets -108, `memFullErr`. No read failed.
2. It is prepared for that: it writes the queue out to free the memory, and tries again.
3. But writing begins with opening a resource file, and that open gets -108 too, for there is no memory left for it. The engine gives up, and names the file it was reading.

How far reading runs ahead of writing decides whether it gets there, hence the dependence on timing.

**Checked by giving it memory.** On a scratch copy of the CD's image with only the engine's `SIZE` raised by 4 MB (both copies of it), all five configurations that had stopped install (the four above and 70 MIPS onto the SCSI card's disk), and so do 35 more runs at rates from 62 to 266 MIPS. None stops. **So this is a limit of Apple's Installer, not a fault found in the emulator.** Installing again, or at another speed, gets past it.

This replaces two statements above: the zone with some 24,000 bytes free belonged to "Mac OS Install", the front end, not to the engine; and the allocation that fails is now known.

**Tests.** `ata::tests::the_channel_interrupts_before_the_drive_says_it_is_done` (no files). The installs above were made by a temporary program, not kept: the kept one is `mac_os_starts_from_a_disk_on_a_pci_scsi_card`.

**Not verified:** whether a real G4 with a fast drive meets the same stop; the 0.5 ms against a real drive.
