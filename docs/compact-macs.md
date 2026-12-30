# Compact Macs: Macintosh 128K, 512K, Plus, SE and Classic (`mac_classic::Mac68k`); the SE/30 (`mac_classic::mac2`)

68000 machines. The SE and Classic have the NCR 5380 and ADB. The 128K and 512K (`Model::Mac128K`, 2026-12-11) have neither: they start System 1.1 from 400K floppies, and their keyboard and mouse are wired to the VIA and SCC directly. The Plus (`Model::MacPlus`, 2026-12-12, last section) is their board with a 128 KB ROM, 800K drives, the 5380 and the M0110A keyboard; it starts System 6.0.3 from a floppy and System 7.0.1 from SCSI. The pointer that froze when the mouse moved during start-up is fixed (2026-12-29, last section); the freeze reported in Cap'n Magneto may have been the same fault. The marks Cap'n Magneto shows under System 7.0.1 are the guest's doing (the last section), not a display fault. Most of what is written about them is in [desktop-app.md](desktop-app.md) (the application grew up around them: LocalTalk, printing, save states, the scripted examples and their regression tests) and [storage-and-hfs.md](storage-and-hfs.md) (disks, CD-ROM). The SE FDHD (`Model::SeFdhd`, model `sefdhd`, 2026-12-16) is the SE's board with a SWIM and two SuperDrives; its SWIM is modelled at the register level (`mac_devices::swim`, the last sections), with no `.Sony` hooks. The SE/30 is a 68030 machine and is built on the IIci's code (`MacIIci` with `Board::Se30`), together with the IIx and IIcx, which share its ROM: the last section.

Shared with the IIci and the Quadra 700: `mac_classic::media68k::Guest68k` holds the drive and volume queue walks, floppy removal and the CD-ROM insert/eject logic once; each machine supplies its guest memory access, drive numbers and floppy state. The `.Sony` driver's Prime and Control calls are served there as well (`serve_sony_prime`, `serve_sony_control`); a machine keeps only what differs per ROM: the addresses the calls are intercepted at, the drive numbers and how a request finishes (`sony_finish`). The hooks are armed only with the ROM they were found in (`media68k::rom_id`: SE `B2E362A8`, Classic `A49F9914`); with another ROM the real driver runs. Still per machine: the traps run in the guest and the delayed mount of SCSI volumes.

CD-ROM: both models boot with an empty drive on the bus; changing a disc in a running SE or Classic is implemented through the shared code but not tested in a guest (no 68000 system disk with Apple's CD-ROM software at hand).

## Machines

Machines: `Mac68k::new_se` (256 KB ROM, 800K disks) and `Mac68k::new_classic` (SuperDrive: 800K and 1.44 MB; internal drive is number 4). `Mac68k::new(Model::Mac128K, rom, 128 or 512 KB)` is the 128K or 512K (64 KB ROM, 400K drives). `Mac68k::new(Model::MacPlus, rom, 1, 2, 2.5 or 4 MB)` is the Plus (128 KB ROM, 800K drives, SCSI).

## Floppy, ADB and SCSI tests

Floppy/ADB/SCSI tests: `cargo test -p mac-classic --test boot_floppy` (needs ROM + `disks/System_6.0.3.dsk`) and `--test scsi_probe`. Desktop: `cargo run --release -p mac-desktop -- --disk disks/System_6.0.3.dsk`.

## Headless SE boot test

Headless SE boot test (needs `roms/MacSE_B2E362A8.rom`, skipped otherwise): `cargo test -p mac-classic --test boot_se`. Debug examples in `crates/mac-classic/examples/`: `boot`, `shots`, `trace`, `iolog`, and `classic_script` (a Classic driven by a script of frames, clicks and keys, with pictures, states and screen-write traces).

## 2026-12-06: a second floppy takes a floppy-booted Classic's boot disk offline: a full system heap

- **Report** (the Linux test session, `TESTING.md` on `linux-testing`): the Classic started from `disks/System_6.0.8.dsk` (no SCSI disk) asks for "System Startup" once a disk goes into drive 2, and the second disk never mounts. Reproduced headless on Windows, with 800K and 1.44 MB second disks; the SE started from System 6.0.3 mounts its second floppy.
- **What happens**, traced: the driver sees the disk in drive 5 and posts the disk-inserted event for drive 5 (correct); the system calls `_MountVol` on drive 5, which allocates the new volume's control block (`_NewPtr` in the system heap, `B2` bytes, then `_ResrvMem`), fails, and calls `_Offline` on drive 4: the File Manager makes room by taking an ejectable volume offline (it flushes the boot volume's MDB, the read and write seen on drive 4). The system then remounts drive 4, ejects it (control 7 from ROM code) and asks for "System Startup". The drive queue (drive 4 SuperDrive 2880 blocks, drive 5 1600 blocks), the event's drive number and the sense lines are all right: nothing in `mount_floppy2` or the IWM is wrong.
- **Why there is no room**: both System disks have old-format boot blocks (version `0x17`) asking for a 128 KB system heap (`bbSysHeapSize` `0x20000`). At the Finder, System 6.0.8 on the Classic has a 136,764-byte heap with **244 bytes free** (110,770 bytes of locked, non-purgeable resources); System 6.0.3 leaves 19,846 of 131,060 free. Easy Access is the only startup extension on either. Whether the external drive is connected makes no difference.
- **Status**: the emulation behaves as the File Manager does with a full system heap. Not verified: that a real Classic with this disk does the same (expected, the guest code being the same), and whether MultiFinder (which lets the system heap grow) avoids it. Not done: any change to the guest's heap (larger boot-block heap, a patched System) — left as an open decision.
- **Tests** (`boot_floppy.rs`): `classic_booted_from_a_floppy_mounts_a_second_800k_floppy`, `..._1440k_floppy`, `se_booted_from_a_floppy_mounts_a_second_floppy`: started from System 6.0.3, a second floppy hot-inserted mounts and the boot volume stays online. The existing hot-plug tests start from SCSI.

## 2026-12-07: a frozen pointer in Cap'n Magneto (not reproduced)

(2026-12-29: a fault in the ADB model that froze the pointer was found and fixed, last section. Whether it caused this report is not known. `adb_unwedged` and the workaround it counted are gone.)

Reported from the app: the Classic profile (`System_6.0.3.dsk` in drive 1, `Cap'n Magneto.img` in drive 2, the mouse captured), in Walk mode a few screens into the world, with the pointer frozen while the status bar still showed 60 fps at 100% and FD2 had 17 writes. Whether the keyboard froze too was not checked. A second session played for five minutes without it.

Tried headless with a scratch script that steered the pointer by the `Mouse` global (`$830`) and was deleted afterwards. It used copies of the same disks, launched the game, started a game and checked after each step that the pointer still followed:
- random motion, clicks and keys, 6,000 frames each on two different seeds;
- walking about ten screens with the compass arrows.

The pointer followed every time; the transceiver's `repeats` never built up with input waiting, and `adb_unwedged` stayed 0. The app's captured path hands each motion straight to `mouse_move` (`main.rs`, `device_event`). **Open:** the cause. It could be an ADB wedge that these inputs did not hit, or the game stuck with interrupts masked (it often runs at mask 1, which holds off the VIA and so the cursor and ADB). If it comes back: is the game still animating, does a key do anything, does releasing and recapturing bring the pointer back, and what does the F8 console show?

## 2026-12-08: Cap'n Magneto under System 7.0.1: the Finder paints over the game (guest behaviour, no emulator fault)

