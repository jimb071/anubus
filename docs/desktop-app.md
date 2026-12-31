# Anubus: the desktop application (`mac-desktop`) and the web frontend

Menus, the F12 hardware panel, profiles and presets, validation, OS compatibility checks, rendering, and how each machine is built. Much of the UI is covered by logic tests only and has not been looked at in a window; each section says what was not verified.

Source layout: `main.rs` (the `App` struct, building and installing a machine, dialogs, `main`), with `App`'s other methods by subject since 2026-12-18: `event_loop.rs` (the winit `ApplicationHandler`), `app_state.rs` (the app's keys, save states, cold restarts, live changes), `app_media.rs` (floppies, disks, host folders, write-back), `app_explorer.rs` (the Disk Explorer's side), `app_io.rs` (serial links, printing, the debug probe), `app_window.rs` (menus, window mode and scale), `app_windows.rs` (the F12 and second-screen windows), `app_profile.rs` (saving and loading the configuration); `pacing.rs` (`Pace`, `Timing`), `input.rs` (`HostKey`, `host_key`, the ADB key map, which events the app's windows take), the window-sizing helpers in `viewport.rs` and the host-time helpers in `clock.rs`; `cli.rs` (flags), `builder.rs` (machines from profiles, tracked media, drop routing, `live_edits`), `actions.rs` (input handlers and the `menu::Action` dispatch), `draw.rs` (presentation), `tests.rs` (a list of modules, one file each in `tests/`). Where a section below says a function is in `main.rs`, look in those. A saved state that cannot be loaded says why (`mac_core::state::strip_magic`: saved by another version of the emulator, with both format numbers, or a state of another machine).

