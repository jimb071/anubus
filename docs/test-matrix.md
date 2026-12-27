# Test matrix: Macintosh Classic to the G4 under Mac OS X 10.2

One configuration at a time, each with its profile in `configs/matrix/` (named `matrix-NN-*.toml`, kept in the repository; `cargo test -p mac-desktop the_test_matrix` checks they load and that nothing blocks them). A run records its result in the table at the end, with the date. "Every run" steps apply to all of them.

**Every run.** Before: `cargo clippy --workspace --all-targets -- -D warnings` clean; the release build of `mac-desktop`. Boot the profile with `cargo run --release -p mac-desktop -- --profile matrix-NN-...` (the app does not list these profiles). A profile that names a user's disk writes to it: for a destructive run, copy the disk and point the profile at the copy. After: the machine's boot suites (below), and the result in the table.

Pass means every checklist step behaves as described, with no processor fault, no restart loop, nothing misdrawn and nothing the model refuses (Rage 128 `cce_unknown` empty where a G4 is run headlessly). Fail names the step and what happened.

## M01: Macintosh SE, System 6.0.3 from floppy

- **Target and OS:** model `se`, ROM `roms/MacSE_B2E362A8.rom` (checksum B2E362A8). 68000 at 7.8 MHz, no FPU or MMU. 4 MB of RAM. System 6.0.3.
- **Storage:** floppy 1 `disks/System_6.0.3.dsk`. No SCSI disk.
- **Cards, display, sound, network:** built-in 512x342 1-bit screen, ADB keyboard and mouse, sound, printer port with the virtual LaserWriter.
- **Checklist:**
  1. Boot to the Finder from the floppy (Happy Mac, then the "Welcome to Macintosh" screen).
  2. Open the disk's window, drag a window, and open the Apple menu.
  3. Eject the floppy (Command-E) and insert a blank one; the Finder offers to initialise it.
  4. Restart from the Special menu: the machine comes back to the Finder.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_se --test boot_floppy`.

## M02: Macintosh Classic, System 6.0.8 from floppy

- **Target and OS:** model `classic`, ROM `roms/MacClassic_A49F9914.rom` (A49F9914). 68000, no FPU or MMU. 4 MB. System 6.0.8.
- **Storage:** floppy 1 `disks/System_6.0.8.dsk`.
- **Cards, display, sound, network:** 512x342 1-bit, ADB, sound, LaserWriter.
- **Checklist:**
  1. Boot to the Finder.
  2. Open the Control Panel and change the desktop pattern.
  3. Print the Finder window to the virtual LaserWriter (PostScript lands in `prints/`). Needs a System 6 LaserWriter driver on the disk: the 6.0.8 floppy has none, and none is among the fixtures (2026-12-11).
  4. Save a state with F5, change something, then load it with F9: the earlier screen returns.
  5. Shut down from the Special menu.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_floppy --test screen_buffer`.

## M03: Macintosh Classic, System 7.0.1 on a SCSI disk

- **Target and OS:** as M02. System 7.0.1.
- **Storage:** SCSI ID 0 `disks/System_7.0.1.hda`, ID 1 `disks/20MB_Test.hda`.
- **Cards, display, sound, network:** as M02.
- **Checklist:**
  1. Boot to the Finder; both disks are on the desktop.
  2. Copy a folder from the system disk to the 20 MB disk, then restart: the copy is still there.
  3. Open About This Macintosh: 4 MB of RAM.
  4. Restart and shut down from the Special menu.
- **Start-up disk:** both disks have a System Folder, and with no start-up disk in PRAM the Classic starts from the highest SCSI ID, the 20 MB disk. Choose the 7.0.1 disk first: the profile setting `startup_scsi_id = 0` (F12 > Drives > Start-up Disk; desktop-app.md), which `m03_...` uses, or the Startup Disk control panel, which neither disk has.
- **Boot tests:** as M02, plus `cargo test --release -p mac-classic --test scsi_probe`.

## M04: Macintosh IIci, System 7.0.1, two screens

- **Target and OS:** model `iici`, ROM `roms/MacIIci_368CADFE.rom` (368CADFE). 68030 at 25 MHz with a 68882 FPU and the 68030's own MMU. 8 MB. System 7.0.1.
- **Storage:** SCSI ID 0 `disks/System_7.0.1.hda`, floppy 1 `disks/NetworkAccess_7.5.dsk`.
- **Cards, display, sound, network:** built-in RBV video at 640x480 in 256 colours. The Anubus Virtual Display in NuBus slot C as the second screen. LocalTalk over UDP (port 9500), and the virtual LaserWriter.
- **Checklist:**
  1. Boot to the Finder on two screens.
  2. In the Monitors control panel, move the menu bar to the other screen and change the depth on both, then restart: the settings are kept.
  3. Drag a window across the boundary between the screens.
  4. Mount the floppy.
  5. Start a second instance with LocalTalk on: the Chooser sees it.
  6. Restart and shut down.
- **As run (2026-12-11):** the profile as it is does not give this setup, so `m04_...` overrides it on its copies. `[slots] onboard_video = true` is not set, so the card would be the only screen. `floppy1` would boot the Network Access floppy at power-on, before the hard disk, so the floppy goes in after the Finder. The test also puts `disks/20MB_Test.hda` at ID 1 (SCSI I/O to a second disk and its mount after a Restart), sets `startup_scsi_id = 0`, and adds Monitors 4.3 (System 6.0.8's), the Chooser and LaserWriter 8 (7.5.3's) to the System disk. The disk has none of the three, and 7.5.3's Monitors 7.5.5 refuses to run under 7.0.1. `rom = "roms/MacIIci_368CADFE.rom"` does not exist; the ROM is found in `roms/68020-68030/` by the ROM search. Step 5 used the virtual LaserWriter on the Mac's cable instead of a second instance (no second app from a test).
- **Boot tests:** `cargo test --release -p mac-classic --test boot_iici`.

## M05: Quadra 700, System 7.5.3, 32-bit addressing

- **Target and OS:** model `quadra700`, ROM `roms/Quadra700-900_420DBFF3.rom` (420DBFF3). 68040 at 25 MHz, whose FPU and MMU are built in. 68 MB. System 7.5.3.
- **Storage:** SCSI ID 1 `disks/Quadra_2047MB_ID1.hda` (sparse).
- **Cards, display, sound, network:** DAFB at 640x480 in 256 colours, EASC sound. No Ethernet, because SONIC is not emulated.
- **Checklist:**
  1. Boot to the Finder.
  2. In the Memory control panel turn 32-bit addressing on, then restart: About This Macintosh shows 68 MB.
  3. Change the depth to thousands and millions in Monitors.
  4. Drag a window; check the QuickDraw fast path is on in F12 > Display.
  5. Restart.