- **Report**: on the Classic (4 MB), the original Cap'n Magneto (`disks/games/Cap'n Magneto.img`, 1985) is clean under System 6.0.8; under System 7.0.1 the playfield shows white horizontal bars, broken border segments and stray marks, which move as the character walks. (Cap'n Magneto 2.1 on `CapnMagneto2168k*.dsk` does not start on a Classic: "Sorry, more powerful system required".)
- **Reproduced** headless on both systems with the same clicks (`examples/classic_script.rs`): 6.0.8 from its floppy with the game in drive 2 is clean; a copy of `Test_Capn_System_7.0.1.hda` with the game in drive 1 shows the marks as soon as "Game" is clicked on the title screen.
- **What the marks are**: pieces of the Finder's own window, the one that lies behind the game. In the reproduction they are the inactive horizontal scroll bar, the "World 3" icon name and part of the vertical scroll bar of the game disk's window, all inside the rectangle (116,216)-(432,292) that the title screen's button window had covered.
- **Traced**:
  - The screen byte under the white bar is written by the game (grey, frame 6382) and then by a ROM blit while `CurApName` is "Finder" (white, frame 6432). The Finder runs `BeginUpdate`/`EndUpdate` on its desktop window and its disk window at that moment: it is answering the update event raised when the game closed its button window.
  - The game's three windows cover the whole screen by then, yet the Finder's window still has its full visible region ((0,0)-(218,404), a plain rectangle).
  - The reason: the game creates its windows invisible (`NewWindow` three times) and never calls `ShowWindow` or `ShowHide`. Its own code (`MOVE.B #1,visible(A4)` at `38F62A`, in the application heap) sets the window record's `visible` byte, and `BringToFront`/`SendBehind` then make the Window Manager compute the regions. That path does not recompute the windows of another application's layer, so System 7 goes on believing the Finder's window is uncovered.
  - The game scrolls the playfield by copying screen memory, so what the Finder painted travels with the scenery until it scrolls off: the "bars that follow the character".
  - Holding Option while opening the game (the Finder closes its window) is no way round: the Finder's desktop is then repainted over the playfield instead, with the disk's icon.
- **Why 6.0.8 is clean**: under the Finder alone (no MultiFinder) there is no other application to repaint anything. System 7 always runs the Process Manager. Not tried: System 6 with MultiFinder, which should show the same marks.
- **The emulator's side, audited and found right** (nothing changed in `mac-classic`):
  - VIA port A reads `CB` throughout on both systems: bit 6 (`vPage2`) stays high and the alternate buffer is never selected. Neither the systems nor the game touch it.
  - `ScrnBase` (`$824`) is `3FA700` on both (RAM top − `$5900`), the Window Manager port's `baseAddr` is the same, and `SeBus::screen_offset` shows that buffer; the alternate one is `$8000` lower (RAM top − `$D900`, `3F2700`). `BufPtr` is `3F7E82` under 6.0.8 and `3F0F88` under 7.0.1, both below the main buffer.
  - Pacing plays no part: the Finder gets time only when the game calls the Event Manager, and the order (close the button window, draw, show the windows by hand, ask for an event) is fixed by the game's code. The floppy's speed does not enter it.
- **Tests**:
  - `tests/screen_buffer.rs` (`system_608_draws_in_the_main_screen_buffer`, `system_701_draws_in_the_main_screen_buffer`): each boots to the Finder; on every frame the picture shown is the main buffer; then `ScrnBase`, the screen port's bitmap, `BufPtr` and the menu bar in the picture.
  - Unit test `the_picture_shown_is_the_buffer_the_page_bit_selects` (no ROM): the picture follows the page bit at 1, 2 and 4 MB and is the main buffer while the line is an input.
- **Not verified**: a real Classic with System 7.0.1 and this game (expected to show the same, the guest code being the same). There is no test with the game itself: it would hang on the window layout of a user's disk. The traces above were made by hand with the scripted runner.
- **The runner**: `cargo run --profile fast -p mac-classic --example classic_script` with `SCRIPT`, `OUTDIR`, `HDA`, `FD1`, `FD2`: frames, clicks, keys, pictures, states, the window list, and who writes a screen byte (`watch`). Its header lists the commands.

## 2026-12-11: the test matrix's M01 (SE, System 6.0.3); a blank floppy initialised as 400K MFS; an uncounted restart

The SE profile of the test matrix ([test-matrix.md](test-matrix.md), M01: `configs/matrix/matrix-01-se-6.0.3.toml`, 4 MB) walked through its checklist, headless, through the app's builder: `mac-desktop` `tests::matrix_tests::m01_se_system_6_0_3_floppy_finder_eject_initialize_restart_and_shut_down`. Two faults turned up, both fixed.

**A two-sided floppy initialised as a 400K MFS volume.** A blank 800K disk got System 6's "This is not a Macintosh disk: Do you want to initialize it?" (Eject, One-Sided, Two-Sided). Two-Sided, Erase and the name's OK left a volume with signature `$D2D7` (MFS) and 391 blocks of 1 KB (400K) on it.
- What the package does. The Disk Initialization package formats (control code 6, `csParam` 2, two-sided), verifies (5), then asks the driver for its format list (status code 6). The SE's ROM driver has none: its Status routine (`$4349BE`, no patch vector; `moveq #-18,d0; cmpi.w #8,26(a0)`) answers only DriveStatus (code 8). The package then falls back on the drive's own state.
- The cause. For the 400K/800K driver, bytes 12 and 13 of a drive's queue element are not `dQDrvSz` but `twoSideFmt` and `needsFlush` (DriveStatus copies the driver's per-drive variables around the element). `fill_missing_drive_sizes` wrote the disk's block count there, as for drivers that do keep a size: `$0640` (1,600 blocks) made `twoSideFmt` `$06`, one-sided. Left at 0 it would have meant one-sided too: the real driver sets it when it reads or formats a disk, and here the HLE does both.
- The fix (`Mac68k::keep_two_side_format`, the SE only, every 15 frames in place of `fill_missing_drive_sizes`). `twoSideFmt` is kept as the real driver would: from the format the Mac asked for (`sony_formatted`, a new `Guest68k` hook called by `serve_sony_control` with `csParam`; One-Sided gives 0), else from the disk's size (800K or more gives `$FF`). A disk put in clears the format choice. Now the same steps give an HFS volume (`BD`).
- The Classic is unchanged. Its newer driver has a format list, and its blank-floppy test (System 7.0.1) already made HFS.
- Not verified: One-Sided on the SE (it should now give a 400K MFS volume); the external drive's initialisation.