Changed since these notes were written (2026-12-02): attaching a drive from the menus before the first start no longer boots the Mac; the panel footer has Reset, Reboot and Quit on the left and Start (OK once running), Apply and Cancel on the right (2026-12-06, WinUAE's layout; Save moved to the Configurations page); the Drives page has a "Share a host folder with the Mac" check box; the 68k machines always have a CD-ROM drive at SCSI ID 3; the panel's Apply inserts and ejects floppies and, where the disc can be changed live (`App::cd_live`: the Power Macs' ATAPI drive, a 68k drive the guest's CD-ROM driver watches), CD-ROMs without a restart (`live_edits`, tested), and anything else asks about restarting; on the chooser, Start with nothing edited starts the Mac (the old Apply & Reboot closed the panel without starting).

## The application

Desktop app: with no flags it opens idle on the F12 panel's Configurations page (title "choose a configuration to start"): "Start" boots the configuration shown (the last-used one, or any saved one whose ROM exists), a saved profile's Start button boots that one, Apply & Reboot boots the edited draft; `--last` boots the last-used profile at once as before (`Cli::chooser`, `App::choosing`, `machine.start`). It lists the profiles in `configs/` (seeded with `se-6.0.3`, `classic-6.0.8`, `classic-7.0.1`, a default profile per runnable model and one per runnable preset: "Default configurations and the ROM scan's auto-fill (2026-12-11)" below; `configs/.last` is git-ignored) and everything is driven from the menus (Machine presets / Edit Current Configuration / resets, Floppy Drive 1 & 2 insert/blank/eject, SCSI Hard Disk Primary (ID 0) / Secondary (ID 1): mount, create blank formatted 20/40/80/250 MB or unformatted, eject; profile `scsi_hd`, `scsi_hd2`, `[scsi_extra]` for IDs 2-6, View speed and scale, File load/save configuration). Flags override the loaded profile; `--profile NAME|PATH` picks one, `--no-profile` starts from built-in defaults. Click the screen to capture the mouse (raw deltas, cursor hidden and locked; the ADB mouse is re-armed on capture and release); Middle-click, Right Ctrl, Ctrl+Alt or losing focus releases (on the Power Mac G4 the middle button is the Mac's: Right Ctrl, Ctrl+Alt or leaving the window release there; see the last section). Left Alt and the Windows key are Command, Right Alt is Option (Machine > Edit Current Configuration > "Alt = Command" turns this off: both Alts are then Option). On Windows, while the mouse is captured a window subclass (`winkeys.rs`) swallows `SC_KEYMENU`/`SC_TASKLIST`/`WM_SYSCHAR`, so tapping Alt or the Windows key neither opens the menu bar or Start menu nor freezes the emulator; capture is only released by Middle-click, Right Ctrl, Ctrl+Alt or focus loss. The guest clock starts at the host time and is kept with it at every speed (see "The guest clock and the host's" at the end), and the 256-byte PRAM persists per model in `pram/pram-<model>.bin` (git-ignored; files older builds kept in `configs/` are moved to `pram/` on first start, and the older shared `pram.bin` is still read and migrated). Machine > Edit Current Configuration > Mouse Sensitivity (0.25x-1.0x, default 0.5x, profile `mouse_sensitivity`) scales raw mouse motion; View > Show Status Bar (profile `status_bar`) toggles the strip under the screen (fps/speed, load, FD1/FD2/SCSI sector counters, NET/SER). While captured on Windows a low-level keyboard hook swallows the Windows keys (they act as Command). Save dialogs append `.dsk`/`.hda`/`.toml` to a name typed without an extension. Floppy menus: Insert Floppy Image swaps (the current disk is ejected first; an eject the guest cannot serve is forced after 1.5 s). It also takes a StuffIt or BinHex archive (`.sit`, `.hqx`, `.sea`, MacBinary `.bin`), which is expanded on the host into a floppy image first; the Disk Explorer expands an archive found on a disk (both in [storage-and-hfs.md](storage-and-hfs.md), "StuffIt and BinHex archives expanded on the host"). The Disk Explorer (2026-12-06) shows the volume with the disk manager's file list (`mac_disk_manager::browser`: sortable Name/Size/Type/Creator/Modified columns, breadcrumbs, double-click into folders) and exports the selection, or everything, as MacBinary II/III, BinHex, AppleDouble or the data fork (`mac_files::transfer::export`); it only reads (the Mac may be using the disk), and editing is the standalone disk manager's job (storage-and-hfs.md, "The disk manager, stage 3"). Machine > Edit Current Configuration > Printer Capture saves what the Mac prints to a serial port (ImageWriter stream) under `prints/` (git-ignored) as `.imagewriter` plus one PNG per page after 2 s of silence (Machine > Finish Print Job Now, Open Prints Folder); LocalTalk Network bridges the printer port's LocalTalk to other instances over UDP on 127.0.0.1 (first free port of `localtalk_port`..+7, default 9500; start two instances with LocalTalk on and the second gets a different node id); the strip shows PRN and NET. Machine > Edit Current Configuration > Virtual LaserWriter (profile `laserwriter`, default on) puts a LocalTalk LaserWriter (NBP, ATP, PAP; `mac-devices/src/laserwriter.rs`) on the Mac's printer-port cable: PostScript jobs land in `prints/` as `.ps` + `.txt` summary (+ `.pdf` with Ghostscript on the PATH); untested against a real driver. File > Save State... / Load State... and F5 / F9 (mouse not captured) save and restore the whole machine under `states/` (git-ignored; includes RAM and disk images; `Mac68k::save_state/load_state`). Emulation stops with a dialog on a processor fault or after 3 restarts before the Finder (`Mac68k::restarts`, `Mac68k::fault`); Hard Cold Reboot starts again. The SCSI Hard Disk menu has all seven IDs; the floppy menus can create unformatted floppies, which the Finder offers to initialize (the real dialogs run in the guest). Changed raw floppy/HDA images are written back on eject, reboot and quit. RAM is 1/2/4 MB on the SE and Classic; the Plus also takes 2.5 MB (`SeBus::ram_index` repeats its second bank, see the Plus's section at the end). LocalTalk regression: `cargo test --release -p mac-classic --test boot_floppy two_macs` (two Classics on a simulated cable and over real loopback sockets); `cargo run --release -p mac-classic --example lttrace` prints the LLAP frames; `--example drive` (env `FLOPPY`, `ACTIONS` with `down:x,y;mv:x,y;up;c:`/`d:` clicks) scripts any floppy-booted guest. Save-state and LaserWriter tests: `cargo test --release -p mac-classic --test boot_floppy save_state` and `... laserwriter`, `cargo test -p mac-devices laserwriter`. ADB regression: `cargo test --release -p mac-classic --test boot_floppy storm` (200 random mouse+keyboard storms: 50 seeds x SE/Classic x with/without keys; `STORM_SEEDS=a..b` to change the range). In-guest SCSI initialization: `cargo test --release -p mac-classic --test boot_floppy apple_hd` (Apple HD SC Setup from the Disk Tools floppy formats a blank disk; `cargo run --release -p mac-classic --example hdsetup` with `ACTIONS="c:X,Y;d:X,Y;w:N;s:name"` scripts the guest). Headless floppy hot-plug (add `INIT=1` with an all-zero `D2` to click through the Initialize dialogs): `cargo run --release -p mac-classic --example hotplug`.

## Command-line flags

Desktop flags: `--model se|classic` (default `se`; picks `roms/MacSE_B2E362A8.rom` or `roms/MacClassic_A49F9914.rom`, `--rom` overrides), `--disk PATH` (floppy: raw or Disk Copy 4.2; an SE refuses 1.44 MB), `--hda PATH` (partitioned SCSI image at ID 0; `--hd` is an alias), `--disk2 PATH` (external floppy, inserted once the Finder runs; SE reads 800K only), `--hda2 PATH` (SCSI ID 1) and `--scsi ID=PATH` (any ID 0-6): bare `.hfv` images are wrapped in memory with `--scsi-driver` (default `disks/apple_scsi_driver.bin`), non-boot volumes are mounted by `Mac68k::mount_scsi_volumes`, and changed raw images are written back on eject/reboot/quit,  `--ram-kb N`, `--speed N` (0 = unthrottled), `--profile`, `--no-profile`, `--no-fast-boot`, `--skip-chime`. Examples: `cargo run --release -p mac-desktop -- --model classic --disk disks/System_7.0.1_Disk_Tools.img` and `... --model classic --hda disks/System_7.0.1.hda --hda2 disks/Startup_7.0.1.hfv` (the ROM boots the first disk with a System; avoid two bootable disks). `mkhda --blank-mb N [--unformatted]` makes a blank HDA (formatted HFS by default).

## In-window UI

In-window UI (no muda, no GTK): the menu bar (File, Machine, Floppy Drive 1/2, SCSI Hard Disk, View) and the F12 / Machine > Hardware Properties panel (tabs Quickstart with a live rom_db badge and CRC32, Configurations, CPU/ROM/RAM with the ROM folder table, Display, Drives, Expansion Slots, Sound/Network/Input) are egui (`ui.rs`, `panel.rs`; egui/egui-winit pinned to 0.36.2 because 0.37's default fonts crate is unpublished), rasterised in software into the softbuffer pixels, with a 24 px bar above the picture. Menu items are the same string ids as before (`menu::parse`). The panel edits a draft profile; Apply & Reboot goes through `reconfigure`. `UI_SHOT=<dir> cargo test -p mac-desktop ui::` writes `menubar.ppm` / `panel.ppm` renders. rfd uses the XDG portal on Linux (no GTK; checked with `cargo tree --target x86_64-unknown-linux-gnu`, but nothing was compiled or run on Linux); the Windows-key hook stays under `#[cfg(windows)]`.

## Input routing, and IIci interrupts

Input routing: egui gets every window event first; a left click starts mouse capture only when it is below the menu bar (physical pixels, scale-factor aware), the F12 panel is closed and egui does not own the pointer (`click_may_capture`, tested). F12 toggles the hardware panel also while the mouse is captured (it releases first). IIci interrupts: the ROM's level 2 handler ANDs RBV registers $03 and $13; $02/$12 are the slot flags/enables (bit 6 = built-in video vertical blank, which runs the cursor VBL task), $03/$13 the main flags/enables (bit 1 = a slot interrupts); enables work like a VIA IER, and the start-up write of $FF to $12 is ignored. Without that the guest's MTemp moved but RawMouse/Mouse never did (cursor stuck). RBV $10 bits 2-0 are the pixel depth. `boot_iici` checks the cursor, the button byte ($172) and 60 Hz Ticks.

## ROM discovery and hardware rules

ROM discovery and hardware rules: `mac_core::rom_db::scan_tree` / `best_for_model_in` walk `roms/` and the profile's `rom_search` folders recursively (depth 6, `.rom`/`.bin`, or any self-consistent 64 KB+ image) and identify ROMs by Apple header checksum and CRC32, never by name; a profile whose `rom` is unset or missing is assigned the best verified ROM for its model automatically (`Profile::rom_path`, `config::rom_status`), and the scan writes the ROM it matched into the default configurations ("Default configurations and the ROM scan's auto-fill (2026-12-11)" below). `validate.rs` holds per-model limits (RAM sizes, FPU, on-board video depth/resolution, NuBus slots) and `validate::check` returns warnings and blockers with the model that would allow the setting ("Requires Macintosh IIci or higher"); the F12 panel shows them above the footer, whose Start, OK and Apply are disabled while a blocker exists, and `panel.apply` refuses blocked drafts. The panel is a fixed-size window clamped to the viewport with scrolling pages and a pinned footer (`the_panel_fits_a_small_window`); `UI_SHOT=<dir> cargo test -p mac-desktop the_panel_fits` writes `small.ppm`.

## ROM registry additions

ROM registry additions: the Power Mac 7300 ROM (960E4BE9) and four New World ROMs (header 3C434852, told apart by size and CRC32: 1.2.0, 1.2.1, 1.4, 1.6) are registered (`rom_db::find_entry(header, crc)`; several revisions may share a header if their CRC32s differ). The IIci's physical NuBus slots are $C, $D and $E (the on-board RBV video takes virtual slot $B; `validate.rs`), and the Slots tab lists only a model's real slots. The ROM table in the CPU, ROM & RAM tab ellipsizes file names so all four columns fit; clicking a row assigns that file. IIci depth rendering is covered by synthetic tests (RBV $10 depth 0-3, VDAC entries for 2-, 4- and 8-bit pixels in `mac2.rs`), not by a guest switching depth.

## wgpu presentation

wgpu presentation (`mac-desktop/src/gpu.rs`, `--renderer auto|gpu|software` or env `MAC_RENDERER`; `auto` tries Vulkan, then any backend wgpu has, and falls back to the softbuffer path when there is no adapter or a present fails; features `vulkan`+`metal` only, because wgpu 25's DX12 backend does not build against this lockfile's `windows` crates): the machine's raw framebuffer (indexed 1/2/4/8 bit, 1-5-5-5, 24-bit, XRGB words; `gpu::Source::{from_color, mono, xrgb}`) is uploaded to a storage buffer as the 64 KB chunks that changed (`Renderer::upload`), a fragment shader decodes it through a 256-entry palette buffer while scaling (nearest at whole-number scales, exactly the software path's sampling; box average when shrinking, bilinear when enlarging by a fraction), and `gpu::picture_rect` (shared with the software path) places it. The egui menu/panel and the status bar remain software-rasterised: `Ui::frame_layers` paints the same triangles over a black and a white layer, `Layers::compose` recovers each pixel's alpha, and only the touched rectangles are uploaded to a premultiplied overlay texture drawn over the picture. Present mode Mailbox, else Immediate, else Fifo (the app paces itself at 60 Hz). The headless tests (`cargo test -p mac-desktop gpu`) render every depth through the shader and compare with `ColorFrame::to_xrgb`, and skip with a message when the host has no adapter. Verified live only as far as "renderer: GPU, AMD Radeon RX 7900 XT (Vulkan)" starting and running; the on-screen overlay was not inspected by eye.

The Power Macs' pictures (2026-12-03): the G3 and G4 wrappers convert the video chip's frame into a `Vec<u32>` of `00RRGGBB` words kept from frame to frame (`Ati::render_xrgb`, `Rage128::render_xrgb`) and hand it out as Xrgb8888 bytes in place (`machine::xrgb_bytes`, a `bytemuck` view; the desktop builds only for little-endian hosts, which a compile-time assertion checks). Before, the G4 allocated two frame-sized buffers and converted pixel by pixel every emulated frame: 1.55 ms a frame at 800x600 in thousands, now 0.36 (see [ppc-g4.md](ppc-g4.md), 2026-12-03), on the thread that also runs the emulation.

## Desktop: drive changes no longer force a cold restart

Every menu change that needs a new machine (mounting or ejecting a SCSI/ATA disk, a CD on a drive the Mac does not watch, model, RAM, ROM) goes through `App::change`. Until 2026-12-06 it asked "Restart Now / At Next Restart / Cancel" and applied a waiting configuration when the guest restarted by itself; that is replaced by the three states below (no question; only Cold Reboot or Start applies what waits).

**Loading a configuration while a Mac runs (2026-12-06).** Load, the Quickstart picker, a double click in the Configurations list and Load From... used to rebuild the machine: Load From... (`Action::LoadConfig`) and `Action::Preset` restarted the Mac without asking, and `PresetLoad` asked, but its question opened behind the F12 window (every `MessageDialog` and file dialog was parented to the Mac's window), so it looked like a hang. The intent was only to look at other configurations. Now `App::show_profile_file` puts the file into the panel's draft and remembers it as `App::shown_path`; the running machine, `profile` and `profile_path` are untouched, and a toast says so. Apply or Start takes the draft as any edit (live edits at once; the rest waits for Cold Reboot, see the three states below), and once taken (`App::adopt_shown`) the file becomes `profile_path`. Save and Save As of a shown configuration write the draft to its file (or a new one) without applying it (`App::save_shown_to`). Closing the F12 window forgets the shown file with the draft. On the chooser Load still builds the machine waiting for Start. Dialogs now take `App::dialog_parent`: the F12 window while it has the focus, else the Mac's window. Covered by `load_tests` (the `App` is built by `App::new`, which `main` uses too, around a G4 machine with an empty ROM; the panel needs a real window, so the draft side is not in the test). **Not verified** in a live window: the dialogs opening over the F12 window, and Save of a shown configuration.

**Floppy ejects and the configuration (2026-12-06).** F12's floppy Eject did nothing when the drive was already empty: `eject_floppy` returned early, so a disk the ROM had ejected at power-on, or one the Mac ejected itself (dragged to the Trash, Put Away, Special > Eject), stayed in the configuration and the F12 draft, and the next Apply or OK put it back. Now `App::notice_guest_ejects` (each frame, before `collect_ejected`) sees a tracked floppy whose drive is empty, not held for the Finder (`floppy_held`) and not mid-swap (`floppy_swapping`), retires it (its last blocks are written back) and frees the slot in the profile, a pending profile and the draft (`clear_floppy_slot`). Eject on an empty drive drops a held disk (`drop_held_floppy`) and frees the slot. Covered by `blank_floppy_tests::ejects_free_the_drive_in_the_configuration` (the guest's own eject is the emulator running `_UnmountVol` and `_Eject`, the calls the Finder makes; **not verified** with a drag to the Trash in a live window). *Added 2026-12-07:* `refused_floppy_tests::a_start_up_floppy_the_mac_refuses_leaves_the_configuration` covers the Linux report's case, headless through `App`. A Classic (4 MB) has the "Minimal" System 7.0.1 floppy (`disks/System_7.0.1.dsk`) in FD1 and `disks/System_7.0.1.hda`, both copies. The floppy starts and refuses the model with a Restart button. Until Restart is clicked, the disk stays in its drive and in the configuration. The click, steered by the low-memory pointer (`$830`), ejects it: FD1 is freed in the profile and the media, the configuration is marked changed, and the TOML written from it has no `floppy1`. The Mac then mounts its hard disk. The report's branch fix (`ad084d9` on `guest-eject-clears-floppy`) is not needed. **Not verified:** the same in the app's window (the save prompt, then a reboot without the refusal). Both drives (FD1, FD2) are watched. CDs the same way: `App::notice_guest_cd_ejects` remembers which CD-ROM drives had a disc (`App::cd_seen`, cleared on rebuild) and, when one goes empty without the app asking (no `cd_change` for it), removes that disc from the profile, a pending profile and the draft. On the 68k Macs every SCSI CD-ROM drive is watched (the Mac's eject is START/STOP UNIT with LoEj, which empties the target); on the G3 and G4 the one ATAPI drive, which holds the configuration's lowest-numbered disc (`Mac::cd_disc_in`). Covered by `cd_eject_tests` (a G4 with an empty ROM, and a IIci with CDs at IDs 3 and 4: only the ejected one leaves) and FD2 in the floppy test. **Not verified**: a disc dragged to the Trash in a live window.

**Three states: the file, the loaded configuration, the running one (2026-12-06).** By design the F12 window works with three configurations: the `.toml` file, the loaded configuration (what F12 shows and Save writes), and the running one (`App::profile`, what the machine was built from plus what it took live).
- `App::loaded` (it was `pending`) holds the loaded configuration when it differs from the running one in settings that need a cold reboot. The panel opens on it (`toggle_panel`, `Action::Hardware`). `App::shown_config` is the draft while F12 is open, else `loaded`, else the running one.
- `App::take(new)` replaces the restart question everywhere (`apply_draft` for Apply and OK, `change` for the menu and page commands): `builder::split_edits` splits `new` against the running configuration. The live part goes to the Mac at once (`apply_live`): floppies, discs in watched CD drives, the timing log, the Voodoo2 rasteriser, the name and description, and the application's own settings (`builder::HostSettings`: scale, CRT size, sharp, window mode, status bar, mouse sensitivity, Alt = Command, speed, fast boot, skip chime, the printers, LocalTalk and its port). Whatever else differs stays in `loaded`; nothing is asked and the Mac is not restarted.
- `builder::cold_sections` sorts what waits by page (`ColdSections`: CPU/ROM/RAM, drives, removable media (a disc for an unwatched CD drive), slots, display, sound and network, advanced; anything unsorted counts as CPU). The F12 window marks those pages in the tree with an amber `*`, the Drives page's hard disk box with `*`, and while a Mac runs shows an amber note (`panel::cold_note`, two lines since 2026-12-27: what is loaded, by model name when another model is chosen, and that a cold reboot is required) with a **Cold Reboot** button (`machine.cold`) in the footer. The title says "[cold reboot needed for some changes]".
- `App::cold_reboot` (Cold Reboot, the footer's Reboot, Machine > Hard Cold Reboot) takes the open window's draft first, then rebuilds with the loaded configuration; the shown file becomes the running one's. A restart from inside the Mac no longer applies anything.
- The **Removable Media** page (`Tab::Media`, `media_page`) has the floppy drives and the CD-ROM drives, moved from Drives. A floppy row shows its disk (no text box any more); Insert, Create and Eject act at once. `insert_floppy_path`, the CD changes and the guest-eject checks update `loaded` as well as the running configuration, so a cold reboot does not undo them. The Drives page keeps the start-up disk, hard disks, the shared folder and the disk tools.
- Save and Save As write `shown_config()` to its file (`shown_path`, else `profile_path`; Save As or a file outside `configs/` asks for one) when it passes validation, and never apply (`save_config_to`). Saving the running configuration makes that file the running one's and clears the unsaved mark.
- `config::set_last_used` does nothing in test builds: a test saving to a temporary file had pointed the real `configs/.last` at it (restored by hand).
- The IIci floppy note said 800K only; the IIci's SuperDrive reads 1.44 MB disks (the IIci floppy test mounts one), so it now says 400K, 800K and 1.44 MB.
- Tests: `three_state_tests` (a running G4 with an empty ROM: memory, a hard disk and the mouse setting through `change`, cold sections, undoing back to nothing waiting; Save of the loaded configuration; on a IIci, a floppy put in while a change waits, then Cold Reboot starting with the loaded configuration); UI tests `removable_media_buttons_act_at_once`, `cold_reboot_changes_are_marked_and_wait_for_the_button` (the note, the amber marks, the button's command, no note without changes) and `the_drives_page_creates_floppies_and_disks` on the new page. **Not verified** in a live window: the note and markers while a real Mac runs, Cold Reboot from the button.

Hard disks still need a restart on the 68k Macs: a SCSI driver is read from each disk only at start-up, and the emulator's post-Finder mount pass (`mount_scsi_volumes`) mounts only drives already in the drive queue, so a disk attached to a running Mac would not appear. Floppies and (on drives the Mac's CD-ROM software watches) CDs change live.

## Machine presets, and the Power Macintosh G4 in the desktop

*Presets* (`mac-desktop/src/presets.rs`, `presets::PRESETS`): one per era, each with processor and clock, RAM (default and the real machine's range), start-up screen and devices; the runnable ones are seeded into `configs/` as `<id>.toml` (`seed_profiles`, after the per-model ones). `mac-iici-25` (68030 25 MHz, 8 MB, 640x480x8, FPU, SuperDrive, SCSI, NuBus C-E, ADB), `quadra-700-25` (68040 25 MHz, 8 MB: 20 MB stalls the ROM's RAM sizing, so 4/8/16/68; 640x480x8 DAFB, NuBus D-E; no Ethernet: SONIC is not emulated), `g3-beige-desktop` (750, 64 MB, DDC monitor up to 1600x1200, Screamer, NAT Ethernet on; its 266 MHz is nominal: the G3's Open Firmware derives the clock from HID1's PLL bits over a ~78.75 MHz base that does not match the board, so it is not set), and the four G4 ones below. `mac-se30-16` (68030 16 MHz, 512x342x1) and `pmac-7100-80` (601 80 MHz, 16 MB) described machines that were not emulated then (models `se30` and `pm7100`, `available: false`): they were not seeded and `validate` blocked them ("not emulated yet"). Both run now; `pmac-7100-80` became `pmac-7100-66` (the 7100 of the PDM ROM) with `pmac-8100-80` beside it (2026-12-17, below).

*G4 presets* (`ppc_g4::presets`, `G4Preset::build`, `hd_slot`/`cd_slot`/`attach_hd`/`attach_cd`; ROM `roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom`, CRC32 `EF98482C`; Rage 128 as `524C`, 800x600x8; USB keyboard and mouse): `g4-sawtooth-450` (7400, 450 MHz, 128 MB, hd + cd), `g4-sawtooth-500-max` (500 MHz, 512 MB, hd master and slave on `ata-4` + cd), `g4-sawtooth-350-min` (350 MHz, 64 MB, cd only), `g4-sawtooth-750-compat` (a 750 card at 400 MHz, 128 MB). All four start Mac OS 9.2.2 from its CD to the Finder.

*Clock*: Open Firmware 4.2.8f1 computes `clock-frequency` from HID1's PLL_CFG (bits 31-28) times its 99.8 MHz bus (checked: `0111` 450, `1011` 500, `1110` 350, `1010` 400, `0000` 900 MHz); `Sawtooth::set_cpu_mhz`/`cpu_mhz` (`PLL_RATIOS`, `BUS_MHZ`) set the straps, `set_cpu_model` the card, and both survive `reset`; on the 7400 `mtspr HID1` keeps PLL_CFG (read-only straps; the 750 is unchanged). The emulated processor still runs at `G4Bus::mips` (the clock is what the firmware and the Mac OS report). The 750's thermal assist unit (THRM1-3) answers when `Cpu::thermal_750` is set, which `Sawtooth::set_cpu_model` does for the 750 card (it stopped at the same calibration loop as the 7400 did); it stays off on the Beige G3, whose behaviour is unchanged. `ppc-g3`'s `mac_os_hd` tests no longer depend on the Control Strip (the installation's user removed it from the desktop): the start-up counts as done when the menu bar is up and the extensions run (the strip is seen, or the sound component programmed the codec), and the Control Strip alert-sound check runs only when the strip is there.

*Desktop*: model `g4sawtooth` ("Power Macintosh G4 (AGP Graphics)", available, RAM 64/128/256/512 MB), `machine::Mac::G4` around `mac-desktop/src/g4.rs` (`G4Machine`: Rage 128 frame as XRGB, ADB key codes mapped to USB HID usages (`ppc_g4::hid::adb_to_hid`), mouse on the USB mouse, Screamer stereo stream, PMU clock and PRAM, `finder_running` = the menu bar drawn, no floppy, no save states), `build_g4` (the profile's `g4_config()`: its `g4_preset` (drive wiring and defaults) with the profile's RAM, `cpu_mhz` and `cpu_card` ("750"); lowest `scsi_cd` image in the ATAPI drive, `scsi_hd`/`scsi_hd2` as `ata-4` master/slave, raw images written back like the G3's, sparse ones in place), NVRAM kept in `pram/nvram-g4sawtooth.bin`, CD hot swap as on the G3, Machine > Model > Power Macintosh G4, F12 CPU page (configuration, clock 350-500 MHz, processor card), Display page (fixed 800x600x8). `validate`: G4 clock must be a PLL multiple (warn outside 350-500), `cpu_card` only on the G4, warnings for floppies and IDs 2-6; a clock set on another model is a warning (fixed by the model). Runner: `--example of_prompt` takes `PRESET=id` (`NORAGE=1` leaves the card out so the console stays on serial) and `HID1=hex`; `--example g3` takes `HID1`. Tests: `ppc_g4::presets::tests` (each preset's card, clock, RAM, video, USB and drive slots, surviving a reset; PLL straps read-only), `--test open_firmware` `the_presets_show_their_processor_clock_and_memory_in_open_firmware`, `mac-desktop` `presets::tests` (processor, clock, RAM, screen, devices; runnable presets valid, the others blocked, which are seeded), `g4::tests`, and `g4_tests::the_g4_preset_starts_mac_os_9_2_2_from_a_cd_to_the_finder` (the seeded profile through `build_machine` to the Finder, keyboard opens a window; skipped without the files). Not verified: the desktop window with the G4 on a real display (no window was opened), sound in the G4's Mac OS, other Rage 128 modes.

## OS compatibility guardrails, hardware metadata, and the not-emulated presets

*Boot-volume reader* (`mac_core::sysver`):
- `boot_system(image)` / `boot_system_file(path)` say which system a volume holds. They take raw, Disk Copy 4.2, Apple-partitioned (the first `Apple_HFS` partition), bare-volume and sparse images, and read the first 64 MB.
- On HFS: find the blessed folder (`drFndrInfo[0]`, else "System Folder" at the root), then the `System` file (`zsys`, or `ZSYS` in System 6) by walking the catalog's leaf nodes. Read its resource fork from its first three extents plus the extents-overflow B-tree (System 6.0.3's floppy System is fragmented), then its `'vers'` resources (BCD): the newer of ID 1 (the file's own version) and ID 2 (the release), else the first. Before 2026-12-18 only ID 1 was read, and the System 7.5.3 CD (`System753.iso`, whose System file says 7.5 in ID 1 and 7.5.3 in ID 2) was refused on the 8500 as "System 7.5 is too old". The installed 7.5.3 and 7.5.5 disks read the same either way.
- `H+`/`HX`, or an HFS wrapper embedding `H+`, is reported as HFS Plus (Mac OS 8.1 or later).
- `vers_fork(v)` builds a resource fork for tests. `cargo run -p mac-core --example sysver -- IMAGE...` prints the result.
- Checked on the repository's images: System 6.0.3, 6.0.8, 7.0.1, 7.5 and 7.5.3, the Mac OS 8.5 and 9.2.2 CDs, and the G3's HFS Plus disk.

*Compatibility* (`mac-desktop/src/compat.rs`):
- `os_range(model)`: SE and SE FDHD 6.0.3-7.5.5, Classic 6.0.3-7.5.5 (Apple lists 6.0.7, but 6.0.3 boots to the Finder: `boot_floppy`; the 6.0.7 floor refused a working 6.0.3 floppy, 2026-12-06), SE/30 6.0.3-7.5.5, IIci 6.0.4-7.6.1, Quadra 700/900 7.0.1-8.1, 7100/8100 7.1.2-9.1, Beige G3 8.0-9.2.2, G4 Sawtooth 8.6-9.2.2.
- `check(model, system)`:
  - too new on a 68k Mac: says what the system needs (68030 for 7.6, 68040 or PowerPC for 8.0, PowerPC for 8.5 and later);
  - too new on a Power Mac: past the model's support;
  - too old: the model's minimum.
- `preflight(profile)`, run by `build_machine`, checks the volume that would boot. That is the floppy, then `scsi_hd`, on the 68k Macs, and `scsi_hd`, then the lowest-ID CD, on the Power Macs. Images without a readable System pass.
- The F12 Quickstart page shows each model's range.
- `build_machine` also refuses a model that is not available, with `config::not_emulated_why`, before any ROM is read; `validate` gives the same reason.

*Presets* (`presets::PRESETS`, ten):
- Each has a `Hardware` record: `cpu`, `clock_khz`, `rom_kb`, the board's `ram_kb` sizes, `address_bits`, `fpu`, `mmu`, `color_quickdraw`, `l2_kb`, `screen`, `audio`, `devices`.
- New: `mac-se-8`, the Macintosh SE FDHD (model `sefdhd`). It was not available at first (*since 2026-12-16 it is*: its SWIM and both SuperDrives are modelled, compact-macs.md; the preset is seeded, and its default profile starts `disks/System_6.0.8.dsk` in the internal drive). Its record: 68000 at 7,834 kHz, 24-bit, 1/2/2.5/4 MB (`validate` limits `sefdhd`), no FPU/PMMU/Color QuickDraw, 512x342x1, 8-bit mono sound, SWIM/NCR 5380/ADB/SCC, System 6.0.3-7.5.5.
- `mac-se30-16` and `pmac-7100-80` carry their full hardware too. SE/30: 68030 at 15.67 MHz, 68882, PMMU, 256 KB ROM. 7100/80: 601 at 80 MHz, 256 KB L2, 4 MB ROM, NuBus, HDI-45 video. (Since 2026-12-17 `pmac-7100-66` and `pmac-8100-80`: see "the Power Macintosh 7100 and 8100" below.)

*Tests*:
- `mac-core` `sysver::tests`: versions read through a built volume and through a partition map, data disks, HFS Plus.
- `mac-desktop` `compat::tests`: the SE accepts 6.0.8/7.1/7.5.5 and refuses 7.6/8.1/9.2.2 and HFS Plus, with the reasons; every model's range; the pre-flight on built volumes in boot order.
- `mac-desktop` `presets::tests`: each preset's processor, clock, RAM sizes, screen and devices; the SE FDHD's ceilings and OS guard; runnable presets are valid and seeded; the three others are blocked in `validate` and refused by `build_machine`.

## Debug drawer: console and memory inspector (2026-12-02, night)

**Opening it**: View > Debug Console & Memory, or **F8** (also with the mouse captured, which it releases). Hidden by default; closed, it costs one probe poll per batch of frames (`App::poll_debug`: a few counter comparisons). A resizable panel along the bottom of the window (`debug.rs`, `Drawer`), with two tabs.

**Console & Errors.** A ring of at most 2,000 entries (`debug::LOG_CAP`; the oldest go first and the header counts them), each with the emulated frame, a level (info, warning, error) and a category. Filters: All, Warnings/Errors, SCSI/ATA, Video/Audio; a search box that narrows the filter further (every word must appear in the line, ignoring case, and a `-word` hides lines containing it, so `-underruns` hides the sound reports; `Drawer::rows`, `Entry::matches`); Clear (menu id `debug.clear`). A report identical to the newest entry (level, category and text) is not added again: that entry counts it, shows `(xN)` and takes the latest frame, so a steady once-a-second warning holds one line instead of filling the ring. While a text box in the drawer has the focus, key presses (other than F8) go to it and not to the Mac (`typed_into_ui` in `main.rs`); releases still reach the Mac so no key is left held down. The probe (`debug::Probe`) reads what each machine already records and logs only what is new since its last look (`Mac::debug_sources`):
- SCSI CHECK CONDITIONs, with the target, operation code, sense key and ASC (new `Ncr5380::check_log`, the last 64, and `checks`, the total); unit attention is logged as info.
- ATA aborts and ATAPI check conditions on the G3's and G4's channels (new `AtaChannel::errors`, the last 64, and `error_count`).
- Accesses nothing answered: the 68k machines' bus-error lists (`fault_log`, first 64), the G3's `unmapped` (first 256) and the G4's (first 4096), with a note when the machine's list is full.
- Rage 128 packets that were not drawn (`cce_unknown`, which now includes packets with a brush type the engine does not model).
- The floppy driver hooks (HLE) on the 68k machines: one line at start-up saying whether they are in force for this ROM (`hle_active` on `Mac68k`, `MacIIci`, `Quadra700`).
- A processor fault (`Mac::fault`), and sound output underruns and frames dropped (new `AudioOut::stats`; at most one line a second).

**Memory.** A hex and ASCII view, 16 bytes a row. The scroll area spans one megabyte at a time (65,536 rows; the whole 4 GB would be more rows than a scroll offset can place exactly), with buttons to move a megabyte and an address box (hex, `$` or `0x` allowed); only the visible rows are read and laid out (`ScrollArea::show_rows`). Quick jumps: low memory `$0`, the globals at `$800`, the screen (the long at ScrnBase, `$824`, read through the same view), the ROM, and on the G4 the Rage 128's frame buffer. On the G3 and G4 a Physical/Virtual switch: virtual addresses are translated as the processor's data accesses would be now (`Cpu::translate_peek`: BATs and the hashed page table, without filling the translation cache, setting a page-table entry's referenced or changed bit, or counting a miss).

**Side-effect-free reads.** Every byte comes through `debug::Peek` (implemented for `Mac`), which calls a new `peek8(&self)` on each bus: `SeBus`, `Mac2Bus`, `QuadraBus`, `G3Bus`, `G4Bus`, and `NubusSlots`/`NubusCard` for the cards. They answer RAM, ROM (with the overlay as it stands, the G4's flash as it would answer now) and video memory (NuBus card VRAM, the DAFB's, the ATI and Rage 128 frame buffers) and `None` for every device register, shown as `--`. Taking `&self` is what guarantees it: no FIFO is popped, no interrupt flag cleared, no overlay switched off, no access counted or logged.

**Tests** (`cargo test -p mac-desktop`, `-p mac-devices`): the ring keeps the newest 2,000 (`the_log_keeps_the_newest_2000_entries`), filters (`filters_pick_their_categories_and_levels`), hidden by default and toggling (`the_drawer_starts_hidden_and_toggles`, and `ui::the_debug_drawer_is_drawn_only_when_open`, which renders both tabs), the probe logging only new events (`the_probe_logs_only_what_is_new`), hex rows (`a_row_shows_hex_ascii_and_gaps`), and side-effect-free peeks on the SE (a ROM-space peek leaves the overlay on), the Quadra 700 (DAFB VRAM yes, its registers and the VIA no), the G3 (a page-table translation that leaves the entry's referenced bit and the miss count alone, while `translate` sets both) and the G4; `nubus::a_peek_reads_memory_and_leaves_registers_alone` (the video card's VBL flag, which a read clears, survives a peek).

**Not verified**: the drawer has not been looked at in a window (only rendered headlessly); the scroll position after resizing the drawer; the IIci's peek through a NuBus card in a real session; how often real guests trip the probe's sources.
## Start-up of a profile with a large host folder; G4 save states; the G4's screen mode (2026-12-03)

**Host folder disks are no longer rewritten on every launch.** A host folder is packed into its `.hda` before the machine is built (`builder::pack_host_folders`). A 2.7 GB `disks/Macintosh/Games` (21 files) cost, in release, 2.6 s to pack, 2.7 s to write, 0.8 s to read back and 2.3 s to hash, about 8.3 s before the Mac started; and the system went on writing the 2.7 GB out while the G4 played its start-up sound, which showed in the app as a start at 60% of real time with a stuttering chime (headless, the same start-up runs at 139-171 MIPS against the 100 asked for). Now:
- the volume's dates are the newest modification time in the folder (`builder::newest_change`, the folder and everything in it) instead of the time of the launch, so an unchanged folder packs to the same bytes (test `an_unchanged_folder_packs_the_same_and_its_image_is_kept`); the volume's creation date is also stable from launch to launch;
- an image file that already holds those bytes is left alone (`file_matches`, compared 8 MB at a time); a new one is written and synced to the disk (`write_synced`) before the Mac starts;
- `config::fnv`, the in-session hash that tells whether a disk changed, works on 64-bit words (about eight times faster; its values are never stored).
Packing still reads the whole folder at each launch (2.6 s here). (Superseded: a `.pack.toml` record skips the pack of an unchanged folder, and since 2026-12-14 a pack runs behind the window; `builder::pack_host_folders` is gone, see the last sections.)

**A new window warms up before the machine runs.** The machine used to start on the frame its window was created, while Windows was still setting up the window, the GPU's device and swap chain and the sound device, which is when the G4's chime plays. Now the window presents `WARMUP_FRAMES` (20, about a third of a second) with the machine held at power-on, and the machine's clock starts after the last of them (`App::warmup`; at most a second, so a window that gets no redraws, such as a minimised one, does not hold it forever). Not verified in a window; there is no headless test of the event loop. **Not verified**: the start-up in a live window after this change (the 60% was not reproduced headlessly, and the cause is inferred from the measurements above).

**Save states on the G4.** The G4 had none then (`G4Machine::save_state` returned nothing), and File > Save State and F5 wrote that as an empty `.state` file and reported "State saved (0 KB)"; an empty state is refused with a notice since. The G4 has save states since 2026-12-08 (the last section), so no machine reaches that notice now.

**The G4's screen mode** is the Mac OS's choice (Monitors, kept on the disk; a game may switch it while it runs: Alpha Centauri plays its intro at 800x600 in thousands and shows its menu at 1024x768 in 256 colours), and the window follows it. The profile's `[video]` size and depth are the 68k machines' NuBus card settings and do not apply to the G3 or G4. When the guest changes mode, a window at 1x or 2x is laid out again for the new size (2x only when that fits the monitor, so 800x600 doubles and 1024x768 may not); with Fit the window now keeps its size and the picture is scaled into it (`Scale::resizes_window` in `viewport.rs` since 2026-12-08, when Integer Scale and Stretch to Fill joined Fit and Fit became the default; see the last section), where before it was still resized when narrower or shorter than the new mode. A fourth scale, **Desktop** (View > Scale > Desktop Size, profile `scale = "desktop"`; also on the F12 panel's Display page as Desktop (CRT)), works like a monitor: the window is sized for the Mac OS desktop's mode (2x when that fits the monitor, else 1x) and every mode fills it, aspect not kept, as on a monitor (`Placement::Stretch` since 2026-12-10; before, the picture was placed like Fit, with bars). The desktop's mode is the one in which the Finder's menu bar stays drawn for three seconds of emulated time (`finder_running`, `DESKTOP_SETTLE`; checked while the mode on the screen is not the one the window was sized for). The wait matters: a game switching modes has the Mac OS redraw the Finder's menu bar at the new size for a moment before the game covers the screen, and without it Alpha Centauri's 1024x768 was taken for the desktop; so Alpha Centauri's 800x600 movie and 1024x768 menu fill a window sized for a 1280x1024 desktop, and a new desktop resolution chosen in Monitors resizes the window. The window opens at the power-on screen's size (800x600 on the G4) and takes the desktop's size once the Finder is up. **Not verified** in a window; an application that draws a light menu bar with its dark rule at row 19 in another mode would be taken for the desktop. That happened: Alpha Centauri's own menu bar (File, Edit, Help, over its Save dialog at 1024x768) stays up for longer than the wait. So the profile can fix the monitor instead: `crt = "1280x1024"` (F12 > Display > CRT size, shown with Desktop (CRT); `Profile::crt_size`, `config::CRT_SIZES`, menu id `crt.WxH` / `crt.auto`). With a size set, the window is sized for it and nothing the Mac does changes it; every mode is stretched into it. Empty (the default, not written to the file) keeps the detection. The status strip shows the emulated screen's size after the CPU load (`Stats::screen`, from `Mac::screen_size` at each redraw), so a guest's change of mode can be seen there. Disk activity on the G3 and G4 comes from their ATA drives (`Mac::disk_io`): `HD` sums the ATA hard disks, and a `CD R<n>` segment after it counts the ATAPI drive's blocks read, lit while it reads; before, those machines showed the unconnected SCSI chip's `R0/W0`. On the 68k machines a SCSI CD-ROM still counts under `HD`.
**Shutting down.** When the Mac powers itself off (Special > Shut Down; on the G4 since the fixes in [ppc-g4.md](ppc-g4.md), 2026-12-03), the desktop now writes the disks, NVRAM and PRAM back at once (`flush_media`), says in its dialog that it is safe to quit, and keeps saying so in the status strip ("SHUT DOWN - safe to quit", `Stats::off`) and the window title until the machine is started again.
**The strip's NET field counts Ethernet too (2026-12-04).** It showed only LocalTalk over UDP, so a G3 or G4 browsing the web through the NAT said "NET off". It now shows `NET ↑1.2K ↓39K` when Ethernet is connected: bytes a second up from the Mac and down to it over the last second (`Mac::ethernet_bytes`, from the NAT's new `bytes_in` / `bytes_out`), lit green while any move, with two arrow glyphs drawn by the strip itself (its font is ASCII). With LocalTalk on as well, both (`NET ↑.. ↓.. LT :port ...`). "NET off" means neither is on.
**Ethernet on the G4.** The G4 always has its built-in GMAC (so AppleTalk set to Ethernet starts on it); F12 > Sound, Network & Input > Ethernet ("Power Macintosh G3 and G4") also connects it to the host's network through the user-mode NAT, as on the G3 (DHCP gives 10.0.2.15; 10.0.2.2 is the host). The validator's "not emulated" warning now spares both. See [ppc-g4.md](ppc-g4.md), "GMAC Ethernet".
## Where a second goes: `MAC_TIMING` (2026-12-03)

With the environment variable `ANUBUS_VERIFY_WRITES` set, the G4's ATA drives read every write back from the disk image and compare; a difference appears in the console as `ATA channel N drive U: a write (command XX) read back different from the disk image` (see [ppc-g4.md](ppc-g4.md), the Mac OS X install section).

With the environment variable `MAC_TIMING` set, the desktop prints a line to standard error each second (`main.rs`, `Timing`): frames run, the emulation's time (total and the longest single run), the drawing's time (total and longest), event loop turns, and the longest gap between them. On the G3 and G4 a second line gives the JIT's counters for that second (`Mac::jit_stats`): blocks compiled, entered, instructions in blocks, instructions stepped, links made, instructions interpreted because their code kept changing, changes of the code memory's protection, cache page evictions, and stores that hit compiled code. More lines (`exit`, `stop`, `step`, `interp`, and since then `map` and `slow`) give the JIT's diagnostic counters that moved in that second (`Mac::jit_counts`; their meaning is in [ppc-core.md](ppc-core.md), "Per-page validity, and what the counters show"). It found the G4's drops to single-digit frame rates at the Mac OS desktop: the emulation, not the drawing (about 3 ms a frame), with the JIT compiling the same changing code again and again (see [ppc-core.md](ppc-core.md), "Code that keeps changing").

**To a file (2026-12-04).** `MAC_TIMING_LOG=file` sends the same lines to that file instead of standard error, and turns the log on by itself (`MAC_TIMING` need not be set): `MAC_TIMING_LOG=timing.log cargo run --release -p mac-desktop`. A relative name is taken from the directory the app is started in. The file is appended to, never emptied: each run begins with a `timing: run started, unix time n` line, so several runs can share one file. Each second is one write, so the file is complete up to the last second if the app is killed. If the file cannot be opened or a write fails, the app says so and logs to standard error. Other messages (ROM scan, renderer, warnings) stay on standard error.

## No menu bar: everything is in the F12 window; screenshots and video (2026-12-04)

**The menu bar is gone.** The window is the Mac's picture (and the status strip): nothing is drawn over it while the F12 window is closed, and the window is 24 points shorter than before for the same picture. This supersedes what the sections above say about a menu bar above the picture (`MENU_POINTS`, `Ui::menu_height` and the bar's share of the click test are removed).

- F12 opens the window (titled "Anubus Settings (F12)" since 2026-12-08, before that "Macintosh Settings (F12)"; also from a captured mouse, which it frees). The window's title bar says "F12: menu" while the mouse is not captured. The start-up chooser opens it by itself, as before.
- WinUAE's layout (2026-12-06, stage 1 of a planned redo; stage 2 splits the pages: Settings: Paths, Quickstart, Configurations; Hardware: CPU and FPU, ROM, RAM, Floppy drives, CD & Hard drives, Expansion slots, Video card; Host: Display, Sound, Network, Input, Capture & States, Miscellaneous). Stage 1 kept it drawn inside the emulator's window; it has since become a window of its own (below). Now:
  - The page column is a tree under Settings (Quickstart, Configurations), Hardware (CPU, ROM & RAM; Drives; Expansion Slots) and Host (Display; Sound, Network & Input; Capture & States; Advanced). The window was 820x680, clamped to the viewport (now the settings window's own size).
  - The footer: Reset, Reboot, Quit on the left; on the right Start (`panel.start`, nothing booted yet) or OK (`panel.ok`: Apply, then close unless a restart question was cancelled), Apply, Cancel (`panel.close`: the draft is dropped).
  - Configurations: a list of the saved profiles (name, description, file; the one shown is marked) with a search, the shown configuration's Name (up to 64 characters typed, `panel::NAME_MAX`) and Description (four wrapped lines that scroll; `Profile::description`, saved only when set; changing either is taken without a restart, `LiveEdits::label`), and Load (`preset.load.N`), Save and Save As (`panel.save`, `panel.saveas`: save what the window shows, nothing applied), Load From (`file.load`), Delete (`preset.delete.N`, the picked file, asks) and View (`cfg.show`). A click picks a row, a double click loads it. Load before the first start builds the profile, keeps it waiting and puts it in the draft to be changed before Start, and leaves the window's size and mode alone until Start (`rebuild` skips `apply_window_mode` while waiting; the window was seen to jump to the profile's scale on Load); with a Mac running it is only shown (see "Loading a configuration while a Mac runs" below). Duplicate is gone (Save As does it).
  - Quickstart: WinUAE's "Emulated Hardware" box with Model and Configuration (a saved one, loaded as above), and a ROM box. `group()` draws the framed, titled boxes the later pages will use.
  - Tests: `the_configurations_list_picks_then_loads`, `the_page_tree_and_the_running_footer`; the footer, tree entries (`tab.<name>`), list rows (`cfg.row.N`) and the Voodoo2 radios (`raster.<slot>.<backend>`) are found by name, not coordinates.
- Stage 2 (2026-12-06, the Hardware pages; Settings' Quickstart too), each page a function of its own in `panel.rs` (since 2026-12-23 in a file of its own under `panel/`) with `group()` boxes:
  - Quickstart (`quickstart_page`): Emulated Hardware (Model, Configuration), Start-up Disks (Floppy 1 except on the G4, the hard disk at ID 0, the CD-ROM drive: the 68k Macs' at SCSI 3 unless a disk is there, the Power Macs' ATAPI drive; the Drives page's commands), ROM (`rom_picker`: the file typed or chosen with `panel.rom`, which sets the draft's ROM and is taken with Apply or Start, unlike `cfg.rom`, which changes the running profile; Default), Summary (model, processor, memory, disks, cards, sound, network).
  - CPU, ROM & RAM (`cpu_page`): CPU beside Memory and Emulation Speed (two columns), the JIT instruction cache (moved here from Advanced, shown for the G3 and G4 only: `jit_cache`), ROM (picker, badge, extra folders with Rescan, the table of ROMs found). The FPU box shows on the 68k Macs only, the PMMU line on the IIci and Quadra.
  - Drives (`drives_page`): Start-up Disk (Power Macs), Floppy Drives (not on the G4, which has none), Hard Disks (SCSI 0-6, or the two ATA disks; an ID holding a CD-ROM or the shared folder says so), CD-ROM (the 68k Macs: the drive at SCSI 3 and any ID with a disc, "Mount a disc at another ID" for the free ones; the Power Macs: the ATAPI drive and the PCI SCSI cards' disks), Shared Folder, Disk Tools. The path boxes take the width the row's buttons leave (a TextEdit in a Grid otherwise shrinks to the column's earlier width).
  - Expansion Slots (`slots_page`): NuBus Slots (68k) or PCI Slots with "The cards" folded, then a box per PCI slot (card, ROM line and buttons, and the card's own box: Voodoo2 Rasteriser, Disks on the Card), then Status: the slot warnings and blocks (`slot_issue`: texts starting "PCI slot " or "Slot $"). The footer no longer lists slot warnings (blocks stay, as they disable Apply): on the other pages it shows "N notes about the expansion cards: see Expansion Slots", a link to the page. The Status box sits under the slots so a long list does not push the settings out of sight. On a NuBus Mac the page has the slots (`anubus-gfx`, the Anubus Virtual Display's NuBus card; a profile that says `color-video`, its older name, keeps it until another card is chosen) and an On-board Graphics box with "On-board video (the built-in display)" (`[slots] onboard_video`, id `onboard.video`): with a display card in a slot it is off unless set (`config::nubus_onboard_video`), the card being the only screen in the main window; on, the Mac has two screens and the card's picture is the second window's (`Mac::nubus_second`, converted whole each frame). Off with no card in a slot is refused by `validate.rs` ("would have no screen") and said in red on the page. Tests: `validate::tests::a_nubus_mac_takes_the_anubus_display_and_needs_one_screen`, `tests::quadra_tests::the_nubus_anubus_display_is_the_main_window_unless_the_onboard_video_is_kept`, `ui::tests::each_power_mac_has_its_own_built_in_display_setting`. Not verified: the two-screen arrangement with a running guest and in a real window.
  - Tests find widgets by name: `fd.N.create` and the menu entries (`act` records them), `boot-device` and `boot-device.N`, the Capture page's buttons; new `slot_warnings_are_on_the_slots_page`, `quickstart_picks_the_rom_and_the_start_up_disks`; the Drives test uses a Classic. Not verified in the live window yet.
- The F12 window is a window of its own (2026-12-06; a first design kept it inside the Mac's window; it was made independent of the emulated hardware): `props.rs`, "Macintosh Settings (F12)", opened at 860x720 logical pixels (at least 560x360, sizable) by `App::sync_props` whenever `panel.open` is set (F12, the chooser at start-up) and closed when it is cleared (Cancel, OK, Start, F12 in either window, the window's close box: Cancel). It has its own egui context and `egui_winit::State` and is drawn with the main window's software rasteriser into a softbuffer surface (since stage 3 of the disk manager both live in the `mac-ui` crate, `soft::render` and `EguiWindow`, which the disk manager uses too), again when egui asks, after input, and every 250 ms for what changes under it. `Panel::show` draws into a `CentralPanel` filling whatever `Ui` it is given (the window, or a test's picture), so the page sizes are the window's and the Mac's screen size no longer limits them. The main window keeps the debug drawer, the Disk Explorer and the quit question; a click on the Mac does not capture the mouse while the settings window is open. Before, on the chooser, loading a profile with another screen size resized the main window through the per-frame screen-size check (`last_screen`); that check now waits for Start too. Seen in the live window: it opens beside the Classic's window on the chooser.
- There are no menus at all (a first version kept them as a row at the top of the F12 window; they were removed). Every command is a control on a page, with the id it always had, so `menu::parse` and the actions are unchanged. Where the old menus' items are now:

  | Old menu item | Where it is |
  |---|---|
  | File > Load Configuration, Show Configuration | Configurations: "Load From...", "View..." (with Load, Save, Save As, Delete) |
  | File > Save State, Load State, Quick Save, Quick Load | Capture & States |
  | File > Disk Explorer, Duplicate a Disk Image | Drives: "Disk tools" |
  | File > Quit; Machine > Soft Reset, Hard Cold Reboot | The window's footer (Quit, Reset, Reboot) |
  | Machine > Presets, Model | Quickstart |
  | Machine > RAM, ROM, Scan ROMs | CPU, ROM & RAM |
  | Machine > Fast Boot, Skip Chime, Alt = Command, Mouse Sensitivity, printers, LocalTalk | Sound, Network & Input (with the new "Finish Print Job Now" and "Open Prints Folder") |
  | Floppy Drive 1 / 2 | Drives: Insert..., Eject, and a Create button (blank or unformatted, 800K or 1.44 MB) |
  | SCSI Hard Disk | Drives: Mount..., Eject, the CD-ROM buttons, and a Create button (blank, sparse, on the Power Macs large blank disks of 8, 32 and 128 GB for Drive Setup to initialize (see [storage-and-hfs.md](storage-and-hfs.md)), unformatted, "Pack Folder to a Disk Image...", "Mount Folder (two-way)...") |
  | View > Speed | CPU, ROM & RAM |
  | View > Scale, Window, Status Bar | Display |
  | View > Debug Console & Memory | Advanced |
  | Capture | Capture & States |

  Not carried over: "Hardware Properties..." (it opened this window) and "ROM Path..." (the ROM is typed, or clicked in the table of ROMs found, on the CPU page).
- On the Drives page the path boxes are a fixed 210 points, so each row's buttons fit the page (they were cut off at the right), and a CD-ROM's Eject button comes before its path, which is shortened in the middle.
- The question asked before quitting with unsaved changes is drawn whether the window is open or not (`panel::overlays`).
- F5 / F9 (quick save and load), F8 (debug drawer) and F11 (fullscreen) work as before (F5 and F9 also from a captured mouse since 2026-12-08, see the last section). F6 and F7 copy and paste text between the Mac and the host (see "Copy and paste" at the end of the application sections).

**Capture & States > Save Screenshot to File...** saves the Mac's picture as a PNG: the picture as the Mac draws it, at its own size, without the F12 window or the status strip (`capture::png`, compressed with `miniz_oxide`; `App::picture`). The dialog starts in `captures/` (git-ignored) with a dated name.

**Capture & States > Record Video to File... / Stop Recording** records that picture as an MP4 (`capture.rs`, `Recorder`).

- **Two encoders.** With `ffmpeg` on the `PATH` (or named by `MAC_FFMPEG`) the frames are piped to it (libx264, CRF 18) and the Mac's sound is written to a WAV beside the output and added as AAC when the recording stops. Without it, the encoder built into the app is used (the `openh264` crate, Cisco's encoder compiled from source, into an MP4 written with the `mp4` crate): video only, because there is no AAC encoder to go with it. The page says which one a recording would use.
- **Timing.** One frame of video for every two emulated frames (30.075 a second; time scale 6,015, 200 ticks a frame). The video's clock is the Mac's: at 2x or unthrottled the video still plays at the Mac's own speed, and the sound stays in step.
- **Encoding is on its own thread.** Up to eight pictures wait for it; if it falls behind, a picture is left out and the one before it is shown longer, so the length stays right. Stop Recording says how many were left out.
- **The size is fixed when recording starts** (made even, as H.264 needs). If the Mac changes its screen mode, later pictures are scaled to fit, centred on black.
- While recording, the title shows `[REC]` and the page shows the time recorded. Quitting finishes the file (`Drop for Recorder`).
- For scripts and checks, without dialogs: `MAC_RECORD=file.mp4` records from the first emulated frame and `MAC_SCREENSHOT=file.png` saves the picture, both when `MAC_CAPTURE_FRAMES` emulated frames (default 600) have run.

**Verified.** Unit tests: the PNG decodes to the same pixels; the built-in encoder's MP4 is read back (one H.264 track, the right size, a length equal to the emulated time) and its first frame decodes to the picture that went in; pictures of another size are fitted; ffmpeg's arguments and the WAV header; a missing ffmpeg is reported; the Capture & States page's buttons give `capture.screenshot` and `capture.record` (also while recording); the Drives page's floppy Create list opens and gives `fd.1.blank.800`; both pages were rendered and looked at; nothing is painted with the window closed. In the app (release build, `MAC_RECORD` and `MAC_SCREENSHOT`): 90 s of a Sawtooth start-up on a copy of the G4 test disk gave a 2,699-frame, 830 KB MP4 (89.74 s, 800x600) with no picture left out and a 1280x1024 screenshot of the desktop; emulation took 380 ms a second against 359 without recording. An SE with no disk gave a 512x342 video and screenshot.

**Not verified.** The ffmpeg path was not run: ffmpeg is not installed on the development machine (its arguments and the fallback when it is missing are tested, the encode and the sound are not). The recorded MP4s were checked by their structure and by decoding in the test, not played in a video player. The pages' buttons and their dialogs were not clicked in the running app (the tests click them in a headless render).

**To know.** OpenH264 is BSD-licensed, but Cisco's cover for the H.264 patents applies to the binaries Cisco distributes, not to a copy compiled from source as here: that matters if the app is given to others.

## The Advanced page: instruction cache size and timing log (2026-12-04)

F12 > Advanced (`panel/host.rs`, `advanced_page`) sets two things kept in the profile's `[advanced]` table (since 2026-12-06 the instruction cache is on the CPU, ROM & RAM page, `jit_cache`, shown for the G3 and G4; the timing log stays on Advanced) (`config::AdvancedCfg`). A profile without the table (every older one) loads with the defaults, and a profile at the defaults writes none.

| Key | Default | What it does |
|---|---|---|
| `jit_cache_pages` | 8192 | Pages of the G3's and G4's instruction cache, 4 KB of guest code each (see [ppc-core.md](ppc-core.md), "The cache's size is set per machine"). |
| `timing_log` | false | Write the per-second `MAC_TIMING` lines to a file. |
| `timing_log_path` | empty | That file. A relative name is inside the repository, as the profile's other paths; ticking the box with no name fills in `timing.log`. |

**The cache size.** Three presets (`config::JIT_CACHE_PRESETS`):

- Low, for 4-8 GB of host RAM: 1,024 pages (4 MB of guest code).
- Balanced, for 16 GB: 4,096 pages (16 MB).
- High, for 32 GB or more, the default: 8,192 pages (32 MB).

Custom takes any count from 512 to 16,384. The page shows the guest code covered (pages x 4 KB) and the host memory for its tables (about 13 KB a page). If the Mac's RAM and ROM have fewer pages than that (`panel::code_page_cap`: RAM / 4 KB, plus 1,024 for the G3's ROM or 4,096 for the G4's flash window), the page says the cache holds only those.

- The builder passes the size to the machine (`set_code_pages` on `BeigeG3` and `Sawtooth`).
- It takes effect when the machine is built, so Apply asks to restart, like other hardware changes. Machine > Hard Cold Reboot takes it too.
- A profile with a size outside 512-16,384 gets a validation warning on the Power Macs and is clamped.
- `PPC_JIT_PAGES=n` in the environment wins over the profile (clamped the same way). The page says so when it is set.
- The 68k Macs ignore the setting.

**The timing log.** Applied at once, without restarting the Mac (`builder::live_edits` treats it like a floppy change; `App::update_timing` starts, stops or moves the log). Browse... opens a save dialog. The environment wins over the profile (`config::timing_target`):

1. A non-empty `MAC_TIMING_LOG` writes to that file (relative to the directory the app was started in).
2. Otherwise `MAC_TIMING` prints to standard error.
3. Otherwise the profile's file, if `timing_log` is on and the path is not blank.

When either variable is set, the page says the log goes there and the setting is not used.

**Verified.** Three start-ups on a copy of the G4 test disk, 109 s each at `MAC_MIPS=100`, all with a profile asking for 1,024 pages and a timing log file:

| Environment | Pages evicted | Where the log went |
|---|---|---|
| Nothing set | 8,284 (the old 1,024-page cache had 8,048) | The profile's file |
| `PPC_JIT_PAGES=8192`, `MAC_TIMING_LOG` | 0 | The `MAC_TIMING_LOG` file (the profile's file was not touched) |
| `PPC_JIT_PAGES=512`, `MAC_TIMING=1` | 16,820 | Standard error |

The page is drawn by the test `ui::...::the_advanced_page_is_drawn` (`UI_SHOT=<dir>` writes `advanced.ppm`; it was looked at). **Not verified:** clicking through the page in the running app (the radio buttons, the custom value, Browse...).

## The Power Macs' instruction rate follows the host (2026-12-03, night)

The G3 and G4 used to run at a fixed 100 MIPS of guest time (`DESKTOP_MIPS`, chosen for the interpreter), which left a JIT-compiled G4 at 60 fps using about half the host's time and Alpha Centauri sluggish when moving units (a real 450 MHz 7400 retires several times that). `Pace` in `main.rs` now moves the rate while the machine runs at normal speed (`speed = 1`; not while fast-booting or at other speeds):

- The rate starts at `DESKTOP_MIPS` (100), which is also its floor, and never exceeds the processor's clock (`Mac::mips`: the G4's PLL setting, 450 for the default preset; `REAL_MIPS` 266 on the G3, so 250 there).
- It moves in steps of 50, the time base's rate in MHz, so the divider stays whole (the Blue and White G3's time base was 10 MHz from 2026-12-13, which divided the same steps; since 2026-12-23 it is 14 MHz and never fewer than nine instructions a tick, so `set_mips` gives that board the multiple of 14 at or under the rate asked and at least 126: the pace's 100 is 126 there, 150 is 140, 250 is 238. Not re-measured in the app; ppc-g3.md, the last section).
- It goes up a step after 30 frames whose average emulation time, scaled to the next step, would stay under 80% of a frame (70% at first; Alpha Centauri's map takes 52% at 100 MIPS on the test host, so the rate never left 100 there).
- It goes down a step when that average is over 90%. After three frames in a row over 95% it drops towards the rate that would have taken 80%, by at most 100 MIPS (`PACE_DROP`, since 2026-12-04); if the frames stay over, it drops again every three frames, so 450 to 100 takes 12 frames. Before, it dropped the whole way at once: in a `MAC_TIMING` log from Alpha Centauri a burst of compiling (64 of 174 seconds had a frame over 25 ms) sent the rate to 100, where it spent 69 of the 174 seconds climbing back 50 at a time. At start-up, where the overrun lasts, the change makes no difference (24 seconds of 107 at 100 before and after).
- `MAC_MIPS=n` holds it at `n` (rounded down to a multiple of 50).
- The status strip shows it after the load (`CPU 51% 250 MIPS`), and the `MAC_TIMING` line ends with it.

A frame stays a sixtieth of a guest second whatever the rate: `Sawtooth::set_mips` and `BeigeG3::set_mips` set the time base's divider to `mips / 50`, so the time base stays at 50 MHz of guest time. The Mac OS measured that rate at start-up against KeyLargo's timer, which keeps device time. A higher rate is therefore a faster processor, and the clock, the timers and the 60 Hz frame are unaffected.

*Measured* on a copy of the G4 test disk at start-up (100 s, `MAC_TIMING`):

| Stretch | Rate | Frame rate | Emulation |
|---|---|---|---|
| Quiet | settled at 250 MIPS | 60 fps | 75–77% of each second |
| Heavy stretch after start-up (the JIT compiling 20,000–44,000 blocks a second, see [ppc-core.md](ppc-core.md)) | stayed at the floor of 100 | 36–60 fps | — |

The heavy stretch is unchanged from before: its cost is compiling, about half of it changing the code chunk's memory protection (5 µs a writable/executable flip pair on a 256 KB chunk, 3.6 µs on one 4 KB page, on the development host).

*Not verified:*
- Alpha Centauri itself.
- The guest's clock against the host's over a long run at a raised rate.
- The G3 at raised rates (its sound start-up boost, `sound_boost`, still runs at `REAL_MIPS` with the divider unchanged).

## Copy and paste of text between the host and the Mac (2026-12-04)

`clipboard.rs`; F6 and F7 (captured or not, so they no longer reach the Mac), and Capture & States > Clipboard (text).

**F7, host to Mac: the text is typed.** The host's clipboard text (`arboard`) becomes key presses on the Mac's keyboard, wherever the Mac's insertion point is (`clipboard::keys`, `Typist`, stepped once per emulated frame in `App::run_frames`). A key goes down on one frame and up on the next, and Shift changes on a frame of its own: about 30 characters a second. No software is needed in the Mac and every system takes it.
- US keyboard layout: every printable ASCII character, Return for a line end of any kind, Tab. Typographic quotes, dashes, the ellipsis and the no-break space become their plain forms. Anything else (accented letters, other scripts) is left out and counted in the note shown.
- At most 10,000 characters a paste (`PASTE_LIMIT`). F7 while it types stops it and lets go of the keys.
- The Mac's own key layout and Caps Lock apply: a Mac set to another keyboard layout gets other characters.

**F6, Mac to host: the Mac's clipboard is read from its memory.** `clipboard::scrap_text` follows the Scrap Manager's globals: `ScrapSize` `$960`, `ScrapHandle` `$964`, `ScrapState` `$96A` (above 0: in memory), then the scrap's items (type, length, data padded to an even length) for `TEXT`. MacRoman becomes Unicode and carriage returns line feeds. When the desk scrap has no text, TextEdit's scrap (`TEScrpLength` `$AB0`, `TEScrpHandle` `$AB4`) is used.
- **Addresses are the Mac's logical ones** (`Mac::scrap_text`): the 68k machines through `Guest68k::g8` (the IIci's low memory is not at physical 0: its video takes the start of bank A), the Power Macs through the processor's translation (`Peek`, `Space::Virtual`). Master pointers are masked to 24 bits on the compact Macs, the IIci, and the Quadra while `MMU32bit` (`$CB2`) is clear.
- **Sixteen frames, the commonest reading** (`ScrapPoll`): the globals are those of the program running at the instant of the reading. On a copy of a Mac OS 9.2.2 test disk, with text copied in SimpleText, 298 of 300 frame-end readings gave the text and 2 the Finder's empty clipboard.
- Text only. A scrap the Mac keeps on disk (the Clipboard file) is reported, not read.

**Verified.** Unit tests: the scrap's items, the 24-bit mask, TextEdit's scrap, the errors; the keys for all 95 printable ASCII characters; the typist's order of events; the poll. Boots (`--release`): a IIci with System 7.0.1 takes `Notes 1+2=3 (ok?) ~A_z` typed into the Finder's name field and gives it back after Command-A, Command-C; a G4 from the Mac OS 9.2.2 CD gives back "Utilities" after the Finder's Command-C on that icon (selected by typing "ut" through the typist). One-off on a copy of the G4 test disk: two lines with a URL typed into SimpleText came back exactly.

**Not verified:** the host's clipboard itself (`arboard` setting and getting text was not run: the clipboard held a picture when it was tried, and it was left alone); F6 and F7 pressed in the running app; the Beige G3, the compact Macs and the Quadra with a real copy; text copied in a browser in the Mac (Internet Explorer, Classilla) or in programs that keep a private clipboard until they are switched out.

## PCI cards in the Power Macs' slots (2026-12-04)

`[slots.pci]` in a profile puts a card in a PCI slot by name: `A1`, `B1`, `C1` on the Beige G3, `2`, `3`, `4` on the G4. Cards are named as in `mac_devices::pci::Card::NAMES`; so far only `usb` (an OHCI USB card with two ports). A table without cards is left out of the saved profile.

- **Expansion Slots page:** for the Power Macs it shows the PCI slots, each with a card menu, and a line per card. A change takes effect at the next start, since the panel's live edits are only floppies, discs and the timing log.
- **`validate`:**
  - a slot the model does not have, or a card that does not exist, blocks the profile;
  - a `usb` card on the G3 gets a warning: Open Firmware finds it, but Mac OS 9.2.2 has no USB family there (see [ppc-g3.md](ppc-g3.md), Phase 1).
  - `Limits::pci_slots` lists the slots, and a test keeps those names equal to `ppc_g3::PCI_SLOTS` and `ppc_g4::PCI_SLOTS`.
- **`build_g3` / `build_g4`:** each card goes into its slot (with a warning if it cannot). On the G4, `sync_slot_probe` then runs on the loaded NVRAM: the `nvramrc` line that has Open Firmware probe the slots goes in while a card is in, and comes out when none is. The NVRAM image in `pram/nvram-g4sawtooth.bin` keeps the line between sessions.
- **Input:** the desktop's keyboard and mouse stay where they were (USB on `usb@18` on the G4, ADB on the G3). Nothing is plugged into a card's ports from the desktop yet.

**Tests:**
- `config` `pci_cards_round_trip_and_stay_out_of_profiles_without_them`;
- `validate` `pci_cards_go_in_the_power_macs_own_slots`;
- `g4_tests::a_pci_card_in_the_profile_goes_into_the_g4_with_its_probe_line` (the card in slot 3 and the line in the NVRAM, then out again without the card; needs the G4 ROM).

**Not verified:** the page and a card in the running app (no window was opened).

## Expansion ROMs and ROM-backed PCI cards (2026-12-04, Phase 2)

**Profiles:**
- `[slots.pci]` takes `usb`, `scsi-53c875` and `rage128-pci` (`mac_devices::pci::CARDS`).
- `[slots.pci_rom]` names a card's expansion ROM file per slot. A card that needs a ROM and has none named gets the first fitting one in `roms/PowerPC/expansion/` (`config::pci_card_rom`: an Open Firmware image for one of the card's PCI IDs).
- `[slots.pci_scsi."slot"]` maps SCSI IDs `0`-`6` to the disks on a SCSI card: sparse images only, used in place, because raw images on the card are not written back yet.

**The system ROM list** (`rom_db`) no longer shows expansion ROMs; see [ppc-g4.md](ppc-g4.md), Phase 2.

**Expansion Slots page:** for each PCI slot with a card:
- the ROM in use: file, PCI IDs, size, the image kinds and its problems (a partial dump, in amber), or why the card cannot start (in red);
- "Choose ROM..." (`pci.<slot>.rom`) and "Automatic";
- for a SCSI card, IDs 0-6 with "Choose..." (`pci.<slot>.disk.<id>`) and "Remove".

The choices go into the panel's draft and take effect at the next start, like the cards.

**`validate`:**
- Blocks: a card that needs a ROM without a usable one (none found, not an option ROM, or a ROM for other PCI IDs), disks for a slot without a SCSI card, an ID outside 0-6, and a missing or raw image.
- Warns: a partial dump, a ROM chosen for an empty slot, and what is known about each card (the USB card on the G3; the Rage 128's second screen not shown; the 53C875: a disk on it needs a SCSI Manager 4.3 driver, so a blank one initialized by Drive Setup, not an HD SC Setup or Pack Folder disk; it works under Mac OS 9.2.2 on both machines, see ppc-g4.md and ppc-g3.md).

**`build_g3` / `build_g4`:** `pci_cards` puts each card in with its ROM and a SCSI card's sparse disks.

**Tests:**
- `config` `pci_cards_round_trip_and_stay_out_of_profiles_without_them` (now with `pci_rom` and `pci_scsi`);
- `validate` `pci_cards_go_in_the_power_macs_own_slots` (ROM checks with made-up ROMs; sparse versus raw disks; IDs);
- `pci_card_tests::a_scsi_card_goes_into_the_g3_with_its_rom_and_disk`;
- `g4_tests::a_rom_backed_card_finds_its_rom_in_the_expansion_folder`.

**A second screen:** Mac OS 9.2.2 on the G4 uses a `rage128-pci` card as a second monitor, but the app has one window with one surface and shows only the main screen. What it would take is in [ppc-g4.md](ppc-g4.md), Phase 2, "What a second screen needs in the app".

**Not verified:** the page and file dialogs in the running app (no window was opened).

## Web frontend

`mac-web` is a wasm-bindgen wrapper (`Emulator`) plus `web/` (index.html, main.js canvas/input glue, an AudioWorklet ring buffer). Web frontend: `rustup target add wasm32-unknown-unknown`, `cargo install wasm-bindgen-cli --version 0.2.130 --locked` (must match the `wasm-bindgen` crate in Cargo.lock), then `sh scripts/build_web.sh` and `python -m http.server -d crates/mac-web/web 8080`; open http://localhost:8080, pick a ROM (and optionally a floppy), Start. Click the canvas to capture mouse/keyboard (Ctrl+Alt releases). `cargo test -p mac-web` runs the wrapper natively.

## 2026-12-05: creating a disk for the PCI SCSI card

On the Expansion Slots page a `scsi-53c875` card has a "New disk size" field (MB, 20 MB to 128 GB, default 2,048; kept per slot in the panel's egui memory) and a Create... button on each SCSI ID's row. Create... sends `pci.<slot>.create.<id>.<MB>`; `App::pci_choice` asks where to save (`disks/SCSI_Card_<size>_ID<id>.hda`), creates a blank sparse image of that size and puts it at that ID in the draft, with a toast saying to initialize it with Drive Setup (a blank disk is what the card needs: Drive Setup puts the SCSI Manager 4.3 driver on it). `actions::size_name` writes sizes as `2GB` or `200MB`.

Checked offscreen through the real panel code (`ui::tests::the_expansion_slots_page_shows_rom_states_and_creates_card_disks`, `page_shot_of`; `UI_SHOT=dir` saves the pictures): the ROM line in red ("Cannot start", a ROM for 1002:5245 in a SCSI card's slot) and in amber (a cut ROM, with the footer's warning), the seven ID rows with Choose..., Create... and Remove, Create... giving `pci.2.create.0.2048`, and a size typed into the field (8192) going with the command. The page scrolls inside the panel, which keeps its own height in a taller window.

Not verified: the save and open dialogs themselves (native; not run headlessly) and the page in a window on screen.

## 2026-12-05: the start-up disk; the second screen

**Start-up disk** (`Profile::boot_device`, TOML `boot_device`, left out while empty; `config::BootChoice`, `config::boot_device_path`):
- Choices: Automatic (empty: the NVRAM's own `boot-device`, as Open Firmware or the Startup Disk control panel left it), Internal hard disk (`hd`), CD-ROM drive (`cd`), a disk on the Beige G3's own SCSI bus (`scsi:<id>`, 2 to 6; since 2026-12-24), a disk on a PCI SCSI card (`pci-scsi:<slot>:<id>`; the G4, and since 2026-12-26 the Beige G3), or an Open Firmware path written as it is.
- On the Drives page (G3 and G4) a "Start-up disk" list offers them (with each disk configured on a 53C875 card, on the Beige G3 and the G4 (AGP Graphics)) and a path field for the last; a line under it says what goes into the NVRAM. On the Expansion Slots page a card disk's row has "Start from it" on the G4 and the Beige G3 ("start-up disk" once chosen).
- `build_g4` writes the resolved path (`ppc_g4::BOOT_HD`, `BOOT_CD`, `scsi_card_boot_path`) into the NVRAM's `boot-device` after loading `nvram-g4.bin`; on the Beige G3 `build_g3` gives the ROM the start-up disk's PRAM record (`config::startup_record`: the ATA disk, the CD, SCSI IDs 2 to 6, a card's disks) and writes an Open Firmware path only when one is chosen as such; see [ppc-g3.md](ppc-g3.md)).
- `validate`: a card disk as start-up disk is blocked without that slot, a 53C875 card in it, a usable ROM, or an image at that ID; warnings for the internal disk or CD chosen without one, a path that does not look like one, a card's disk on the Blue and White G3 and the G4 (PCI Graphics) (ignored), an empty or impossible SCSI ID on the Beige G3, a `scsi:` choice on another model, and the setting on other models (ignored).
- Tests: `config::tests::the_start_up_disk_choice_reads_back_and_resolves_per_model`, `validate::tests::a_card_start_up_disk_needs_the_card_its_rom_and_the_disk`, `g4_tests::the_g4_writes_the_profiles_start_up_disk_into_its_nvram` (built only; the cold start itself is `ppc-g4`'s), `ui::tests::the_start_up_disk_is_chosen_on_the_drives_and_slots_pages` (offscreen: the list, choosing the card's disk, "Start from it").
- Layout fix found with the offscreen pictures: a card disk row with a long path ran past the panel and cut off "Remove"; the row now shows the file name (shortened in the middle), with the path on hover.

**The 68k Macs' start-up SCSI ID** (2026-12-11, for the test matrix's M03 and M04; `Profile::startup_scsi_id`, TOML `startup_scsi_id = 0`..`6`, left out while unset):
- Unset, the ROM chooses as a real Mac does: the start-up disk record in PRAM (XPRAM `$78`-`$7B`, `DefaultStartup`), which the Startup Disk control panel writes, or else the highest SCSI ID with a System on it. So a profile with a System disk at ID 0 and another System (a Disk Tools folder, say) at ID 1 starts from ID 1 on a blank PRAM.
- Set, `builder` calls `Mac::set_startup_scsi_id` after loading `pram-<model>.bin`. The SE, Classic, IIci and Quadra 700 hand the record (drive `$FFFF`, driver refnum `$FFDF - id`; `mac_devices::rtc::startup_record_for_scsi`) to the RTC, which puts it into PRAM at the ROM's reads of `$78` in each power-on (`Rtc::startup_record`), until a read finds the extended PRAM signed (`NuMc` or `Bugs` at `$0C`, `rtc::PRAM_SIGNATURES`). The Quadra's ROM reads `$78` once before checking the signature. On a blank PRAM it then resets the extended PRAM, which writes ID 0's record, and reads `$78` again. The record that only the first read saw was lost; M05 found this (quadra-700.md). It is written cleanly, and the rest of PRAM is unchanged. The setting wins over a choice made in the Startup Disk control panel, at every cold start. On the G3 and G4 it does nothing (they use `boot_device`, above).
- F12 > Drives (68k Macs, and since their models came the 6100, 7100, 8100 and 8500): a "Start-up Disk" group with a list, "The Mac's own choice" and "SCSI ID n" for each ID with a disk (`panel::startup_scsi_id`). Since 2026-12-26 also "SCSI ID n (CD-ROM)" for a drive with a disc: the ROMs start from it like a disk. On the LC 580 and the Power Macs the choice did nothing at the first start with a blank PRAM until then (docs/power-mac-pdm.md, last section); there and on the 8500 it goes in when the ROM reads it (`Cuda::startup_record`, `TntBus::startup_record`). Tests: `scsi_cd_start_tests` (with the ROMs), `ui::tests::the_scsi_macs_start_up_choice_lists_the_disks_and_the_cd`.
- `validate` warns (never blocks) for an ID above 6, an ID with no disk, and the setting on a Power Mac.
- Tests: `rtc::tests::the_startup_record_is_put_in_at_the_first_read_of_its_address`; `validate::tests::the_start_up_scsi_id_needs_a_scsi_mac_and_a_disk_or_disc_at_that_id` (also the TOML round trip); the M03 (Classic) and M04 (IIci) matrix tests start from ID 0 through it, with a second System disk at ID 1 on the Classic.
- The M05 matrix test starts the Quadra 700 from ID 1 through it, on a blank PRAM.
- **Not verified**: the list on the Drives page in a live window.

**Second screen** (`second.rs`, `SecondScreen`; `Mac::second_screen`; `PciSlots::display_card`):
- While the running machine has a display card in a slot (a PCI Rage 128, a Voodoo4 or 5, the Anubus Virtual Display), a second window ("... - second screen") shows the card's picture: the chip model's `render_xrgb` (8-bit modes through the palette, the hardware cursor drawn), taken once per machine frame and drawn with softbuffer, placed in the window as the main window's scale places its picture (`viewport::picture`, then `second::scale_into`; nearest pixel), black while the card has no mode. A new picture size sizes the window to it once. Since 2026-12-09 a frame in which the picture did not change is not drawn again, and whether there is a card is asked without converting its picture (`Mac::has_second_screen`); see [anubus-display.md](anubus-display.md), "With a Voodoo4 or Voodoo5".
- A Voodoo4 or Voodoo5 showing full-screen 3D has the main window while it does (2026-12-09; the same section).
- The Anubus Virtual Display's built-in 3D (`[slots] anubus_3d`, the 3D group in its slot on the Expansion Slots page, the notes in Status) is in [anubus-display.md](anubus-display.md), "Built-in 3D"; its picture has the main window like a Voodoo2's. The engine's texture memory (`[slots] anubus_3d_texture_mb`: 4, 8, 16 or 32 MB a texture unit, 16 when not written; the combo under the tick box) is in the same file, "The engine beyond a Voodoo2 card"; the engine as a pair of boards for 3dfx's drivers at 1024x768 (`[slots] anubus_3d_pair`, the tick box under the texture memory) in "The engine as a pair of boards".
- It opens with the machine (after the main window), closes when the machine no longer has the card (another profile) and with the app; closing it keeps it closed until the card goes and comes back.
- Input stays with the main window: the second window's events go to `App::second_screen_event` only (drawn, closed); a click in it gives the focus back to the main window (moving and sizing it by its frame is left alone). The Mac OS moves the pointer onto the second screen itself (past the main screen's right edge in its default arrangement). Clicking the second window releases a captured mouse (the main window loses the focus for a moment).
- Tests: `second::tests::a_picture_fills_the_window_with_its_proportions_kept`, `g4_tests::a_pci_display_card_is_the_second_screen`; the picture under Mac OS 9.2.2 is `ppc-g4`'s `the_mac_os_extends_its_desktop_onto_a_pci_rage_128`.

**Not verified (needs a look at a real screen):** the second window itself (opening, its size and position, the picture updating, closing on a profile switch, focus going back to the main window on a click, mouse capture after that); key presses while the second window has the focus (they go nowhere); the second window in fullscreen mode (it stays a window); HiDPI scaling of the second window.

## 2026-12-05: 3dfx cards

- `[slots.pci]` takes `voodoo2` (no ROM), `voodoo4` and `voodoo5` (their Mac ROMs; the automatic lookup prefers a file whose name has the card's name, as the two share PCI IDs). The Expansion Slots page lists them with the others.
- Pass-through: the G3 and G4 wrappers' `refresh` take a Voodoo2's front buffer while its video output is on (`PciSlots::passthrough`), so the main window, screenshots and video show the 3D picture, and the display card's again when it goes off (`g4_tests::a_voodoo2_takes_the_main_screen_while_its_output_is_on`).
- The Voodoo4/5 is a display card for the second window like the PCI Rage 128 (`PciSlots::second_screen`).
- `validate` warns: the Voodoo2 shows only while a 3D program drives it and needs its extensions (Quake II draws on it, untextured: the beta 5 renderer misreads OpenGL 1.2.4's texture objects, see ppc-g4.md); with MacVoodoo's extensions the Mac OS uses a Voodoo4/5 as a second monitor in the second window (see ppc-g4.md: its desktop drawn through the 2D engine and command FIFO since 2026-12-05; before that the warning said the card stayed blank and took the menu bar); its 3D engine is not modelled; a Voodoo4 ROM chosen for a Voodoo5 card (by its file name) or the reverse.
- Not verified: Quake II on the Voodoo2 in the app's window (checked headless by `--test voodoo`). `configs/test/test-quake2-voodoo2.toml` (named "TEST: ...", git-ignored like all profiles) starts the G4 with a Voodoo2 in slot 4 from `disks/Test_Quake2_Voodoo2.hda`, the test's disk written out with `VOODOO_DISK_OUT` (an absolute path): Mac OS 9.2.2, the Voodoo2 extensions, no ATI OpenGL renderer, Quake II in Startup Items set for OpenGL and the first demo.

## 2026-12-05: the Drives page on the Power Macs

- The G3 and G4 have two ATA hard disks and one ATAPI CD-ROM drive, but the page showed seven SCSI IDs, each with a CD-ROM line: disks at IDs 2-6 were not attached, and of several CD images only the lowest ID's went in the drive, so mounting a disc at another ID did nothing (and the disc in use was hard to tell). Now the page shows "Hard disk", "Hard disk 2", one "CD-ROM drive" line (Mount, Eject, the disc), and, for reference, the disks on PCI SCSI cards, which are changed on the Expansion Slots page. On the Power Macs a disc put in replaces the one there whatever its ID (`Profile::set_scsi_cd`; a profile's CD images stay keyed by SCSI ID, a new one at `POWER_MAC_CD_ID` 3); test `a_power_mac_has_one_cd_drive`.
- Not verified: the page in an on-screen window.

## 2026-12-05: Quake II in the app; the Windows key while captured

- A live run of the test profile: Quake II on the Voodoo2 in the main window at 60 fps (150 MIPS), as in the headless test (untextured, earlier frames showing through).
- Win+Q opened the Windows Start menu although the mouse was captured, and the window lost the focus (so the capture); Quake II's main menu was up behind it (drawn untextured: white bars), which looks like a hang, since the menu takes only the keyboard and hides the pointer. The keyboard hook that swallows the Windows key runs on the emulator's thread; Windows silently removes a low-level hook that once kept it waiting past its timeout. Now the hook is put in again every two seconds while captured (`winkeys::refresh_hook`). Not verified on screen; that the hook had been removed is a guess (nothing tells the app). Superseded on 2026-12-30 (last section): the hook has a thread of its own.
- The Expansion Slots page tests' click positions moved down with the three new card descriptions.

## 2026-12-05: the window's size while a Mac starts ("desktop" scale)

- With `scale = "desktop"` and no `crt` size, the window waits for the Finder's menu bar to learn the desktop's mode; until then it took the mode on the screen (Open Firmware's 800x600 on the G4), doubled, and the doubling was checked against the whole monitor, so the window plus the status strip came out taller than the screen (the strip squeezed) until the desktop came up. Now the desktop's last mode is kept per model in `configs/desktop-<model>.txt` and the window opens at it; and the doubling is checked with the status strip and about 96 pixels for the title bar and taskbar (`WINDOW_FRAME`). A `crt` size still wins. Not verified on screen.
- Found: `tests::clipboard_tests::an_icons_name_comes_back_from_the_g4s_clipboard` (Mac OS 9.2.2 from its CD) depends on `pram/nvram-g4sawtooth.bin`, which every G4 profile shares and the app saves: after live runs of the Quake II test profile it no longer reaches the Finder (no `Utilities` on the clipboard), and with that file moved aside it passes. What in the saved NVRAM stops the CD start was not looked into (its `boot-device` is the usual `hd:,\:tbxi`; the Mac OS's own start-up disk setting is a candidate). (No CD but Alpha Centauri's had been used since installing 9.2.2: the saved NVRAM carries those start-up settings.) Now the saved machine state (PRAM, the G3/G4 NVRAM, the desktop's last mode) is under `config::state_dir()`: `configs/` in the app, an empty folder of its own in this crate's tests, so the machine tests start from first power-on; the test passes with an app's saved file in place.

## 2026-12-05: the Expansion Slots page test's failures, found

- `ui::tests::the_expansion_slots_page_shows_rom_states_and_creates_card_disks` failed now and then (seen with four test threads, but not caused by them): its ROMs are in a temp folder named with the process ID, the folder's path is in the page's red error line, and the line wraps by its length. A 4-digit process ID wrapped it one way, a 5-digit one the other; every row below moved by a line and the click on Create... missed. The folder's number is now always five digits (`{:05}` of the ID); six runs with four threads passed (failing two in three before).

## 2026-12-05 (night): Quake II's world on the Voodoo2

- The Voodoo2's setup unit culled by the wrong sign, so Quake II's walls were never drawn and earlier frames showed through ("trails"). Fixed in the model (ppc-g4.md, "Quake II textured"): the test profile now shows the whole world, untextured (white walls) with the stock renderer. Not verified in the app's window.
- Textures need the 3dfx renderer patched (it reads the texture name where an older Apple OpenGL kept it). The headless test does that on its own disk with `Q2_PATCH_RENDERER`; the test profile's disk (`disks/Test_Quake2_Voodoo2.hda`, written by `VOODOO_DISK_OUT`) gets the patched copy only if written with that variable set too: `configs/test/test-quake2-voodoo2-textured.toml` ("TEST: Quake II textured ...", git-ignored) starts from `disks/Test_Quake2_Voodoo2_Textured.hda`, written so. The app changes no one's disk.
- Verified in a live app run (release, the textured profile): Quake II textured and lightmapped at 640x480, about 27 fps with the status bar at 45% speed. The red full-screen tint seen while taking damage is Quake II's damage blend and comes and goes as it should; the main menu draws properly. The game is very slow (seen in the live run): emulation runs at about 45% of real time. Profiled headless (ppc-g4.md, "where Quake II's time goes" and the section after): the Voodoo2's software rasteriser was 80-85% of it; it now takes about half the time, with identical pictures. Not re-checked in the app. The untextured profile was not re-run in the app.
- The Voodoo2 can draw on the host GPU (ppc-g4.md, "the Voodoo2 drawn on the host GPU"): the app is built with mac-devices' `gpu` feature, and `VOODOO2_RASTER=compute` (or `render`) in the environment when the app starts picks the rasteriser for every Voodoo2 it makes; without an adapter the card stays on the CPU. Headless, Quake II's demo runs about four times as fast on either. Not tried in the app's window. The profile and the Expansion Slots page choose it now (next section); the variable still wins.

## 2026-12-05 (late night): the Voodoo2's rasteriser on the Expansion Slots page

- With a Voodoo2 in a slot, the Expansion Slots page shows a "Rasteriser" row under the card: CPU (reference), GPU compute, GPU render, with what each costs. It sets `[slots] voodoo2_raster` (`compute`, `render`; left out for the CPU, the default), one setting for every Voodoo2 in the profile. Applied while the Mac runs it is a live edit (`LiveEdits::raster`): the running cards switch at once and the Mac keeps running; otherwise the cards take it when they are made.
- Under it: "Drawing now:" what draws the running card in that slot (`PanelCtx::raster`, from `Mac::voodoo2_status`: the backend, the GPU adapter, the note), in amber "The GPU rasteriser could not be used: ..." when the card fell back to the CPU (no adapter, a shader that failed to build), "Apply to switch." while the choice differs from what runs, "The card is not running" when it is only in the draft. An amber line says when `VOODOO2_RASTER` is set in the environment (it is used and the setting is not), and when the build has no GPU rasteriser (mac-devices without `gpu`).
- A Beige G3 save state loaded in the app keeps each Voodoo2's rasteriser (ppc-g4.md, same date).
- Tests: `ui::tests::the_voodoo2_rasteriser_is_chosen_and_reported_on_the_slots_page` (the fallback's reason in amber, nothing amber while the GPU draws, clicks on GPU compute and CPU set the draft), `config::tests::the_voodoo2_rasteriser_round_trips_and_defaults_to_the_cpu`, the live-edit test, and `g4_tests::a_voodoo2_takes_the_main_screen_while_its_output_is_on` on each backend.
- `configs/test/test-quake2-voodoo2-textured.toml` (git-ignored) now asks for GPU compute.
- Not verified: the page and a GPU backend in the app's window with Quake II running.
## 2026-12-05 (late night): Quake II on the Voodoo4/5

- The Voodoo4/5's second screen now shows the card's overlay when the desktop is off and the overlay on (`Vsa100::frame`), which is how MacVoodoo's OpenGL shows its frames: Quake II's 3D picture appears in the second screen's window. *Since 2026-12-07 (last section) the card can draw on the GPU too, and the Expansion Slots page's Rasteriser row covers it.* (Was: the card drew on the CPU only.)
- `configs/test/test-quake2-voodoo4-textured.toml` (git-ignored, "TEST: Quake II textured on the Voodoo4 ...") starts the G4 with a Voodoo4 in slot 4 from `disks/Test_Quake2_Voodoo4_Textured.hda` (written by the `--test voodoo` disk builder with `VOODOO_DISK_OUT`: MacVoodoo's extensions, its renderer patched, Quake II in Startup Items). The app's G4 always has its Rage 128, so Quake II's DrawSprocket asks which display to use: pick the small one (the Voodoo4) and OK. Seen working in the app's window (2026-12-06); the headless tests run without the Rage 128 (ppc-g4.md, same date).
## 2026-12-06: from the Linux test session (CachyOS, Hyprland, RTX 3060)

Reported in `TESTING.md` on the `linux-testing` branch (based on `34cef71`, before the Voodoo4/5 3D work):
- **File dialogs panicked on Linux** ("there is no reactor running ... Tokio 1.x runtime"): rfd was built with `xdg-portal` and `tokio`, but its blocking `FileDialog` runs the portal call outside any Tokio runtime. Fixed on that branch (`6cbc801`): the Linux-only rfd line uses `async-std` instead (Cargo.lock loses Tokio's portal pieces); a picker was opened and a floppy inserted in a live run. Cherry-picked to main (`5a9c70b`); `cargo build --locked` and clippy pass on Windows with that lock file.
- **The picture is soft under a tiling window manager**: Hyprland sets the window's size (about 1900x1040 on a 1080p screen), and the app fits the picture to it at a fractional scale: 0.97 for a 1280x1024 Mac desktop (box-filtered), 1.30 at 1024x768 (bilinear), 1.03 full screen. Now the Display page's Sharp option (below).
- `ui::tests::the_expansion_slots_page_shows_rom_states_and_creates_card_disks` fails on Linux: the error line holds the temp folder's path, which wraps differently, and the clicks miss by 15 px. Fixed (below): the test clicks where the page drew its targets.
- Both Voodoo2 GPU rasterisers work there (Vulkan on the RTX 3060): in the app GPU render ran Quake II at 96-98% speed, GPU compute at 83%.
## 2026-12-06: Sharp scaling; the slots-page test finds its buttons

- *Superseded 2026-12-07 (area average, last section): Sharp no longer letterboxes at a whole number; the picture fills the window and only the filter changes.* **Sharp** (Display page check box "Sharp: scale by whole numbers"; profile `sharp = true`, left out while off; command `view.sharp.on`/`off`, taken at once). With it the picture is scaled by the largest whole number that fits the window and centred with the dark background (`0x101010`, both presenters) around it, also with the Fit and Desktop (CRT) scales, which otherwise stretch it to the window by any factor and filter it; a picture larger than the window is still shrunk to fit (filtered). One decision for both presenters: `gpu::picture_fit` (then `gpu::picture_rect` as before). For windows sized by hand or by a tiling compositor (Hyprland gave a 1900x1040 window on a 1080p monitor: 1280x1024 was shrunk to 0.97). Tests: `gpu::tests::sharp_scales_by_whole_numbers_and_shrinks_only_what_does_not_fit` (the Hyprland numbers), `config::tests::sharp_scaling_round_trips_and_is_off_by_default`, `ui::tests::sharp_scaling_is_toggled_on_the_display_page`, the menu parse test. Not tried in the app's window yet (Windows or Hyprland).
- **The panel's tests find what they click**: in test builds, `panel::note_rect` records where each command button (`cmd`, by its id), the PCI disk-size field (`pci.<slot>.disk-size`), "Start from it" (`pci.<slot>.start-from.<id>`) and the Sharp box (`view.sharp`) were drawn, with the part of the page then showing; `ui::tests::widget_at` gives a target's centre and fails clearly when it is scrolled out of sight. `the_expansion_slots_page_shows_rom_states_and_creates_card_disks` also puts the ROM that fits in slot 2 (whose rows it clicks) and the other card's in slot 4, so the path-holding "Cannot start" line is below them; it passes with the default, a 107- and a 212-character temp folder (`TMP`). `the_start_up_disk_is_chosen_on_the_drives_and_slots_pages` finds "Start from it" the same way (its Drives-page list still clicks by position).
- **A second floppy on a floppy-booted Classic**: not a fault of the drive emulation; System 6.0.8 fills the Classic's system heap (compact-macs.md, same date).

## 2026-12-07: Sharp fills the window with crisp pixels (area average)

From the Linux report (`linux-testing`'s TESTING.md): with whole-number Sharp, a maximised 1900x1026 tile showed a 1024x768 game at 1x (about 40% of the window) and 800x600 at 1x (25%); and under the status strip (about 1004 px high) the 1280x1024 desktop did not fit at 1x, so it was shrunk and filtered as before.

- **Now:** Sharp does not change where the picture goes; Fit and Desktop fill the window as without it. It changes the filter when the picture is enlarged by a fraction. Instead of bilinear, each window pixel takes the area average of the Mac pixels it covers: a Mac pixel stays a flat block, and only a window pixel that straddles the edge between two Mac pixels blends them, each by the exact share of the window pixel it covers (integer arithmetic, so the weights are exact at any size). *Corrected the same day: the first version was sharp-bilinear (enlarge by the next whole number with nearest sampling, then filter down); its edge weights only approximate the coverage. The area weights come from the CachyOS session's `origin/sharp-bilinear` commit fc390db.* At a whole-number scale it is exactly nearest. A picture shrunk to fit (the 1280x1024 desktop under the status strip) is averaged over each pixel's footprint either way: no filter makes a 0.97x picture crisp; hiding the status strip gives 1x there.
- **Code:**
  - `gpu::picture_fit` lost its `sharp` argument. (Since 2026-12-08 the presenters place the picture with `viewport::picture`, which uses it.)
  - `gpu::picture_filter` chooses `Filter::Nearest`, `Smooth` or `Sharp` (the shader's `misc[1]`: 0, 1, 2).
  - `gpu::sharp_tap` is the per-axis reference: the texel and the next one's weight. The shader's `area_axis` is the same in WGSL; both compute, for window pixel `i`, the first Mac pixel `i*src/dst` and, when the pixel crosses into the next one, that one's share `((i+1)*src - x1*dst)/src`.
  - `gpu::sharp_scale` draws a picture this way on the CPU. The software presenter uses it for Sharp, converting a 1-bit screen to words first; elsewhere it still samples the nearest pixel, Fit included.
  - `Renderer::render`, `render_to_vec` and `Gpu::present` take `sharp`.
- **Label:** "Sharp: crisp pixels at any size", with a tooltip saying what it does.
- **Tests (`gpu::tests`):**
  - `sharp_fills_the_window_and_only_changes_the_filter`: the Linux window's numbers, 1024x768 to 1338x1004 sharp, 1280x1024 to 1255x1004 averaged, 640x480 at 2x nearest.
  - `sharp_taps_blend_only_the_pixel_on_each_edge`: exactly nearest at 3x; at four fractional scales only a pixel straddling an edge blends, by exactly its share past the edge.
  - `sharp_scale_keeps_texels_flat_and_blends_the_edge_pixel`, including black, white, black drawn 4 wide: 0, 170, 170, 0.
  - `sharp_on_the_gpu_matches_the_cpu`: the shader against `sharp_scale`, within one level a channel, at three fractional sizes; it ran on this machine's adapter.
  - The earlier whole-number test is replaced.
- **Seen:** a 1024x768 Finder screenshot scaled to 1338x1004 by `sharp_scale`, compared with nearest sampling. Nearest gives some strokes one pixel wider than others; Sharp kept them even, with soft single-pixel edges (looked at with the sharp-bilinear weights; not looked at again with the area weights, which differ only in the edge pixel's mix).
- **Not verified:** the app's window itself (Windows or Hyprland), the GPU path in the running app (only the offscreen render test), the software presenter's speed with Sharp at large window sizes.

## 2026-12-11: the G4's AGP card (`[slots] gpu`)

`[slots] gpu` names the card in the G4's AGP slot: `"rage128"` (the Rage 128 Apple shipped, `524C`; also when empty, and then not written) or `"radeon7500"` (an ATI Radeon 7500, `5157`; see [ppc-g4.md](ppc-g4.md), 2026-12-11, "the Radeon 7500 in the AGP slot"). Names are matched without regard to case.
- `config::g4_agp_device` gives the PCI device ID, or an error for any other name; `config::G4_AGP_CARDS` lists the names. `Profile::g4_config` puts the ID in `G4Preset::agp_device`, and `G4Preset::build` passes it to `G4Bus::attach_rage128_as`, which puts the Radeon there for `5157`.
- The Expansion Slots page shows two radio buttons under the "AGP display card" check box while the box is ticked (`agp.gpu.524c`, `agp.gpu.5157`), with a note on the Radeon's state while it is chosen (since 2026-12-11, night: its command processor and 2D and 3D engines are modelled; [ppc-g4.md](ppc-g4.md), "the Radeon's command processor, 2D and 3D engines, and AGP"; since 2026-12-12 the note also lists what was checked: Mac OS X's shadows, genie and mode changes, Mac OS 9's mode changes and QuickDraw 3D through RAVE, [ppc-g4.md](ppc-g4.md), "2026-12-12"). It takes effect at the next start. The test matrix's M10 profile, `configs/matrix/matrix-10-g4-osx-10.2-radeon.toml`, is M08 with the Radeon.
- Validation: an unknown name blocks the start ("AGP graphics: \"…\" is not an AGP card the G4 takes (rage128, radeon7500)."); `gpu` on another model is a warning that it is not read; the Radeon with `agp_video` on is a warning that it is newer than the Rage 128: both systems reach their desktops on it (Mac OS X 10.2 with Quartz Extreme, Mac OS 9.2.2 with ATI's 2D acceleration); under Mac OS 9 QuickDraw 3D, Quake III Arena's OpenGL and a QuickTime movie were checked (2026-12-12), other games and longer play are untested.
- A save state needs no new format: the card's registers and video RAM are vectors, and which chip it is follows from the device ID in the state.
- Tests: `config::tests::the_g4s_agp_rage_128_is_on_unless_the_profile_says_otherwise` (parsing, writing, the unknown name), `validate::tests::a_g4_without_its_agp_rage_128_needs_a_pci_display_card` (the issues), `g4::tests::a_profile_with_the_radeon_shows_its_picture` (the profile built, a 1024x768 32-bit pixel in the main picture, and back from a state).

## 2026-12-07: a G4 without its AGP Rage 128

**Why.** With the AGP Rage 128 and a Voodoo4/5 both there, Quake II's DrawSprocket asks "Please select a display", and Quake II has already hidden the pointer by then (see [ppc-g4.md](ppc-g4.md), 2026-12-07 (night)). The headless 3dfx tests avoid the question by starting the G4 without the Rage 128; the app now can too.

**The setting.** `[slots] agp_video` (`SlotsCfg::agp_video`):
- It is on by default, and a profile written before it existed reads as on. It is written to the file only when off (`agp_video = false`).
- The Expansion Slots page shows it on the G4 as an "AGP Graphics" box with a check box, "AGP display card (the built-in display)" (until 2026-12-11 "AGP Rage 128 (the built-in display)"). It takes effect at the next start. Below it, since 2026-12-11, the card: see "The G4's AGP card" below.
- `Profile::g4_config` passes it to `ppc_g4::presets::G4Preset::agp_video`. `G4Preset::build` attaches the Rage 128 only when it is on.

**What the app does without it.**
- `G4Machine::refresh` takes the picture from the PCI display card (`PciSlots::second_screen`), in the main window, at the card's size. A Voodoo2's pass-through still comes first. With no card picture, the window is black at 800x600.
- `G4Machine::card_is_main_screen` is true, so `Mac::second_screen` gives `None` and no second window opens.
- Input is the same as always: relative USB mouse motion, and the keyboard.

**Validation.** On the G4 with `agp_video = false`, a profile with no `rage128-pci`, `voodoo4`, `voodoo5` or (since 2026-12-08) `anubus-gfx` card in a G4 slot is blocked: "PCI slots: without the AGP Rage 128 the G4 needs a display card…". A Voodoo2 does not count, since it only passes a picture through. `panel::slot_issue` routes it to the Expansion Slots page's Status box. The Voodoo4/5 warning says what happens without the Rage 128, and its stale "3D engine is not modelled" is gone.

**The mouse on two screens.** The app never maps the pointer to absolute coordinates. Captured host motion, times `mouse_sensitivity`, goes to the USB mouse as deltas, and the Mac OS keeps the position, which goes negative on a screen placed to the left of the main one. So a second screen on the left cannot skew the mapping; there was nothing to fix.

**Tests.**
- `config::tests::the_g4s_agp_rage_128_is_on_unless_the_profile_says_otherwise`: the default, an older file, the round trip with `false`, and `g4_config`.
- `validate::tests::a_g4_without_its_agp_rage_128_needs_a_pci_display_card`.
- `g4::tests::without_agp_video_the_pci_display_card_is_the_picture`: a PCI Rage 128 card's mode and a pixel in the main picture; no second screen.
- `ppc_g4::presets::tests::a_preset_without_agp_video_has_no_rage_128`.
- Release: `clipboard_tests::a_g4_without_agp_video_starts_on_its_pci_card` starts Mac OS 9.2.2 from the CD, with `rage128-pci` in slot 4, to the Finder in the main window.

The G4 had no save states then, so there was no save-state round trip to test (it has them since 2026-12-08, the last section).

**Seen headless.** The `test-quake2-voodoo4-textured` profile, with `agp_video = false`, run through `build_machine` on a copy of its disk, reaches the Finder on the Voodoo4 (640x480, in the main window, pointer visible), and Quake II starts without the display question.

**Seen there, fixed the same day:** the desktop icons' names drew as black boxes without their text on the Voodoo4. The card's 2D engine dropped MacVoodoo's glyph loads and painted the transparent 0s of its text; see [ppc-g4.md](ppc-g4.md), "2026-12-07 (late night)".

**Not verified:** the app's window itself; Quake II played through in the app this way.

## 2026-12-07 (overnight): the Voodoo4/5 on the GPU rasterisers

- `[slots] voodoo2_raster` is now the setting for every 3dfx card in the profile: the Voodoo2, Voodoo4 and Voodoo5 (the name is unchanged so profiles keep working). The CPU stays the default; `VOODOO2_RASTER` in the environment still wins.
- `builder::pci_cards` gives a Voodoo4/5 the profile's rasteriser when it is made (`Vsa100::choose_raster`).
- `Mac::voodoo2_status` and `Mac::set_voodoo2_raster` now go through `PciSlots::rasterised` and `PciSlots::choose_raster`, which cover both kinds of card. Live switching while the Mac runs carries the card's memory over: it is read back from the GPU being left and uploaded whole to the one taken.
- `PciSlots::adopt_rasterisers` (after a save state is loaded) covers the Voodoo4/5 too.
- Expansion Slots page: a Voodoo4 or Voodoo5 slot shows a "3D Rasteriser" box, the Voodoo2's "Rasteriser" row with "Drawing now:" (the backend and the adapter) and the fallback note.
- Test: `g4_tests::a_voodoo4_or_5_takes_the_profiles_rasteriser`. It builds a G4 with each card on each backend, checks the status (the slot, what draws it or why not), runs a frame, switches to the CPU live, and runs another.
- Not verified: the page in a window, and Quake II on a Voodoo4/5 in the app's window on a GPU backend (headless runs: ppc-g4.md, same date).

## 2026-12-08: the Voodoo5's two chips

- A `voodoo5` card now has both of its VSA-100s (see [ppc-g4.md](ppc-g4.md), same date). Nothing changes in a profile.
- `[slots] voodoo2_raster` and the Expansion Slots page's "3D Rasteriser" choice apply to both chips (`Vsa100::choose_raster`); "Drawing now" reports the master's. On a GPU backend each chip keeps its own copy of its 32 MB on the GPU, 64 MB for the card.
- The second screen's window shows the combined picture when the guest has the chips share it (`Vsa100::frame`).
- Not verified: any of this in the app's window. MacVoodoo's OpenGL renderer (Quake II) draws with the master alone, so the app shows what it showed before.

## 2026-12-08 (later): save states on the G4

- File > Save State, Load State, Quick Save (F5) and Quick Load (F9) work on the G4 as on the other machines: `G4Machine::save_state` and `load_state` (`mac-desktop/src/g4.rs`) around `Sawtooth`'s (see [ppc-g4.md](ppc-g4.md), same date, for what a state holds). The actions and the Capture & States page are unchanged.
- `Mac::save_state` takes `&mut self` now: the G3 and G4 first bring what a 3dfx card's GPU rasteriser drew into the card's memory (`sync_rasterisers`).
- After a load the G4 keeps the profile's speed (`set_mips`; the state's own is the saving session's), takes the state's PRAM as the one to write to `pram-g4sawtooth.bin`, and presents the loaded picture (`refresh`). The 3dfx cards keep the rasteriser chosen on the Expansion Slots page, made anew from the loaded memory.
- As on the G3, the state brings its own hard disks, which are no longer written back to their image files ("State loaded (its disks are not written back to the image files)"); CD images and sparse disk files stay the running machine's. A sparse disk (the Mac OS X profiles') is not in the state and goes on being written in place after a load, so a state loaded after the guest wrote to it runs over the disk as it is now. Tried under Mac OS X 10.2, the volume stayed consistent; that is not a guarantee ([ppc-g4.md](ppc-g4.md), "2026-12-11 (small hours)").
- **The G3 without its on-board video** (2026-12-09): `[slots] onboard_video = false`, the "On-board ATI video" tick box on a G3 profile's Expansion Slots page; a PCI display card is then the main window's picture and there is no second window for it ([anubus-display.md](anubus-display.md), "The Beige G3 with the card as its only screen").
- Formats (**since 2026-12-13 the G4's is `G4SAWTH5` and the G3's `G3BEIGEB`, format 11**: the Blue and White G3 added fields to the sound cell, Cuda and the G3's bus; older states are refused by their header). Before that: the G4's is `G4SAWTH4` (since 2026-12-10, the OpenPIC's edge latches; `G4SAWTH3` earlier that day, when the machine gained its FireWire controller; the desktop always attaches it, [ppc-g4.md](ppc-g4.md)) and the G3's `G3BEIGEA` (format 10; the version byte goes on from `9` to `A`, since 2026-12-09) ([anubus-display.md](anubus-display.md), "Save-state formats"); the 68k machines' were unchanged then (since 2026-12-14 the IIci family's is `IICISAV` 6 and the Quadras' `QD700SV6`: the sound chip model gained the Sonora's and then the V8's fields, [mac-iici.md](mac-iici.md)). A state of another machine or format is refused with the reason (`mac_core::state`).
- Tests: `g4::tests::a_blank_g4_shows_black_at_800x600_and_takes_input_on_usb` (its own state loads with the PRAM and the speed, saves the same, a G3's is refused by name); the existing G3 and 68k state tests.
- In the app's window (a live run, 2026-12-08, Quake II on a Voodoo4 on the G4): Save State and Load State from the F12 window work and bring the game back mid-play, the card's GPU copy included. F5 and F9 did nothing there, because the game had the mouse: see the next section.

## 2026-12-08 (night): F5 and F9 from a captured mouse; the Name and Description fields

**F5 and F9.** Reported from the app: Save State and Load State in the F12 window worked on the G4, but F5 and F9 in the Mac's window did nothing. The cause was not the machine: `window_event` ran the two keys only while the mouse was not captured (the Capture & States page said so), and a game is played with it captured; the keys then went to the Mac as its own F5 and F9.
- The application's keys are one table now (`main.rs`: `host_key`, `HostKey`, `App::host_key_pressed`): F5 quick save, F9 quick load, F6 and F7 the clipboard, F8 the debug drawer, F11 fullscreen, F12 the settings window. All of them act captured or not, on every machine, and the Mac sees neither their presses nor their releases. So a Mac program cannot be given F5 to F9, F11 or F12 from the host keyboard (it could not get F6 to F8, F11 and F12 before either).
- A load no longer releases the mouse (`read_state`): F9 in the middle of a game leaves the game with the mouse. The keys the old machine held are forgotten, as before.
- With the keyboard in a text field of the main window (the debug drawer), the keys go to the field, as before; with the F12 window in front, they go to that window.
- Tests: `host_key_tests::the_function_keys_the_application_keeps`; `f5_and_f9_save_and_load_the_quick_state_captured_or_not` (an `App` around a compact Mac: F5 writes `states/quick-<name>.state`, the name passed through `config::file_safe`, a byte of RAM is changed, F9 brings it back, captured and not, and the capture is as it was).
- Not verified: the keys in the app's window (the test calls `host_key_pressed`, where `window_event` sends every key of the table; winit's delivery of F5 and F9 with the cursor grabbed is the same path F6 to F8 already use).

**Configurations page.** Added because a test profile's name ran past the end of the field:
- Name takes up to 64 characters when typed (`NAME_MAX`; the seeded names are up to 61). A longer name read from a file is shown as it is and is not cut; it can only get shorter.
- Description is four lines, wrapped, and scrolls when longer. It may hold line breaks (TOML keeps them); the list shows it on one line.
- The list gives up 60 points of height to the taller field (`list_h`).
- Checked in the headless picture of the page (`UI_SHOT`, `configs.ppm`) and by `ui::tests::the_configurations_list_picks_then_loads` (every button still inside the page). Not verified: in the app's window.

## 2026-12-08 (last): the sound queue under a surplus; the silence after Unthrottled was not reproduced

**The report** (a live run on `7a68b54`, the G4 with Quake II on a Voodoo4): Emulation Speed from 1x to Unthrottled (the status bar showed 126-127 %) and back to 1x left the game silent until `snd_restart` in its console.

**What the application does above 1x** (unchanged): it pushes no sound to the device at any speed but 1x (2x to 8x and Unthrottled, and the boot fast-forward), and throws away what the machine made. So no sound is queued while fast-forwarding; the queue plays out its 50-150 ms, fades and waits. At 1x the first three frames fill the prebuffer and it plays again.

**Not reproduced, and the cause not found.** What was checked:
- *The host queue* (`audio.rs`, `Stream`): by reading and by the new test `silence_while_fast_forwarding_ends_when_1x_returns` (ten seconds of 1x, two minutes with nothing pushed, 1x again: heard from the third frame, one underrun counted, nothing dropped; the same after a burst that overfills the queue). The old code passes this test too: the queue did not wedge before either.
- *The guest cannot see the host's speed.* The G4 is stepped the same way at every speed: a frame is the same count of instructions, the devices and the Screamer are clocked by instructions (`G4Bus::advance`), and nothing in `ppc-g4`, `ppc-core` or the G4's devices reads the host's clock (only `slirp.rs` does). The one host-driven difference is the instruction rate (`Pace`), which moves only at 1x.
- *Headless, the machine's sound output watched* (a temporary probe in `ppc-g4/tests/voodoo.rs`, Quake II on the Voodoo4, the Screamer's host stream drained and counted every 500 M instructions; not kept): the demo is heard throughout; when it ends the game sits in its console, which is silent (the output channel keeps running and plays zeros: this is the game with nothing to play, and looks like a fault if the console is not in view). Typed into that console: `timedemo 1` and `demomap demo1.dm2`, then `timedemo 0` and the demo again, then `snd_restart` and the demo again: heard every time. A state saved at the console and loaded: the demo is heard. The instruction rate changed during the demo (100, 200, 100, 300, 100, 150, 100 MIPS, as `Pace` does): heard throughout.
- So neither the machine nor the queue lost the sound in any of these. **Not verified:** the real device path (cpal, WASAPI) across a long silence, which no test here reaches; the exact sequence of the live run. If it happens again, F8's Console & Errors (Video/Audio) shows the queue's underruns and dropped frames once a second, and whether the game is in a demo or at its console tells whether there is anything to play.

**What was changed** (`crates/mac-desktop/src/audio.rs`), the part of the request that stands on its own: how the queue takes more sound than the device plays.
- Before: the read rate was trimmed by at most 0.3 % and anything over 150 ms was dropped from the front at every push. The G4 at 1x is already 0.25 % fast (735 frames a video frame, made 60.15 times a second, against 44,100), which left 0.05 % for the device's own clock; past that the queue sat full, with a small skip (a click) sixty times a second, and 150 ms of delay.
- Now, between twice the fill (100 ms) and the full queue the rate rises by up to 1.5 % more (`MAX_SURPLUS_TRIM`; a quarter of a semitone at the very top), so a surplus of up to 1.8 % is taken with no skip (`a_surplus_the_trim_can_take_never_skips`: 1.2 % fast for twenty seconds, nothing dropped).
- A queue that still fills skips once, back to the 50 ms fill, and the sound after the skip is blended in from the last frame played over 128 device frames (`BLEND_FRAMES`, about 3 ms). At 127 % that is one skip about every third of a second in place of one a frame, and none of them a click.
- Test `sound_made_faster_than_real_time_is_skipped_smoothly_and_1x_recovers`: twenty seconds of a 100 Hz tone made at 127 %, always playing and heard, no step larger than a blend's; then 1x: at most one more skip, and for a minute the queue stays between 50 and 102 ms with nothing dropped and no underrun.
- The application still pushes nothing above 1x (at 8x or on a compact Mac running many times too fast the skips would leave little but noise); the tests drive `Stream` as it would be driven if it did.
- Not verified: by ear.

## 2026-12-08 (night): the applications are Anubus and the Anubus Disk Manager

The names shown in the applications changed; the Cargo packages, the executables' file names (`mac-desktop`, `mac-disk-manager`), the profiles and the folders did not.

- **Titles.** The main window: "Anubus — <machine> — <profile>" and the bracketed notes as before (`App::title`, `APP_NAME` in `main.rs`); the chooser "Anubus — <machine> — choose a configuration to start"; the F12 window "Anubus Settings (F12)"; the second screen's title starts with the main window's. Message boxes are titled "Anubus". The disk manager's window and its message dialogs: "Anubus Disk Manager" (`Manager::title`, `view.rs`).
- **Icons.** `icon/anubus_icon.png` and `icon/anubus_dm.png` are 512x512 copies of the 2048x2048 originals (which stay outside the repository); beside each an `.ico` (16 to 256 pixels) and `_128.rgba` (128x128 raw RGBA), made from the same picture with Pillow.
  - *Windows:* every window is given the icon through winit (`mac_ui::window::with_icon`: the window's icon and, on Windows, the task bar's; `mac_ui::window::icon` makes it from the embedded RGBA bytes). The main window, the second screen, the F12 window and the disk manager all take it.
  - *The executables* (Windows only): `build.rs` in `mac-desktop` and `mac-disk-manager` embeds the `.ico` with the product name and description (`winresource`, a build dependency on Windows hosts only). Checked: Explorer's icon extracted from both debug executables is the right picture, and their version information reads "Anubus" and "Anubus Disk Manager". Without a resource compiler the build goes on and warns.
- `mac-disk-manager` is also a library of `mac-desktop`; its resource is linked into its own executable only (checked: `mac-desktop.exe` carries its own icon).
- Not verified: the icons in a live window's title bar and task bar by eye; Linux and macOS (winit sets a window icon on X11 only; Wayland takes the icon from a desktop entry, which is not installed).

## 2026-12-08 (night, later): the window keeps its own size; Integer Scale, Stretch to Fill, Nearest; the pointer mapped through the picture

**What was there.** Fit already kept the window's size when the guest changed mode (2026-12-03), but the default scale was 2x, which lays the window out again for every mode: a game switching to 640x480, or a Voodoo taking the screen over, shrank the window. The second screen's window was sized again for every mode of its card whatever the scale.

**Now** (`crates/mac-desktop/src/viewport.rs`, new; `menu::Scale`):

| F12 > Display > Scale | Profile `scale` | The window | The picture |
|---|---|---|---|
| Fit (Keep Aspect Ratio) | `fit` (**the default**) | keeps the size the window was given | as large as fits, aspect kept, centred; bars at the sides or above and below |
| Integer Scale | `integer` (new) | keeps its size | the largest whole multiple that fits (1x, 2x, 3x...), centred |
| Stretch to Fill | `stretch` (new) | keeps its size | all of the window, aspect not kept |
| 1:1 Native (Resize Window) | `1x` | sized for each mode the guest switches to | each Mac pixel one window pixel |
| 2x (Resize Window) | `2x` | sized for each mode, doubled when that fits the monitor | each Mac pixel four |
| Desktop (CRT) | `desktop` | sized for the CRT size, or the Mac OS desktop's mode only | all of the window, like Stretch (since 2026-12-10; it was like Fit, which letterboxed 800x600 at 1280x960 in a 1280x1024 CRT) |

- A picture larger than its area is shrunk to fit with every scale but Stretch; none crops. In a window the "Resize Window" scales did not size (full screen), the picture is whole-number scaled and centred as before.
- **A profile that says `scale = "2x"` keeps doing so.** Profiles always write their scale, so every profile saved before this change still resizes its window: choose Fit on the Display page (it is taken at once) and save. Only new profiles and ones without the key get Fit.
- A maximised window is never sized by a scale (`App::apply_scale` returns for it); full screen was already left alone.
- The second screen's window (`second.rs`) is sized for its card's first picture, and for later modes only with the "Resize Window" scales; otherwise the picture is scaled into it.
- **Filter.** A picture at a whole-number scale is exact. At a fraction it is bilinear (the default), Sharp (the area average, as before) or, new, **Nearest** (Display page check box "Nearest: no smoothing at any size", profile `nearest = true`, command `view.nearest.on`/`off`; it wins over Sharp): `gpu::Smoothing`, `gpu::picture_sampling`. The software presenter samples the nearest pixel unless Sharp, as it did.
- **The pointer.**
  - *Absolute:* `viewport::to_guest` gives the Mac pixel under a window position, `None` on the bars; `to_guest_clamped` takes a position on the bars to the picture's edge. Each Mac pixel owns the window pixels its block covers. The emulated machines have no absolute pointing device (the mouse is ADB or USB, relative), so nothing sends this to the guest; the Display page shows it ("The Mac's 640x480 is drawn 1440x1080 (2.25x) at (240, 0) of the 1920x1080 window; pointer over Mac pixel (320, 240)."), which is also how to check a placement by eye.
  - *Relative (captured):* the host's raw mouse counts times the sensitivity, as before, whatever the picture's size. New, off by default: **"Pointer speed follows the picture's scale"** (Sound, Network & Input page; profile `pointer_follows_scale = true`) divides the movement by the picture's scale on each axis first (`viewport::delta_to_guest`), so the Mac's pointer keeps pace with the hand when a 640x480 screen is shown three times enlarged. The bars do not enter into a movement. It is off by default because it halves the speed existing setups have at 2x.
- `App::picture` is where the last frame's picture was drawn and the mode it showed (set by both presenters).

**Tests.** `viewport::tests` (9): the rectangle and the pointer for 640x480 in 1920x1080 and in 5120x1440 with Fit, Integer, Stretch and 1:1 (pixel edges, the bars, the last pixel, even shares of window pixels per Mac pixel, movements, clamping). Five planted faults (rounding for flooring, a bar's edge taken as picture, Stretch ignoring the status strip's offset, one axis's scale used for both, Integer made to follow the mode) each failed one. Also `the_display_page_offers_every_scale_and_nearest` (clicks on the page), `the_scale_defaults_to_fit_and_the_view_switches_round_trip`, `nearest_is_never_filtered_and_wins_over_sharp`, `the_display_page_says_where_the_picture_and_the_pointer_are`.

**Not verified.** Any of it in a live window: a real mode switch in a 1920x1080 or 5120x1440 window, a Voodoo4 or Voodoo5 taking the screen over, the maximised case, the feel of the pointer option, Nearest on the GPU presenter by eye (the shader's code 0 is the path whole-number scales already use). The headless tests cover the arithmetic and the panel.

## 2026-12-08 (late): the Anubus Virtual Display on the Expansion Slots page

The card `anubus-gfx` ([anubus-display.md](anubus-display.md)) is in each PCI slot's list on the G3 and the G4.

- **No ROM to choose.** The card makes its own (`Card::built_in_rom`), so its slot shows "ROM and Mac OS driver: built in" where other cards have the ROM's status and the Choose ROM button.
- **Start-up Size** (`[slots] anubus_size`, written only when set): one of the card's ten sizes from the list, or any other typed as `WIDTHxHEIGHT` (an even width from 320 to 5120, a height from 200 to 2880). `config::anubus_size` parses it; `builder::pci_cards` gives it to the card (`AnubusGfx::start_at`), which adds the custom size to its mode list and makes it the driver's default mode. Text that is not a size shows in red under the field and as a warning; the card then starts at 640x480.
- **Which window.** Beside the machine's own video the card is the second screen (the second window). On the G4 with the AGP Rage 128 unticked it is the main window's screen; `validate::is_display_card` counts it, so such a profile is not blocked.
- **Two display cards.** New with this: on a G4 without the AGP Rage 128 the first display card in slot order is the main window's screen and the next one the second window's (`PciSlots::nth_screen`, `Mac::second_screen`); before, a second display card there was shown nowhere. A display card that still has no window (two beside the machine's own video, three without it) gets a warning: "... its picture is not shown".
- **One card.** A second `anubus-gfx` in a profile blocks the start (the driver serves one).

Tests: `the_anubus_displays_start_up_size_round_trips` (`config.rs`), `the_anubus_display_is_one_card_with_a_size_it_takes` (`validate.rs`), `an_anubus_display_takes_the_profiles_start_up_size` (`tests.rs`, needs the G4 ROM), `the_anubus_display_has_a_start_up_size_and_no_rom_to_choose` (`ui.rs`; `UI_SHOT=dir` saves the page).

**Not verified:** the card's picture in the application's windows by eye, and the Start-up Size list operated by hand (the page was rendered and read; the tests set the profile's text).

## 2026-12-10: Desktop (CRT) is a monitor: the window and the Mac's video agree

Desktop (CRT) placed the picture like Fit, so 800x600 in a 1280x1024 CRT showed at 1280x960 with bars. It now fills the window in every mode (`Placement::Stretch`), and the CRT size is also the monitor plugged into the machine's built-in video.

- **The monitor.** `Profile::monitor` is the CRT size with the Desktop (CRT) scale, else `None`. `Mac::set_monitor` puts its EDID (`ddc::edid_for`) on the G3's ATI chip or the G4's AGP Rage 128, at build time and whenever the scale or the CRT size changes. `None` puts back the default multiple-scan EDID (`ddc::edid`). A G3 profile with `no_ddc` and the 68k Macs are left alone. The Mac OS reads the EDID when its video driver starts, so a change is seen at the next restart. The G4 keeps the monitor across a restart (`Sawtooth::reset`), and both keep it across a save state, which does not hold it.
- **What the EDID says.** The CRT size is the preferred (first) detailed timing: the VESA or Apple timing for the Macs' sizes, 1280x1024 at 75 Hz (135 MHz, an established timing too); reduced blanking at 60 Hz for any other size. Only the established and standard timings that fit are listed, with 1024x768 as a second detailed timing when it fits. The image size is 72 dpi at the CRT size (1280x1024: 451 by 361 mm). The product code and serial come from the size ("Anubus CRT"), so another size is a monitor the Mac OS has not seen.
- **Why 72 dpi.** Mac OS 9.2.2 on the G4 does not start a new monitor at its preferred timing. It starts it at the mode nearest 72 dpi on the monitor's size. At 0.28 mm a pixel it chose one mode down every time (832x624 on a 1024x768 CRT, 1152x870 on 1280x1024, 1280x1024 on 1600x1200). At 72 dpi it starts at the CRT size: 1280x1024 and 1024x768 were checked, from the installed 9.2.2 disk, whose own saved setting is 1280x1024.
- **Mac OS X 10.2.** Its Setup Assistant stays at 800x600 with a 1280x1024 monitor as with the default one. The Installer CD runs at 1280x1024 with the default monitor, so the Setup Assistant probably sets 800x600 for itself. Not verified: what the installed system starts at after the Setup Assistant.
- `of_prompt` (G4): `CRT=WxH` plugs in such a monitor.

Tests: `ddc.rs`, `a_crt_of_one_size_prefers_it_and_offers_only_what_fits`; `ppc-g4`, `a_reset_keeps_the_monitor_on_the_rage_128`; `g4.rs`, `the_crt_size_is_the_monitor_the_rage_128_reads` (the profile, `set_monitor`, a save state, back to Fit); the scale tests now expect Desktop (CRT) to fill the window.

**Not verified:** any of it in the application's window by eye; the G3's ATI driver's choice for a new monitor (the same rule is assumed); a CRT size the driver has no timing for (above 135 MHz, such as 1600x1200, it starts at the largest mode it can drive).

## 2026-12-11: no floppy items in the G4's status strip

The strip under the screen showed `FD1 - | FD2 -` on the G4, which has no floppy drive (seen in a screenshot of a live run, Mac OS X 10.2 at 1280x1024).
- `Mac::has_floppy` (false on the G4 alone) sets `Stats::no_floppy`, which leaves the two FD items out. The strip then reads: speed, CPU, screen size, `HD`, `CD`, `NET`, `PRN`, `SER`.
- Every other machine is unchanged, the Beige G3 included (it has its floppy).
- Test: `statusbar::tests::segments_show_disk_counters_and_activity` (its last part).
- Not verified: the strip in the app's window. The new build could not replace `mac-desktop.exe` while the app was running.

## 2026-12-11: doubled letters typed at 2x and above

**Report** (a live run, the G4 under Mac OS X 10.2 at 4x): letters typed in Terminal came out twice: `curl -I http://google.coom`, `googlee`.

**Cause.** The app sends a key's press and release when the host has them, and the Mac repeats a held key itself after its repeat delay, timed in its own time. At 4x a press of about 120 ms lasts about 480 ms of the Mac's time, past that delay.

**Fix** (`fastkeys.rs`, `FastKeys`).
- While the Mac runs above 1x (2x to 8x, Unthrottled, the boot fast-forward), an ordinary key is let go after `HOLD_FRAMES` (3) of the Mac's frames, 50 ms of its time, and the host's own release later is dropped.
- The modifiers (Command, Shift, Caps Lock, Option, Control, left and right) stay down as long as the host holds them, so shortcuts and capitals work.
- At 1x nothing changes: a held key repeats.
- Reset on a state load, on releasing the mouse and on a new machine.
- So a key held down does not repeat while fast-forwarding.
- Tests: `fastkeys::tests::a_key_is_let_go_after_three_frames_while_fast_and_its_late_release_dropped`, `modifiers_stay_down_while_fast_and_nothing_changes_at_1x`.
- Not verified: typing in the app's window at 4x. The new build could not replace `mac-desktop.exe` while the app was running.

## 2026-12-11: the G4 up to 2 GB

The Power Mac G4 (`g4sawtooth`) takes 64, 128, 256, 512 and 768 MB, 1, 1.5 and 2 GB of RAM: four PC133 DIMMs of up to 512 MB (ppc-g4.md, "2 GB of memory"). These are the choices in F12 > CPU, ROM & RAM > Memory (`panel::RAM_G4`), in `validate`'s limits and in the G4 presets' RAM range (`presets::G4_RAM`). The TOML keeps `ram_kb` as written (2 GB is `ram_kb = 2097152`), and `g4_config` passes it on. Under Mac OS 9.2.2 a 2 GB G4 uses 1.5 GB, Mac OS 9's ceiling. Mac OS X 10.2 uses all of it. The other models are unchanged: the Beige G3 at 32 to 256 MB, the 68k Macs at their boards' sizes. Test: `validate::tests::the_g4_takes_up_to_2_gb_and_the_others_keep_their_limits`. **Not verified:** a 2 GB profile started in the app's window. The presets still start at their own sizes; the 500 MHz preset keeps 512 MB.

## 2026-12-11: the G3's Finder detection

`G3Machine::finder_running` was true as soon as the ATI's hardware cursor was on. Mac OS 9.2.2 turns the cursor on for its "Welcome to Mac OS" screen, about 2,000 frames before the Finder (found by the test matrix's M06). It now also needs the menu bar drawn (`g4::menu_bar_shown`, the G4's test), so the app's restart-loop guard (`RESTART_LOOP`) and the Desktop scale's settling on the desktop's size (`desktop_seen`) wait for the real desktop. On a PCI card alone it was already the menu bar. Test: the M06 matrix test (the Finder at about 2,300 frames, not 300).

## 2026-12-11: the Macintosh 128K and 512K in the app

- Model ids `mac128k` (128 KB) and `mac512k` (512 KB). Both are `mac_classic::Model::Mac128K`, with ROM `roms/68000/Mac128-512_28BA61CE.rom` (`config::MODELS`, `Profile::is_mac128k`). `Profile::set_model(Model::Mac128K)` picks the id from the RAM size. `--model mac128k|mac512k` on the command line sets that RAM unless `--ram-kb` gives one.
- Hardware rules (`validate`):
  - RAM is 128 KB or 512 KB only (the message says "128 KB", not "0 MB": `config::ram_text`);
  - a hard disk or CD-ROM blocks the profile ("no SCSI port");
  - a start-up SCSI ID gets a warning.
- The builder refuses any ROM but a 64 KB one for them.
- F12 > Hardware's RAM list has the one size.
- Window title: "Macintosh 128K" or "Macintosh 512K".
- Seeded into `configs/` as `mac128k.toml` and `mac512k.toml` since 2026-12-11 (no disk; "Default configurations and the ROM scan's auto-fill" below). The test matrix's profile is `configs/matrix/matrix-11-mac128k-1.1.toml`.
- Floppies may be Disk Copy 4.2 or raw images kept in MacBinary, as the 1984 disks are (`DiskImage::from_bytes`). Such a file is never written back. A dropped `.bin` that is not an archive goes to a floppy drive.
- Keys: the M0110 keyboard has no arrows, keypad, function keys or Control, so those host keys do nothing.
- The mouse is the real quadrature path: the ROM accelerates, as on the hardware.
- Tests:
  - `validate::tests::the_128k_and_512k_take_their_own_memory_and_no_hard_disk`;
  - the M11 matrix test, `matrix_tests::m11_...`;
  - `mac-classic` `boot_mac128k`;
  - the machine and its findings: compact-macs.md, "the Macintosh 128K and 512K".
- **Not verified**: the models in the F12 window and a live window (headless only).

## Default configurations and the ROM scan's auto-fill (2026-12-11)

**Default configurations** (`mac-desktop/src/defaults.rs`). Each model in `config::MODELS` has one: `config::model_profile`, described by `defaults::machine_defaults` (RAM, screen, the drive controllers as emulated, the PRAM or NVRAM file, the canonical ROM path, the start-up disk). All paths are relative to the repository.

| Model | RAM | Screen | Drives | PRAM / NVRAM |
|---|---|---|---|---|
| `mac128k`, `mac512k` | 128 KB, 512 KB | 512x342, 1-bit | IWM, two 400K drives; no SCSI | `pram/pram-mac128k.bin`, `pram/pram-mac512k.bin` |
| `se` | 4 MB | 512x342, 1-bit | IWM, two 800K drives; SCSI (NCR 5380), IDs 0-6 | `pram/pram-se.bin` |
| `classic` | 4 MB | 512x342, 1-bit | SuperDrive (800K, 1.44 MB) and a second drive; SCSI (NCR 5380) | `pram/pram-classic.bin` |
| `macplus` (since 2026-12-12) | 4 MB | 512x342, 1-bit | IWM, two 800K drives; SCSI (NCR 5380); disk `disks/System_7.0.1.hda` | `pram/pram-macplus.bin` |
| `iici` | 8 MB | 640x480, 8-bit | two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 5380); disk `disks/System_7.0.1.hda` | `pram/pram-iici.bin` |
| `quadra700` | 8 MB | 640x480, 8-bit | two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 53C96); disk `disks/System_7.0.1.hda` | `pram/pram-quadra700.bin` |
| `g3beige` | 64 MB | 640x480, 8-bit | ATA (two disks), ATAPI CD-ROM; floppy (MFM, 1.44 MB) | `pram/nvram-g3beige.bin` |
| `g4sawtooth` | 128 MB | 800x600, 8-bit | ATA (master and slave), ATAPI CD-ROM; no floppy | `pram/nvram-g4sawtooth.bin` |

- Every runnable model now has a seeded profile: the three base profiles cover the SE and the Classic, and `default_profiles` adds `mac128k.toml`, `mac512k.toml`, `iici.toml`, `quadra700.toml`, `g3beige.toml` and `g4sawtooth.toml`, then the runnable presets (16 files; 17 with `macplus.toml` since 2026-12-12). An existing `configs/` gets only the files missing from its `.seeded` list; a deleted one is not written again.
- **Corrected:** the canonical ROM paths of the IIci, the Quadras, the LC II, the SE/30 and the Power Macs 7100, 8100 and 8500 named files at the top of `roms/`, while the ROMs sit in `roms/68020-68030/`, `roms/68040/` and `roms/PowerPC/`. A seeded IIci or Quadra 700 profile therefore named a ROM that was not there, and started only because the fallback scan found the ROM elsewhere. The paths now follow the folders. `Profile::rom_path`'s last resort (the path shown when no ROM is found) is the model table's file instead of a list of its own.
- F12 > Quickstart: choosing a model switches the draft to that model's default hardware (`defaults::switch_model`: RAM, ROM, screen, FPU, network, the G4's processor card and clock) and keeps the name and the drives (but see the Configuration list below: since 2026-12-17 a saved configuration for the new model is loaded in its place, and a name that was another model's configuration gives way to the model's). Before, only the RAM changed and the ROM was cleared, so the screen of the previous model stayed. Reset to Model Defaults (`defaults::reset_to_defaults`) gives the model's default configuration for every model and keeps the name, the description and the drives (floppies, SCSI and ATA disks, CDs, host folders, the start-up disk choice); the model's own start-up disk is taken only when the profile had no drive at all. Before, the SE and Classic were reset to `Profile::default`, and every reset dropped the drives. A line under the Model list shows the model's defaults (`MachineDefaults::line`).
- F12 > Quickstart, CPU and Model (2026-12-15): Emulated Hardware has a CPU list above the Model list. It offers four families: 68000, 68030, 68040, PowerPC (`config::CPU_GROUPS`; `config::cpu_group` puts the 68020 with the 68030, the 68LC040 with the 68040, and every PowerPC together). The Model list shows only that family's six to eight models, in the catalog's order, under the note that explains a greyed-out model the pointer rests on. The CPU shown is always the draft model's own family (`config::model_cpu_group`), so a configuration or preset loaded into the window sets both lists, with no state of its own and nothing new in the TOML. Choosing another family switches the draft to that family's default model (`config::cpu_group_default`: the SE, IIci, Quadra 700, Beige G3) through `defaults::switch_model`, so the summary and defaults line follow at once. This replaced one list of all 29 models, which no longer fitted the window's first height (860x720), and, for part of the same day, a two-column list grouped under headings. Tests: `config::tests::every_model_is_in_one_cpu_group`, `ui::tests::choosing_a_cpu_family_lists_its_models_and_takes_its_default`, `ui::tests::a_loaded_preset_shows_its_cpu_family_and_its_models`, and the choosing and greyed-out tests.
- Models that are not emulated stay in the Model list, greyed out, and cannot be chosen (`config::not_emulated_why`). The reason for the one the pointer rests on is shown in a note at the top of the open list, not as a tooltip: in egui 0.36 a tooltip on an entry of an open list was drawn only every other frame (seen headless: the tooltip's closure ran on alternate frames, including frames with no input). The note has a fixed height, so the list does not change size under the pointer. The **Macintosh Plus** (`macplus`) was added there: its ROMs were in the registry but it had no entry in the model table. It runs since 2026-12-12 (the last section). None of these models is seeded; `build_machine` refuses them before any ROM is read.

**ROM registry** (`mac_core::rom_db`):

- **Corrected:** the Macintosh Plus v1 entry had the header `4D1EEA7B`. The v1 ROM's header, which is also its word sum, is `4D1EEEE1`.
- CRC32s were taken from the dumps in the ROM collection: Plus v1 `4FA5B399`, Plus v2 `7CACD18F`, SE FDHD `F530CB10`.
- The SE FDHD entry named the model `se-fdhd`; the model table's id is `sefdhd`, so `primary_for("sefdhd")` found nothing. It now names `sefdhd` and still also runs the SE.
- The `97221136` ROM also names `iix` and `se30` (the IIx, IIcx and SE/30 share it).
- The Beige G3's `78FDB784` revision was added by its header alone. No dump was at hand, so there is no CRC32: a 4 MB image with that first word is taken as that revision, since Power Mac ROMs have no word sum to check.
- `RomEntry::family` (`RomFamily`) tells the four kinds apart:
  - `Classic68k`: the word sum applies;
  - `OldWorld`: 4 MB, header word and CRC32;
  - `NewWorld`: the `Mac OS ROM` files with header `3C434852`;
  - `NewWorldBoot`: the G4's Open Firmware flash, whose first word is `blr`.
- `rom_db::identify(bytes)` gives the entry for an image.
- The scan's text (`config::rom_scan_text`) names the family and the machines each ROM runs, for example "68k ROM for the Macintosh 128K; Macintosh 512K".
- The loose files at the top of a ROM collection's `Macintosh/ROM/` folder carried names one slot off from their contents (renamed 2026-12-17, see below). For example, "1986-01 - 4D1EEEE1 - MacPlus v1.ROM" holds the 128K's `28BA61CE` ROM; the copies in `Old_World_Mac_Roms.zip` are named correctly. The scan never goes by name, so this does not matter to the app, but it does matter when taking a CRC32 by hand. Since 2026-12-17 they are renamed: each loose dated file carries the name of the zip entry with the same bytes (CRC32), so every name now matches its header.

**Auto-fill**:

- `defaults::matched_roms(scan)` keeps, for each model id, the best usable ROM (`rom_db::pick_best`: verified, else a known alternate).
- `defaults::fill_rom(profile, matches, rule)` writes the match into a profile and returns the new path, stored relative to the repository by `config::store_path`. There are two rules:
  - `RomFill::EmptyOrMissing`: only a `rom` that is unset, blank or names no file;
  - `RomFill::Unusable`: also a file that is not a usable ROM of the model (`rom_db::check_file` says wrong model, bad checksum or unrecognised).
- A `rom` that names a usable ROM of the model is never replaced, so an alternate revision chosen on purpose stays.
- `defaults::apply_to_default_profiles(dir, matches, rule)` applies a rule to the default profiles only (the file names `config::default_profiles` writes), saves those that changed and creates none.
- Where it runs:
  - `config::seed_defaults` fills a profile it is about to write by `EmptyOrMissing`, so a new `iici.toml` names the IIci ROM wherever it was found. The scan runs only when a file is written.
  - F12 > CPU, ROM & RAM > Rescan: `machine.fillroms`, `EmptyOrMissing`; a dialog only when a profile changed.
  - The command `machine.scanroms` does the same and lists every ROM found.
  - F12 > CPU, ROM & RAM > Apply Matched ROMs to Defaults: `machine.applyroms`, `Unusable`; a dialog lists the changes.
  - Choosing a model in Quickstart, or Reset to Model Defaults, uses the last scan's table (`PanelCtx::rom_rows`).
- When the loaded configuration, or the one the F12 window shows, is one of the files changed, its ROM is changed in memory too. Saving it afterwards therefore does not put the old path back (`App::apply_matched_roms`).

**Tests**:

- `mac-core` `rom_db::tests`:
  - `every_emulated_machine_s_rom_checksums_are_in_the_registry`: the checksums above, with their models and families;
  - `synthetic_68k_old_world_and_new_world_images_are_identified`: forged images of each family are identified, and caught when their CRC32 or size is wrong;
  - `real_68k_old_world_and_new_world_roms_are_identified_when_present`: the ROMs in `roms/`, each verified or a known alternate for its machines.
- `mac-desktop` `defaults::tests`:
  - every runnable model's defaults: RAM, screen, PRAM file (the path the app really uses), relative ROM path, a valid profile, seeded;
  - the models that do not run are described but refused;
  - a scan matches forged ROMs under meaningless names and in sub-folders to their models;
  - the real ROMs fill every runnable model when present;
  - the fill rules;
  - applying rewrites only default profiles that need it and creates none;
  - switching model keeps the name and drives.
- **Not verified**: a real `78FDB784` dump; the dialogs themselves in a window (their text and when they appear are tested).

**Checked in the F12 window, headless** (2026-12-11, later; `ui::tests`, which draw the real panel with the software rasteriser and click it, `UI_SHOT=<dir>` to keep the pictures):

- `the_model_defaults_line_fits_under_the_model_list_for_every_model`: the defaults line of each runnable model (eight, nine with the Plus), at 660 and 560 points wide, lies inside the page, below the Model list and above Reset to Model Defaults.
- `choosing_a_model_takes_its_defaults_and_keeps_the_name_and_drives`: the Model list opened and an entry clicked (IIci, G4, 512K, and the Plus) gives that model's defaults with the name and drives kept.
- `models_that_are_not_emulated_cannot_be_chosen_and_say_why`: a click on the SE FDHD, LC II or Power Macintosh 7100 (and the Plus, SE/30, Quadra 900 and Quadra 800 until they ran) leaves the draft unchanged, and resting the pointer on one shows its reason in the visible part of the list.
- `reset_to_model_defaults_keeps_the_name_and_drives`.
- `defaults::tests::rescan_and_apply_change_only_the_default_profiles_the_rules_allow`: on a folder of default profiles in every state plus profiles of the user's own, Rescan fills only the empty and missing ROMs and its dialog appears only when a profile changed (a second Rescan gives none); Apply replaces another machine's ROM, a bad dump and an unknown image; a usable ROM chosen on purpose and the user's own profiles stay byte for byte.

**Faults found by those checks, and fixed:**

- The page was drawn wider than the window. The page's scroll area was `window width - 190`, which left out the window's margins, so about 14 points of every page were cut off at the right. It now takes the room left beside the page list. In a narrow window, such as a compact Mac at 1x, the Quickstart page was pushed wider still: the Configuration list grew to fit a long configuration name, and the ROM row's field was sized as if its buttons were narrower than they are. The two lists now take the group's width (up to 300 points) and cut a long name with "...". The ROM field takes what is left after its label and buttons. The ROM badge's text wraps.
- The model list showed about ten models and scrolled. egui sizes a popup by its first, invisible pass, which it caps at `spacing.default_area_size` (600 x 400), whatever `ComboBox::height` asks for. The F12 window raises that cap to 640 points high.
- The Summary box said "Memory: 0 MB" for the 128K; it now uses `config::ram_text` ("128 KB").
- The ROM badge's words: "Verified official ROM" (with the ROM's name and revision), "Known alternate revision", "Bad dump / modified checksum", "Another model's ROM", "Unrecognized ROM", "Missing"; the CRC32 line says the numbers are computed from the file.
- The page shots stepped the clock by 0.1 s but left egui's frame time at its 1/60 s default, so animations (a tooltip's fade-in) lagged the clock; `predicted_dt` now matches.

## 2026-12-12: the Macintosh Plus in the app

The machine and its findings are in compact-macs.md, "the Macintosh Plus". In the app:
- **Model list**: `macplus` is `available: true` and has no `not_emulated_why` entry. `Profile::model()` maps it to `Model::MacPlus`, and `--model macplus` selects it. The window title and the ROM prompt name it.
- **Default configuration** (`config::model_profile`, seeded as `configs/macplus.toml`): 4 MB, the built-in 512x342 1-bit screen, no FPU, both floppy drives empty, `disks/System_7.0.1.hda` at SCSI ID 0, the ROM `roms/68000/MacPlus_v3_4D1F8172.rom`, PRAM in `pram/pram-macplus.bin`.
- **Quickstart**: choosing the Plus and Reset to Model Defaults follow the rules above (name and drives kept; the System 7.0.1 disk only for a profile with no drive). The RAM list is 1, 2, 2.5 and 4 MB (`panel::RAM_PLUS`); `config::ram_text(2560)` is "2.5 MB".
- **ROMs**: the scan matches v3 (`4D1F8172`, verified) and v1 and v2 (`4D1EEEE1`, `4D1EEAE1`, known alternates) to the Plus only, whatever the files are called; the fill and apply rules are the same as for every model.
- **Checks**: `validate` allows RAM of 1, 2, 2.5 or 4 MB, no FPU and the 1-bit 512x342 screen only. `build_machine` refuses a ROM that is not 128 KB and any other RAM size. `compat` accepts Systems 3.0 to 7.5.5.
- **Tests**: `defaults::tests::the_plus_resets_to_its_defaults_and_takes_a_matched_rom` (Reset with and without drives, the fill of an empty ROM, the RAM and screen limits, a v1 ROM under a meaningless name matched by a scan when the ROM collection is there); the Plus rows of `every_runnable_machine_has_a_complete_default_configuration`, `real_roms_fill_every_runnable_machine_when_present` and the `ui::tests` above; `compat::tests::each_model_takes_its_own_range`. `mac-core` `rom_db::tests::the_plus_roms_in_the_collection_are_found_by_content`.
- **Not verified**: the Plus in a live window (the F12 pages were drawn and clicked headless; the machine was run headless only).

## 2026-12-12: the Macintosh SE/30, IIx and IIcx in the app

The machines and their findings are in compact-macs.md, "the Macintosh SE/30, IIx and IIcx". In the app:
- **Model list**: `se30`, `iix` and `iicx` are `available: true` (the SE/30 no longer has a `not_emulated_why` entry). `Profile::mac2_board()` maps each to its `mac_classic::mac2::Board`, and `build_machine` builds `MacIIci::new_board`. The window title names the model, and the ROM prompt asks for "Macintosh SE/30, IIx or IIcx (97221136)". The machines not emulated were then the SE FDHD, the LC II and the Quadra 900 (the Quadra 900 runs since; see below).
- **Default configurations** (`config::model_profile`, seeded as `configs/se30.toml`, `iix.toml` and `iicx.toml`): 8 MB, the FPU, `disks/System_7.0.1.hda` at SCSI ID 0, no Ethernet, the ROM `roms/68020-68030/MacIIcx_97221136.rom`, and PRAM in `pram/pram-<model>.bin`. The SE/30 uses its built-in 512x342 1-bit screen (the video section stays at its default). The IIx and IIcx have the Anubus Virtual Display in NuBus slot `$9` (`[slots.nubus] 9 = "anubus-gfx"`). The preset `mac-se30-16` ("Macintosh SE/30 (16 MHz, 8 MB)") is seeded as `configs/mac-se30-16.toml`.
- **Quickstart and Reset to Model Defaults** follow the common rules: name and drives kept, and the System 7.0.1 disk only for a profile with no drive. The RAM list is 1, 2, 4, 5, 8, 16, 32, 64 and 128 MB (`panel::RAM_GLUE`, from `Board::RAM_MB`). The Display page explains the SE/30's fixed screen and the IIx/IIcx's card, and the processor section says the PMMU is built into the processor.
- **ROMs**: the scan matches `97221136` to all three models, whatever the file is called. The fill and apply rules are those of every model.
- **Checks**: `validate` limits the SE/30 to the 1-bit 512x342 screen with no NuBus slot, and the IIx and IIcx to 640x480 at 8 bits with slots `$9`-`$E` and `$9`-`$B`. RAM must be one of the listed sizes, and the FPU is allowed. `build_machine` refuses a ROM that is not 256 KB and any other RAM size. `compat` accepts System 6.0.3 to 7.5.5 on the SE/30 and IIcx and 6.0.2 to 7.5.5 on the IIx; Mac OS 7.6 needs a 32-bit clean ROM. Messages that name the oldest machine with an FPU or with colour now say "SE/30" and "IIx".
- **Tests**: `defaults::tests::the_se30_family_resets_to_its_defaults_and_shares_one_rom` covers Reset with and without drives, the IIx's card, the RAM, screen and slot limits, and the real ROM under a meaningless name matched to all three models when the ROM collection is there. The SE/30, IIx and IIcx rows of `every_runnable_machine_has_a_complete_default_configuration` and `real_roms_fill_every_runnable_machine_when_present`, and `mac-core` `rom_db::tests::every_emulated_machine_s_rom_checksums_are_in_the_registry`, cover them as well.
- **Not verified**: the three machines in a live window. The profiles were built and the machines run headless only.

## 2026-12-12: the Macintosh Quadra 900 in the app

The machine and its findings are in quadra-900.md. In the app:
- **Model list**: `quadra900` is `available: true` and has no `not_emulated_why` entry. `Profile::is_quadra()` is true for the 700 and the 900, `Profile::is_quadra900()` for the 900 only. `build_machine` builds `Quadra700::new_quadra900` and refuses a ROM that is not 1 MB and any RAM size that is not a power of two from 4 to 256 MB. The window title names the Quadra 900; the ROM prompt asks for "Macintosh Quadra 700/900 (420DBFF3)".
- **Default configuration** (`config::model_profile`, seeded as `configs/quadra900.toml`): 16 MB, the FPU, the on-board DAFB at 640x480 and 8 bits, no NuBus card, `disks/System_7.0.1.hda` at SCSI ID 0, both floppy drives empty, no Ethernet, the ROM `roms/68040/Quadra700-900_420DBFF3.rom`, PRAM in `pram/pram-quadra900.bin`.
- **Quickstart and Reset to Model Defaults** follow the common rules (name and drives kept; the System 7.0.1 disk only for a profile with no drive). The RAM list is 4, 8, 16, 32, 64, 128 and 256 MB (`panel::RAM_QUADRA900`). The Display page names the five NuBus slots, the Drives page the SWIM IOP, and the processor section says the PMMU is built in. The processor-clock multiplier stays a Quadra 700 option: `validate` warns when a 900 profile sets one, and `build_machine` runs the 900 at 1x.
- **ROMs**: the scan matches `420DBFF3` to the Quadra 700 and the 900, whatever the file is called; the fill and apply rules are those of every model.
- **Checks**: `validate` allows the power-of-two sizes from 4 to 256 MB, the FPU, 640x480 up to 24 bits, and NuBus slots `$A` to `$E` (`$9` is the on-board video). `compat` accepts System 7.0.1 to Mac OS 8.1, as on the 700.
- **Soft power**: `Mac::powered_off` reports Egret's power-down. After Special > Shut Down the app saves the disks and stops with "The Mac has shut down" (the title shows `[shut down: safe to quit]`), as on the G3 and G4. `Mac::reset_count` counts Egret's restart requests on the 900.
- **Tests**:
  - `defaults::tests::the_quadra_900_resets_to_its_defaults_and_shares_the_700_s_rom`: Reset with and without drives, the PRAM file, the RAM and slot limits, and the real ROM under a meaningless name matched to both Quadras when the ROM collection is there.
  - The Quadra 900 rows of `every_runnable_machine_has_a_complete_default_configuration`, `real_roms_fill_every_runnable_machine_when_present`, `config::tests::the_model_table_names_canonical_roms_and_seeds_only_runnable_models` and `validate::tests::the_quadra_900_limits_cover_power_of_two_ram_to_256_mb_and_slots_a_to_e`.
  - The `ui::tests` model-list and defaults-line checks.
  - `tests::the_quadra_900_default_profile_boots_7_5_3_and_shuts_down_through_egret` (release, with the ROM and `disks/Quadra_2047MB_ID1.hda`): the seeded profile through `build_machine` on a copy of the disk, the Finder, Shut Down, and the app's stop. It is the only shut-down test that runs the app's own frame loop (`App::run_frames`); the others step the machine. When the Mac powers off, that loop shows "The Mac has shut down" in a message box, which waited for an OK nobody could give, so the test never ended (found 2026-12-12; nothing in the Quadra 900's Egret or IOPs was at fault, the power-down arrives 67 frames after Shut Down). Since 2026-12-13 `App::notice` in a test build records the text in `App::notices` and opens nothing, and the test requires exactly that one notice. The app proper is unchanged: the message box is still shown.
- **Not verified**: the 900 in a live window (the F12 pages were drawn and clicked headless, the machine run headless); the floppy menus on the 900 (the machine-level insert is tested in `boot_quadra900`).

## The guest clock and the host's (2026-12-12)

**The report.** At speeds other than 1x the Mac's time drifted from the host's. Under Mac OS X 10.2 on the G4 it also read six hours early on a host in US Central time (UTC−6).

**Why the time was early.** The clock chip is seeded with the host's *local* time, which is what the Mac clock holds.
- Mac OS X gets UTC from it by subtracting the machine location's `gmtDelta` in XPRAM (`0xEC`, the low 24 bits signed). This was read from the 10.2 kernel: `ApplePlatformExpert::registerNVRAMController` reads 4 bytes at XPRAM `0xEC` into the field that `getGMTTimeOfDay` subtracts, with the 1904 epoch.
- Our PRAM held 0 there, so local time was taken for UTC and the time zone was subtracted a second time.

**Why it drifted.** The chips (PRAM chip, Egret, Cuda, PMU) count seconds of emulated device time. So do the Mac OS's own `Time` (`0x20C`, from the one-second interrupt on the 68k Macs and from the time base under Mac OS 9) and Mac OS X's kernel clock. At 2x they gain a second every host second; at 45% or while paused they fall behind.

**Now:**
- **Time zone.** Every build writes the host's current UTC offset, daylight saving included, into the machine location's `gmtDelta` (`clock::set_time_zone`, `Mac::set_time_zone`). The top byte's high bit is set during daylight saving time. Latitude and longitude are kept.
  - On the G4 it also goes into the flash NVRAM's `APL,MacOS75` partition (`ppc_g4::nvram::set_xpram`), where the Mac OS and Mac OS X keep XPRAM on that machine. That partition's data starts with XPRAM byte 0, with `NuMc` at `0x0C`; the PMU's PRAM does not carry it. The partition is written only once the Mac OS has made it.
- **Drift.** About once a host second, `clock::ClockSync` compares the chip with the host's local time.
  - When the chip is 2 s or more off, it is set to the host's time plus the user's offset. Low-memory `Time` is moved by the same amount, but only while it counts within 2 s of the chip, which is to say while the Mac OS keeps it.
    - The IIci's and the Quadra's low memory is found through their MMUs (`Mac::low_memory`); on the IIci it is not at physical 0.
    - Under Mac OS X, physical `0x20C` holds exception vector code. It does not match the clock, so it is left alone.
  - A move of the chip that the frames run cannot explain (more than 3 s plus 1% off) was made in the Mac: Date & Time, or a network time server. It is kept as the user's offset.
  - A pause is caught up when the Mac runs again. Loading a state starts the sync afresh, so the state's old time is brought to the host's.
- **Mac OS X still drifts above 1x.** It reads the chip only at start-up and keeps its own time from the time base. Turn on "Set date & time automatically" in Date & Time: the NAT forwards NTP (UDP).

**Verified:**
- `clock::tests::the_time_zone_goes_in_the_machine_location`;
- `ppc_g4::nvram::tests::xpram_is_written_in_the_mac_os_partition`;
- `mac-desktop` `the_guest_clock_is_kept_with_the_hosts_at_any_speed` (release, IIci at the Finder): 10 s of the Mac's time against 5 of the host's is pulled back with `Time`, a 60 s pause is caught up, and a clock the user set an hour on stays there.
- The user's saved G4 NVRAM had `gmtDelta` 0 in both banks.

**Not verified:** Mac OS X showing the right time after the fix, Mac OS 9 on the G3 or G4 under the sync, and the Quadra's MMU path, none of which were run.

## 2026-12-12 (night): the Radeon 7500's 3D on the host GPU

- With `[slots] gpu = "radeon7500"`, the Expansion Slots page shows a "3D drawing" row under the AGP card, with Host GPU and CPU (reference). It sets `[slots] radeon_3d`: `cpu`, or left out for the GPU, the default. `config::radeon_3d` and `config::radeon_3d_setting` read and write it.
- `builder::build_g4` applies the setting (`RADEON_3D` in the environment wins). When no adapter is found, a start-up warning says so and the card draws on the CPU.
- Applied while the Mac runs, it is a live edit (`LiveEdits::radeon_3d`, `Mac::set_radeon_3d`): video RAM carries over and the card switches at once.
- "Drawing now:" shows what draws the running card (`PanelCtx::radeon_3d`, from `Mac::radeon_3d`), with the reason in amber when the GPU was asked for and is not used.
- `G4Machine::refresh` calls `Rage128::sync_display` before the picture is converted, so the frame shows what the GPU drew. Save states bring the GPU's work into video RAM first (`Sawtooth::sync_rasterisers`).
- Tests: `config::tests::the_radeon_3d_backend_round_trips_and_defaults_to_the_gpu`, and the live-edit test.
- Not verified: the page in the app's window, and a long session in the app on the GPU path (the measurements were taken headless: ppc-g4.md, "The Radeon's 3D on the host GPU").

## 2026-12-12 (night): the G3's and G4's rate climbs by the cost it measures

- `Pace` (main.rs) took a step up only when the frames, scaled in proportion to the rate, would fit in 80% of a frame. With the Radeon's 3D on the host GPU the cost grows more slowly than the rate. Return to Castle Wolfenstein took 57% of each frame at 100 MIPS, and the app stayed at 100 (57% x 1.5 = 86%), although the host runs the level at 200 MIPS 1.3 times as fast as real time.
- The step's cost is now measured. The last window at another rate gives the cost of a MIPS (kept between a quarter and twice the proportional cost, against a change of scene between the two windows). With nothing measured yet, one step is tried while the frames take under the target.
- For a cost in proportion to the rate this gives the rates it gave before. Coming down is unchanged.
- Tests: `pace_tests::the_rate_follows_the_host_time_to_spare` (unchanged) and `the_rate_climbs_by_the_cost_measured_between_two_rates`.
- Not verified: in the app's window with the game.

## 2026-12-13: the Blue and White G3 in the app

Model `g3bw`, "Power Macintosh G3 (Blue & White)" (`config::MODELS`, `ui::RUNNABLE`; the machine is docs/ppc-g3.md's last section).

- **The machine** is the Beige G3's type on another board: `G3Machine::for_board(Board::Yosemite, ..)`, built by `builder::build_g3`. `Profile::is_g3()` is true for both models, `is_g3bw()` for this one.
- **ROM**: `roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom` (1 MB), found by the ROM scan through `rom_db`'s `g3bw` entry.
- **Seeded profile** `g3bw.toml`: 128 MB, `[slots.pci] J12 = "rage128-pci"`. There is no built-in video, so `[slots] onboard_video` does not apply, and a profile without a display card in a slot is refused (`validate`).
- **Limits**: RAM 64, 128 or 256 MB; PCI slots `J12`, `J11`, `J10`, `J9`.
- **Disks** (corrected 2026-12-13, later): the hard disks are the master and slave of the Ultra ATA controller's first bus (the CMD646, ppc-g3.md), and the CD is on the built-in ATA bus (`G3Machine::cd_at`). At first the hard disk and the CD shared the built-in bus and a second hard disk was refused.
- **Start-up device**: Automatic is the hard disk when there is one, else the CD; the hard disk's path is the Ultra ATA controller's (`ppc_g3::yosemite::BOOT_ULTRA`), the CD's is on the built-in bus (`config::boot_device_path`). The variables go into the CHRP `common` partition of `pram/nvram-g3bw.bin`.
- **Compatibility entry**: Mac OS 8.5.1 to 9.2.2 (`compat.rs`); only 9.2.2 was run.
- **Tests** (`tests::g3bw_tests`): the profile is seeded and valid; the machine builds on its own board; with the ROM, the card's ROM and the disk, the profile starts Mac OS 9.2.2 to the Finder at the app's 100 MIPS (release).
- **Preset** `g3-blue-white` ("Power Macintosh G3 Blue & White (128 MB, Rage 128 card)", `presets::PRESETS`, now eleven): model `g3bw`, 128 MB of 64/128/256, the Rage 128 card in `J12`, 640x480 (the window's first size: Mac OS 9.2.2 sets 1280x1024 on the card's emulated monitor since 2026-12-13, and offers 640x480 to 1600x1200, docs/ppc-g3.md); seeded as `configs/g3-blue-white.toml` and offered in F12 > Machine > Presets and Quickstart. Tests: `presets::tests` (its hardware record) and `g3bw_tests::the_blue_and_white_g3_preset_is_seeded_round_trips_and_may_start`.
- **Time base**: this board's was 10 MHz of guest time, not the Beige G3's 50 (ppc-g3.md, "Mac OS X 10.2 starts"); `set_mips` kept the divider whole at the pace's steps of 50 (10 at 100 MIPS, 25 at 250). Since 2026-12-23 it is 14 MHz with at least nine instructions a tick, because Mac OS 9's clock ran 5.4 times slow at 10 MHz: the board's slowest rate is 126 MIPS (ppc-g3.md, the last section).
- **Not verified**: the model in the app's own window; save states; Mac OS X through a profile (the headless test in `ppc-g3` starts it at 266 MIPS).

## 2026-12-13 (later): the Rage 128's 3D setting, the Power Mac G4 (PCI Graphics) and the Macintosh IIsi

**"3D drawing" for the Rage 128.** The Expansion Slots page shows the row under the AGP card whichever chip it is (Rage 128 or Radeon 7500), and under the first `rage128-pci` card of a G3 or G4. It is still `[slots] radeon_3d` (`cpu`, or left out for the host GPU), also taken from `RADEON_3D`; `Mac::set_radeon_3d` and `Mac::radeon_3d` cover the G3's slots and the G4's. The builder's warning when the GPU cannot be used reads "ATI video card: ...".

**Model `g4yikes`, "Power Macintosh G4 (PCI Graphics)".** The Blue and White G3's machine with a 7400 (`G3Machine::g4_pci`, ppc-g3.md): `Profile::is_g3()` and `is_g3bw()` are true for it, `is_g4_pci()` for it alone. It uses the Blue and White G3's ROM (`rom_db` lists both models for it), which the builder patches in memory (`BeigeG3::load_g4_rom`), its own NVRAM file `pram/nvram-g4yikes.bin` (the machine writes its name line into `nvramrc` after the file is loaded and after a reset), and the same limits, slots, disks and Mac OS range. Seeded as `g4yikes.toml`; preset `g4-pci`. Tests: `g3bw_tests::the_power_mac_g4_pci_*` (seeded and valid; it builds with a 7400; with the ROM, the card's ROM and the disk it starts Mac OS 9.2.2 to the Finder, release).

**Model `iisi`, "Macintosh IIsi".** `Board::Iisi` of `mac_classic::mac2` (mac-iici.md, the last section), through `Profile::mac2_board()`.

- Seeded profile `iisi.toml`: 8 MB, no FPU, the on-board video at 640x480 and 8 bits, `disks/System_7.0.1.hda` at SCSI ID 0, `pram/pram-iisi.bin`. Preset `mac-iisi-20` (`presets::PRESETS`, now thirteen).
- Limits: RAM a whole number of MB from 2 to 64 (the page offers 2, 5, 8, 17 and 64); no FPU (the CPU page says why in place of the checkbox, and a profile with `fpu = true` is refused with that reason); no cards in its slot. System 6.0.7 to 7.6.1 (`compat.rs`); only 7.0.1 was run.
- Soft power: `Mac::powered_off` now reads the IIsi's too, so Shut Down stops the app with its disks saved, as on the Quadra 900.
- Test: `matrix_tests::the_iisi_default_profile_boots_7_0_1_and_shuts_down_through_egret` (the Finder at frame 1,273, off 68 frames after Shut Down; release).
- **Not verified**: the model in the app's own window; the F12 pages for it were not drawn.

## 2026-12-13 (night): the G4's mouse has three buttons and a wheel; the sound queue's reserve

- **Buttons.** On the Power Mac G4 (`Mac::has_usb_mouse`) the host's right and middle buttons are the USB mouse's second and third (`Mac::other_button`, `Sawtooth::usb_mouse_button`); Mac OS X takes the right one as a secondary click (Warcraft III's orders). The middle button therefore no longer releases the pointer on the G4: Right Ctrl, Ctrl+Alt or leaving the window do. On every other machine the mouse has one button, the right button does nothing, and middle-click releases as before. Releasing lets go of all three buttons.
- **Wheel.** While the pointer is captured the host's wheel turns the G4's USB mouse's wheel (`Mac::wheel`): a notch is a click; a touchpad's pixels count 40 to a click, the remainder kept (`App::wheel_rest`). The mouse reports it only to a host using the report protocol; Mac OS X picks it up after a restart ([ppc-g4.md](ppc-g4.md), the last section).
- **The sound queue's reserve** (`audio::Stream::fill`). The queue started playing at 50 ms and aimed the rate trim at that fill. When the emulator's frames come unevenly (a game short of processor) that ran dry again and again: scratchy sound, although the guest's own sound had no gaps. Now an underrun within 5 s of playing starting adds 25 ms to the reserve, up to 125 ms. Thirty seconds of playing without one gives 25 ms back, and another machine starts at 50 ms. The queue's limit is three times the reserve once that passes 50 ms. A fast-forward, which runs the queue dry once on purpose, does not grow it.
- Tests: `audio::tests::a_queue_that_keeps_running_dry_keeps_more_in_reserve`, `an_underrun_fades_out_and_waits_for_the_prebuffer_again` (now waits for the larger reserve).
- **Not verified:** any of it in the app's window: the right button in Warcraft III, the middle button and the wheel under Mac OS X, whether the reserve stops the scratches and what latency it settles at.

## 2026-12-13 (sixth session): the Macintosh Classic II and LC III

Both run on `mac_classic::mac2` (`Board::ClassicII`, `Board::LcIII`; [mac-iici.md](mac-iici.md), the last sections), through `Profile::mac2_board()`. The profiles are seeded by `default_profiles()` at the app's next start (`classicii.toml`, `lciii.toml`) with the presets (`mac-classic-ii.toml`, `mac-lc-iii.toml`; `presets::PRESETS`, now fifteen).

**Model `classicii`, "Macintosh Classic II".**
- Profile: 4 MB, no FPU, the built-in 512x342 1-bit screen, `disks/System_7.0.1.hda` at SCSI ID 0, `pram/pram-classicii.bin`. Preset `mac-classic-ii`, "Macintosh Classic II (16 MHz, 4 MB, System 7)".
- Limits: RAM 2, 4, 6 or 10 MB (`CLASSIC_II_RAM_MB`; the page offers those four); no FPU (the CPU page says the socket is empty); no slot; the screen is fixed. The builder refuses a ROM that is not 512 KB. System 7.0.1 to 7.6.1 (`compat.rs`); only 7.0.1 was run.
- Soft power: Shut Down ends in Egret's power-down, and the app stops as on the IIsi.
- The debugger's "ROM" bookmark is `$4000_0000 + Board::rom24()`, so the Classic II's points at `$40A0_0000`.
- Test: `the_classicii_default_profile_boots_7_0_1_and_shuts_down_through_egret` (the Finder at frame 1,178, off 68 frames after Shut Down; release).

**Model `lciii`, "Macintosh LC III".**
- Profile: 4 MB, no FPU, the built-in video at 640x480 and 8 bits, `disks/Quadra_2047MB_ID1.hda` (the sparse System 7.5.3 disk the `matrix-05` profile also uses: System 7.0.1 refuses this model) at SCSI ID 0, `pram/pram-lciii.bin`. A running machine writes to that disk; point the profile at a copy to keep the original. Preset `mac-lc-iii`, "Macintosh LC III (25 MHz, 4 MB, System 7.5)".
- The monitor: the Display page has a "Monitor" list in place of the size and depth lists: the 12-inch 512x384, the 13-inch 640x480, the 15-inch portrait 640x870 (1 bit) and the 16-inch 832x624. The builder turns the profile's `[video]` size into the monitor's sense code (`builder::lciii_monitor`, `sonora_monitor::for_size`) and gives it to the machine before its first frame; the Mac OS picks the mode and the depth from it. A change takes effect at the next start, not at Apply.
- Limits (`validate::check_lciii_display`): RAM 4, 6, 8, 12, 20 or 36 MB; no FPU; no slot; one of the four monitor sizes; the portrait at 1 bit only; above 8 bits only 16 bits at 640x480. The builder refuses a ROM that is not 1 MB with the checksum `ECBBC41C` (the fixture collection's file of that name is the Quadra 700's ROM). System 7.1 to 7.6.1 (`compat.rs`); only 7.5.3 was run.
- No soft power: Shut Down ends at "It is now safe to switch off your Macintosh." and the app keeps running; the message's Restart button starts the machine again.
- Test: `the_lciii_default_profile_boots_7_5_3_and_shuts_down_to_the_switch_off_message` (on a copy of the disk in a `ScratchDir`; the Finder at frame 2,282; release). At 4 MB the Finder is still busy 600 frames after it starts, and a click on Special then is lost: the test tries Special > Shut Down up to four times (it took two).

**Not verified:** either model in the app's own window; the F12 pages for them were not drawn; the LC III's 512x384, portrait and 832x624 monitors from the app (832x624 boots in mac-classic's `boot_lciii`).

## 2026-12-14: host folders packed behind the window; a cache that survives the Mac's writes

**Why a launch took one to two minutes.** The last profile (`configs/G4_OSX_8GB.toml`) shares a 9.2 GB host folder, and its `.pack.toml` record required the image's length and modification time to be as last written. The Mac writes to its own volume while it runs, and a session that ended without the final flush left those different, so the next launch found the record stale and read and packed all 9.2 GB before it opened a window, printing nothing. With a valid record the build took 0.66 s and the first frame came at 1.04 s.

**The pack runs behind the window** (`packjob.rs`). `builder::begin_build` plans the profile's host folders on the main thread (a cache check: a walk of the listing and a few header reads, about 0.1 s for the 743-file, 9.2 GB folder) and returns `Begun::Built` when every folder is ready, the old fast path, or `Begun::Packing` with a stand-in machine (the profile without its host-folder disks, never run) and the folders to pack. `PackJob::start` packs them on a thread: progress in a shared `Status` (stage, bytes done of the total, folder i of n), the result on a channel; dropping the job cancels it (checked after each file read and each megabyte written), and a new job cancels and joins the one before it, so two packs never write one image. The app polls it in `about_to_wait` and, when it is done, plans again (the packed folders now match; a folder that failed becomes a warning), builds the real machine and starts it: from `main` (the chooser and `--last`), the chooser's Start (remembered when pressed during the pack), Apply, a change of profile (which cancels the pack in progress), and a cold reboot. Quick-load is refused while packing; quitting cancels the job and waits up to 5 s. Only a complete image is renamed into place (`write_sparse` writes `.partial` and removes it on cancel). What is shown: `packing Games (9.2 GB)…` on standard error before anything else and `packed Games in N.N s` at the end; the window title `[45%: Packing the host folder Games: Reading (4.1 GB of 9.2 GB)]`; and in the window a "Preparing the host folder" box with the status line and a progress bar (`MenuModel::packing`, drawn in `panel::overlays`). `hostpack::pack_folder_disk_with` reports progress and can be stopped (`hostpack::CANCELLED`); the folder is now read once (it was read twice, the first time only to size the free space).

**The record, version 2** (`packcache.rs`; its module doc has the rules). It holds the folder, a fingerprint of the listing (every name, size and modification time; empty when the host changed the folder during a session), the driver's hash, the map of host files to Mac files, the image's layout (disk size, the HFS volume's offset in the partition map, its signature `BD`, `H+` or `HX`) and the volume's catalog when folder and volume last agreed (`[[since]]`, with the time `agreed`). The image is reused whatever the Mac wrote to it, however far the sparse file grew and whatever its modification time; it is packed again only when the listing differs, the image is missing, truncated, resized or no longer opens as a sparse image with that partition and signature, or the driver or record version changed. A version 1 record is honoured when folder, listing and driver match and the image passes the same checks, so the existing records do not cause a repack; the app writes version 2 at its next flush. A reused image starts its session with the recorded catalog, so the first sync copies back what the Mac changed since the folder and volume last agreed, including in a session that crashed. Before any repack, `packjob::salvage` copies back from the old image (version 2 record, image intact) the files the Mac changed; deletions in the Mac are not carried over. When a sync finds the folder changed on the host the record is kept with an empty listing (it used to be forgotten), so the catalog stays for the salvage; the record is written to a `.partial` and renamed.

Tests: `packcache::tests` (`guest_writes_to_the_image_keep_it_reusable`: changed bytes, a grown sparse file, a later time; `a_change_on_the_host_packs_again`: a file added, resized, touched, renamed, and the driver, folder or an empty listing; `a_missing_truncated_or_damaged_image_packs_again`; `a_version_1_record_is_checked_and_honoured`; `the_listing_counts_what_packing_reads`), `packjob::tests` (a worker packs while the caller runs; a job stopped mid-pack leaves the image alone; a second job follows the first and failures are reported; a repack first copies back what the Mac changed), `hostpack`'s `a_pack_reports_its_progress_and_can_be_stopped`, `ui`'s `the_packing_progress_is_drawn_in_the_window`, and `host_folder_tests::a_host_folder_is_packed_while_the_app_runs` (the App without a window, with the IIci ROM: the stand-in, polling, the deferred build, a cache hit on rebuild, a change of profile mid-pack).

**Not verified:** the progress box, the title and the chooser's Start during a pack in a live window (the box is only drawn in a test); a pack of the 9.2 GB folder at its full size (only its listing was timed); quitting while the volume is built in memory, where the cancel is not checked (the quit then waits up to 5 s; the image is safe). A 9 GB folder is still built in memory. If the app stops between a sync writing host files and the record's save, a later salvage could copy a Mac version over a host edit made in that moment.

## 2026-12-14 (seventh session): blank disks take a System install

The SCSI Hard Disk's Create (blank, formatted) and the floppy drives' Create (blank) make their volumes with `mac_core::hfs_write` (`hda::blank_hda`, `build_empty_volume`). Until now each B-tree header node held its node map where the Mac keeps user data, so the File Manager saw every node free. The System 7.5.3 Installer stopped at once on such a disk with "An unknown error #-127 has occurred"; Special > Erase Disk in the Finder was the way round it. The map is now where the Mac reads it. A blank hard disk's catalog and extents files are now the size the Mac's Erase Disk makes them: 1/128 of the volume each, at most 1 MB. A blank 80 MB disk from `blank_hda` took the full Easy Install of 7.5.3 on a IIci and then started the Mac on its own. The details, the tests and the installed images kept in the collection are in [storage-and-hfs.md](storage-and-hfs.md), "Blank disks and the System 7.5.3 Installer".

**Not verified:** in a live window, an install onto a disk made with Create. Only the same `blank_hda` call, headless, was run through the Installer. Blank disks made before this change keep the fault: erase them in the Finder before installing.

## 2026-12-14 (seventh session): the Macintosh LC 580 / Performa 580CD

**Model `lc580`, "Macintosh LC 580 / Performa 580CD"** (`mac_classic::q630::Quadra630`, `Mac::Lc580`; [quadra-630.md](quadra-630.md)).

- **Profile:** 8 MB, no FPU (a 68LC040), 640x480 at 8 bits, `disks/Quadra_2047MB_ID1.hda` at SCSI ID 0, `pram/pram-lc580.bin`, no Ethernet. The app writes `configs/lc580.toml` at its next start.
- **ROM:** the builder refuses one that is not 1 MB with the checksum `06684214`.
- **RAM:** 4, 8, 16 or 32 MB (the sizes the ROM accepts of the flat RAM).
- **System versions:** 7.5.1 to Mac OS 8.1 (`compat.rs`); only 7.5.3 from SCSI and the Performa CD's 7.5.1 were run.
- **No floppy drive** (SWIM2 is not emulated): the Removable Media page says so and shows no floppy drives, and every floppy call does nothing.
- **CD-ROM:** a drive at SCSI ID 3, as on the other 68k Macs.
- **Internal ATA disk** (since 2026-12-14): the profile's `ata_hd`, on the Drives page as "Internal Hard Disk (ATA)" (see the last section).
- **Clock and PRAM** are Cuda's. The start-up disk record goes straight into Cuda's PRAM at `$78`.
- **Restart and Shut Down:** Restart counts in `reset_count`; Shut Down switches the machine off (soft power).
- **The model list** (Quickstart) now has its rows 1 pixel apart instead of egui's 3. With the new model the list no longer fit the smallest window: `ui::tests::choosing_a_model_takes_its_defaults_and_keeps_the_name_and_drives` found the Power Mac G4 below the visible part.
- **Test:** `the_lc580_default_profile_boots_7_5_3_and_switches_itself_off` (release). It boots a scratch copy of the default disk, reaches the Finder at frame 1,354, and switches off 120 frames after Special > Shut Down.

**Not verified:** the model in the app's own window (the F12 pages for it were not drawn); save states from the app; a disc change while the machine runs.

## 2026-12-14 (seventh session): the LC 580's internal ATA disk

- **Profile:** `ata_hd` (TOML `ata_hd = "disks/..."`, left out when empty) is the LC 580's internal ATA disk, the master on its ATA bus. `builder::build_machine` attaches it. A raw image is read whole and written back on eject, restart and quit, under the key `builder::ATA_HD_ID` (`0x80`) in `Media::hd`; `Mac::hd_data` answers for it. A sparse image is used in place.
- **Drives page:** for the `lc580` only, a group "Internal Hard Disk (ATA)" with the path, Mount..., Create (blank sparse images of 250, 500, 1024 or 2047 MB; `ata.blank.N`, `App::create_ata_disk`) and Eject (`ata.mount`, `ata.eject`). Its note says the ROM's own ATA driver starts from the disk, and that a blank one is initialized with the Performa CD's Internal HD Format (then Restore All Software), or with Drive Setup.
- **Other:** a change comes in at the next cold reboot (the cold-section check covers `ata_hd`). The Disk Explorer lists the disk as "ATA Disk". `validate::check` warns when another model has `ata_hd`. Keeping the drives when the model changes keeps `ata_hd` as well.
- **Save states** of the LC 580 now carry the ATA disk's contents (a sparse image is not copied).
- **Test:** `the_lc580_takes_its_internal_ata_disk_from_the_profile` covers the TOML round trip, the attachment, the write-back, a sparse image and the warning. The install path itself is in `boot_lc580` (docs/quadra-630.md, last section).

**Not verified in the app's window:** the Drives page group drawn, Create, and an install run by hand.

## 2026-12-14 (eighth session): serial ports to the host

The SCC's modem and printer ports can be carried to the host (`serial_link.rs`). The profile's `[network]` has `modem_link` and `printer_link`, both left out when empty. The F12 page Sound, Network & Input has a field for each, with the forms on hover:

| Link | What it does |
|---|---|
| `listen:PORT` or `listen:ADDRESS:PORT` | Waits for a TCP connection, on 127.0.0.1 when no address is given. One connection at a time; another is taken when it ends. |
| `tcp:HOST:PORT` | Connects to a TCP server, and again a second after the connection ends or fails. |
| `file:PATH` | Opens PATH for reading and writing: a serial device (`COM3`, `\\.\COM10`, `/dev/ttyUSB0`), a named pipe another program serves (`\\.\pipe\NAME`), or a pseudo-terminal or FIFO (on Unix, an end that `socat -d -d pty,raw,echo=0 pty,raw,echo=0` prints). |

**How a link runs:**
- Each link has its own threads; the emulator trades bytes with it once a frame (`HostPort::pump`).
- What the Mac sends in asynchronous mode goes out. Bytes sent while nothing is connected are dropped, as on a real port.
- What comes in waits on the SCC's line (`Scc::queue_rx_bytes`). It enters the three-byte receive FIFO one character time apart at the baud rate the Mac programmed, while the FIFO has room. The host can send as fast as it likes and nothing is lost to an overrun: in effect the link has flow control.
- DCD and CTS are on while the other end is connected, so a modem program sees a carrier and a printer driver a ready printer.
- A port in SDLC mode (AppleTalk on the printer port) is left to LocalTalk.
- A linked port is taken from the virtual ImageWriter: the printer port's bytes go to the link, not to printer capture.
- The links are the application's settings (`HostSettings`): a change applies to the running Mac at once, and an unchanged link keeps its connection.
- `validate::check` warns about a link it cannot read, and about the ImageWriter left without its port.

**Not done:** Anubus does not create a named pipe or a pseudo-terminal itself. Creating one needs platform calls that safe Rust does not reach, and `unsafe` is kept to the PowerPC JIT. It opens one that another program made. The modem control outputs (DTR, RTS) are not passed to the host, and a serial device's baud rate is not set from the Mac's.

**Tests** (`serial_link::tests`, real sockets on 127.0.0.1):
- link text parsed;
- a listening port takes a client: carrier up, 2,000 bytes through the FIFO in order, bytes back to the client, carrier down when it leaves;
- a connecting port reaches a server, and reports one that is not there;
- a port in SDLC mode is left alone.

Also: `scc::tests::bytes_from_a_host_link_arrive_at_the_baud_rate_and_wait_for_room`; the live edit in `apply_changes_floppies_and_watched_cd_drives_without_a_restart`; `validate` `a_serial_link_that_cannot_be_read_is_reported`.

**Not verified with a guest:** a terminal or modem program in the Mac (ZTerm, a BBS over `tcp:`), MacTCP or Open Transport PPP over the link, a real serial device or a named pipe.

## 2026-12-14 (eighth session): CD audio, the Quadra 900 preset, ROMs from firmware updaters

- **CD audio.** A `.cue` sheet can be mounted wherever a CD image can (pickers, drag and drop, `scsi_cd`, live disc changes); `builder::read_cd` reads it. The drive gets the data track, and the disc's audio tracks go to the drive's player. `Mac::mix_cd_audio` adds what the drives play to the Mac's sound after `drain_audio`, in both the normal and the fast-forward paths, so the play position keeps time with the Mac. Details, and what Apple's driver sends, in [storage-and-hfs.md](storage-and-hfs.md) ("CD audio").
- **Preset `quadra-900-25`:** Macintosh Quadra 900, 25 MHz, 16 MB (the board's RAM sizes: powers of two from 4 to 256 MB), FPU, five NuBus slots, seeded as `quadra-900-25.toml`. The Quadra 700's preset was there already. (The Quadra 650 and 800 joined later the same day; see the next section.)
- **ROMs from Apple's firmware updaters:** `mac-disk-manager extract-rom UPDATE [OUT.rom] [--model NAME] [--force]` (`romtool.rs`; it replaces the `fwrom` example of `mac-core`).
  - UPDATE is the updater as downloaded: a `.smi` in MacBinary or BinHex, one with its AppleDouble file, a `.smi.sit`, a decoded disk image, or the firmware file itself.
  - It builds the ROM with `mac_core::fw_update` (formats in its module doc and [ppc-g4.md](ppc-g4.md)) and reports each section's Adler-32 as verified. It writes OUT only when every check passes, and keeps an existing OUT unless `--force`.
  - The G3 Firmware Update 1.1 gives the Blue and White G3's ROM. The G4 Firmware Update 4.2.8 needs `--model`: it holds 26 machines' configuration records, and `Sawtooth` gives the registry's `EF98482C`.
  - A build of another model's record is reported as not in the registry. The header-only match would otherwise call it the Sawtooth ROM.
  - Tests: `fw_update::tests` (a synthetic `fw99` file: built per model, damaged files, sections and records refused, the file found in a volume, in an NDIF image and in a StuffIt archive; the real updaters when the collection has them) and `romtool::tests` (arguments; nothing written on an error or over a file).
  - The disk manager's window has it too since the next section (Extract ROM...).

## 2026-12-14 (ninth session): the Quadra 650 and 800; Extract ROM in the disk manager

- **Models `quadra650` and `quadra800`** (`available: true`; the Quadra 800 had been listed as not emulated). Both name the ROM `roms/68040/MacQuadra650_F1ACAD13.rom`, which the registry now gives both machines (`rom_db`; the first Quadra 800s' `F1A6F343` is an alternate revision of the 800).
  - `Profile::is_quadra()` includes them; `Profile::wombat()` says which.
  - `build_machine` builds `Quadra700::new_wombat`. It refuses a ROM that is not 1 MB, and RAM that is not 8 MB plus up to four SIMMs of 4, 8, 16 or 32 MB (`wombat_banks`).
  - With Ethernet on, the machine gets the NAT (`Quadra700::nat`): the built-in Sonic is joined to the host's network as the G3's and G4's Ethernet are. `validate` no longer warns about Ethernet on these two.
  - The window title names the machine (`Wombat::name`).
- **Defaults** (`config::model_profile`): 16 MB, the FPU, the on-board DAFB II at 640x480 and 8 bits, Ethernet on, `disks/Quadra_2047MB_ID1.hda` (System 7.5.3; 7.0.1 and 7.1 without its enabler refuse these machines), a PRAM file each (`pram-quadra650.bin`, `pram-quadra800.bin`). The Drives page says SuperDrive, the Display page names the DAFB II and the slots $C-$E, the processor section says the PMMU is built in. The RAM list is `panel::RAM_WOMBAT` (8, 12, 16, 20, 24, 32, 40, 48, 56, 72, 88, 104, 136 MB), the same sizes as `validate::WOMBAT_RAM_KB`. `validate::limits`: up to 16 bits at 640x480, NuBus `C`, `D`, `E`. `compat`: System 7.1 to Mac OS 8.1.
- **Presets `quadra-650-33` and `quadra-800-33`:** 33 MHz, 8 MB, FPU, Ethernet; seeded (`PRESETS` 18; 38 default profiles).
- **Tests:**
  - the model rows of `every_runnable_machine_has_a_complete_default_configuration` and `real_roms_fill_every_runnable_machine_when_present`;
  - the preset tables;
  - `validate::tests::the_wombat_memory_sizes_are_the_board_and_four_simms`;
  - `tests::the_quadra_650_and_800_presets_build_the_wombat_board` (a stand-in ROM: the model, 33 MHz, the NAT, the SIMM rule, a state round trip);
  - `tests::the_quadra_800_preset_boots_7_5_3_and_saves_state` (release, with the ROM and the System 7.5.3 disk: through the app to the Finder, a quick save and load).
  - The tests that used the Quadra 800 as their model that does not run now use the Power Macintosh 7100 or 8500.
- **Not verified:** the two machines in a live window (the panel pages were drawn by the headless tests, the machines run headless); the serial links on these models (the SCC and its code are the Quadra 700's).

**Extract ROM in the disk manager's window.** The toolbar's Extract ROM... (`Cmd::ExtractRom`):

1. It asks for the updater (`Host::pick_update`).
2. When the updater builds the ROM of several machines, it asks which one (`Dialog::RomModel`, the names from `fw_update::models_in_update`).
3. It builds the ROM with every section's checksum verified.
4. It asks where to save, suggesting `<machine>_<CRC32>.rom` beside the updater (`Host::save_rom`).
5. It shows the same report as `extract-rom`: the version, the size, the CRC32, each section verified, and the registry's name for the build.

A file that is not an updater, or a damaged one, gives a message saying why, and nothing is written. Cancelling the save writes nothing. The native save dialog asks before it replaces a file.

Tests:
- `tests::ui::extract_rom_asks_for_the_machine_and_saves_its_rom`: the toolbar button, the model chosen by a click, the file and the report;
- `extract_rom_builds_one_machine_s_rom_and_writes_nothing_on_failure`;
- `extract_rom_builds_the_sawtooth_rom_from_apple_s_g4_updater` (release, with the updater: 26 machines listed, `Sawtooth` gives `EF98482C`);
- `fw_update::tests` list the models of the synthetic and the real file.

**Not verified:** the native file dialogs themselves (the tests answer them through `Host`).

## 2026-12-16: the Macintosh LC II

**Model `lcii`, "Macintosh LC II"** (`available: true`; it was listed as not emulated). It runs on `mac_classic::mac2::Board::LcII` ([mac-iici.md](mac-iici.md), last section) through `Profile::mac2_board()`.
- Profile (`lcii.toml`): 4 MB, no FPU, the built-in video at 640x480 and 8 bits, `disks/System_7.0.1.hda` at SCSI ID 0, `pram/pram-lcii.bin`. Preset `mac-lc-ii`, "Macintosh LC II (16 MHz, 4 MB, System 7)" (`PRESETS` 22; 46 default profiles).
- The monitor: the Display page has a "Monitor" list, as the LC III's: the 12-inch 512x384 and the 13-inch 640x480. The builder turns the profile's `[video]` size into the sense code (`builder::lcii_monitor`, `v8_monitor::for_size`) before the machine's first frame; a change takes effect at the next start.
- Memory (CPU page): 4, 6, 8 or 12 MB, the last shown as "12 MB (10 MB usable)" (the V8 reaches 10 MB).
- Limits (`validate::check_lcii_display`): one of the two monitor sizes; above 8 bits only 16 bits at 512x384. No FPU, no slot. The builder refuses a ROM that is not 512 KB with the checksum `35C28F5F`. System 7.0.1 to 7.6.1 (`compat.rs`, unchanged); 7.0.1 and 7.5.3 were run (headless).
- Test: `the_lcii_default_profile_boots_7_0_1_on_its_monitors` (release, with the ROM and the disk: the default profile at 640x480 and again at 512x384, through the builder to the Finder, on a copy of the disk).
- The model rows were added to the default-configuration, ROM-scan, preset and `RUNNABLE` tables; the not-emulated list test now uses the SE FDHD and the Power Macs alone.

**Not verified:** the LC II in the app's own window; its F12 pages were not drawn by eye.

## 2026-12-16: the Macintosh Quadra 950

**Model `quadra950`, "Macintosh Quadra 950"** (`available: true`), on the Quadra 900's board with its own board ID and 33 MHz (`Quadra700::new_quadra950`; [quadra-900.md](quadra-900.md), last section).
- The ROM is `roms/68040/MacQuadra950_3DC27823.rom`, its own; the builder refuses any other ("needs its 1 MB ROM (3DC27823)"). The registry has it with its CRC32, and the ROM scan fills the model from it.
- `Profile::is_quadra900()` is true for the 950 as well (every page and limit of the 900 applies: Egret, the IOPs, the RAM sizes, the five NuBus slots, no processor-clock multiplier); `Profile::is_quadra950()` tells it apart for the builder, the window title and the ROM prompt.
- Profile (`quadra950.toml`): 16 MB, FPU, 640x480x8, `disks/System_7.0.1.hda`, `pram/pram-quadra950.bin`. Preset `quadra-950-33`, "Macintosh Quadra 950 (33 MHz, 16 MB)" (`PRESETS` 23; 48 default profiles).
- The Quickstart Model list's 68040 family now has nine models; its popup is 440 pixels high so all nine and the note show without scrolling.
- The ROM prompt now names the Wombat ROM (`F1ACAD13`) for the Wombat models, which it used to give as the 700/900's.
- Test: `the_quadra_950_default_profile_boots_7_0_1_as_a_quadra_950` (release, with the ROM and the disk: title, 33 MHz, the Finder, box flag 20, Egret's clock, ADB through the IOP; the 700/900 ROM refused).

**Not verified:** the 950 in the app's window; the taller Model list drawn by eye.

## 2026-12-16: the Macintosh SE FDHD

**Model `sefdhd`, "Macintosh SE FDHD"** (`available: true`; it was listed as not emulated, then partly emulated). It runs on `mac_classic::Model::SeFdhd` with the modelled SWIM ([compact-macs.md](compact-macs.md), last section); `Profile::model()` maps it, and `--model sefdhd` picks it on the command line.
- Default profile (`sefdhd.toml`): 4 MB, 512x342x1, `disks/System_6.0.8.dsk` in the internal drive, `pram/pram-sefdhd.bin`. The ROM scan fills it from `B306E171`. The preset `mac-se-8` is seeded now (`presets::tests`).
- Memory: 1, 2, 2.5 or 4 MB, as on the Plus (`builder`, `validate`).
- ROM check: the registry's `B306E171` entry is marked alternate, because it is another revision for the SE. It used to read "Known alternate revision" for the SE FDHD too, although it is that model's own ROM. A ROM is now an alternate only when it is not the asked-for model's primary (`rom_db::is_alternate_for`, used by `check` and `pick_best`), so it reads Verified for `sefdhd` and stays an alternate for `se`.
- Storage text (Machine page): "SWIM, an internal and an external SuperDrive (400K, 800K, 1.44 MB); SCSI (NCR 5380), IDs 0-6". Floppy Drive 2 is the external drive. The guest's ejects (Command-E, Put Away, Shut Down) come back to the app through `take_ejected` for the write-back, as on the other compact Macs.
- Matrix profile `configs/matrix/matrix-26-sefdhd-6.0.8.toml`, test `m26_se_fdhd_two_superdrives_800k_eject_initialize_state_and_shut_down` (docs/test-matrix.md, M26).
- The not-emulated lists in the tests (`defaults`, `ui`) now hold the Power Macs alone.

**Not verified:** the SE FDHD in the app's own window; its F12 pages drawn by eye.

## 2026-12-17: the Power Macintosh 8500/120

**Model `pm8500`, "Power Macintosh 8500/120"** (`available: true`; it was listed as not emulated). `pm8500.rs` (`TntMachine`) puts `ppc_tnt::Pm8500` behind `mac_core::Machine`, and `Mac::Tnt` holds it; what each part does is in [power-mac-8500.md](power-mac-8500.md), last section.
- Quickstart: the PowerPC family of the Model list now offers it, with no not-emulated reason. The window title, the ROM prompt ("96CD923D or 9630C68B") and the Machine page's storage line ("SCSI on two buses: internal (MESH) and external (53C94), IDs 0-6, a CD-ROM drive at ID 3; no floppy") name it; the defaults line says NVRAM.
- Default profile (`pm8500.toml`, seeded at run time like every model's, not tracked): 64 MB, 640x480 on the 13" display, 2 MB of video RAM, `disks/Startup_7.5.3.hfv` at SCSI ID 0, `pram/nvram-pm8500.bin`, Ethernet off. Preset `pmac-8500-120`, "Power Macintosh 8500/120 (120 MHz, 64 MB, 13-inch display)" (`PRESETS` 24, without a disk like the other presets; 52 default profiles).
- The 8500 is a SCSI Mac on the Drives page (Start-up Disk by SCSI ID, seven IDs, the CD-ROM drive at 3) with an External check box per ID (the profile's new `scsi_external` list: those IDs go on the 53C94's bus). No floppy rows anywhere; a note says SWIM3 is not emulated.
- Display page: Monitor (12-inch RGB 512x384, 13-inch RGB 640x480, 17-inch multiple-scan 832x624) and Video RAM (2 or 4 MB). CPU page: RAM 16 MB to 1 GB in powers of two; no FPU check box (the 604 has one) and no JIT cache (the 8500 runs the interpreter at its fixed 120 MIPS).
- Validation: those sizes, a warning for floppies, the external IDs (0 to 6, warned when nothing is there or on another model). The builder refuses a ROM that is not 4 MB, another RAM size or monitor.
- The debug drawer lists the board's unmapped accesses (`debug::Unmapped::Tnt`) and reads memory through the 604's translation (`TntBus::peek8`).
- Tests: see power-mac-8500.md. The tests that used the 8500 as their model that does not run now use the 7100 and 8100.

**Not verified:** the 8500 in the app's own window: its pages drawn by eye, the keyboard, mouse and sound by hand, the clipboard.

**The Quickstart's Configuration list follows the model (2026-12-17).** (Since 2026-12-27 the list holds the app's own configurations, not the files; last section.) The list held every saved configuration, whatever the model, and its box showed the draft's name, so after choosing an LC 580 it could still say "Macintosh LC III" over the LC 580's ROM. Now:
- `PresetRow` carries the model it configures, and the list holds only the configurations for the model shown ("No saved configuration for this model." when there are none).
- Choosing another CPU family or model (`panel::follow_model`) loads the first saved configuration for the new model (`preset.load.N`, as a click in the list). With none, the box says "Custom" (`panel::config_shown`: the configuration loaded is another model's), and a name that was another model's configuration becomes the model's name, which Save then proposes.
- The popup is no wider than its box: egui lays a ComboBox's entries out without wrapping, so a long name (the G4's Quake II test presets) widened it past the window's edge, where egui moves a popup left, over the page column. Entries are cut with "..." and show their whole name on hover.

Covered by `ui::tests::the_configuration_list_follows_the_model` (the list for the LC III, its entries within the box, the CPU list to the 68040 loading the Quadra 700's configuration, the Model list to the LC 580 with none: "Custom" and the model's name). **Not verified** in a live window: the popup's placement at the window's right edge.

## 2026-12-17: the Power Macintosh 7100 and 8100

**Models `pm7100`, "Power Macintosh 7100/66", and `pm8100`, "Power Macintosh 8100/80"** (`available: true`; they were listed as not emulated). `pdm.rs` (`PdmMachine`) puts `ppc_pdm::Pdm` behind `mac_core::Machine`, and `Mac::Pdm` holds it; what each part does is in [power-mac-pdm.md](power-mac-pdm.md), "In the desktop app".
- Quickstart: the PowerPC family of the Model list offers both. Every model in the table now runs, so `config::not_emulated_why` gives no reason for any, and the Model list's note about greyed-out models is drawn only while some model is unavailable (the greying itself stays for the next model listed before it runs). The window title, the ROM prompt ("9FEB69B3") and the storage line (Curio's 53C94, IDs 0-6, a CD-ROM drive at ID 3, no floppy) name them; the defaults line says PRAM.
- Default profiles (`pm7100.toml`, `pm8100.toml`, seeded at run time): 40 MB, 640x480 on the 13" display, `disks/Startup_7.5.3.hfv` at SCSI ID 0, `pram/pram-pm7100.bin` / `pram-pm8100.bin`, Ethernet off. Presets `pmac-7100-66`, "Power Macintosh 7100/66 (66 MHz, 40 MB, 13-inch display)", which replaces `pmac-7100-80` (the 7100/80 had another ROM, `9B7A3AAD`), and `pmac-8100-80`, "Power Macintosh 8100/80 (80 MHz, 40 MB, 13-inch display)", without a disk like the 8500's (`PRESETS` 25; 56 default profiles). The Quickstart's Configuration list shows each under its model.
- SCSI Macs on the Drives page (Start-up Disk by SCSI ID, seven IDs, the CD-ROM drive at 3), all on Curio's bus (a note says the 8100's internal bus is left empty); no External boxes, no floppy rows (a note says SWIM3 is not emulated).
- Display page: a note (the on-board video on the 13-inch display, 640x480). CPU page: RAM 16, 24, 40, 72 or 128 MB (32 MB stops the start-up: power-mac-pdm.md); no FPU check box.
- Validation (`limits` `pm7100`/`pm8100`, `check_pdm_display`): those sizes, 640x480, a warning for floppies. The builder (`check_pdm`) refuses a ROM that is not 4 MB, another RAM size or screen.
- The debug drawer lists the board's unmapped accesses (the 8500's record, `debug::Unmapped::Tnt`) and reads virtual memory through the page table (`Pdm::physical`).
- `Machine::low_memory` translates logical page 0 on the PDM: the clock code (`low_time`) reads `Time` there.
- Tests: `pdm::tests` and `pdm_tests` (power-mac-pdm.md); `ui::tests::the_7100_and_8100_are_chosen_under_powerpc` (in place of the test that hovered them as not emulated); `defaults`, `validate`, `presets` and `config` tests with their rows, sizes and seeded profiles. The tests about models that do not run now go through the model table and check none is refused.

**Not verified:** the 7100 and 8100 in the app's own window: their pages drawn by eye, the keyboard, mouse and sound by hand, the clipboard.

## 2026-12-18: the 8100's internal bus, 32 MB on the 7100 and 8100, `main.rs` split

- **The 8100's disks go on its internal bus** (the second 53C94, which starts System 7.5.3 since this session: power-mac-pdm.md, "The fourth session"), as on the real machine: `PdmMachine::scsi` is the 8100's internal bus and the 7100's one bus (Curio's), and the Drives page shows the **External** box beside each ID on the 8100 too (on the 8500 it means the 53C94 instead of MESH; on the 8100 Curio's 53C94 instead of the internal chip). `scsi_external` IDs move there at the build (`PdmMachine::move_to_external`); their disks are still tracked for write-back by ID (`Mac::hd_data`). On the 7100 the setting warns that the model has one bus. A note on the page says which bus the IDs are on. The default 8100 profile now starts from the internal bus.
- **32 MB is offered again** on both (16, 24, 32, 40, 72, 128 MB): the board model now has the SIMM sockets, and 32 MB is a 16 MB and an 8 MB bank (power-mac-pdm.md).
- **Save states:** the 7100's and 8100's are `PDM601B`, the 8500's `PM8500D` and the Beige G3's format 12 (`G3BEIGEC`); older ones are refused by their header (the shared MESH model and the PDM board gained fields).
- **`main.rs`** went from 4,351 lines to 1,346: `App`'s methods moved by subject into the files listed in "Source layout" above (moved, not changed: the methods are `pub(crate)` now because a method's privacy follows the module of its `impl`), and the free helpers to `input.rs`, `viewport.rs`, `clock.rs` and `app_explorer.rs`, re-imported at the crate root so other modules' paths stay. `tests.rs` (7,259 lines) became one file per test module in `src/tests/` (`matrix_tests.rs` is the largest, 2,916 lines).
- Tests: `pdm::tests::the_disks_and_the_cd_drive_go_on_the_main_bus`; `pdm_tests::the_7100_and_8100_build_with_their_disks_on_their_buses` (External on each model; 32 MB in two banks; 12 and 64 MB refused); the default-profile Finder test checks that the 8100 read its internal bus and the 7100 Curio's; `validate` checks the External warning on each model and 32 MB.

**Not verified:** the External box and 32 MB in the app's own window (by hand); the split app in a window (the tests drive `App` without one).

## 2026-12-18: the Quickstart's Configuration box shows long names whole

The Configuration box and its list were held to the other lists' width (at most 300 points) and cut longer names with "...", so a preset such as "Power Macintosh 8500/120 (120 MHz, 64 MB, 13-inch display)" read "...(120 MHz, 64 MB, 1...". The box and its list are now as wide as the longest name of the model's configurations needs (`panel::config_width`: the text at the button font, the padding and the arrow), but never wider than the room from the box's left edge to the right edge of the visible page (less 16 points for the popup's frame), so the list still cannot be pushed left over the sidebar. A name longer than that is still cut, and the box and the entry show it whole on hover. Tests: `ui::tests::the_configuration_list_follows_the_model` (the box grows past 300 points, the entries stay within the page) and `a_long_configuration_name_is_shown_whole` (the 8500's preset at 760 points: box and entries over 340 points, both entries as wide).

## 2026-12-18: dropped archives, `.dmg`, floppy rows, the 2D box, stale menu names

Found while writing the user wiki (`wiki/`), and fixed:
- **A StuffIt or BinHex archive dropped on the window** (also in MacBinary) went to `drop_target` as it was and was mounted as a "hard disk" on a free SCSI ID (the comment there said archives were expanded before it; nothing did). `App::dropped` now expands it first, as Insert... does (`archive_file`, `expand_archive`: the save dialog for the image), and places the image it made like any dropped image (`App::place_dropped`): a floppy-sized one in floppy drive 1, a larger one on a free ID. Test: `drop_tests::a_dropped_archive_is_expanded_and_its_image_placed` (a StuffIt archive and the same in BinHex, made with `sit_write`, recognised and their floppy image placed in drive 1).
- **The Disk Manager listed `.dmg` as a disk image** (its Open dialog and a double-click in a pane), but Mac OS X's UDIF images are not read. `browser::IMAGE_EXTENSIONS` no longer has it; a plain uncompressed one still opens through "All files". The firmware updater picker keeps `.dmg` (its error explains what a Disk Copy image needs). Test: `browser::tests::image_rows_are_known_by_extension_and_dmg_is_not_one`.
- **The shut-down and restart-loop messages** told the user to choose "Machine > Hard Cold Reboot", a menu removed with the menu bar; they now say to press F12 and click Reboot at the foot of the window.
- **Floppy rows on machines without a floppy drive**: the Drives page's Floppy Drives group showed on the Blue and White G3 and the G4 (PCI Graphics), and the Quickstart's Floppy 1 row on those and the LC 580. One rule now, `Profile::has_floppy` (not the Sawtooth G4, the Yosemite board's two models, the LC 580, the 8500 or the PDM), for both pages; `Mac::has_floppy` (the status strip's FD items) also answers false for the Yosemite board. Test: `config::tests::only_models_with_a_floppy_drive_show_one`.
- **"2D acceleration on the video card"** was offered on every model; only the Quadras' board uses it (`Quadra700::accel`, with a NuBus video card), so the Display page shows it for `Profile::is_quadra` only, with its tooltip corrected. Test: `ui::tests::the_2d_acceleration_box_is_offered_on_the_quadras_only`.

## 2026-12-18: settings that did nothing, and the app's home folder

- **Sound output** (`[audio] enabled`, Sound, Network & Input) was only shown in the summary. Off, the host is now sent silence (`event_loop.rs`: the frame's samples zeroed after the recording took them, so the output stream keeps its pace and a video recording keeps the sound); it is one of the `HostSettings`, so it is taken at once. The box no longer says "(ASC / PWM)".
- **Fast boot and Skip chime** were offered on every model, but the Quadras' board, the LC 580 and the Power Macs report their start-up's disk read at once (`boot_pacing_done` is true), so fast boot ended on its first frame. The page shows them where they act (`Profile::has_fast_boot`: the compact Macs and the Mac II family), Skip chime only while Fast boot is on. Test: `config::tests::fast_boot_is_offered_where_the_start_up_reports_its_disk`.
- **`[audio] sample_rate`, `[network] ethernet_bridge` and `serial_ip`** were read and written but never used; they are gone from `AudioCfg` and `NetworkCfg`. Profiles are read without `deny_unknown_fields`, so older files with them still load, and the keys are dropped when the profile is saved (`the_new_tables_parse_with_partial_contents` checks both); the four tracked `configs/matrix/matrix-*` profiles that had them lost them.
- **The app's home folder** (`config::repo_root`: `configs/`, `roms/`, `disks/`, `pram/`, `states/`, `captures/`, `prints/`, and where relative paths start) was the checkout fixed at compile time (`CARGO_MANIFEST_DIR`), so a copied executable used the original checkout's folders. It is now chosen once at start-up (`data_root`): `ANUBUS_HOME`; else the nearest folder at or above the executable with `configs/` or `roms/` (a build in the checkout's `target/` finds the checkout, a copy with its own folders finds those); else the checkout while it exists (build output elsewhere, as on a machine with `target-dir` set); else the executable's folder. Tests always use the checkout. Test: `config::tests::the_data_folder_follows_the_executable_before_the_checkout`. Not verified: a copied app in a window.


## State file names made safe (2026-12-19)

The Save State dialog's suggested name and the quick state's file took the profile's name as it was, so "Power Macintosh 8500/120 (...)" gave a name Windows refused ("The file name is not valid"), and its F5 state a path into a folder `quick-Power Macintosh 8500` that does not exist. `config::file_safe` now turns `<>:"/\|?*` and control characters into `-` and drops trailing dots and spaces; `state_file_name` and the new `quick_state_path` use it. A profile whose name had none of these keeps its old quick state. Test: `config::tests::a_state_s_name_leaves_out_what_windows_refuses`.

## The Beige G3's SCSI disks (2026-12-23)

On the Beige G3 the Drives page is "Hard Disks (ATA and SCSI)": Hard disk and Hard disk 2 are the ATA master and slave as before, and SCSI 2 to SCSI 6 (`[scsi_extra]`) are disks on the built-in SCSI bus (MESH), attached like the 68k Macs' SCSI disks. The row under whose ID the profile keeps the ATAPI drive's disc is shown as taken. On the Blue and White G3 and the G4 (PCI Graphics) a disk at IDs 2 to 6 gives a warning and is left out. Details, tests and what was not verified: [ppc-g3.md](ppc-g3.md), "SCSI disks on MESH in the desktop".

## `panel.rs` and `matrix_tests.rs` in several files (2026-12-23)

`panel.rs` (3,725 lines) keeps the window, the shared widgets (`act`, `cmd`, `group`) and the page dispatch (861 lines); each page is a file under `panel/`: `configurations.rs`, `quickstart.rs`, `cpu.rs`, `display.rs`, `drives.rs`, `media.rs`, `slots.rs` and `host.rs` (Capture & States, Advanced, Sound/Network/Input). Repeated rows became helpers (`path_field`, `taken_row`, `sensed_monitor`, one label for the floppy drive note); the widgets, their order, labels and command strings are the same, and the UI tests pass unchanged.

`tests/matrix_tests.rs` (2,921 lines) keeps the shared helpers (182 lines); the tests are in `tests/matrix_tests/`: `compact.rs` (M11, M01, M26), `classic.rs` (M02, M03), `iici.rs` (M04), `quadra.rs` (M05, the Quadra 900 and 950), `defaults.rs` (IIsi, Classic II, LC II, LC III, LC 580) and `ppc.rs` (M06, M07). The test names are the same, so a filter by name (`cargo test --release -p mac-desktop m11_mac_512k`) works as before; a test's full path has its family's module in it (`tests::matrix_tests::compact::m11_...`), where earlier sections give `matrix_tests::m11_...`.

## 2026-12-23: the home folder's order checked with a copied release build

The release `mac-desktop.exe` was copied to a temporary folder outside the checkout and started with `--profile` naming a profile that does not exist: that path seeds the default configurations in the home folder, prints "no such profile ...; profiles are in `<home>/configs`" and exits with 2, without a window. Six cases, each as the READMEs and `data_root` say:

| The copy | `ANUBUS_HOME` | Home chosen |
|---|---|---|
| alone in a folder, nothing beside or above it | unset | the checkout it was built from |
| the same | a temporary folder | that folder (its `configs/` was made and seeded, 56 files) |
| two folders below a folder holding `roms/` | unset | the folder holding `roms/` |
| with `configs/` beside it | unset | its own folder |
| with `configs/` beside it | a temporary folder | `ANUBUS_HOME`'s folder |
| with `configs/` beside it | set but empty | its own folder (an empty value does not count) |

The temporary copies were removed afterwards. **Not verified:** the last step of the order (the executable's own folder when the checkout no longer exists), which needs the checkout moved away; `config::tests::the_data_folder_follows_the_executable_before_the_checkout` covers it on `data_root` itself. A copied app run in a window (a Mac started from it) is still not tried.

## 2026-12-23: the Beige G3's Drives rows checked without a window

- `ui::tests::the_beige_g3s_drives_page_has_ata_and_scsi_rows` draws the Drives page for a Beige G3 profile at the window's width: **Hard disk**, **Hard disk 2** and SCSI 2, 4, 5 and 6 each have Mount and Eject, a click gives that ID's command (`hd.2.mount`, `hd.6.mount`, `hd.5.eject`, `hd.0.eject`), the ID the CD's disc is kept under (3) has no buttons, and the G4's page has no `hd.2` row.
- `g3_tests::the_beige_g3_mounts_scsi_disks_beside_its_ata_start_up_disk` (release, the ROM and three disks): a profile with the Mac OS 9.2.2 disk on ATA, the "SCSI Test" disk at SCSI 2 and a new formatted 20 MB disk (`blank_hda`, what Create > 20 MB... makes) at SCSI 5 is saved, loaded and built. What it found is in docs/ppc-g3.md ("SCSI beside ATA"): the Mac starts from the SCSI disk, not the ATA one; and the 20 MB volume did not mount from an ATA start until `mac_core::hda` wrote Apple's mark in the driver partition's map entry (fixed the same day).

## 2026-12-23: the Power Macintosh 6100

**Model `pm6100`, "Power Macintosh 6100/60"** (`ppc_pdm::Model::Pm6100`, which starts since this day: power-mac-pdm.md, last section), a PDM machine like the 7100 (`Profile::is_pdm`, `pdm::model_for`).

- RAM: 8, 16, 24, 40 or 72 MB (`pdm::RAM_MB_6100`, `validate::PM6100_RAM_KB`, the CPU page's `RAM_PM6100`): the board's 8 MB alone, or with one pair of SIMMs. `pdm::ram_mb(model)` gives the builder each model's list (`check_pdm`); the 7100 and 8100 keep theirs.
- The default profile `pm6100.toml` (40 MB, 640x480, `disks/Startup_7.5.3.hfv` at SCSI ID 0, `pram/pram-pm6100.bin`) and the preset `pmac-6100-60` (60 MHz, no L2 cache); 58 seeded profiles, 26 presets.
- The rest is the 7100's: one bus (External only warns), the CD-ROM drive at ID 3, the 13-inch display, no floppy; System 7.1.2 to Mac OS 9.1 in `compat`.
- **Save states** of the three PDM machines are `PDM601D` (with the SCSI disks, since 2026-12-26; `PDM601C` first kept the RAM without its empty pages); older states are refused by their header.
- Tests: `pdm::tests::only_a_4_mb_rom_makes_a_machine_with_the_ram_asked_for` (the 6100 with 8 and 72 MB; every offered size of every model fits its sockets), `pdm_tests` (the build and the default profile to the Finder, now three models), `ui::tests::the_7100_and_8100_are_chosen_under_powerpc` (the 6100 too), and the lists in `config/tests.rs`, `validate/tests.rs`, `presets.rs`, `defaults.rs` and `compat.rs`.

**Not verified:** the 6100 in the app's own window (its pages by eye, the keyboard, mouse and sound by hand).

## 2026-12-27: `--help`

`mac-desktop --help` (or `-h`) prints every flag and exits; a mistake on the command line prints what it is and the same text, with status 2. `cli::parse` returns errors now, so it is tested: `cli::tests::the_usage_and_the_flags_agree` compares the usage with the flags the parser takes. `mac-disk-manager` refuses an unknown option with status 2; it used to open its window and try to read a file of that name.

## 2026-12-27: the test matrix's profiles are not offered

The twelve `matrix-NN-*.toml` profiles were in `configs/`, so every list of configurations (Quickstart's Configuration box, the Configurations page) showed them as "Matrix NN: ...". Choosing a model loads its first configuration by file name, which for the Quadra 700 could be the matrix's. They are in `configs/matrix/` now; `config::list_profiles` does not look into folders. `--profile matrix-NN-...` still starts one (`config::find_profile`). When `configs/.last` names one at its old place, the app starts with `classic-7.0.1`, as for any profile that is gone. Tests: `ui::tests::the_quickstart_offers_only_the_apps_own_configurations` (the list opened for every model) and `config::tests::the_test_matrix_profiles_are_found_by_name_but_not_listed`.

## 2026-12-27: configurations are built behind the chooser's window

- **The hang.** Choosing `G4_OSX_8GB` in the Quickstart (or only the Power Mac G4, whose first configuration by file name it was) stopped the F12 window for about 16 seconds, and Windows greys a window that does not answer for 5. On the chooser every choice built the whole machine on the window's thread. The 8 GB disk was not the cost: it is sparse, and the check of its system reads 64 MB at most. The CD image (632 MB) is read whole, and it and the shared folder were on a hard disk that sleeps after 20 minutes: 4.1 s to read it uncached, plus the time to wake and seek. With the files in the host's cache the same build takes 0.3 to 0.7 s, so it did not show in tests. There was no lock involved.
- **Now** (`app_load.rs`): the window shows the configuration at once and `builder::begin_build` runs on a worker thread; `App::poll_load` installs the machine. Until then the machine and profile are the ones before, and the footer says "Reading the disks of ...". Start pressed meanwhile is remembered. Another choice replaces the one under way (one build runs at a time). One that cannot be built says so, and the window goes back to what it showed. Mount and Eject on the chooser (`App::change`) go the same way. `Machine`s are `Send` for this (`NubusCard: Send`).
- **A Mac that was never started** is not flushed (`flush_media`): each choice compared its flat disks with their files and listed its shared folders again, on the same sleeping disk.
- **The ROM table** is scanned again only when the configuration names other ROM folders (0.14 s each time).
- **Still on the window's thread:** the build before the window opens (the last configuration used), a cold reboot, and a disc put in a running Mac.
- **The Quickstart's line** said a Power Mac G4 starts Mac OS 8.6 to 9.2.2 and refuses any other system; it names Mac OS X 10.2 now on the three models that run it (`compat::starts_text`).
- Tests: `background_load_tests` (the build held back as by a sleeping disk, with an 8 GB disk and a 96 MB CD), `compat::tests::the_quickstart_names_mac_os_x_where_it_runs`.

## 2026-12-27: the Quickstart offers the app's own configurations only

- **What it showed.** Its Configuration list was the files in `configs/` for the model: a user's own (`G4_OSX_8GB`), five git-ignored `TEST:` profiles, and the shipped ones as the user had last saved them. Of the seeded files here ten had disks, CDs or a shared folder saved into them, and `mac-lc-iii.toml` had become an LC 580, listed under that model. A filter by file name would have let all of those through.
- **Now** the list is `config::builtin_profiles`, the profiles in the code that are written into `configs/` at the first start. Nothing in `configs/` changes it, a deleted file does not shorten it, and each entry has the drives it ships with: none, or the model's one start-up disk. `quick.load.FILE` loads one through `config::builtin_path`, a path that is no file (`<built-in>/FILE`): `config::load` reads it, `.last` can hold it, and Save asks for a name, so a file of the same name is not overwritten. The ROM is the one the last scan matched.
- **Choosing a model** loads the model's default (`quadra700.toml`'s, not the first file by name).
- **The box** shows the name of what is loaded, also a saved one that is not in the list. "Custom" and "No saved configuration for this model." are gone: every model has a configuration of its own.
- **The Configurations page** lists the files as before. The `TEST:` profiles are in `configs/test/` (git-ignored), which no list shows; `--profile test-quake2-voodoo2` finds them (`config::find_profile`).
- Tests: `ui::tests::the_quickstart_offers_only_the_apps_own_configurations` (every model, beside the files, a user's, a test's and a matrix profile), `the_configuration_list_follows_the_model`, `config::tests::a_built_in_configuration_does_not_come_from_its_file`, `background_load_tests::a_quickstart_configuration_belongs_to_no_file`.

## 2026-12-27: message boxes that were never shown, and a model without its ROM

- **What happened.** The Power Macintosh G4 (PCI Graphics) was chosen in the Quickstart with no ROM for it in `roms/`. "Reading the disks of ..." stayed, the F12 window only beeped, and one processor core was busy. The app had opened a message box ("cannot read the ROM"): the window list had it, owned by the F12 window, not visible, with its owner disabled.
- **Why it was not visible.** Windows shows a new dialog once its thread's message queue is empty, and a repaint asked for counts. winit 0.30 puts a repaint that comes while a dialog is open back in the queue (`WM_PAINT` while `should_buffer`), so the queue is never empty. The footer's spinner had asked for one just before. winit also ends a round of messages after each repaint, so with two windows any dialog could meet it.
- **Now** `mac_ui::DialogGate` holds dialogs back until a round of the event loop has painted nothing (a second at most). `App::notice` puts its text in a queue that `about_to_wait` shows, so code after it runs before the user has read it; commands (which open the questions and file dialogs) and dropped files wait for the gate too. The disk manager's commands do the same.
- **A configuration whose ROM file does not exist** is shown with nothing built: the badge says Missing and the footer says to choose the ROM file. Start says which file is missing, looks for it again, and leaves the configuration shown; it used to go back to the one before, so its ROM could not be chosen.
- **Save and Quit** no longer quits when the configuration could not be saved.
- Tests: `mac_ui::dialog_gate::tests`, `background_load_tests::{a_configuration_without_its_rom_stays_shown_until_one_is_chosen, start_looks_for_the_rom_again}`.

Confirmed by hand in the app's window: the Missing badge, the footer's line, the message box that Start then shows, and F12 working again after OK.

## 2026-12-27: the media dialogs remember their folder; what a refused floppy is told

- **Folders.** Insert and Mount opened in the folder of the image already in that drive, else in `disks/`, so an empty drive always went back to `disks/`. `App::pick_media` opens in the folder a file of the same kind was last chosen from: `floppy`, `hard-disk` (SCSI, ATA, the PCI SCSI card), `cd` and `image` (the Disk Explorer's Open, Duplicate). `config::remember_dialog_dir` keeps them in `configs/.folders` (git-ignored). A folder that is gone gives the old behaviour. ROM, state and save dialogs still open in the folder they did.
- **Forward slashes.** Paths are stored with `/`, and Windows' `SHCreateItemFromParsingName` refuses those (checked with a real folder), after which `rfd` sets no folder at all and Windows picks one. `menu::native_dir` turns them round for the open and save dialogs.
- **Drives of a model that is not running yet.** With the 512K running and the Plus chosen in F12, Insert... tried an 800K disk in the 512K and refused it, and Apply put a changed floppy into the running Mac. While the window's draft has another model than the Mac here (`App::other_mac`), the drive buttons (floppies, hard disks, CDs, Create, Share a folder) edit the draft only (`insert_shown`, `change_shown`), a floppy is checked against that model (`builder::floppy_fits`), and `split_edits` keeps floppies and discs for the cold reboot. A file dropped on the picture still goes to the Mac running.
- **A data floppy inserted before Start** (2026-12-28) went into the waiting machine's drive, where the ROM ejects a disk without boot blocks, while the same disk in the configuration is held back until the Finder runs. On the chooser Insert... and Eject now change the configuration and build the machine again (`insert_shown`, `eject_shown`). An eject by the Mac shows a message (`notice_guest_ejects`). A data disk inserted while the ROM is still starting is ejected, as on a real Mac.
- **The Quickstart's configurations name no disk** (2026-12-28). `config::model_profile` leaves every drive empty; `builtin_profiles` offers `se.toml` and `classic.toml` in place of the three `base_profiles` that name disks (those are still seeded into `configs/`; their old built-in names load the plain entries, for `.last`). `reset_to_defaults` keeps the drives and adds none. Where a section above gives a default profile's disk, it is only the one its tests mount. Files already in `configs/` are not changed.
- **A refused floppy** was always told "an SE reads 800K only", on every model. `builder::floppy_refused` says what the file is (a hard disk image, or a disk of its size), what this model reads, and for the 128K and 512K that there is no SCSI port.
- **Tests:** `media_dialogs_remember_their_folder`, `a_refused_floppy_is_told_for_the_machine_it_was_put_in`. The dialogs themselves were not opened.

## 2026-12-29: Fast floppies (the SE FDHD)

- **Report.** The SE FDHD was very slow to start from System 7.0.1's Install 1 disk. The emulation kept up (about 20 times real time); its SWIM drives turn at the real speed (`mac_devices::swim`), 50 to 60 sectors a second with seeks. The first sector came 33 s after power-on, the Installer started at 69 s and the disk went quiet at about 100 s, against 55 s on the Classic, whose `.Sony` hooks take no time. The part before the first sector (the memory test, and about 15 s waiting for a SCSI disk that is not there) is already run flat out by Fast boot.
- **`fast_floppy`** (`Profile`, on by default, offered by `has_fast_floppy`: the SE FDHD only): the event loop runs flat out while sectors move (`pacing::FloppyRush`, from `fd_io`), until 30 of the Mac's frames pass without one. Only at the 1x setting. Sound is off meanwhile, as in a fast boot, and held keys are let go early (`fastkeys`).
- **Tests:** `an_se_fdhd_reading_its_start_up_floppy_is_mostly_run_flat_out`, `a_floppy_is_at_work_until_no_sector_moved_for_half_a_second`.
- The user confirmed a start from an install disk in the window. **Not verified:** a format, which counts sectors only as they are stored: its verify and seeks may run at real time.

## 2026-12-30: the Windows key hook on its own thread

**Reported:** the window still does not take the Windows key for Command (the Start menu opens).

- The low-level keyboard hook (`winkeys.rs`) was installed on the window's thread, which also runs the emulator. Windows calls such a hook through the installing thread's message loop and, when the answer takes longer than its timeout, passes the key on as if there were no hook (and after enough of those removes the hook without a word). A frame that runs long, a disk rush at full speed or a dialog is enough. Putting the hook in again every two seconds (2026-12-05) brought a removed hook back but did nothing for the single late answer.
- Now `install_hook` starts one thread, once, that installs the hook and only waits in `GetMessageW`; it answers at once whatever the emulator does. The hook stays for the life of the program and takes the Windows keys only while the Mac has the mouse (`set_captured`), as before; `refresh_hook` is gone, and `remove_hook` only forgets the keys not yet handed over. The `unsafe` stays in `winkeys.rs`, where the hook's already was.
- Unchanged: with the pointer free (not captured) the Windows key is Windows's. Win+L and Ctrl+Alt+Del cannot be taken by any program.

**Not verified.** Any of it on screen: a test cannot press a real Windows key (injected keys are passed through on purpose). That the late answer was the cause is inferred from how Windows treats these hooks, not observed.

## 2026-12-30: Control above 1x

`fastkeys.rs` keeps the modifiers down while the Mac runs fast and lets every other key go after three frames. Its list held `$3B` for Control, the virtual key code; the host's key table (`input.rs`) sends ADB's raw codes, in which Control is `$36` and `$3B` is the left arrow. So at 2x and above, during Fast boot and during a floppy rush, Control was let go after three frames (Control-click, Control chords) and the left arrow was held like a modifier. The list now has `$36`. Test: `modifiers_stay_down_while_fast_and_nothing_changes_at_1x`. Not tried in the window.

New test `a_change_to_a_model_of_another_processor_waits_for_a_cold_reboot`: every pair of models with different processors (68000, 68030, 68040, 68LC040, 601, 604, 750, 7400), both ways, marks the Processor page and names both Macs in the note.