- **As run (2026-12-11):** `m05_...` adds `disks/20MB_Test.hda` at ID 0 (SCSI I/O between two disks, and the second disk after a Restart) and sets `startup_scsi_id = 1`. The 20 MB disk's Disk Tools System would otherwise be chosen. The 7.5.3 disk's own saved settings start the DAFB in millions, not the profile's 256 colours. The DAFB offers no thousands (step 3): neither does the real Quadra 700's. The QuickDraw fast path (step 4) draws only on the Anubus NuBus card, so with the DAFB alone it is on but takes nothing.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_quadra700`.

## M06: Beige G3, Mac OS 9.2.2

- **Target and OS:** model `g3beige`, ROM `roms/PowerPC/PowerMacG3_79D68D63.rom` (79D68D63). PowerPC 750. 128 MB. Mac OS 9.2.2.
- **Storage:** ATA `disks/G3_9.2.2_Sparse_2047MB_ID0.hda` (sparse).
- **Cards, display, sound, network:** the ATI Rage on the board with a DDC monitor, Screamer sound, Ethernet through the NAT.
- **Checklist:**
  1. Boot to the Finder.
  2. Change the resolution and depth in Monitors.
  3. Play the startup sound.
  4. Load a web page through the NAT (DHCP gives 10.0.2.15).
  5. Restart and shut down from the Special menu.
- **Boot tests:** `cargo test --release -p ppc-g3 --test open_firmware --test mac_os --test mac_os_hd`.

## M07: G4 Sawtooth, Mac OS 9.2.2

- **Target and OS:** model `g4sawtooth`, ROM `roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom`. PowerPC 7400 at 450 MHz with AltiVec (preset `g4-sawtooth-450`). 256 MB. Mac OS 9.2.2.
- **Storage:** ATA `disks/G4_9.2.2_Sparse_2047MB_ID0.hda` (sparse).
- **Cards, display, sound, network:** Rage 128 (`524C`) on AGP, USB keyboard and mouse, Screamer, GMAC Ethernet through the NAT.
- **Checklist:**
  1. Boot to the Finder.
  2. Switch depth and resolution in Monitors: 256 colours, thousands and millions.
  3. Restart from the Special menu: the same desktop comes back, with no Disk First Aid notice.
  4. Load a web page.
  5. Save a state, quit, then load it.
- **Boot tests:** `cargo test --release -p ppc-g4 --test open_firmware --test mac_os --test mac_os_hd --test big_disk --test anubus`.

## M08: G4 Sawtooth, Mac OS X 10.2 on the Rage 128 (DDC monitor)

- **Target and OS:** as M07 with 512 MB. Mac OS X 10.2 (6C115), without safe mode (`-x`).
- **Storage:** ATA `disks/G4_OSX_8GB_ID0.hda` (the installed system, past the Setup Assistant).
- **Cards, display, sound, network:** Rage 128 (`524C`) with its 2D engine and scaler, the default DDC monitor, FireWire, GMAC Ethernet.
- **Checklist.** These are the G4 sub-matrix from 2026-12-11, run headlessly from a save state at the Finder (`of_prompt` with `OSX=1`):
  1. **Finder scrolling and views at 1024x768 in millions.**
     - *Goal:* icon, list and column views scroll and page without missing tiles or stale copies.
     - *Also:* menus open and close cleanly, and the pointer switches between arrow and I-beam.
     - *Pass:* every frame complete, and the model refuses no register write or packet.
  2. **256 colours.**
     - *Goal:* Displays switches to 256 colours (untick "Show modes recommended by display" first).
     - *Pass:* desktop, windows, menus and the pointer have the right colours and stride; window drags draw.
  3. **Desktop (CRT) monitor (M09).**
  4. **Shut Down from the Apple menu.**
     - *Pass:* the guest powers off (PMU shutdown), the volume is unmounted cleanly, the write log has no mismatches, and a cold start boots straight back to the Finder.
  5. **Setup Assistant network pages, not skipped.**
     - Needs `disks/G4_OSX_10.2_Setup.hda`, from before the Setup Assistant ran.
     - *Pass:* every page draws and advances, through to the Finder.
  6. **Desktop save, load and reset after setup.**
     - *Pass:* a version-4 state saves and loads, Reset reboots to the Finder, and the disk and NVRAM survive.
- **Boot tests:** `cargo test --release -p ppc-g4 --test mac_os_x` (and the M07 list).

## M09: G4 Sawtooth, Mac OS X 10.2, Desktop (CRT) monitor

- **Target and OS:** as M08. The only change is the scale: `desktop`, with `crt = "1024x768"`. The monitor's EDID prefers 1024x768 and offers nothing larger. Like a tube, the window shows every mode the Mac sets stretched to fill it (`viewport.rs`).
- **Checklist:**
  1. Boot to the Finder; the monitor is listed as "Anubus CRT".
  2. In Displays, only modes up to 1024x768 are offered; switch to 800x600 and back, and to thousands.
  3. The WindowServer and the interrupts keep running: the clock in the menu bar advances, and the pointer moves.
- **Boot tests:** as M08.

## M10: G4 Sawtooth, Mac OS X 10.2 on an ATI Radeon 7500 (Quartz Extreme)

- **Profile:** `configs/matrix/matrix-10-g4-osx-10.2-radeon.toml`. M08 with `[slots] gpu = "radeon7500"`: an ATI Radeon 7500 (RV200, `5157`, 64 MB) in the AGP slot, with an Open Firmware ROM of Anubus's own (no ATI ROM is used). The card has its command processor, the 2D engine and the 3D engine that Quartz Extreme draws with. The UniNorth bridge offers AGP 2x and 1x (the Sawtooth's AGP is 2x; the Radeon offers 4x too) with sideband addressing, and a GART (ppc-g4.md, 2026-12-11 (night), "the Radeon's command processor").
- **Checklist:**
  1. Boot to the Finder: the Aqua desktop at 1600x1200 in millions, drawn by ATI's driver through the command processor (Quartz Extreme composites the windows, the menu bar and the Dock as textured triangles).
  2. Move windows and open menus: no missing tiles, no stripes, the right colours.
  3. The Dock's genie effect and window shadows draw.
  4. Quartz Extreme is in use. (10.2 has no `/usr/sbin/system_profiler`, which came with 10.3, and its Apple System Profiler shows no Quartz Extreme line: check the I/O Registry with `ioreg -l` in Terminal, and the command processor's counters.)
  5. Repeat step 1 with 1 GB and with 2 GB of memory.
  6. Save a state, quit, then load it.
- **Results (2026-12-11 and 2026-12-12, headless):**
  - Step 1 passes at 256 MB, 1 GB and 2 GB (`of_prompt` with `RAGE=5157 OSX=1 FIREWIRE=1`), and in the boot test `mac_os_x_10_2_composites_its_desktop_on_the_radeon_with_quartz_extreme`. AGP was negotiated at 2x with sideband addressing; fast writes are off because the bridge does not offer them.
  - Steps 2 to 4 pass headless (2026-12-12, at 512 MB), after a fix. Window shadows had a gap about 245 pixels from each window's left: the shadow's 8-bit texture tiles are uploaded 256 bytes apart, and the model rounded the byte offsets of its copies to 1 KB (ppc-g4.md, 2026-12-12). The genie draws into the Dock and leaves the window's miniature there, menus and the translucent Dock draw over the windows. Displays switched 1600x1200 to 1280x960 and 1024x768, and millions to thousands, with the compositor drawing on in 3D and the genie working in thousands. Step 4: the I/O Registry has the accelerator (`IOAccelerator`, `IOGLBundleName` `ATIRadeonGLDriver`) and `IOAGPCommandValue` `0x07000302` (2x, sideband), and `dmesg` reports no accelerator error.
  - Step 6 passes headless (2026-12-12, at 512 MB). A `G4SAWTH4` state was saved on the Aqua desktop with Quartz Extreme compositing (4,082 triangles drawn, none skipped) and loaded into a new machine with a copy of the disk as it stood. After the load: Command-M minimised a window into the Dock with the genie, the File menu opened, Command-N opened a new window with its shadow, and the pointer drew where it was moved. The command processor ran 1,457 ring submissions (3,460 triangles) with nothing skipped or refused, and no stall. The state was then loaded again inside the same run, as the app's Load State does, and the same actions gave the same counts. The quit between saving and loading was a separate run of the headless runner, not the app.
  - None of the steps was run in the desktop window.
  - Mac OS 9.2.2 on the same card (not this profile: M07's disk with `gpu = "radeon7500"`), headless: with ATI's extensions it reaches the Finder, drawn by the 2D engine; a window dragged and the File menu opened redraw correctly, and the colour cursor draws. Boot test `mac_os_9_2_2_draws_its_desktop_with_the_radeons_2d_engine`. In Monitors (2026-12-12), millions, thousands and 256 colours, and 1600x1200 and 1024x768, each drew correctly, after a fix: one-pixel columns of filler beside buttons and lists, from a scissor taken as inclusive where the Radeon's is exclusive. QuickDraw 3D models opened in SimpleText draw through ATI's RAVE engine on the 3D engine, lit, shaded and turned with the depth test, after two fixes: `3D_CLEAR_ZMASK` now clears the depth buffer, and float vertex colours follow the colour-order bit (ppc-g4.md, 2026-12-12). OpenGL, games and QuickTime were not tried.
- **Boot tests:** `cargo test --release -p ppc-g4 --test mac_os_x` (the Radeon case is one of them) and `--test mac_os_hd` (Mac OS 9.2.2 on the Radeon).

## M11: Macintosh 512K, System 1.1 from floppies

- **Profile:** `configs/matrix/matrix-11-mac128k-1.1.toml`. The 512K (`mac512k`, 512 KB, the 64 KB ROM `28BA61CE`). The 1984 System Disk (System 1.1, Finder 1.1g) in the internal drive, the Write disk (MacWrite) in the external one. Both are 400K MFS disks, Disk Copy 4.2 in MacBinary, in `disks/New folder/`. There is no SCSI or ADB: the keyboard is on the VIA's shift register and the mouse on the SCC.
- **Checklist:**
  1. The boot beep, then the Finder with 512 KB and both disks.
  2. The Write disk's window; Sample Memo opens MacWrite; typing at the insertion point; File > Quit, without saving.
  3. The external disk ejected with Command-E; another disk put in its place.
  4. Save state and load.
  5. Restart (the programmer's switch: System 1.1 has no Restart).
- **Also:** the 128K (128 KB) to the Finder; MacPaint drawing; the Guided Tour (Finder 1.0). These are `mac-classic`'s `boot_mac128k`.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_mac128k`; `cargo test --release -p mac-desktop m11_mac_512k`.

## M12 to M26: the machines added after M11 (backfilled 2026-12-16)

These rows were written from the machines' boot suites, not from a run of the app. None has a `matrix-NN` profile yet: each uses the model's seeded default profile or the preset named. Their checklists list what the boot tests do; a step the tests do not cover is marked "not run". The results table records the strict fixture run of 2026-12-16.

## M12: Macintosh Plus, System 6.0.3 from floppy and 7.0.1 on SCSI