**A restart not counted.** `Mac68k::restarts` (which the app's restart-loop warning reads) counts a drop in `Ticks` (`$16A`). On the SE's Restart the ROM's memory test leaves `$6DB6DB6D` in `Ticks` before the count starts again at 0. `watch_restarts` kept that value as the last one and ignored the drop after it (its guard: the last value under 2^24). It now keeps only plausible values, so the drop is seen. Unit test `a_restart_through_the_memory_test_is_counted`.

**Seen, all as on a real SE.**
- The startup chime, then the Finder in about 2,000 frames.
- Command-E on the startup disk leaves its icon dimmed: System 6 keeps an ejected volume offline.
- Restart from the Special menu ejects the floppy, and the ROM shows the question-mark disk until it goes back in.
- Shut Down ejects it and shows "You may now switch off your Macintosh safely" (no soft power).

## 2026-12-11: the test matrix's M02 (Classic, System 6.0.8)

The Classic profile ([test-matrix.md](test-matrix.md), M02: `configs/matrix/matrix-02-classic-6.0.8.toml`) walked through its checklist inside the app (`App`, so F5 and F9 are the app's keys): `mac-desktop` `tests::matrix_tests::m02_classic_system_6_0_8_floppy_control_panel_quick_state_and_shut_down`. No fault found.
- System 6.0.8 starts from its 1.44 MB floppy (volume "System Startup") on the SuperDrive.
- The General control panel's desktop pattern changes, and the System writes it to the floppy.
- A quick state saved and loaded brings back the exact screen.
- Shut Down ejects the floppy and shows the switch-off message.
- Printing was not tried: the floppy has no printer driver (no LaserWriter or ImageWriter in its System Folder), and the only LaserWriter driver among the fixtures is LaserWriter 8, which needs System 7.

## 2026-12-11: the test matrix's M03 (Classic, System 7.0.1 on SCSI); the start-up disk; SCSI volumes after a restart

The Classic profile with System 7.0.1 on SCSI ID 0 and a 20 MB data disk on ID 1 ([test-matrix.md](test-matrix.md), M03), walked inside the app: `mac-desktop` `tests::matrix_tests::m03_classic_system_7_0_1_scsi_copy_restart_about_and_shut_down`.

**Which disk the Classic starts from.** Both disks have a System Folder (the 20 MB one in its Disk Tools folder). With nothing chosen, the ROM started from ID 1. Swapping the disks, the one at ID 1 still started: the ROM takes the highest SCSI ID (the usual description of a Mac with no start-up disk chosen; not compared with a real Classic). The choice is `DefaultStartup`, 4 bytes at extended PRAM `$78`, read by `_GetDefaultStartup` (ROM `$CC8`; `_SetDefaultStartup` at `$CD2`):
- The first word is the drive number and the second the driver's reference number: `$FFDF` for SCSI ID 0, `$FFDE` for ID 1, and so on.
- The ROM's match (`$EA6`) wants `dQRefNum` equal to the reference number and `dQDrive` equal to the drive number, or the drive number `$FFFF` for any drive. A record of `0000 FFDF` matched nothing: the ROM still waited for the disk and then took ID 1.
- `FFFF FFDF` started the 7.0.1 disk, and the Finder came about 2,250 frames sooner, since the ROM no longer waits for the other IDs.
- The Classic signs its extended PRAM `Bugs` at `$0C` (the Quadra 700 has `NuMc`). With any other signature the ROM resets the extended bytes, the start-up record included.
- At `$D24` the ROM waits for up to a time from `_InternalWait` (15 s when that gives 0) for the drive with reference number `$FFDF`, the internal disk, to appear in the drive queue.

The desktop has no start-up disk setting for the 68k Macs; the profile panel's applies to the Power Macs. On the 68k Macs the guest's Startup Disk control panel sets it, and the per-model PRAM file keeps it.

**A second SCSI disk gone after Restart (fixed).** The ROM leaves a SCSI volume unmounted when it holds no System it starts from, and nothing in the guest mounts it later. `Mac68k` mounts these itself (`mount_scsi_volumes`: `_MountVol` on each unmounted fixed drive at an event call two seconds after the Finder starts). The first start of M03 showed both disks only because of this. It ran once per machine (`scsi_mount` 0, 1, 2), so after Special > Restart the 20 MB disk's driver was back in the drive queue (drive 8, reference `-34`) but its volume was not mounted, with or without the copy. `watch_restarts` now sets `scsi_mount` and `finder_seen` back when it counts a restart: by then the memory test and the ROM have rewritten low memory, so the old Finder's `CurApName` cannot trigger the mount early. Test: `a_restart_mounts_the_scsi_volumes_again`. `MacIIci` and `Quadra700` do the same once per machine and have no restart watch: not fixed there, and not tried.

**The copy.** 11 items and 1.3 MB from the 7.0.1 disk to the 20 MB one, about 2,400 frames. Data forks identical. Each resource fork differs only in bytes 16 to 127, the part of a resource fork's header reserved for the system: the copy holds a clean record of the file's name, type, creator and Finder flags, where the originals carry the same fields with stale bytes left after the name. That is the Finder writing its record as it copies, not sectors damaged in transit. Everything after byte 128 is identical.

**About This Macintosh named the machine "Macintosh SE" (fixed 2026-12-29).** The Classic's ROM reads the model from VIA PA3, which the emulator showed high; the ROM's upper half is not involved. See the last section, "The Classic names itself on VIA PA3".

## 2026-12-11: the start-up SCSI ID as a profile setting

What M03's test did by hand is now a profile setting, `startup_scsi_id` (desktop-app.md, "The 68k Macs' start-up SCSI ID"). When it is set, the RTC puts the `DefaultStartup` record (XPRAM `$78`-`$7B`: drive `$FFFF`, driver refnum `$FFDF - id`; the format verified in M03 above) into PRAM at the ROM's first read of `$78`. `Mac68k::set_startup_scsi_id`, `mac_devices::rtc::startup_record_for_scsi`. Unset, nothing in PRAM is touched, and the ROM chooses as before (the highest SCSI ID with a System on a blank PRAM). M03's test now uses the setting. Tests: `rtc::tests::the_startup_record_is_put_in_at_the_first_read_of_its_address` (the record's bytes, written once, only when set) and `validate::tests::the_start_up_scsi_id_needs_a_scsi_mac_and_a_disk_or_disc_at_that_id` (warnings and the TOML round trip).

## 2026-12-11: the Macintosh 128K and 512K (`Model::Mac128K`)

One model for both: the RAM size says which (128 KB or 512 KB; the desktop's ids `mac128k` and `mac512k`). Both 64 KB ROMs run: `28BA61CE`, the later one, which the profiles use, and `28BA4E50`, the first. Their `.Sony` driver is at the same addresses in both.

**Bus** (`SeBus::new_original`, `SeBus::original`). It is the SE's decoder with these differences:
- The boot overlay is VIA PA4 (1 = ROM at 0), not the first ROM-space access. While it is up, RAM is at `$600000`; the ROM tests memory there before it clears PA4.
- `$580000` is open bus (no SCSI chip).
- There is no ADB transceiver.
- PB3 is the mouse button (low when pressed), PB4 is X2 and PB5 is Y2.
- The IWM's own drive-select line (`$A`/`$B`) picks the floppy drive (`Iwm::line_selects_drive`), not PA4 and not the driver's current drive number. Without this the 64K ROM's insertion poll never saw a disk in the external drive.
- Screen at RAM top - `$5900` and sound at RAM top - `$300`, as on the SE: `$1A700` on a 128K, `$7A700` on a 512K.

**Floppy hooks** (64K ROM; capstone disassembly):
- `.Sony`'s header is at `$401690`. Prime is at `$40181C` and jumps through `JDiskPrime` (`$226`); the code proper starts at `$401822`, which is the hook.
- Control (`$40176A`, through `JDiskControl` `$242`) starts at `$401770`. It knows codes 1 (kill), 7 (eject) and 8 (tag buffer) only. There is no format or verify: those came with the 128K ROM.
- The finish is `$401756`: it stores `DskErr`, clears the driver's busy byte and jumps to `JIODone`.
- Drives 1 and 2. The current drive is at `SonyVars+$12`, as on the SE.
- Disks of 400K at most. The drive-queue size patch (`fill_missing_drive_sizes`) is skipped, because this driver knows its one size.
- The flashing-disk-icon routine was not looked for (`icon_draw` = 1, never reached); the first disk read ends the fast boot.

**Keyboard** (`mac_devices::direct_input::Keyboard`, the M0110 protocol over the VIA's shift register):
- The Mac shifts a command out under the keyboard's clock (ACR bits 4:2 = 111). The model raises the shift interrupt one byte time later (2,600 cycles).
- The reply goes once the Mac has turned the register to shift-in (011).
- Inquiry `$10`: the next transition, or `$7B` (null) after a quarter of a second. Instant `$14`. Model `$16`: `$03`, the M0110's. Test `$36`: `$7D`.
- A transition is `code << 1 | 1`, with bit 7 set on release.
- The desktop's ADB key codes are the M0110's for the main block. Keypad, arrows, function keys and Control are dropped: the M0110 has none.
- At boot the ROM sends Model, then Inquiry continuously.

**Mouse** (`QuadMouse`):
- X1 is SCC channel A's DCD and Y1 is channel B's; each edge raises that channel's external/status interrupt. The ROM's level-2 handler (`$400BBC`) reads RR2 through channel B and dispatches on its status bits. Entries 1 and 5 (B and A ext/status) go to the mouse code, which reads X2 and Y2 from port B.
- Direction, found against that handler: X1 equal to X2 after the edge moves left; Y1 equal to Y2 moves down. The pairs are in opposite phase.
- One count per edge. The next edge waits until the Mac has reset the last interrupt. The ROM accelerates: 40 counts moved the pointer 75 pixels.
- **Corrected 2026-12-12** (found on the Plus, see its section): the counts went out at least 800 cycles apart from the start of the frame, all at once. They now go out spread over 100,000 cycles (three quarters of a frame), the first one interval after the move, with the axes taking turns. Sent at once they arrived while the vertical blanking task updated the pointer, which loses counts. The pointer now follows one frame later, and the 64K ROM doubles a frame's move once its counts reach `CrsrThresh` (`$8EC`). The tests' `point` helper therefore waits for the pointer before correcting, and steps one count at a time within 12 pixels of its target; with 6-count corrections every frame it overshot and never settled.

**Two SCC faults found by the mouse** (they affect every 68k Mac):
- RR2's status codes for channel A were swapped: transmit gave 101 and external/status 100. The Z8530's codes are A transmit 100 and A external/status 101. The unit test asserted the wrong value and was corrected.
- WR9's channel resets were swapped: `$40` (01) reset channel A and `$80` (10) reset B. The ROMs (the SE's and Classic's too) reset B, set it up, then reset A, which wiped B's set-up. The 128K lost its vertical mouse axis to it.
- On the SE and Classic the drivers set their channels up again when opened, which hid both. The full `mac-classic` and `mac-desktop` suites were rerun after the fixes (test-matrix.md, M11).

**Disks**: the 1984 disks in `disks/New folder/` are Disk Copy 4.2 images kept in MacBinary (type `dImg`, creator `dCpy`). `DiskImage::from_bytes` now takes the data fork of a MacBinary file and reads it as an image. The app never writes such a file back: it is not raw, and only raw images are saved. A `.bin` dropped on the window (not an archive) goes to a floppy drive. The disks:
- System Disk: System 1.1, Finder 1.1g, Disk Copy, Font Mover.
- Write: MacWrite and a Sample Memo dated July 16, 1984.
- Paint: MacPaint.
- Backup Disk: MacWrite and MacPaint.
- Macintosh Guided Tour: Finder 1.0, with the tour as its start-up "Finder" and the real one as "RealFinder".
- Write/Paint Tour.

**Verified** (`mac-classic` `--test boot_mac128k`, all six; `mac-desktop` M11):
- System 1.1 reaches the Finder in 153 frames on a 512K and on a 128K. The 128K has 107K free on the System Disk.
- The boot beep (peak 14,043).
- Menus pulled down and items chosen with the mouse.
- Windows opened by double-click.
- MacWrite launched from its icon and from Sample Memo. It took typing with Shift ("hello sS") and quit through File > Quit and "Save changes before quitting?" No.
- MacPaint drew with the brush. On Backup Disk it says "The disk is almost full" (0K free) and quits, as it should.
- The external drive mounted its disk when the Finder ran. Command-E ejected it, and its icon stayed dimmed, as Finder 1.x does. Another disk went in and mounted.
- A reset (the programmer's switch; System 1.1 has no Restart) came back to the Finder with both disks.
- A save state (1,357 KB) loaded back to the same picture.
- The first ROM, `28BA4E50`, on a 128K: the Finder by frame 180 (the `mac128k` example with `ROM=` and `RAM_KB=128`; not in a test).
- The Guided Tour showed its lessons. "Let Me Use my Macintosh!" went on to RealFinder (Finder 1.0) with its Training menu.

**System 1.x switches Systems**: MacWrite launched from the Write disk made that disk's System and Finder the running ones. After the quit, Write is the first disk on the desktop and the System Disk the second. This is the old System's behaviour, not a fault (M11 found it when Command-E ejected the System Disk it had selected).

**Not verified**:
- The serial ports (an ImageWriter on the 128K).
- The sound beyond the beep (MacPaint and the Tour make none here).
- The keypad (M0120).
- The 128K with MacWrite and MacPaint (only the 512K ran them).
- The tour's "(Unknown Disk)" icon, which is presumably its saved desktop.
- Erase Disk and Disk Copy (the driver has no format call; Disk Copy may drive the IWM itself).
- The F12 window with these models in a live app (the profile was built and run headless only).

## 2026-12-12: the Macintosh Plus (`Model::MacPlus`)

The desktop's id is `macplus`. All three ROMs run: `4D1F8172` (v3, which the profiles use), `4D1EEEE1` (v1) and `4D1EEAE1` (v2). Their `.Sony` driver is at the same addresses in all three.

**Bus** (`SeBus::new_plus`, `SeBus::plus`; `original` is set as well). It is the 128K's decoder with these differences:
- The ROM is 128 KB, mirrored through `$400000`-`$43FFFF`. From `$440000` to the end of each 1 MB of ROM space it reads 0 (`rom_byte`). The ROM compares the longs at `$420000` and `$440000` (`$4003E4`): when they differ it is on a Plus, not a 512Ke, sets `$B22` to `$C0`, and looks for SCSI. With the ROM mirrored there as well, the ROM never probed the bus.
- The 5380 is at `$580000`, as on the SE: the SCSI Manager reads at `$580000` and writes at `$580001`, the registers `$10` apart, pseudo-DMA at `+$200`. The start-up scan (`$407D40`) tries IDs 6 down to 0 and boots the first disk with a driver.
- RAM is 1, 2, 2.5 or 4 MB, in two banks: bank A is the first 2 MB (or all of 1 MB), bank B the rest. The 2.5 MB set has 512 KB in bank B, which repeats from `$200000` to `$3FFFFF` (`ram_index`). While the overlay is up, `$600000` reaches bank B, A21 picking the bank (the ROM boots with this at every size; not checked against a real board).
- The overlay, the screen and sound buffers (RAM top - `$5900` and - `$300`, the alternates with PA6 and PA3 low) and the mouse wiring are the 128K's.

**Floppy hooks** (`.Sony` header at `$417D30`):
- Prime is at `$41806A` and jumps through `JDiskPrime` (`$226`); the hook is `$418070`.
- Control is at `$417F12`, through `JDiskControl` (`$242`); the hook is `$417F18`.
- The finish is `$417EE0`, the SE's code byte for byte.
- Drives 1 and 2, 800K disks at most. The drive-queue size patch keeps the two-sided format, as on the SE. The IWM's drive-select line picks the drive, as on the 128K.
- The flashing-disk-icon routine has no copy of the SE's (`icon_draw` = 1).

**SCSI** (`mac_devices::scsi`, two corrections that apply to every 5380 user):
- With DACK (pseudo-DMA), the chip ignores the register lines: a read is the input data register and a write the output data register. The Plus's pseudo-DMA address `$580200` has register lines 0, and its reads returned the current-data register without moving the transfer on.
- After the last byte of a DMA send, DRQ stays up until the Mac turns DMA mode off (`send_done`). The Plus's blind write loop (`$41744E`) waits for DRQ once more after the last byte and hung without it.

**Keyboard** (the M0110A; `Keyboard::new_m0110a`):
- Model answers `$0B`.
- An arrow or keypad key goes as two transitions: the keypad prefix `$79`, which the Mac answers with Instant, then the transition of the key's code less `$40`. The ROM's handler (`$4025E4`-`$4026C0`): `$79` sets `$217` and sends Instant (`$40262E`); the next byte's code, `(b & $7F) >> 1`, gets `$40` added while `$217` is set, and goes through the keypad's own table; `$4026BC` clears `$217`. Sending the code unreduced put the arrows in the wrong `KeyMap` bits.
- The keypad keys have the codes ADB kept (`$52` is 0). The arrows have the Plus's own codes: left `$46`, right `$42`, up `$4D`, down `$48` (ADB moved them to `$7B`-`$7E`). The keypad's `=`, `/`, `*` and `+` share those codes and need a shift prefix on the real keyboard; they were not sent until 2026-12-30 (last section). Function keys and Control are dropped, as on the 128K.

**Mouse**: the SCC handlers are at `$401AB6` (the level-2 dispatch, which masks the RR0 change with RR15), `$401BD8` (X) and `$401C00` (Y); they move `MTemp` (`$828`). Vertical moves were lost whenever the horizontal ones went first. The cursor task of the vertical blanking interrupt (`$401E98`-`$401EDC`) reads `MTemp`, scales the move and writes `MTemp` back. The SCC interrupt, a level above it, can come in between, and its count is lost. A frame's counts all went out at the start of the frame, which is when the task runs. They are now spread over most of the frame (the 128K's mouse section). A count can still land inside the task, as on the real machine: under System 7.0.1, 39 of 40 vertical counts arrived in some runs.

**Verified** (`mac-classic` `--test boot_macplus`, release; the `macplus` example):
- System 6.0.3 from an 800K floppy in 1 MB: the boot beep (peak 13,385), the Finder at frame 522, `ScrnBase` `$FA700`. The same with ROMs v1 and v2.
- System 7.0.1 from `disks/System_7.0.1.hda` at SCSI ID 0 in 4 MB: the Finder at frame 2316, `ScrnBase` `$3FA700`. A floppy inserted at the Finder mounted beside the hard disk. The example also reached the Finder in 1, 2 and 2.5 MB (`ScrnBase` `$FA700`, `$1FA700`, `$27A700`) and with ROMs v1 and v2.
- Keys through the M0110A protocol, each seen in `KeyMap` while down and gone after: A (bit 0), Shift (`$38`), the left, up, down and right arrows (`$46`, `$4D`, `$48`, `$42`), keypad 0 (`$52`) and keypad Enter (`$4C`).
- The mouse: 60 counts right and 40 down moved `RawMouse` 60 and 40 (39 in some System 7 runs).
- A save state (6.4 MB at 4 MB of RAM) restored into a fresh machine ran on at the Finder with the same volumes. The state's model byte is 3; an unknown byte is refused (before, any byte other than 0 and 1 loaded as a 128K).
- `MemTop` reads `$F9FF4` at the Finder under System 7.0.1 at every RAM size (`$400000` under System 6.0.3); `ScrnBase` follows the RAM.

**Not verified**:
- The serial ports and LocalTalk on the Plus.
- The keypad's `=`, `/`, `*` and `+` (not sent), and the other keypad keys in a guest.
- A SCSI disk at an ID other than 0, two SCSI disks, and a SCSI CD-ROM.
- Systems older than 6.0.3 (the Plus shipped with System 3.0).
- The F12 window with the Plus in a live app (the profile was built and run headless only).

## 2026-12-12: the Macintosh SE/30, IIx and IIcx (`mac2::Board`)

The three machines share the 256 KB ROM `97221136` (`roms/68020-68030/MacIIcx_97221136.rom`) and the GLUE board logic: a 68030 with a 68882 at 15.6672 MHz (`IIX_HZ`), VIA1 and VIA2, an NCR 5380, the ASC, a SWIM in IWM mode, ADB through VIA1 and the RTC with its PRAM. They run on the IIci's code: `MacIIci::new_board(Board::Se30 | Iix | Iicx, rom, ram)`; `Board::Iici` is the IIci (`MacIIci::new`). The desktop ids are `se30`, `iix` and `iicx`; the PRAM files are `pram/pram-se30.bin`, `pram-iix.bin` and `pram-iicx.bin`.

**What differs from the IIci** (`Board::has_rbv` is false):
- No RBV. VIA2 is a real VIA at `$50F0_2000`. Port A bits 0-5 are the slot interrupt lines of slots `$9`-`$E` (active low), and CA1 is "any slot" (`Mac2Bus::sync_card_irqs` sets the flag on a line's falling edge). VIA2 interrupts at level 2, as on the IIci.
- The ASC's interrupt is VIA2 CB1, set when the ASC's line goes active (`Mac2Bus::sync_asc_irq`, called after each ASC access and each `Asc::tick`).
- The model is read by the ROM at `$4083F768` from VIA1 PA6 and VIA2 PB3 (inputs, 1 when not driven): IIx 0/0, IIcx 1/1, SE/30 1/0. It sets `BoxFlag` (`$CB3`) to 1, 2 and 3 respectively; all three were seen at the Finder.
- RAM (`Mac2Bus::ram_index`): bank A is at 0. Bank B follows it, and its contents repeat over a window as large as bank A; the pair repeats every twice bank A's size. Bank A is the whole memory at 1, 4, 16 and 64 MB, half of it at 2, 8, 32 and 128 MB, and otherwise the largest of 64, 16, 4 and 1 MB that fits (`glue_bank_a`). VIA2 PA6-7 report bank A's SIMM size (0 = 1 MB, 1 = 4 MB, 2 = 16 MB, 3 = 64 MB). The ROM's start-up test 5 (`$40803944`, sizes from the table at `$40803A00`) writes past the top of memory and expects the write to wrap. Without the wrap the machine showed the Sad Mac. Sizes offered: 1, 2, 4, 5, 8, 16, 32, 64 and 128 MB (`Board::RAM_MB`).
- The ROM is 256 KB, mirrored through `$4000_0000`-`$4FFF_FFFF`, and overlays RAM at 0 until VIA1 PA4 goes low, as on the IIci. It is not 32-bit clean: the system starts in 24-bit mode (32-bit mode needs MODE32 or the Memory control panel's setting with System 7). With more than 8 MB, a 24-bit system uses the first 8 MB (`BufPtr` `$7F6588` at 8, 32 and 128 MB).
- NuBus: the IIx has slots `$9`-`$E`, the IIcx `$9`-`$B` (`Board::slots`), and neither has built-in video. The SE/30 has no NuBus slots. Its 030 direct slot takes no card here, and its built-in video is slot `$E` (below).

**Floppy hooks** (`SONY_HOOKS`, by ROM): the `.Sony` driver header is at `$4082D72C`, Prime at `$82DB7C`, Control at `$82D8F8`, and the common finish at `$82DC2E`, all as 24-bit addresses. Drives 1 and 2 take 400K, 800K and 1.44 MB disks (the SWIM's drive-select line picks the drive). With no SCSI disk, the ROM waits for the default SCSI disk to come ready before it tries the floppy, so a floppy-only boot reaches the Finder about 600 frames later than a SCSI one (with 8 MB, System 6.0.3 from a floppy at frame 2301 against System 7.0.1 from SCSI at 1682).

**The SE/30's screen** (`VideoCard::se30`, `mac_devices::nubus`): the machine's 512x342 1-bit video is a card in slot `$E` with 64 KB of video RAM. The main buffer is at `$FE00_8040` (`$E0_8040` in 24-bit mode, which is `ScrnBase`). The alternate buffer is at `$FE00_0040` and is shown when VIA1 PA6 is an output driven low (`VideoCard::set_alt_page`). Apple's Declaration ROM for this video was not available. The card's declaration ROM is built like the Anubus Virtual Display's, with the same driver and a single 1-bit 512x342 mode, under the board name "Macintosh SE/30 Video". The system cannot tell it from the real one. A program that reads Apple's sResources directly would see the difference. Save states keep it as kind `se30-video`, with the buffer shown.

**Display cards on the IIx and IIcx** (`VideoCard::in_standard_space`): the `97221136` ROM's Slot Manager reaches a card only through its standard space (`$Fs00_0000`, `$s0_0000` in 24-bit mode). When a card set `f32BitMode` it left memory corrupt once the driver opened. The cards on these boards therefore put the frame at the start of the standard space, do not claim `f32BitMode`, and offer only the modes that fit in the 960 KB below the registers. The driver reads the frame's address from the card instead of computing it ([nubus-video.md](nubus-video.md), the last section). That ROM also runs an sResource with ID `$22` as the board's PrimaryInit, and the card's vendor list moved to `$24`, which is its proper ID.

**Verified** (`cargo test --release -p mac-classic --test boot_se30`; the `se30` example):
- The SE/30 with 8 MB, System 7.0.1 from `disks/System_7.0.1.hda` at SCSI ID 0: the Finder at frame 1682 on the 512x342 screen, `BoxFlag` 3 and `ScrnBase` `$E0_8040`. A and Return were seen in `KeyMap` while down and gone after. Thirty mouse moves of (4, 3) moved `MTemp` more than 30 pixels each way, and the button read down and up (`$172`). An 800K floppy inserted at the Finder mounted beside the hard disk ("System Tools"). A save state restored into a fresh machine ran on to the same picture with the same volumes.
- From the floppy alone with 4 MB: System 6.0.3 (800K) reached the Finder at frame 1832 and System 6.0.8 (1.44 MB) at 1867. The IIcx reached the Finder from 6.0.8 as well.
- The IIx and IIcx with the Anubus Virtual Display in slot `$9`: System 7.0.1 reached the Finder at frames 1687 and 1688 on the card, with `BoxFlag` 1 and 2.
- The SE/30 with 5, 32 and 128 MB reached the Finder at frames 1331, 1682 and 1682. With 1 MB, System 7.0.1 does not start, as on a real SE/30: it needs 2 MB.
- The unit tests in `mac2.rs`: the overlay and ROM mirror, the bank wrap at 8, 5 and 4 MB, the SIMM size bits, the model bits, a slot interrupt through VIA2 PA0 and CA1 to level 2, the ASC through CB1, the 5380 and ASC registers, the SE/30's two buffers, the slot ranges, and an SE/30 save state.

**Not verified**:
- System 7.1 to 7.5.5. The only 7.5 image at hand (`System 7.5.3_ID2.hda`) stops after 21 SCSI blocks on the IIci too, so it says nothing about these boards. System 6.0.8 was booted only from a floppy: `6.08_40MB.img` is a bare HFS volume with no partition map, which the ROM cannot start from.
- 32-bit mode (the Memory control panel or MODE32) and anything above 8 MB in use by the system.
- Sound through the ASC in a guest (only the interrupt path is tested), the serial ports, and LocalTalk.
- The SE/30 at its real speed: its timing is the IIx's clock with the IIci's instruction timing, not measured against hardware.
- Real NuBus cards' declaration ROMs on the IIx and IIcx; only the Anubus card was tried.

## 2026-12-16: the Macintosh SE FDHD (`Model::SeFdhd`), in part (superseded by the next section)

**The ROM** is `B306E171` (256 KB, from the fixture collection's `Old_World_Mac_Roms.zip`; the loose "B306E171" file beside it holds the Mac LC's ROM), copied to `roms/68000/MacSEFDHD_B306E171.rom`. Its `.Sony` driver is the Classic's (`A49F9914`): the Prime, Control and finish entries and the disk-icon routine are the same bytes at the same addresses (`$434B7C`, `$4348AA`, `$434854`, `$400F1E`), and 33 of its 64 4 KB pages match the Classic ROM's first 256 KB.

**The model** (*superseded:* the SWIM is now modelled and the hooks are gone; see the next section). `Model::SeFdhd` was the SE's bus (`SeBus::new`) with the Classic's floppy set-up: the `.Sony` hooks at the Classic's addresses (`hle_roms` lists `B306E171`), the SuperDrive (`iwm.superdrive`), drives 4 and 5, 1.44 MB disks. The SWIM's own registers are not modelled; the hooks serve the driver's requests, as on the Classic. Saved states give it model number 4; the other models keep theirs.

**Verified** (`boot_floppy`, release, with the ROM): `se_fdhd_starts_from_a_1440k_system_disk` (System 6.0.8's 1.44 MB disk to the Finder, in drive 4). Starting from the 800K System 6.0.3 disk also reaches the Finder.

**Not working: the external drive** (*fixed* in the next section: the hooks' disk-in-place answers made the ROM install drives 4 and 5 as HD20s, so its real external drive, drive 2, was never polled). Started from a floppy, the SE FDHD's drive queue holds drive 1 (driver refnum -5, file system 0) besides drives 4 and 5 (refnum -2), where the Classic's holds only 4 and 5. A disk put in the external drive (5) at the Finder is never noticed: no Status or Control call for drive 5 follows, where the Classic makes calls 20 to 22 for it and mounts the disk. Why this ROM installs drive 1, and what its disk-insertion poll reads for drive 5, was not looked into. Until then the desktop app keeps `sefdhd` as not emulated (`config::not_emulated_why` says why).

**Not verified:** the SE FDHD's start-up with a SCSI disk; System 7 on it; 400K and 800K disks in its SuperDrive.

## 2026-12-16: the SE FDHD's SWIM (`mac_devices::swim`); both SuperDrives; no `.Sony` hooks

The SE FDHD now runs Apple's own `.Sony` driver against a model of the SWIM (Super Woz Integrated Machine), with no hooks (`hle_roms` is empty for `SeFdhd`; `Mac68k::hle_active()` is false). The internal drive is drive 1 and the external drive 2; both are SuperDrives and take 400K, 800K, 720K and 1.44 MB images.

**Where the code is.**
- `mac_devices::floppy` holds the drives and the tracks. `FloppyDrive` covers the drive's sense lines and commands. `DiskFormat` gives each format's sides, zones, speeds and cell times. `Track::build` lays out one side of one track from the image: GCR nibbles, or MFM bytes with their marks. `store_written` decodes the data fields of a written stream back into the image. `floppy::gcr` has the 6-and-2 code, the address and data fields with their three-checksum scramble, and the 2:1 interleave. `floppy::mfm` has the IBM System 34 track, CRC-CCITT, and the data fields found in a written stream.
- `mac_devices::swim::Swim` is the chip. It covers the IWM mode and the ISM mode, the switch between them, the two drive enables, and the drive register and command protocol. It is shared code with no machine or ROM knowledge. The machine passes it the VIA's head-select line (PA5, `SEL`) and PA4, the CPU cycle of each access, and the two drives' images.
- `SeBus` routes `$DFE1FF`-`$DFFFFF` (address bits 9-12 select the register) to it when `swim` is `Some`. `Mac68k` creates it for `SeFdhd`, connects drive 2 when a second floppy is given, and gathers the chip's ejects into `take_ejected`. It also counts blocks moved (`fd_io`, from `Swim::blocks`) and syncs the chip each frame.

**How the ROM drives it** (the ROM's `.Sony` is the Classic's code; addresses as on `B306E171`):
- *Detection and the switch to the ISM* (`$435A18`). Four writes to the IWM mode register with bit 6 at 1, 0, 1, 1 (`$57, $17, $57, $57`) switch the chip to ISM mode. The ROM then checks that the phase register reads back what it wrote (`$F5`, `$F6`, `$F7`). A write of `$F8` to the zeroes register returns the chip to IWM mode. The model watches bit 6 of the last four mode writes (a 4-bit window, `0b1011`), so the switch works from any earlier state.
- *Parameters* (`$435B48`): 16 bytes written to register 3 in a row; any write to the mode register resets the index.
- *Drives*: the drive table at `$435108` maps drive 1 to slot `$4A` (ENBL1, PA4 = 1), drive 2 to `$8C` (ENBL1, PA4 = 0), drive 3 to `$CE` (ENBL2, the external connector), and drives 4 and 5 to the HD20. The driver numbers the drives it finds from 1, so on the SE FDHD drive 1 is the internal drive and drive 2 the external one, and the `Swim` is built with `pa4_selects_internal` set. The hooks of the earlier section answered as the Classic's drives 4 and 5, and the ROM then took those to be HD20s. That is why the external drive was never noticed.
- *Drive registers* (address CA2 CA1 CA0 SEL): 0 step direction, 1 disk in place (0 = in), 2 stepping (0 = busy), 3 write protect (0 = protected), 4 motor (0 = on), 5 track 0 (0 = at track 0), 6 disk switched (1 = switched), 7 tachometer, 8 and 9 the index pulse in MFM mode, A SuperDrive (1), B MFM mode (1), C two-sided (1), D ready (0), E installed (0), F HD media (0). *Commands* (address CA1 CA0 SEL, value CA2, latched by an LSTRB pulse): 0 direction, 1 clear switched, 2 step, 3 MFM (0) or GCR (1) mode, 4 motor on (0) or off (1), 6 eject.
- *ISM registers*:
  - Writes: 0 data, 1 mark, 2 CRC (outside a write, the IWM configuration), 3 parameters, 4 phases, 5 setup, 6 mode zeroes, 7 mode ones.
  - Reads: 8 data, 9 mark, 10 error (cleared by the read), 11 parameters, 12 phases, 13 setup, 14 mode, 15 handshake.
  - Mode bits: 0 clear FIFO, 1 and 2 drive enables, 3 action, 4 write, 5 head select, 6 ISM, 7 motor.
  - Handshake bits: 0 mark at the FIFO's head, 1 CRC not zero, 3 sense, 4 motor, 5 error, 6 two bytes, 7 one byte.
  - The FIFO holds two entries, each a byte with its mark and CRC flags. Reading starts on the first mark of a run of marks (the A1 A1 A1 sync). Reading too slowly is an overrun and writing too slowly an underrun; both set the error register.
- *MFM*: the driver reads the address mark through the mark register and checks `handshake & $22` at the last CRC byte. To write a sector it writes two zeros, sets action, then writes 10 zeros, three `A1` marks, `FB`, 512 bytes, the CRC register and four `4E` bytes. A format waits for the index pulse on drive register 8 or 9. A track is 12,500 bytes at HD density and 6,250 at DD; the head's place is the CPU time modulo the track's time.
- *IWM*: mode `$17`. The data register shows each nibble once, bit 7 set as the nibble completes and clear on a second read. In the write handshake, bit 7 means ready and bit 6 means no underrun. A data write with Q6 and Q7 high and the drive enabled starts a write, and Q7 going low ends it. GCR tracks have 12 to 8 sectors in five zones at 394, 429, 472, 525 and 590 rpm, 16 µs a nibble.

**A format's track alignment.** The 800K format (Initialize, Two-Sided) writes each track in one go. A run of about 1,200 sync bytes comes first, then the 12 sectors, a little more than one turn in all, so the tail overwrites the syncs. It then reads the first address field to come round (the vector at `$22A`, `$43D0E4`) and times the syncs left before it, which sets the gap for the next try. System 6's patch to this check (in RAM, at `$15F40` under 6.0.8) requires that field to be sector 0's, and returns seekErr (-81) otherwise. With the old semantic model the track was rebuilt from the image at its own rotation, the field read back was some other sector, and the driver retried with shorter gaps (10,441 bytes, then 72 fewer each time) and gave up with "Initialization failed!". After a GCR write that contains an address field, `Swim::align_to_format` now turns the drive's track (`rotation`, kept in save states) so that this sector's address field sits where it was written. The 800K format then completes on the first try for each track.

**Writes** are stored by meaning: the data fields in the written stream are decoded into the image, and the track is laid out again from the image. Sync and gap lengths, and anything else that is not a data field, are not kept.

**Verified** (release, ROM `B306E171`, `disks/System_6.0.8.dsk` and `disks/System_6.0.3.dsk`):
- `boot_floppy`:
  - `se_fdhd_starts_from_a_1440k_system_disk`: from drive 1, with no hooks, to the Finder at frame 3362.
  - `se_fdhd_starts_from_its_external_drive`: the internal drive is empty and the disk is in drive 2.
  - `se_fdhd_booted_from_800k_mounts_a_1440k_disk_in_its_external_drive` and `..._an_800k_disk_...`.
  - `se_fdhd_hot_plugs_and_ejects_floppies`.
  - `se_fdhd_writes_reach_the_1440k_image`.
  - `se_fdhd_starts_in_1_2_and_2_5_mb`.
- `mac-desktop` `m26_se_fdhd_two_superdrives_800k_eject_initialize_state_and_shut_down`, in this order:
  - the chime and the Finder with 4 MB;
  - an 800K disk mounted from the external drive and ejected with Command-E;
  - a blank 800K disk initialized two-sided (GCR, 2,860 frames);
  - a blank 1.44 MB disk initialized (MFM, 5,420 frames; HFS checked with `hfs_read`);
  - a state saved and loaded;
  - Shut Down.
- Fixture-free (`mac-devices`):
  - `swim::tests`: the switch between IWM and ISM; both drives' status in both modes; eject; GCR fields read in time, lost nibbles, a sector written, underrun, and the format alignment; the ISM's ID field, overrun, a sector written, a CRC error, the index pulse; save and reload.
  - `floppy::tests` and the `gcr` and `mfm` tests: the codecs, the track layouts and the stored writes.

**Not verified:** System 7 on the SE FDHD; One-Sided (400K) initialize; a 720K disk in a guest; copy protection or anything else that reads raw track timing (writes are not kept as raw nibbles); the tachometer's exact pulse rate (the driver here does not time it).

**Other SWIMs.**
- The Classic, the SE and the 68k II-family machines keep their IWM and `.Sony` hooks. The `Swim` could replace them on machines whose ROM has the SWIM driver (the Classic's ROM is the same driver), but this was not tried.
- The LC 580 (`q630`) has a SWIM2 at I/O offset `$1E000`, which reads as 0 there, so the machine has no floppy (docs/quadra-630.md). As the SWIM2 is generally described, it drops the IWM mode and reads GCR through the ISM register set. That was not checked against the LC 580's ROM. Hooking it up needs that GCR path in `Swim` and the LC 580's drive-select wiring; it is not done.
- The Beige G3 has a SWIM3 with DBDMA. Its board register selects the PC-style floppy controller instead (docs/ppc-g3.md, phase 8 milestone 4), so 800K disks there still need a SWIM3 model, which is a different register set.

## 2026-12-27: Systems 3.1 and 4.0 on the 512K ejected their own start-up disk

- **Symptom.** A 512K (64K ROM) started from the 400K disks "System 3.1 / Finder 5.2" or "System 4.0 / Finder 5.4" drew the desktop, then asked "Please insert the disk" for the disk it had started from. The disk was out of the drive.
- **Cause.** The real driver's Prime sets the drive's "disk in place" byte (`-3` of its drive queue element) to 2 at the first access to a disk (`$401878`: `move.b #$2,$3(a1,d1.w)`), before its drive poll has looked. The hook copied the sectors and left the byte at 0, so at frame 142 the poll found a "new" disk, set 1 and posted a disk-inserted event. The Finder's `_MountVol` answered -55 (already online), the Finder passed that to `DIBadMount`, and the Disk Initialization package of these Systems ejects the disk (`_Eject` from the package). System 1.1's does not.
- **Fix.** `serve_sony_prime` sets the byte to 2 when it is 0 or 1 (`set_disk_accessed`), on every machine with the `.Sony` hooks. 8 (fixed disk) is left alone.
- **Excel.** Microsoft Excel 1.03 (394 KB, all resource fork) fits alone on a 400K MFS disk. From the external drive, with System 3.1 or 4.0 in the internal one, it starts on the 512K, asks for a name, and opens Worksheet1 under System 4.0. Excel 1.5 (461 KB) and later do not fit a 400K disk.
- **Tests:** `boot_mac128k` `systems_3_1_and_4_0_keep_their_startup_disk_on_a_512k`; the byte itself in `media68k`'s driver test.
- **Not verified:** printing and saving from Excel; its help (`Excel.Help` does not fit beside it); System 3.0's disk in the collection, whose Finder offers "minor repairs" (not followed up).

## 2026-12-29: the pointer froze when the mouse moved during start-up (ADB's INT line)

- **Symptom.** An SE with System 6.0.8, restarted after installing it: the Finder ran at full speed with the pointer frozen and the keyboard dead. A second restart worked. A save state of it showed the transceiver sent `$21` (flush the keyboard) 45,000 times.
- **What INT (VIA PB3) means**, from the ADB manager's own code (System 6.0.8's copy in RAM at `$D740`-`$D99E`; the ROM's has the same layout of globals at `($CF8)`). The interrupt handler samples it at each step:
  - as the command byte completes (ST=00): low means the command **collided** with a transfer of the transceiver's. Bit 7 of `+$15E` is set and the queued command is sent again;
  - with the first reply byte (ST=01): low means **nobody answered** (bit 5; the count is cleared);
  - with the second (ST=10): low is the **service request** (bit 6), and the next address to poll is taken from the bitmap at `+$14E`;
  - with a later one: the end of the data.
- **Cause.** `mac_devices::adb` showed the service request at the first of these steps. When the mouse had moved or been clicked as the System flushed the keyboard, the flush looked like a collision and was sent again, for ever: only polling the mouse would have cleared the request. An empty reply also always had INT low with its second byte, a false service request that sent the scan on to empty addresses.
- **Fix.** INT stays high as a command completes and carries the service request with the second byte, data or not. An autopoll of an empty address answers too (nothing, with the service request), so a scan goes on.
- **The workaround is gone.** `unwedge_adb` (compact Macs and the II family) wrote into the ADB manager's globals when a command had repeated 12 times with input waiting. Ordinary mouse polling repeats too, so it also fired when nothing was wrong. Both input-storm tests pass without it. `Mac68k` keeps the unused `adb_unwedged` field so that older save states load.
- **Checked:** the frozen state, loaded with the fix, leaves the loop and the pointer moves. `boot_floppy` `the_mouse_moved_during_startup_still_works_in_the_finder` (SE and Classic, System 6.0.3 from a floppy and 7.0.1 from SCSI): with the old code none of the four reached the Finder while the mouse kept moving. Transceiver tests: `a_flush_is_accepted_while_the_mouse_has_moved`, `an_autopoll_of_an_empty_address_asks_for_service`.
- **Not verified:** a real transceiver's timing of a collision (the model never reports one); more than one keyboard or mouse.

## 2026-12-29: a floppy put in at the Classic's flashing "?" was ejected

- **Symptom.** The Classic started with every drive empty shows the "?" disk. Any start-up floppy put in then (System 6.0.3, 6.0.8, 7.1) came straight out again, with no sector read.
- **Cause.** The `.Sony` Prime hook served only drives with a disk in them; a read of an empty drive ran the ROM's own driver. The Classic's keeps trying the drive, so a read of the boot blocks was under way when the disk went in. The driver then found a disk but nothing it could read through the IWM model, and finished with -17. The ROM's start-up loop (`$400E0C`-`$400E24`) goes on looking after -65 (`offLinErr`) or -64, and ejects the disk (`$400E86`) after any other error.
- **Fix.** The hook answers a read or write of an empty floppy drive with -65 at once (`Guest68k::serve_sony_prime`), on every machine with the hooks.
- **Tests:** `disk_at_question_mark`: Plus, SE, SE FDHD, Classic, SE/30, IIci, IIsi, Classic II, LC II, LC III and Quadra 700, each with a disk put in at three moments. Before the fix only the Classic failed. System 7.1's Install disk reaches the Installer on the Classic.
- **Not covered:** the 128K and 512K, the IIx and IIcx (the SE/30's ROM), the Quadra 650, 800, 900 and 950.

## 2026-12-29: the Classic names itself on VIA PA3

**Reported by the user:** the Classic with System 7.0.1 (`Startup_7.0.1.hfv`) was "Macintosh SE" in About This Macintosh, with the SE's icon.

- The SE and the Classic have no machine ID register and their ROMs are both version `$0276`. Where the SE's ROM sets `HwCfgFlags` (`$268`: `move.w #$C400,$0B22`), the Classic's calls `$43E004`, which leads to `$43F770`: it makes VIA PA3 an input (`bclr #3` in the direction register), reads it, and on 0 puts `$0B` in `BoxFlag` (`$CB3`); on 1 it makes the line an output again, as on the SE (the modem port's clock select). Both ways it then sets `HwCfgFlags` to `$C400`.
- The emulator showed every port A input high, so the ROM took the SE's way and `BoxFlag` stayed `$FF`, what the memory test fills low memory with. System 7.0.1's Gestalt answers 5 (the SE) for it and 17 (the Classic) for `$0B`: the trap was traced on both, 5 before and 17 with the byte set.
- **Fixed:** `Mac68k::reset` holds PA3 low on `Model::Classic` (`CLASSIC_PA3`). The SE, SE FDHD and Plus are untouched.
- The ROM tests `BoxFlag` for `$0B` in more places, which now run for the first time: see "The Classic's own ROM paths" below.
- The System's reads of `$F80078` and the ROM's of `$F80000` and `$F80080` are the SE's test ROM signature (`$55AAAA55`), the same on both models.
- **Tests:** `boot_floppy`: `the_classic_names_itself_and_the_se_does_not` (`BoxFlag` `$0B` and `$FF`), and `system_701_boots_from_a_scsi_hard_disk_on_classic` checks the byte at the Finder.
- **Sound played from the wrong buffer (fixed the same night).** `SeBus::sound_offset` took PA3 for the Plus's second sound buffer on every model. With the line an input reading 0, the Classic's sound came from `$3FA100`, not `$3FFD00`. Only the 128K, 512K and Plus (`original`) have that buffer; the SE's ROM drives the line high, so the SE never showed it. Checked in `the_classic_names_itself_and_the_se_does_not`.
- System 7.0.1 and 7.5.3 (`Startup_7.5.3.hfv`) both answer Gestalt `mach` with 17 on the Classic. The SE FDHD answers 5, `gestaltMacSE`, under 7.5.3: its ROM is version `$0276` too and has no model routine, and Gestalt has no value of its own for the FDHD model, so "Macintosh SE" is what a real one shows.
- **Not verified:** the About window itself, sound and the Brightness control panel, by hand.

### The Classic's own ROM paths

Traced with `BoxFlag` at `$0B` (no disk, and to the Finder of 7.0.1 and 7.5.3). The extra code is in `$43CBA8`-`$43FFFF`, behind two jump tables at `$43D000` (the floppy driver's) and `$43E000`.

- **`.Screen`, the brightness driver** (`$43E04E`; installed and opened at `$43F856` from the driver install at `$794`, unit 51). Open reads one byte of PRAM at `$80` (above `$79` it is used, otherwise `$A6`) and `$43E136` turns it into a duty value from the table at `$43E15E`, written to `$172` odd bytes from `$3FFD01`: the bytes of the sound buffer that set the disk speed on the 128K. On the Classic they set the screen's brightness. **Not emulated:** the bytes land in RAM (`$19` after a start with blank PRAM) and nothing reads them, so the Brightness control panel changes nothing on screen. The address is fixed, not `SoundBase`; `ram_index` folds it onto the real buffer with less than 4 MB.
- **`.EDisk`, the ROM disk** (`$43E1D0`, installed at `$43F898`, unit 52). Only when the keys Command-Option-X-O are down at start-up (`KeyMap` against `$43F910`) or PRAM's start-up device (`$78`) is `$0006FFCB`. Open looks for the disk's header at each 64 KB from `ROMBase` to `$500000`. The 256 KB dump has no disk; `rom_peek` repeats the ROM there, so the search reads the ROM again. Not seen running; with those keys held the start-up is untested.
- `$41D924` (called on the way): bit 15 of the PRAM word at `$07`, cleared when a key pattern is held. Ran once; the bit was clear.
- `$43F7F2` and `$43F806` (from the floppy driver): on the Classic no write to VIA PA4, the SE's choice between two internal drives. `$43F79A` skips the presence test for drive 2. `$43DE48` picks the table at `$43D880` over `$43D89E`. The floppy hooks stand in for this driver; both drives pass the boot tests.
- **The factory test** (`$401C2C`): the ROM makes PA0 an input and, reading 0, jumps to `$43E000`. PA0 reads high here, as it must.
- After start-up the Classic's port A direction is `$77` (PA3 an input), the SE's `$7F`.

## 2026-12-30: the host's numeric keypad, and the Plus's arrows in the app

**Reported:** in Dark Castle on the Plus the top row's digits worked and the host's numeric keypad did nothing, with Num Lock on or off.

**Cause, two parts.**
- The desktop's key table (`mac-desktop/src/input.rs`, `adb_code`) had no entry for any keypad key, so they were dropped before any machine saw them, on every model.
- The table sends ADB's raw codes, in which the arrows are `$3B`-`$3E`. The M0110A (`mac_devices::direct_input`, `keypad_code`) only knew the arrows as `$7B`-`$7E`, the numbers the tests used, so the Plus's arrows did nothing in the app either (the user wiki said they worked; the boot test passed because it sent `$7B`).

**Fix.**
- `adb_code`: `Numpad0`-`Numpad9` are `$52`-`$59`, `$5B`, `$5C`; point `$41`, `*` `$43`, `+` `$45`, Num Lock (and `NumpadClear`) Clear `$47`, `/` `$4B`, Enter `$4C`, `-` `$4E`, `=` `$51`. These are physical keys, so Num Lock's state does not matter. ADB keyboards report them unchanged; the USB keyboard's table (`hid.rs`) already had them.
- The M0110A takes the arrows by either numbering, and sends the keypad's `+`, `*`, `/` and `=` as the real keyboard does: Shift down (`$71`), the prefix `$79` and the arrow's transition (left, right, up, down in that order), and on release the arrow's release and Shift up (`$F1`). With Shift already held it adds none and lets none go; with two such keys held Shift goes up after the last. The M0110 (128K, 512K) still drops all of them: its separate keypad is not modelled.

**Verified.**
- Unit tests: `the_numeric_keypad_has_its_own_codes` (desktop), `the_keyboard_reports_the_numeric_keypad_s_own_codes` (ADB), `the_m0110a_sends_every_keypad_key_and_the_desktop_s_arrows`.
- In a Plus at the System 7.0.1 Finder (`boot_macplus`, `system_701_boots_from_scsi_and_takes_keys_the_mouse_and_a_floppy`): `KeyMap` shows `$46` for the desktop's left arrow, `$4D` for up, `$58` for keypad 6, and `$38` with `$46` for keypad `+`; each gone on release.

**Not verified.** Dark Castle itself, or any key in the real window. That the real M0110A sends `$71` before `$79` for those four keys was taken from descriptions of its protocol, not from a keyboard. How the 128K's ROM treats the M0110's keypad.