- **Target and OS:** model `macplus`, ROM `roms/68000/MacPlus_v3_4D1F8172.rom` (4D1F8172; also v1 `4D1EEEE1` and v2 `4D1EEAE1`). 68000 at 7.8 MHz. 1, 2, 2.5 and 4 MB. System 6.0.3 and 7.0.1.
- **Storage:** floppy 1 `disks/System_6.0.3.dsk` (800K); SCSI ID 0 `disks/System_7.0.1.hda`.
- **Cards, display, sound, network:** built-in 512x342 1-bit screen, the M0110A keyboard and the quadrature mouse, sound.
- **Checklist:**
  1. System 6.0.3 boots from the floppy to the Finder in 1 MB, on all three ROMs.
  2. System 7.0.1 boots from SCSI; keys, the mouse and a floppy put in at the Finder work.
  3. Restart, Shut Down and a save state through the app: not run.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_macplus`.

## M13: Macintosh SE/30, System 7.0.1 on SCSI

- **Target and OS:** model `se30`, ROM `roms/68020-68030/MacIIcx_97221136.rom` (97221136, shared with the IIx and IIcx). 68030 at 16 MHz with a 68882. 1 to 128 MB. System 6.0.3, 6.0.8 and 7.0.1.
- **Storage:** SCSI ID 0 `disks/System_7.0.1.hda`; floppies `disks/System_6.0.3.dsk`, `disks/System_6.0.8.dsk`.
- **Cards, display, sound, network:** built-in 512x342 1-bit screen (a slot `$E` card), ADB, floppy by the `.Sony` hooks.
- **Checklist:**
  1. System 7.0.1 boots from SCSI to the Finder; keyboard, mouse and a floppy work.
  2. System 6 boots from a floppy.
  3. The machine starts with 32 and 128 MB.
  4. System 7.5.3 in 32-bit mode with more than 8 MB, and ASC sound in a guest: not run.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_se30`.

## M14: Macintosh IIx and IIcx on the Anubus NuBus display

- **Target and OS:** models `iix`, `iicx`, ROM `roms/68020-68030/MacIIcx_97221136.rom` (97221136). 68030 at 16 MHz with a 68882. System 7.0.1.
- **Storage:** SCSI ID 0 `disks/System_7.0.1.hda`.
- **Cards, display, sound, network:** no built-in video: the Anubus Virtual Display (`anubus-gfx`) in a NuBus slot.
- **Checklist:**
  1. Both run the Finder on the NuBus display card.
  2. Monitors, a second card, Restart and Shut Down: not run.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_se30 the_iix_and_iicx`.

## M15: Macintosh IIsi, System 7.0.1 and 7.5.3

- **Target and OS:** model `iisi`, ROM `roms/68020-68030/MacIIsi_36B7FB6C.rom` (36B7FB6C). 68030 at 20 MHz. 2 to 64 MB. System 7.0.1 and 7.5.3.
- **Storage:** SCSI ID 0 `disks/System_7.0.1.hda`, or `disks/Quadra_2047MB_ID1.hda` (7.5.3); 800K and 1.44 MB floppies.
- **Cards, display, sound, network:** built-in video, Egret (PRAM, clock, keyboard and mouse, power), the chime.
- **Checklist:**
  1. System 7.0.1 boots to the Finder with keyboard, mouse and clock through Egret.
  2. 800K and 1.44 MB floppies mount; a saved state carries on.
  3. Restart comes back to the Finder; Shut Down powers off through Egret.
  4. The smallest and largest memory start; the chime plays.
  5. System 7.5.3 boots to the Finder.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_iisi`; through the app's builder: `cargo test --release -p mac-desktop the_iisi_default_profile`.

## M16: Macintosh Classic II, System 7.0.1

- **Target and OS:** model `classicii` (preset `mac-classic-ii`), ROM `roms/68020-68030/MacClassicII_3193670E.rom` (3193670E). 68030 at 16 MHz. 2, 4, 6 and 10 MB. System 7.0.1.
- **Storage:** SCSI ID 0 `disks/System_7.0.1.hda`; a floppy.
- **Cards, display, sound, network:** built-in 512x342 1-bit screen, Egret, the V8-family sound.
- **Checklist:**
  1. System 7.0.1 boots to the Finder; every memory size starts.
  2. A floppy mounts and a saved state carries on.
  3. Shut Down powers off through Egret.
  4. The chime and system beeps play and end in silence, also after a restart in mid-beep.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_classic2`.

## M17: Macintosh LC II, System 7.0.1 and 7.5.3

- **Target and OS:** model `lcii` (preset `mac-lc-ii`), ROM `roms/68020-68030/MacLCII_35C28F5F.rom` (35C28F5F). 68030 at 16 MHz, no FPU. 4 to 12 MB installed (the V8 uses 10 MB). System 7.0.1 and 7.5.3.
- **Storage:** SCSI ID 0 `disks/System_7.0.1.hda`, or `disks/Quadra_2047MB_ID1.hda` (7.5.3); a floppy.
- **Cards, display, sound, network:** the V8's video with 512 KB of video RAM: 640x480, or 512x384 on the 12-inch monitor; the V8's sound.
- **Checklist:**
  1. System 7.0.1 boots to the Finder at 640x480; the 12-inch monitor gives 512x384.
  2. Every memory size starts.
  3. A floppy mounts and a saved state carries on; the chime plays and ends in silence.
  4. System 7.5.3 boots in colour and names the machine an LC II (box flag 31).
  5. Monitors depth changes, Restart and Shut Down: not run.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_lcii`.

## M18: Macintosh LC III, System 7.5.3

- **Target and OS:** model `lciii` (preset `mac-lc-iii`), ROM `roms/68020-68030/MacLCIII_ECBBC41C.rom` (ECBBC41C). 68030 at 25 MHz. 4 to 36 MB. System 7.5.3 (7.0.1 refuses the model, as on real hardware).
- **Storage:** SCSI `disks/Quadra_2047MB_ID1.hda` (7.5.3); floppies.
- **Cards, display, sound, network:** Sonora video: 640x480, 832x624 (16-inch), 512x384 (12-inch), 640x870 grey (portrait), by the monitor's sense code; Sonora sound.
- **Checklist:**
  1. System 7.5.3 boots to the Finder in colour; each monitor gives its size.
  2. Monitors sets thousands of colours.
  3. The smallest and largest memory start; the chime plays; a floppy mounts.
  4. Shut Down ends at the switch-off message (no soft power), and the machine restarts.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_lciii`; through the app: `cargo test --release -p mac-desktop the_lc_iii_profile`.

## M19: Quadra 900, System 7.0.1, 7.5.3 and Mac OS 8.1

- **Target and OS:** model `quadra900`, ROM `roms/68040/Quadra700-900_420DBFF3.rom` (420DBFF3, the Quadra 700's). 68040 at 25 MHz. 4 to 256 MB.
- **Storage:** SCSI disks with System 7.0.1 and 7.5.3; the `Mac OS 8.1.hfv` volume; a floppy.
- **Cards, display, sound, network:** DAFB, Egret, the SWIM and SCC IOPs, two 53C96 chips, five NuBus slots.
- **Checklist:**
  1. The ROM picks the Quadra 900 entry, loads the SCC IOP firmware, starts both IOPs and chimes.
  2. System 7.0.1 boots with keyboard, mouse, clock and a floppy.
  3. System 7.5.3 boots, saves its state, restarts and shuts down through Egret.
  4. Mac OS 8.1 reaches the Finder.
  5. The serial ports, the second SCSI bus and 400K/800K floppies: not run.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_quadra900`; through the app: `cargo test --release -p mac-desktop the_quadra_900_default_profile`.

## M20: Quadra 950, System 7.0.1 and 7.5.3

- **Target and OS:** model `quadra950` (preset `quadra-950-33`), ROM `roms/68040/MacQuadra950_3DC27823.rom` (3DC27823). 68040 at 33 MHz on the Quadra 900's board.
- **Storage:** SCSI disks with System 7.0.1 and 7.5.3 (`disks/Quadra_2047MB_ID1.hda`); a floppy.
- **Cards, display, sound, network:** as M19.
- **Checklist:**
  1. System 7.0.1 boots to the Finder as a Quadra 950 (box flag 20).
  2. System 7.5.3 runs, and its saved state loads.
  3. Restart, Shut Down and Mac OS 8.1: not run on this model.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_quadra950`; through the app: `cargo test --release -p mac-desktop the_quadra_950_default_profile`.

## M21: Quadra 650 and 800 (the Wombat board), System 7.5.3 and Mac OS 8.1

- **Target and OS:** models `quadra650`, `quadra800` (presets `quadra-650-33`, `quadra-800-33`), ROM `roms/68040/MacQuadra650_F1ACAD13.rom` (F1ACAD13); the first revision `roms/68040/MacQuadra800-Centris610-650_F1A6F343.rom` (F1A6F343) also starts them. 68040 at 33 MHz. 8 to 136 MB.
- **Storage:** SCSI `System 7.5.3 - IIci 80MB.hda`; the `Mac OS 8.1.hfv` volume; System 7.5 and 7.6 floppies.
- **Cards, display, sound, network:** DAFB II, the built-in Sonic Ethernet through the NAT.
- **Checklist:**
  1. The shared ROM tells the 650 from the 800 by the board ID.
  2. System 7.5.3 runs on the 800 with keyboard, mouse and clock; 136 MB in 32-bit mode.
  3. The 650 starts from 7.6 and 7.5 floppies; System 7.1 refuses it without its enabler.
  4. A 650 state loads and restarts; other models refuse it.
  5. Mac OS 8.1 reaches the Finder on the 800.
  6. The Ethernet driver sends and receives through the host network (the driver's own calls; MacTCP and Open Transport: not run).
- **Boot tests:** `cargo test --release -p mac-classic --test boot_quadra800`; through the app: `cargo test --release -p mac-desktop -- the_quadra_800_preset the_wombat_presets`.

## M22: Centris 650, Centris 610 and Quadra 610

- **Target and OS:** models `centris650`, `centris610`, `quadra610` (presets `centris-650-25`, `centris-610-20`, `quadra-610-25`), the Wombat ROM of M21 (F1ACAD13 or F1A6F343), told apart by the board ID. The Centris 610 is a 68LC040 without FPU; the 610s have 4 MB on the board and two SIMM slots.
- **Storage:** as M21.
- **Cards, display, sound, network:** as M21 (DAFB II at 640x480 with 1 MB of video RAM on the 610s).
- **Checklist:**
  1. System 7.5.3 reaches the Finder on each.
  2. Gestalt tells a program the Centris 610 has no FPU.
  3. The memory sizes offered are the board's and up to four SIMMs.
  4. Mac OS 8.1 and 32-bit mode on each.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_quadra800`.

## M23: LC 580 / Performa 580CD, System 7.5.3 and the Performa CD

- **Target and OS:** model `lc580`, ROM `roms/68040/MacLC630-Quadra630-Performa630_06684214.rom` (06684214, the Quadra 630 family's). 68LC040 at 33 MHz. 4 to 32 MB.
- **Storage:** SCSI `System 7.5.3 - IIci 80MB.hda`; the `Performa CD.toast` and `Mac_OS_8.0.iso` discs in a SCSI CD-ROM drive; the internal ATA disk (`ata_hd`).
- **Cards, display, sound, network:** Valkyrie video at 640x480 in 256 colours, Cuda (keyboard, mouse, PRAM, soft power). No floppy (SWIM2), no chime.
- **Checklist:**
  1. System 7.5.3 boots from SCSI to the Finder in colour; 4 and 32 MB start.
  2. The Performa CD starts to its Finder; a disc put in at the question mark starts the machine.
  3. Internal HD Format and Restore All Software make an ATA disk that starts the machine.
  4. Drive Setup from the Mac OS 8 CD initialises an ATA disk the machine mounts.
  5. Through the app: the default profile boots 7.5.3 and switches itself off.
- **Boot tests:** `cargo test --release -p mac-classic --test boot_lc580`; through the app: `cargo test --release -p mac-desktop lc580`.

## M24: Blue and White G3, Mac OS 9.2.2 and Mac OS X 10.2

- **Target and OS:** model `g3bw` (preset `g3-blue-white`), boot ROM `roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom` (Open Firmware 3.1.1, built from Apple's G3 Firmware Update 1.1). PowerPC 750. Mac OS 9.2.2; Mac OS X 10.2.
- **Storage:** a copy of `disks/G4_9.2.2_Sparse_2047MB_ID0.hda` on the CMD646 Ultra ATA controller or on Paddington's cell; `disks/G4_OSX_10.2_Setup.hda`.
- **Cards, display, sound, network:** a Rage 128 card in the 66 MHz slot, Burgundy sound, ADB through Cuda.
- **Checklist:**
  1. Open Firmware reaches its prompt and describes the machine.
  2. Mac OS 9.2.2 starts to the Finder from either ATA controller; the Ultra ATA slave mounts.
  3. Monitors switches the Rage 128's modes and depths; 640x480 is kept on a monitor without DDC.
  4. Sounds play through the Burgundy; QuickDraw 3D draws on the Rage 128 (CPU and host GPU).
  5. Mac OS X 10.2 starts to its window server (kept tests, `mac_os_x_10_2_starts_from_the_ata_disk` and `mac_os_x_10_2_starts_from_the_ultra_ata_disk`); its CD's Installer writes to the Ultra ATA disk (kept test, `mac_os_x_10_2s_installer_writes_to_the_disk_on_the_blue_and_white_g3`); it installs from its two CDs and the Setup Assistant reaches the Finder (kept test since 2026-12-26, `mac_os_x_10_2_sets_up_to_the_finder_on_the_blue_and_white_g3`), where a second disk behind the CD-ROM drive and one on the SCSI bus are mounted.
  6. Ethernet under Mac OS 9.2.2 and Mac OS X (kept tests).
  7. FireWire and a USB keyboard under Mac OS: not run.
- **Boot tests:** `cargo test --release -p ppc-g3 --test blue_white` and `--test mac_os_x`; through the app: `cargo test --release -p mac-desktop the_blue_and_white_g3`.

## M25: Power Mac G4 (PCI Graphics), Mac OS 9.2.2

- **Target and OS:** model `g4yikes` (preset `g4-pci`), the Blue and White's boot ROM of M24 with its processor check lifted. PowerPC 7400. Mac OS 9.2.2.
- **Storage:** as M24.
- **Cards, display, sound, network:** as M24.
- **Checklist:**
  1. Open Firmware starts and names the machine `PowerMac1,2`.
  2. Mac OS 9.2.2 starts to the Finder; the Ultra ATA slave mounts.
  3. The Anubus card takes ring commands in J12, J10 and J9.
  4. Mac OS X 10.2: installs from its two CDs, and the Setup Assistant reaches the Finder (runs of 2026-12-24); its CD's Installer writes to the Ultra ATA disk (kept test, `mac_os_x_10_2s_installer_writes_to_the_disk_on_the_power_mac_g4_pci`).
- **Boot tests:** `cargo test --release -p ppc-g3 --test blue_white power_mac_g4_pci` and `--test mac_os_x power_mac_g4_pci`; through the app: `cargo test --release -p mac-desktop the_power_mac_g4_pci`.

## M26: Macintosh SE FDHD, System 6.0.8, two SuperDrives

- **Target and OS:** `mac_classic::Model::SeFdhd` (model `sefdhd`), ROM `roms/68000/MacSEFDHD_B306E171.rom` (B306E171). 68000, 4 MB. System 6.0.8. Profile: `configs/matrix/matrix-26-sefdhd-6.0.8.toml`.
- **Storage:**
  - Internal SuperDrive: `disks/System_6.0.8.dsk` (1.44 MB).
  - External SuperDrive: `disks/System_6.0.3.dsk` (800K), then blank 800K and 1.44 MB images.
  - Both drives go through the SWIM model (`mac_devices::swim`), with no `.Sony` hooks.
- **Cards, display, sound, network:** as M01.
- **Checklist:**
  1. The startup chime; System 6.0.8 starts from the internal drive (drive 1) to the Finder with 4 MB.
  2. An 800K disk in the external drive (drive 2) mounts and is read in GCR through the IWM mode; Command-E ejects it.
  3. A blank 800K disk is initialized Two-Sided: every GCR track formatted through the IWM; an HFS volume of about 800K.
  4. A blank 1.44 MB disk is initialized: every MFM track formatted and verified through the ISM; an HFS volume of 1.44 MB.
  5. A state saved, the machine run on, the state loaded: the same picture, and the Mac goes on.
  6. Shut Down ejects both floppies, then "You may now switch off your Macintosh safely".
- **Boot tests:** `cargo test --release -p mac-classic --test boot_floppy se_fdhd`; through the app's builder: `cargo test --release -p mac-desktop m26_`.

## M27: installs on the Power Macs (2026-12-23)

The machines that had only been started from disks installed elsewhere, each installed from Apple's CD onto a blank disk and then started twice from that disk, the second time with the PRAM or NVRAM the first left. All headless, release, on scratch copies.

- **Power Macintosh 7100/66 and 8100/80** (40 MB, blank PRAM): the System 7.5 Version 7.5.3 CD at SCSI ID 3 (the 8100's on its internal bus), a blank 160 MB disk from `hda::blank_hda` at ID 0.
- **Power Macintosh 8500/120** (64 MB, blank NVRAM): the same CD and disk on the internal bus (MESH).
- **Blue and White G3 and Power Mac G4 (PCI Graphics)** (128 MB, Rage 128 in the 66 MHz slot at 640x480, new NVRAM): the Mac OS 9.2.2 CD as master on Paddington's ATA, a blank 1,000 MB sparse disk as the CMD646's master.
- **Checklist:**
  1. The CD starts the machine to the Finder with the blank disk attached.
  2. The disk is made ready: on the 7.5.3 machines the blank volume mounts as "Untitled"; on the 9.2.2 machines Drive Setup initialises the ATA disk.
  3. Apple's Installer (Installer 4.0.3, Easy Install; Mac OS Install) runs to its success message.
  4. Shut Down from the CD's Finder.
  5. The new disk starts the machine with no CD, to the Finder, with no system error.
  6. It does so again with the PRAM or NVRAM the first start left, after a clean shut-down.
- **Tests kept:** `cargo test --release -p ppc-tnt --test install` (the 8500, about three minutes); `cargo test --release -p ppc-g3 --test install_yosemite` (both machines, about five minutes). The 7100's and 8100's installs take 10 to 20 minutes each and are recorded as procedures in docs/power-mac-pdm.md.

## M28: Power Macintosh 6100/60, System 7.5.3 (2026-12-23)

- **Target and OS:** model `pm6100`, ROM `roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom` (9FEB69B3, the 7100's and 8100's too). PowerPC 601 at 60 MHz. 8 to 72 MB (the board's 8 MB and one pair of SIMMs). Profile: the seeded default `configs/pm6100.toml`; no `matrix-NN` profile.
- **Storage:** SCSI `Startup 7.5.3.hfv` (wrapped with Apple's driver) at ID 0 on its one bus; the System 7.5.3 CD (`System753.iso`) at ID 3.
- **Cards, display, sound, network:** the on-board video on the 13-inch display, 640x480 in 256 colours; the AWACS; Cuda (keyboard, mouse, PRAM). No floppy (SWIM3), no Ethernet, no card.
- **Checklist:**
  1. The chime plays and, with no disk, the "?" disk shows.
  2. System 7.5.3 starts from the disk to the Finder in the board's 8 MB, and again with the PRAM and the disk the first start left.
  3. With 16 and 64 MB of SIMMs (24 and 72 MB) the Finder comes up with all of the RAM; a state saved on the way loads.
  4. The Mac OS takes the machine for a 6100/60 (`BoxFlag` 69), the 7100 for a 7100/66 (106) and the 8100 for an 8100/80 (59).
  5. Two starts with the PRAM carried over, from the disk and from the CD, with 16 MB of SIMMs.
  6. Through the app: the default profile starts 7.5.3 to the Finder, F5 and F9.
- **Boot tests:** `cargo test --release -p ppc-pdm --test rom_start`; through the app: `cargo test --release -p mac-desktop pdm`.

## Not covered

What has no configuration above, and why:

- System 7.5.3 on a compact Mac.
- Mac OS 9.0.4: started from its CD only (`ppc-g3` `mac_os`, `blue_white`), not installed.
- Mac OS 8.5 and 8.6 have no configuration of their own here, but `ppc-g3` `install_8_5` installs 8.5 from its CD on the Beige G3 and runs the 8.6 Update on it, on an ATA and on a SCSI disk: **pass** (2026-12-26). There is no 8.6 CD, so 8.6 itself is not started from one. 8.5's Installer used to stop with "Problems were encountered reading the source file": a fault of the emulator's ATA interrupts (ppc-g3.md, last section).
- Mac OS Install 9.2.2 on the Sawtooth G4 stops with the same words and "Big System Morsels" in about one run of ten, depending on the speed. That one is the Installer's own memory (ppc-g4.md, last section).
- Mac OS 9.0.4 on the G4 (PCI Graphics): its CD does not list that machine and Open Firmware refuses it, as a real one would: a limit of that CD, not a fault. It needs a later 9.0.4 CD or an installed disk.
- Mac OS 8.0 on the Quadra: from its CD only (quadra-700.md).

## Results

| Run | Date | Result | Notes |
|---|---|---|---|
| M24, M25: Mac OS X 10.2 on the Blue and White G3 and the G4 (PCI Graphics) | 2026-12-26 | **Pass, after two fixes** | `ppc-g3` `mac_os_x`, both machines: the Setup Assistant to the Finder with sound, DHCP, the volume, a state, Connect to Server, a restart and Shut Down. Fixes: the Ethernet cell's chip ID; the G4's `compatible` list, without which it had no volume (ppc-g3.md, last section). |
| M24, M25: more disks under Mac OS X 10.2 | 2026-12-27 | **Pass, after a fix** | `ppc-g3` `mac_os_x`, both machines: a disk as the slave behind the CD-ROM drive and one on the I/O chip's SCSI bus mount, stay mounted through a state and are unmounted by Shut Down. Fix: each drive on an ATA cable has its own registers (ppc-g3.md, last section). |
| M24, M25: Ethernet under Mac OS 9.2.2 | 2026-12-26 | **Pass, after two fixes** | `ppc-g3` `blue_white`: Internet Explorer reads a page from the host on both. Fixes: the BMac+ transmit program; an interrupt storm (ppc-g3.md, last section). |
| Mac OS 8.0, 8.5, 9.0.4 and 9.2.2 on the Power Macintosh 8500 | 2026-12-26 | **Pass / refused** | `ppc-tnt` `rom_start`, from the CDs: 8.0, 8.5 and 9.0.4 to the Finder. 9.2.2 refuses the machine with its own message, as on a real one. |
| Mac OS 8.0, 8.5 and 9.0.4 on the Power Macintosh 6100, 7100 and 8100 | 2026-12-26 | **Pass, after one fix** | `ppc-pdm` `rom_start`, from the CDs: the Finder at the second start; at the first the System turns 32-bit addressing on, ejects the disc and restarts. That restart hung in Cuda's handshake (power-mac-pdm.md, last section). |
| Save states on every Power Mac | 2026-12-26 | **Pass, after one fix** | `mac-desktop` `states_on_the_...` (8 models): F5 in the middle of the chime and in the Finder, F9 in a new machine: sound, picture, disc and disks as they were. The PDM machines' states lacked their disks. |
| The start-up disk by SCSI ID | 2026-12-26 | **Pass, after one fix** | `mac-desktop` `scsi_cd_start_tests`: IIci, Quadra 700, LC 580, 6100, 7100, 8100, 8500, from a chosen disk or the CD, on a blank PRAM. The LC 580 and the Power Macs had ignored it at a first start. |
| M08 step 1: Finder scrolling and views | 2026-12-11 | **Pass, after a fix** | Icon view paged with the track, and its thumb was dragged back to the top. List view paged. Column view switched, and its Applications column filled. The View menu opened and Escape closed it. A search was typed into the Search field. Fault found and fixed: the I-beam over the Search field was a solid black 16x16 square, and a headless pointer could not reach the field (ppc-g4.md, 2026-12-11). |
| M08 step 2: 256 colours | 2026-12-11 | **Pass** | 1024x768 at 8 bits (pitch 1024). Checked: the colour table (the standard one through the gamma curve, channels in order), the Finder windows, scrolling, the View menu, typing and a window drag. The WindowServer draws everything at 8 bits itself, the pointer included: no engine commands, and the hardware cursor is parked. The I-beam's yellow edge pixels are its inverting edge over the field's grey dither (index 245 becomes 10), which a real machine would show too. Headless pointing now finds the arrow in the frame. ppc-g4.md, "2026-12-11 (later)". |
| M08 step 3 / M09: Desktop (CRT) monitor | 2026-12-11 | **Pass** | Cold boot (no `-x`) with the 1024x768 CRT EDID, headless. Displays names the monitor "Anubus CRT" and offers 640x480 to 1024x768, nothing larger even with "recommended" unticked. Switched 800x600 thousands, then 1024x768 thousands, 1024x768 millions and 832x624 millions: each mode drew correctly, the pointer moved, and every vertical blank was acknowledged. Fault found and fixed: `Sawtooth::load_state` put the default 1600x1200 monitor back. Open: the system starts a new CRT at 800x600, 95 Hz, which its EDID does not declare (ppc-g4.md, "2026-12-11 (evening)"). The desktop window was not looked at in this step; a live run in the app later showed the CRT there at 1280x1024 (row below). |
| M08 step 4: Shut Down | 2026-12-11 | **Pass** | Apple menu > Shut Down... > Return: the PMU got its power-off (`'MATT'`) about 1,000 M instructions later, with no restart. The volume header's "unmounted cleanly" bit was set and its inconsistent bit clear. The cold start from that disk and its NVRAM went straight back to the Finder at 1024x768 in millions, with no repair. It also works with the Internet Setup dialog open. The model keeps executing after the power-off; the desktop app stops at it. The Finder boot test now ends with Shut Down and checks both, with the shut-down's writes read back and compared (90 writes, none mismatched). ppc-g4.md, "2026-12-11 (night)". |
| M08 step 5: Setup Assistant, network pages not skipped | 2026-12-11 | **Pass** | From a scratch copy of the pre-setup disk, with the Ethernet attached but not connected (nothing left the host). Pages done: registration filled in (the form insists on the State and a valid phone number), the questions, the account, Get Internet Ready, How Do You Connect (Ethernet; the modem and AirPort greyed), the manual TCP/IP page and its pop-up, .Mac later. Sending the registration failed cleanly (Register Later). Then Mail, time zone, date and Done, to the Finder, with no "Internet Setup" prompt afterwards. No refused packets, faults or stalls in 20 runs. No test added (nothing found; the walk would double the Finder test's time). ppc-g4.md, "2026-12-11 (late night)". |
| M08 step 6: save, load and reset | 2026-12-11 | **Pass, after a fix** | Headless, from the Finder after setup, format `G4SAWTH4`. A state saved straight after a load is byte-for-byte the one loaded: Rage 128, OpenPIC, ATA and DBDMA, GMAC, PMU, NVRAM. A Reset after a load restarts to the Finder, logged in, menus working, no refused packets. Fault found and fixed: a load switched off the ATA write checks (`ANUBUS_VERIFY_WRITES`) and dropped their record; test `a_state_load_keeps_the_write_checks_and_brings_the_states_nvram`. After the fix, every write was read back with no mismatch. A state loaded over the sparse disk after the guest wrote to it (a folder made, then the state loaded and another made) left the volume consistent and cleanly unmounted. That is one case, not a guarantee: the desktop does not save a sparse disk with a state. The app's own window was not used. ppc-g4.md, "2026-12-11 (small hours)". |
| M08, a live run in the app | 2026-12-11 | **Pass (reported)** | In `mac-desktop`'s window, a local profile and disks. "Anubus CRT" at 1280x1024, about 60 to 63 fps. Built-in Ethernet (`00:05:02:09:08:07`) got a NAT DHCP lease (`10.0.2.15`, mask `255.255.255.0`, router `10.0.2.2`). DNS confirmed (Terminal's `ping google.com` resolved; the echoes went unanswered, which is expected because the NAT answers ICMP only for itself). Gateway ping answered (3 of 3, about 5 ms); `curl -I http://example.com` got the server's response (TCP end to end). IE 5.2 shows no sites because they redirect to HTTPS, which it cannot speak. Several ATA volumes and the CD at once: StuffIt Expander expanded `Q3A.toast_.sit` cleanly on a second volume, "Games". No floppy drive, correctly (Removable Media shows only the CD-ROM). Settles the CRT in the app's window (step 3) and a real DHCP lease (step 5). ppc-g4.md, "2026-12-11: a live run in the app". |
| M01: SE, System 6.0.3 from floppy | 2026-12-11 | **Pass, after two fixes** | Headless through the app's builder (the profile, its floppy copied): `mac-desktop` `matrix_tests::m01_se_system_6_0_3_floppy_finder_eject_initialize_restart_and_shut_down`. Startup chime, then the Finder with 4 MB in about 2,000 frames. The disk's window opened and dragged by its title; the Apple and Special menus. Command-E ejected the disk (its icon stays dimmed, as System 6 does). A blank 800K floppy brought "Do you want to initialize it?"; Two-Sided, Erase, OK. Restart (which ejects the floppy; the question-mark disk until it goes back in) came back to the Finder. Shut Down showed "You may now switch off your Macintosh safely". Faults found and fixed: the initialised disk got a 400K MFS volume, because the emulator wrote a size over the driver's `twoSideFmt` (now HFS); and the restart was not counted, because the memory test's pattern passes through `Ticks` (this also hid restart loops). compact-macs.md, "2026-12-11". The app's own window was not used. Boot tests: `boot_se`, `boot_floppy`, all of `mac-classic`. |
| M02: Classic, System 6.0.8 from floppy | 2026-12-11 | **Pass, except step 3 (blocked)** | Headless through the app (`App`, so F5 and F9 are the app's keys), the profile's 1.44 MB floppy copied: `mac-desktop` `matrix_tests::m02_classic_system_6_0_8_floppy_control_panel_quick_state_and_shut_down`. Startup chime; the Finder with 4 MB in about 2,070 frames. Apple menu > Control Panel: the General panel's desktop pattern stepped from grey to black and set; the System saved it to the floppy (17 sectors written). F5, the disk's window opened, F9: the screen exactly as saved, and the loaded Mac went on (Special menu). Shut Down: the floppy ejected, then "You may now switch off your Macintosh safely". **Step 3 (printing to the virtual LaserWriter) blocked by the fixtures, not the emulator:** the 6.0.8 floppy (volume "System Startup") has no printer driver, and the only LaserWriter driver in `disks/` is LaserWriter 8 (on `Quadra_2047MB_ID1.hda`), which needs System 7. Needed: a System 6 LaserWriter driver (System 6's Printing disk); the virtual LaserWriter is still untested against a real driver (desktop-app.md). No emulator fault found. Boot tests: `boot_floppy` (40), `screen_buffer` (2). The app's own window was not used. |
| M03: Classic, System 7.0.1 on SCSI | 2026-12-11 | **Pass, after a fix** | Headless through the app (`App`), both disks copied: `mac-desktop` `matrix_tests::m03_classic_system_7_0_1_scsi_copy_restart_about_and_shut_down`. **The profile starts from the wrong disk by itself:** with nothing chosen in PRAM, the Classic ROM starts from the SCSI disk with the highest ID, here the 20 MB disk's Disk Tools System (swapping the disks confirmed it; this is the real ROM's choice, not a fault). The test chooses ID 0 in PRAM, as the Startup Disk control panel would (neither disk has one), and the Finder came in about 1,970 frames with both disks. The System Folder dragged onto the 20 MB disk: 11 items, 1.3 MB, about 40 s of guest time; every data fork identical, every resource fork identical except bytes 16 to 127, where the Finder writes its own record of the file's name, type, creator and flags as it copies. About This Macintosh: Total Memory 4,096K, System Software 7.0.1, but the model reads "Macintosh SE" (open, below). Restart: back to the Finder with both disks, the copy unchanged. Shut Down: "It is now safe to switch off your Macintosh." The app wrote the disks back and the copy is in the 20 MB disk's file. **Fault found and fixed:** after a Restart the 20 MB disk was missing from the desktop. The ROM leaves SCSI volumes without a System it boots from unmounted, the emulator mounts them two seconds after the Finder starts, and that was done once per machine; now again after each restart (`Mac68k::watch_restarts`; test `a_restart_mounts_the_scsi_volumes_again`). **Open:** "Macintosh SE" in About This Macintosh, perhaps because the ROM file is a 256 KB dump (rom_db: "256 KB dump") and the System identifies the Classic from its missing half; not verified. The IIci and Quadra 700 mount their SCSI volumes once per machine in the same way and have no restart watch, so a second SCSI disk there would also vanish after a Restart (for M04 and M05). compact-macs.md, "2026-12-11: the test matrix's M03". Boot tests: all of `mac-classic`, `scsi_probe` included. The app's own window was not used. |
| M04: IIci, System 7.0.1, two screens | 2026-12-11 | **Pass after fixes, except steps 2 and 3 (partial and blocked)** | Headless through the app (`App`) on copies, with the profile's gaps overridden (see M04's "As run"): `mac-desktop` `matrix_tests::m04_iici_system_7_0_1_two_screens_monitors_floppy_restart_and_shut_down`. **1.** Chime, then the Finder from ID 0 in about 1,170 frames with both SCSI disks and two screens: the RBV's 640x480 (main) and the Anubus card in slot C. **2.** Monitors 4.3: 256 colours on the RBV, thousands on the card. Menu bar dragged onto the card. Restart: back to the Finder (664 frames) with both disks, both depths kept and the card placed to the right (640 to 1280). **Not kept:** the menu bar stays on the RBV and the card is left inactive, out of the desktop (`gdFlags` `$2101`). Monitors 4.3 recorded the card as 512x384, its first video sResource (nubus-video.md, "2026-12-11: M04"; open, fix options there). **3.** Blocked by that. **4.** The Network Access floppy mounted in the internal drive. Dragged onto the 20 MB disk, the Finder copied it to SCSI ID 1, and every file compared fork by fork (resource bytes 16-127 aside, as in M03), in the running Mac and in the disk's file after the app wrote it back. **5.** Chooser > AppleTalk Active > LaserWriter 8 lists "Virtual LaserWriter" (LocalTalk frames both ways): the first real driver to find it. A second app instance was not used. **6.** Shut Down: "It is now safe to switch off your Macintosh" (no soft power on the IIci; the model runs on behind it). **Faults found and fixed:** the IIci's chime was silent (the ASC claimed to be the Enhanced ASC; with that fixed, three wavetable faults left a DC level, not a tone), and the 20 MB disk vanished after a Restart (the M03 fault, here in `MacIIci`). Both are in mac-iici.md, "The test matrix's M04". **Added:** the profile setting `startup_scsi_id` (desktop-app.md); M03's test now uses it. Boot tests: all of `mac-classic` (`boot_iici`, `boot_quadra700` with its EASC chime included), all of `mac-desktop`. The app's own window was not used. |
| M05: Quadra 700, System 7.5.3, 32-bit addressing | 2026-12-11 | **Pass, after two fixes** | Headless through the app (`App`) on copies (see M05's "As run"): `mac-desktop` `matrix_tests::m05_quadra_700_system_7_5_3_32_bit_monitors_scsi_restart_and_shut_down`. Chime (EASC). The Finder from ID 1 ("Untitled") with the 20 MB disk, in about 1,850 frames. **2.** The Memory control panel's own radio button: 32-bit addressing on ("will be on after restart"). Disk Tools dragged from the 20 MB disk (ID 0) onto the start-up disk (ID 1, sparse): 5 files, every fork identical (resource bytes 16-127 aside), in the machine and in the sparse file after the app wrote it. Special > Restart: 659 frames, both disks, `MMU32Bit` set, `BufPtr` above 64 MB. About This Macintosh: Total Memory 69,632K, Largest Unused Block 67,342K. **3.** Monitors: 256 colours (8 bits), then millions (32); there is no thousands on this DAFB, as on the real machine. **4.** The Monitors window dragged by its title. The fast path is on and took nothing (the DAFB is not its screen). **5.** Restart: millions, 32-bit addressing and both disks kept. Shut Down: "It is now safe to switch off your Macintosh." **Faults found and fixed:** (1) the 20 MB disk was gone after a Restart: the mount was once per machine, the M03 and M04 fault (`Quadra700`, `QuadraBus::resets`). (2) The start-up SCSI ID did not hold on a blank PRAM: the Quadra's ROM reads the record before it checks its `NuMc` signature, then writes its defaults (ID 0's record among them) and reads again. The record is now put in at each read of `$78` until one is made with the PRAM signed (`rtc::PRAM_SIGNATURES`). **Open:** About This Macintosh names the machine "Macintosh", though `BoxFlag` is `$10`, the Quadra 700's (as M03's Classic was named "Macintosh SE"). quadra-700.md, "2026-12-11: M05". Boot tests: all of `mac-classic`, all of `mac-desktop`. The app's own window was not used. |
| M06: Beige G3, Mac OS 9.2.2 | 2026-12-11 | **Pass, after a fix** | Headless through the app (`App`, the profile's builder: DDC monitor, NAT) on a copy of the sparse disk: `mac-desktop` `matrix_tests::m06_beige_g3_mac_os_9_2_2_monitors_chime_web_page_restart_and_shut_down`. **3.** The chime: a loud tone fading over about 2.4 s (344 samples at full scale, in its loudest part; not traced). **1.** The Finder at the DDC monitor's 1024x768 in thousands, about 2,300 frames. **2.** Monitors ("Emulated DDC"): 256 colours (8 bpp), 800x600, then millions (32 bpp; Millions is offered only below 1024x768). **4.** Internet Explorer: DHCP lease, then `http://10.0.2.2:<port>/` from a server on the host ("Hello from the host" shown), with the NAT limited to the host. **5.** Special > Restart: the same desktop at 800x600 in millions, no Disk First Aid notice, in 84 + 2,139 frames. Special > Shut Down: Cuda's power-off 80 frames later. **Fault found and fixed:** the desktop took the G3's Finder to be up when the pointer came on, which Mac OS 9.2.2 does with its "Welcome to Mac OS" screen, about 2,000 frames early. `G3Machine::finder_running` now also needs the menu bar, as the G4's does. This matters to the app's restart-loop guard and to the Desktop scale's choice of size. Boot tests: all of `mac-desktop`; `ppc-g3`'s own were not changed. The app's own window was not used. |
| M07: G4 Sawtooth, Mac OS 9.2.2 | 2026-12-11 | **Pass** | Headless through the app (`App`, the profile's builder: 7400 at 450 MHz, 256 MB, Rage 128, NAT) on a copy of the sparse disk: `mac-desktop` `matrix_tests::m07_g4_mac_os_9_2_2_monitors_restart_web_page_and_state`. **1.** The Finder in about 3,570 frames, at the disk's own 1280x1024 in millions. **2.** Monitors ("Emulated DDC"): thousands (15 bpp), 256 colours (8), millions (32), then 1024x768, each read back from the CRTC. **3.** Special > Restart: the same desktop at 1024x768 in millions, with no Disk First Aid notice, in 94 + 3,574 frames. **4.** Internet Explorer: DHCP lease, then a page from a server on the host (NAT host only; the step is shared with M06, `web_page`). **5.** File > Save State's code (`App::write_state`, to a temporary file): 286 MB. The app and its machine dropped ("quit"), the profile built again, the state loaded (`read_state`): the picture is the saved one pixel for pixel, the mode 1024x768 in millions, and the Finder runs on. No fault found. Note: the disk copy has 104 K free (the fixture is nearly full). Boot tests: all of `mac-desktop`, `ppc-g4`'s `mac_os_hd` and `two_gigabytes`. The app's own window was not used. |
| M10 steps 1-4: G4 Sawtooth on the Radeon 7500, Mac OS X 10.2 and Mac OS 9.2.2 | 2026-12-12 | **Pass, after four fixes** | Headless (`of_prompt`, `RAGE=5157`) on scratch copies of both disks. **Mac OS X** (512 MB): window shadows, the genie into the Dock (in millions and thousands), menus and the translucent Dock draw correctly; Displays switched 1600x1200, 1280x960, 1024x768 and millions to thousands. 10.2 has no command-line `system_profiler` and its Apple System Profiler shows no Quartz Extreme line; the I/O Registry has the `IOAccelerator` (`ATIRadeonGLDriver`) and `IOAGPCommandValue` `0x07000302`, and `dmesg` no accelerator error. **Mac OS 9.2.2** (256 MB): Monitors switched millions, thousands, 256 colours, 1600x1200 and 1024x768; QuickDraw 3D models in SimpleText draw through ATI's RAVE engine on the 3D engine, turned with the depth test. **Faults found and fixed:** (1) window shadows broke every 256 texels: the 2D engine rounded `SRC_OFFSET`/`DST_OFFSET` to 1 KB; (2) one-pixel filler columns under Mac OS 9: the Radeon's scissor is exclusive at the bottom right; (3) RAVE drew nothing: `3D_CLEAR_ZMASK` now clears the depth buffer to `RB3D_DEPTHCLEARVALUE`; (4) RAVE's colours had red and blue swapped: float vertex colours follow the colour-order bit. ppc-g4.md, "2026-12-12". **Open:** a magenta column left once after 256 colours to millions under Mac OS 9; the app's own window was not used. (OpenGL, QuickTime and step 6: the next row.) Boot tests: `ppc-g4` `mac_os_x`, `mac_os_hd`, `mac_os`; all of `mac-desktop`. |
| M10 step 6, and Mac OS 9.2.2's OpenGL and QuickTime on the Radeon 7500 | 2026-12-12 | **Pass, after four fixes** | Headless (`of_prompt`, `RAGE=5157`) on scratch copies. **Step 6:** a state saved on the Aqua desktop with Quartz Extreme on, loaded into a new machine and again inside the same run; afterwards the genie, menus, a new window with its shadow and the pointer drew correctly, with no skipped or refused packet and no stall. **Mac OS 9.2.2** (512 MB): the disk has no OpenGL program, so Quake III Arena 1.30's folder (from its CD) was put on a second disk (`HD2FOLDER`). It switches to 640x480 in thousands, plays its films as textures and loads `q3dm1`: the level, the sky, the weapon and the HUD draw through ATI's OpenGL renderer on the TCL unit (about 1.4 million triangles in a short run, none skipped). QuickTime Player plays its Sample Movie through ATI's video driver, a 4:2:2 YUV texture drawn by the 3D engine. **Faults found and fixed:** (1) `WAIT_FOR_IDLE` (type-3 `0x26`) was refused: now taken; (2) texture format 5, ARGB4444 (Quake's 16-bit textures, the HUD), was not read; (3) triangles reaching behind the eye were not clipped: drawn inverted across the screen with depths below 0, they hid the whole level; now cut at the near and far planes; (4) texture formats 10 and 11, 4:2:2 YUV (QuickTime's frames), were not read. ppc-g4.md, "2026-12-12 (later)". **Open:** Quake's mouse input headless (the view was not turned), long play, other games, the app's own window. Tests: `cargo test --workspace`; `ppc-g4` `mac_os_x`, `mac_os`, `mac_os_hd`. |
| M11: Macintosh 512K, System 1.1 from floppies | 2026-12-11 | **Pass (a new model; two SCC faults fixed)** | Headless through the app (`App`'s builder; both floppies copied, though the app never writes a MacBinary image back): `mac-desktop` `matrix_tests::m11_mac_512k_system_1_1_two_floppies_macwrite_eject_state_and_restart`. **1.** Boot beep (peak 14,043). The Finder at frame 153 with `MemTop` 512 KB, "System Disk" in drive 1 and "Write" in drive 2. **2.** The Write window by double-click. Sample Memo (July 16, 1984) opened MacWrite. "Hi " typed through the keyboard's own protocol, Shift included. File > Quit, "Save changes before quitting?" No, back to the Finder. **3.** Command-E ejected Write (a Control eject of drive 2; the System Disk stayed in), and Paint mounted in its place. Found on the way: after MacWrite, the Finder runs from Write's System (System 1.x switches to the launched application's disk), so Write is the first disk on the desktop; this is the old System's behaviour. **4.** A state (1,357 KB) saved, the window opened, the state loaded: the saved picture, and the Finder runs on. **5.** Reset: the Finder again in 153 frames with System Disk and Paint. `mac-classic` `boot_mac128k` (six tests) adds: the mouse both ways by quadrature counts; the 128K to the Finder; MacWrite typing and quitting; MacPaint drawing; two drives; the Guided Tour to RealFinder (Finder 1.0). **Faults found and fixed:** the SCC's RR2 status codes for channel A were swapped (transmit and external/status), and its WR9 channel resets were swapped, so channel B's set-up was wiped (all 68k Macs; compact-macs.md, "the Macintosh 128K and 512K"). Boot tests after the fixes: all of `mac-classic`, all of `mac-desktop`. The app's own window was not used. |
| M12: Plus | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_macplus`: 6.0.3 from floppy on the v1, v2 and v3 ROMs, 7.0.1 from SCSI with keys, mouse and a floppy. Checklist steps beyond the tests, and the app's own window, were not run. |
| M13: SE/30 | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_se30`: 7.0.1 from SCSI, System 6 from floppy, 32 and 128 MB. 7.5.3 in 32-bit mode not run. Checklist steps beyond the tests, and the app's own window, were not run. |
| M14: IIx and IIcx | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_se30`: the Finder on the Anubus NuBus card on both. Checklist steps beyond the tests, and the app's own window, were not run. |
| M15: IIsi | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_iisi`, and the default profile through the app's builder: 7.0.1 and 7.5.3, Egret, floppies, Restart, Shut Down, the chime, a state. Checklist steps beyond the tests, and the app's own window, were not run. |
| M16: Classic II | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_classic2`: 7.0.1, every memory size, a floppy, a state, Shut Down, chime and beeps. Checklist steps beyond the tests, and the app's own window, were not run. |
| M17: LC II | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_lcii`: 7.0.1 at 640x480 and 512x384, 7.5.3 in colour, every memory size, a floppy, a state, the chime. The LC's ROM (`350EACF0`) does not start on this board. Checklist steps beyond the tests, and the app's own window, were not run. |
| M18: LC III | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_lciii`, and the profile through the app: 7.5.3 on four monitors, thousands in Monitors, memory, chime, a floppy, Shut Down's message. Checklist steps beyond the tests, and the app's own window, were not run. |
| M19: Quadra 900 | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_quadra900`, and the default profile through the app: 7.0.1, 7.5.3 (state, Restart, Shut Down through Egret), Mac OS 8.1. Checklist steps beyond the tests, and the app's own window, were not run. |
| M20: Quadra 950 | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_quadra950`, and the default profile through the app: 7.0.1 as a Quadra 950, 7.5.3 and its state. Checklist steps beyond the tests, and the app's own window, were not run. |
| M21: Quadra 650 and 800 | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_quadra800`, and the presets through the app: 7.5.3, 7.5 and 7.6 floppies, Mac OS 8.1, 136 MB in 32-bit mode, a state, the Sonic driver's calls. Both ROM revisions. Checklist steps beyond the tests, and the app's own window, were not run. |
| M22: Centris 650, Centris 610, Quadra 610 | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_quadra800`: 7.5.3 and Mac OS 8.1 on each, the board IDs, no FPU on the Centris 610. Checklist steps beyond the tests, and the app's own window, were not run. |
| M23: LC 580 | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `boot_lc580`, and the profile through the app: 7.5.3 from SCSI, the Performa CD, the internal ATA disk formatted and restored, soft power. No floppy, no chime. Checklist steps beyond the tests, and the app's own window, were not run. |
| M24: Blue and White G3 | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `blue_white`, and the profile through the app: Open Firmware 3.1.1, Mac OS 9.2.2 from both ATA controllers, the Rage 128's modes, Burgundy sound, QuickDraw 3D; Mac OS X 10.2 to its window server only. Checklist steps beyond the tests, and the app's own window, were not run. |
| M25: Power Mac G4 (PCI Graphics) | 2026-12-16 | **Pass (boot tests)** | Strict fixture run of 2026-12-16 (headless, release). `blue_white`, and the profile through the app: Open Firmware names it `PowerMac1,2`, Mac OS 9.2.2 to the Finder. Checklist steps beyond the tests, and the app's own window, were not run. |
| M26: SE FDHD | 2026-12-16 | **Pass, after three fixes** | Headless through the app's builder (`mac-desktop` `matrix_tests::m26_se_fdhd_two_superdrives_800k_eject_initialize_state_and_shut_down`, release). The Finder came up at frame 3362. The 800K format took 2,860 frames and the 1.44 MB one 5,420. Fixes: (1) a SWIM model replaced the `.Sony` hooks; (2) the drives are numbered 1 and 2, so the ROM no longer takes the external drive for an HD20; (3) after an 800K format writes a track, the track is turned so the first sector written comes round first, which System 6's format check requires (compact-macs.md). The `boot_floppy` `se_fdhd_*` tests pass: start-up from either drive, 800K and 1.44 MB in the external drive, hot plug, writes, 1, 2, 2.5 and 4 MB. Not run: the app's own window, System 7, SCSI. |
| M27: System 7.5.3 installed on the Power Macintosh 7100 | 2026-12-23 | **Pass (a run, not a kept test)** | All six steps. The blank disk mounts beside the CD; Installer 4.0.3, Easy Install, "Installation was successful" after 20 to 23 billion instructions and 72,344 blocks written; Shut Down's message; the disk starts the machine twice (Finder at 0.95 billion instructions each time, `DSErrCode` 0). No "-127", no other dialog. |
| M27: System 7.5.3 installed on the Power Macintosh 8100 | 2026-12-23 | **Pass (a run, not a kept test)** | All six steps, on the internal bus: 72,366 blocks written; the disk starts the machine twice (Finder at 1.15 and 1.10 billion). `DSErrCode` at the first start was read only after its shut-down. |
| M27: System 7.5.3 installed on the Power Macintosh 8500 | 2026-12-23 | **Pass, after one fix** | `ppc-tnt` `install`. Step 2 failed at first: the blank disk never mounted beside the CD, nor did any second disk on this machine, because `mac_core::hda` left Apple's mark out of the driver partition's map entry; fixed in the image writer (docs/storage-and-hfs.md). Then all six steps: 89,125 blocks written in 17.4 billion instructions, Cuda's power-off, two starts from the disk under the DR emulator (`DSErrCode` 0). |
| M27: Mac OS 9.2.2 installed on the Blue and White G3 | 2026-12-23 | **Pass, after one fix** | `ppc-g3` `install_yosemite`. Step 3 failed at first: Mac OS Install stayed at "Updating Apple hard disk drivers" for good, because the board's 10 MHz time base made Mac OS 9's time run 5.4 times slow; the time base is 14 MHz now (docs/ppc-g3.md). Then all six steps: Drive Setup writes 17,838 blocks, Mac OS Install 670,630 and "The installation process has finished"; the first start shows the Mac OS Setup Assistant (quit, not filled in), the second the Finder; 600 frames are 570 to 630 ticks at each start. |
| M27: Mac OS 9.2.2 installed on the Power Mac G4 (PCI Graphics) | 2026-12-23 | **Pass** | `ppc-g3` `install_yosemite`, with the same fix: all six steps, 670,613 blocks installed. |
| M27: other systems on the Blue and White G3 and the G4 (PCI Graphics) | 2026-12-23, 2026-12-24 | **Pass / refused / not run** | **Mac OS 9.0.4 CD, Blue and White:** pass with the Anubus Virtual Display (`blue_white`, a kept test); with the Rage 128 there is no picture, because the card's ROM dump is cut short in the middle of its driver. **Mac OS 9.0.4 CD, G4 (PCI Graphics):** refused by Open Firmware (the CD's `Mac OS ROM` does not list `PowerMac1,2`), as a real one would be. **Mac OS X 10.2, both machines:** pass, after three fixes (docs/ppc-g3.md, the last section): Disk Utility, both CDs, the restart between them and the Setup Assistant's first page on the new disk; from a disk installed on the Sawtooth, the whole Setup Assistant to the Finder. Runs, not kept tests (since 2026-12-26 `mac_os_x` keeps the Installer's first part). **Mac OS 8.6:** not run, no bootable CD in the collection. |
| M28: Power Macintosh 6100/60 | 2026-12-23 | **Pass (boot tests), after three fixes** | Strict fixture run of 2026-12-23 (headless, release). `rom_start` and the default profile through the app: all six steps. Fixes: (1) the board's ID read `3010`, which the ROM does not know (it stopped after the chime); (2) its SIMM bank is at `0x08000000`, not in the 7100's windows (it had 8 MB whatever was fitted); (3) the 601's decrementer counts nanoseconds and the real-time clock's divider is rounded up, so the ROM's clock measurement gives each board its own `BoxFlag` (55, 55 and 60 before on the 6100, 7100 and 8100). The 8, 10, 16, 24, 40, 72, 136 and 264 MB sizes each reached the Finder in the runner. System 7.5.3 installed from its CD onto a blank disk (Easy Install, 40 MB, a throwaway headless run, not a kept test), and the disk then started the machine twice. The app's own window was not tried. |
