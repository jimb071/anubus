# Macintosh Quadra 900 (shares `Quadra700`)

**Status (2026-12-12): boots System 7.0.1 and System 7.5.3 to the Finder from SCSI, in colour, with keyboard, mouse, clock, floppy, Restart and Shut Down; available in the desktop app as model `quadra900`.** The sections after "Current state" are the bring-up notes in the order they were written; where they disagree with "Current state", "Current state" is right.

## Current state

`Quadra700::new_quadra900(rom, ram)` builds the machine on the Quadra 700's board model (`QuadraBus::q900`, `Quadra700::is_quadra900`). The ROM is the 700's (`420DBFF3`, 1 MB); it takes the 900's decoder entry (kind $0E) from the ID the VIAs answer.

| Part | Model |
|---|---|
| Processor | 68040 with FPU, 25 MHz (the 700's core; the desktop's processor-clock multiplier is not offered on the 900) |
| RAM | Contiguous from 0; 4, 8, 16, 32, 64, 128 and 256 MB boot (power-of-two sizes: the ROM sizes banks of 4 MB x 2^n). The ROM's start-up memory test grows with the size: System 7.0.1 reaches the Finder at about frame 276 with 4 MB, 458 with 16 MB, 1186 with 64 MB, 2156 with 128 MB and 4095 with 256 MB. 68 MB (the 700's 64 + 4 layout) is not offered. |
| Video | The on-board DAFB, decoded as on the 700: registers at `$F980_0000` (including the 53C96 DRQ bit 9 at `$F980_0024`), video RAM at `$F900_0000`; 640x480, 1 to 24 bits. The DAFB must be decoded on the 900 too: without it the ROM faults millions of times and the screen stays black. |
| NuBus | Slots $A to $E (`Quadra700::install_card_sized` takes `A`-`E` on the 900, `D`-`E` on the 700). |
| Sound | The ASC/EASC as on the 700 (the chime plays). |
| ADB, PRAM, clock, power | Egret (`mac_devices::egret`), on VIA1's shift register; ADB data goes through the SWIM IOP. |
| Floppy | Two drives behind the SWIM IOP (`mac_devices::iop::SwimIop`, the .Sony driver's messages on channel 2). |
| Serial | The SCC IOP's mailbox (`Iop`); messages are completed as sent and the SCC chip answers at `$50F0_C020` as in bypass mode. |
| SCSI | Two 53C96 chips: `esp` at `$50F0_F000` (pseudo-DMA `$F100`) carries the disks, `esp_ext` at `$50F0_F402` (pseudo-DMA `$F500`) is an empty bus. Both raise VIA2 CB2. |

**The IOPs** (`mac_devices::iop`, module doc for the register and mailbox layout). The 6502s and their firmware are not run: `Iop` keeps the 32 KB RAM and the message channels, and `SwimIop` answers the Quadra ROM's drivers at the level of their messages. Two details the drivers depend on:

- The host's data register is byte-wide at offset 8, but the drivers write it with `move.l`, which reaches the chip as four byte accesses at offsets 8 to $B. All four offsets are the data register; decoding only offset 8 lost three bytes of each long word (the ADB autopoll map stayed 0, so the mouse and keyboard were never polled).
- ADB (channel 3): messages from the host are `flags, count, command, data`; set-autopoll is `$60 02 xx map_hi map_lo`. The ROM's ADB start-up runs 51 collision-resolution passes; that is the ROM's design, not a stall.

**.Sony over the SWIM IOP (channel 2)**:

- The IOP-to-host message for "disk inserted" is code **1**. Code 2 makes the driver post a `diskEvt` whose high word is -1, and the File Manager's filter (`$4081_C7FC`) then ejects the disk.
- In the status reply, bytes +6 to +9 are drive flags: byte 7 is the disk-in-place state (1, or 2 once accessed) and byte 9 is $FF (two-sided). The long word at +$A is copied by the driver to `dQDrvSz` (its low word, the block count) and `dQDrvSz2` (its high word), so +$A..+$B hold the block count and +$C..+$D its high word. +$1A holds the plain block count, and +$1E the icon bits.
- With the wrong size bytes, or code 2, a floppy inserted at the Finder is ejected at once.

**Egret one-second mode.** The ROM sends `01 1B 03`. From then on, every second, Egret sends the unsolicited packet `01 00 03 <seconds, big-endian>` (mode 1 sends `03 00 00`), and the ROM's handler stores the time in `Time` ($20C). Without these packets `Time` stays fixed. The System 7 Finder then never processes a newly mounted floppy: it mounts, but no icon appears.

The packet starts only after the lines have been quiet for 8000 CPU cycles (`QUIET_CYCLES`: Idle, TIP low). If the Mac raises TIP with the shift register set to output before the first data byte, the tick is aborted and re-armed, and the Mac's own packet goes first. Without these two rules, a tick that started during the ROM's polled clean-up of an Egret session hung Restart.

**Power.** Egret pseudo command `$0A` (power down) and `$11` (restart) become `Egret::take_power_request`. `Quadra700::step` stops the machine on power-down (`powered_off`; frames still count, nothing runs) and resets it on `$11` (`restarts` counts these). System 7.5.3's Special > Restart does not send `$11`: it starts the ROM over through the RESET instruction. `QuadraBus::reset_devices` therefore also ends Egret's session (`Egret::reset_session`: phase idle, TREQ released, one-second mode off until the ROM turns it on again). Special > Shut Down sends `$0A`.

**SCSI Manager 4.3 and the second chip.** System 7.5.3's SCSI Manager 4.3 probes both buses. While one chip answered at both addresses, it hung at "Starting up" in its target-mode code. The second chip must be a separate, empty `Ncr53c96`. Putting the disks on the `$F402` chip instead broke System 7.0.1, whose SCSI Manager uses `$F000` only.

**Save state.** `Quadra700::save_state` stores the IOPs' RAM and mailboxes, the SWIM IOP's state (autopoll map, drive status), Egret (including one-second mode) and `esp_ext`. The format is positional (postcard), so the magic went from `QD700SV3` to `QD700SV4` (`QD700SV5` since 2026-12-14, when the shared sound chip model gained the LC III's Sonora fields, and `QD700SV6` the same day, when it gained the Classic II's V8; [mac-iici.md](mac-iici.md), the last sections). A state saved at the Finder loads and the machine carries on (the mouse and Restart verified after loading).

**Earlier work that still applies:**

- The Egret PRAM read at `$4081_524E`: `Quadra700::serve_egret_pram` completes the ROM's request block at once, so that `$1EFC` holds PRAM byte $8A before the Memory Manager reads it. See "Quadra 900 status (bring-up)" below.
- The decoder entry and the Egret line protocol: see "Identification and Egret" below.

**Verified** (`cargo test --release -p mac-classic --test boot_quadra900`, about 30 s; each test works on a temporary copy of its disk):

- `the_rom_picks_the_quadra_900_entry_and_loads_the_scc_iop_firmware`.
- `the_rom_talks_to_egret_initialises_pram_starts_both_iops_and_chimes`.
- `system_7_0_1_boots_from_scsi_with_keyboard_mouse_clock_and_floppy` (`System_7.0.1.hda`, then `System_7.0.1_Disk_Tools.img` inserted at the Finder, mounted and read).
- `system_7_5_3_boots_saves_its_state_restarts_and_shuts_down_through_egret` (the sparse `Quadra_2047MB_ID1.hda`, 32 MB, in colour; SCSI Manager 4.3 probes the second bus; save, load, Special > Restart back to the Finder, Special > Shut Down to Egret's power-off).
- Unit tests in `mac_devices::iop`, `mac_devices::egret` and `quadra700::tests`. These cover the data register at four offsets, the insertion message and drive size, one-second mode and its ordering against the Mac's packets, power requests, the 900's I/O decode, and the state round trip.
- In the desktop: `the_quadra_900_default_profile_boots_7_5_3_and_shuts_down_through_egret` (`mac-desktop`): the seeded profile through the builder, the window title, the Finder, then Shut Down, after which the app stops with its disks saved.

A boot from the System 7.0.1 floppy reads through the IOP and then shows the System's own refusal of the machine. That floppy is a "Minimal" install for other models, so the refusal is correct behaviour.

**Not verified:**

- 400K and 800K floppies: only 1.44 MB images were inserted. The status reply reports the size of any image.
- Writing to a floppy.
- Ejecting a floppy from the Finder through the IOP's eject message.
- Disks on the second SCSI bus: nothing is attached to `esp_ext`, and the desktop puts all disks on the first.
- The serial ports and LocalTalk through the SCC IOP: no guest used them.
- NuBus cards in slots $A to $C: only the decode and `install_card_sized` were checked.
- Mac OS 8.x.
- RAM sizes above 32 MB under System 7.5.3 in 32-bit mode: the 64 to 256 MB runs above are System 7.0.1, which runs in 24-bit mode.
- The keyboard's Power key.
- Egret's ADB SRQ handling with more than the keyboard and mouse.

## Quadra 900 status (bring-up)

These are notes from before the IOPs were modelled. The "does not boot" statements in them are superseded by "Current state".

`$3800_0000` is not hardware. At Memory Manager time the ROM's 040 page tables (SRP $7FCC00, identical on the 700 and 900) have all 128 root entries pointing at the same pointer table. Every logical address therefore aliases physical RAM modulo 32 MB, and logical $3800_0000 is physical 0.

The 900's variant of the ZoneParam (zone at $3800_0000-$3800_1800) would therefore sit on the vectors, trap table and low-memory globals, and the Memory Manager would corrupt them. That variant is chosen only because `$1EFC` bit 4 stays at the $FF fill; on real hardware the PRAM byte arrives in time.

The fix is `Quadra700::serve_egret_pram`. It completes the ROM's Egret PRAM request block at once from PRAM: A0 at $4081524E, before `_EgretDispatch` $A092; byte 1 is the command (2 read, 8 write), the word at +2 the address, the word at +6 the length, and the long at +8 the buffer. With it, `$1EFC` = 0 and the zone is the normal one at $2000.

The ROM then waited in the ADB manager's start-up (`btst #5,$15d(a3)` at $4080A8E6) for an IOP that answered nothing. Modelling the IOP message channels and the SWIM IOP's ADB messages (see "Current state") removed that stop.

**$1EFC finding**: `$1EFC` is a copy of PRAM byte $8A (ReadXPRam of 1 byte into `$1EFC`, called at ROM $4B186 just before the Memory Manager starts). On the 700 the RTC-chip path stores it at once. On the 900 the same routine takes the Egret path ($15204), which issues the request through the ROM's interrupt-driven Egret Manager (`_EgretDispatch`, A-trap $A092) and returns without waiting. `serve_egret_pram` answers it inside the call.

## Identification and Egret

The ROM carries a table of hardware decoder entries (list at $31C8). Each entry has these fields:

- +0: pointer to the I/O base-address table;
- +4: pointer to the RAM bank table;
- +$12: product kind;
- +$13: class;
- +$18: hardware flags;
- +$20/+$24: mask and value, matched against the ID long word `VIA1 PA, VIA1 PB, VIA2 PA, VIA2 PB` that the loop at $2F78-$2F96 builds.

The three entries found:

- **Kind $10** (PA & $56 = $40, VIA1 PA = $C1) is the Quadra 700.
- **Kind $0E** (PA & $56 = $50; the model answers $D1) is the Quadra 900.
  - Flags $07A31807.
  - RAM bank table: 0-64 MB, 64-128 MB, 128-192 MB and 192-256 MB, with a 4 MB granule.
  - It uses the 700's I/O base table: VIA1 $50F00000, VIA2 $2000, SCC $C020, ASC $14000, SWIM $1E000, DAFB $F9800000, and a block of configuration registers at $5000E000.
- **Kind $0F** (PA & $56 = $12) is another machine of the same ROM, which was not pursued. Its map is IIci-like: the SCC at $4000, the SWIM at $16000, an NCR 5380 at $10000, and RAM banks of 2 MB up to 8 MB.

With the kind-$0E entry, the hardware flags make the ROM:

- look for the 53C96 at $50F0_F402 as well as $50F0_F000;
- treat the SCC as behind an IOP: it downloads an 18-byte 6502 test program through the IOP host registers and reads it back;
- talk to Egret.

**Egret** is the Quadra 900's 68HC05 microcontroller (PRAM, clock, ADB, power). It talks over VIA1's shift register.

- **Lines:** PB3 is TREQ (Egret to Mac, low while it has data), PB4 BYTEACK, PB5 TIP. ACR $1C is shift-out under the external clock; $0C is shift-in.
- **Mac to Egret:** TIP goes up. For each byte the Mac writes SR and raises BYTEACK (the byte shifts and the SR flag sets), then lowers BYTEACK. TIP going down ends the packet (`type, command, data`; type 1 is pseudo, 0 is ADB).
- **Egret to Mac:** the answer arrives as a dummy byte, shifted in when TIP falls, then `type, flags, command, data`, one byte per BYTEACK falling edge. TREQ stays low until the last real byte; $FF is the filler if the Mac keeps clocking.
- **Pseudo commands:**
  - 01 autopoll; 03 time; 07 read PRAM (streams from the address to the end of PRAM); 08/0C write PRAM; 09 set time;
  - 0A power down; 11 restart; 1B one-second mode;
  - 0B/0E/21 accepted;
  - 0D ADB reset; 0F DFAC read; 15 version;
  - any other command is answered `02 02 cmd`.
- **ADB packets** go to `AdbTransceiver::egret_command`.
- **PRAM at start-up:** the ROM validates PRAM (`NuMc` at $0C, $A8 at $10), finds it invalid on a first start, writes its defaults with command $0C/$08, then plays the chime.

## Mac OS 8.1; the desktop preset (2026-12-14)

**Mac OS 8.1** reaches the Finder with 64 MB from the same wrapped volume as on the Quadra 700 (`SysVersion` `$0810`). Test `boot_quadra900::mac_os_8_1_reaches_the_finder_on_the_quadra_900` (about 23 s with `--profile fast`).

**Preset.** The desktop's presets now include `quadra-900-25` (Quadra 900, 25 MHz 68040, 16 MB, the RAM sizes the ROM sizes: 4 to 256 MB), seeded into `configs/` like the others ([desktop-app.md](desktop-app.md)). The machine was already selectable as model `quadra900`; the preset makes it one choice in the configuration chooser.

**The Quadra 650 and 800** are not modelled. They are not variants of this board: their memory controller (djMEMC, MEMCjr on the 650 class) and decoder entry differ, so they need their own board model and their own ROM (`F1ACAD13`). Nothing was done towards them; the desktop lists them as not emulated.

## 2026-12-16: the Quadra 950

**Status: the Quadra 950 starts System 7.0.1 and System 7.5.3 to the Finder on its own ROM and is in the desktop app as model `quadra950` (preset `quadra-950-33`).**

**The ROM.** `MacQuadra950_3DC27823.rom` (1 MB, checksum `3DC27823`, CRC32 `0E11206E`), from the fixture collection's `Old_World_Mac_Roms.zip`. The loose file named "Quadra 950" beside it is the IIsi's ROM, which is why the 950 had been dropped. The loose file named "Color Classic" holds this ROM (docs/quadra-800.md, last section). 179 of its 256 4 KB pages are the same as the 700/900 ROM's. The `.Sony` driver and QuickDraw rectangle entries are the same bytes at the same offsets, and the Egret PRAM trap is at `$4081_524E` as on the 900, so the hooks apply to it (`Q950_HLE_ROM`).

**Identification.** The two ROMs have the same ProductInfo records but one: under the VIA ID mask `$56`, the match `$10` (decoder kind 8, the 900's) gives box flag 20 (Gestalt 26, the Quadra 950) in this ROM and box flag 18 in the 700/900 ROM. The Quadra 900 answers `$50` (VIA1 port A `$D1`); the 950 answers `$10` (port A `$91`, bit 6 low).

**The model.** `Quadra700::new_quadra950(rom, ram)`: the 900's board (`QuadraBus::q900`) with `QuadraBus::q950`, which sets VIA1 port A to `$91` and the clock to 33 MHz (`QUADRA_950_HZ`; `Quadra700::hz`). Everything else is the 900's: Egret, the two IOPs, two 53C96 chips, DAFB, five NuBus slots, the same memory sizes. `q950` is not in saved states, so the 700's and 900's state format is unchanged; a state carries the ROM's checksum, so it loads only on a machine with the same ROM, and the machine keeps its own `q950`.

**The desktop app.** Model `quadra950` ("Macintosh Quadra 950"; `Profile::is_quadra900` is true for it, `is_quadra950` tells it apart). The default profile matches the 900's: 16 MB, FPU, 640x480x8, `disks/System_7.0.1.hda`, `pram-quadra950.bin`. The builder refuses any ROM but `3DC27823`; with the 700/900 ROM the machine would start as the box flag 18 model. Preset `quadra-950-33`. The ROM registry knows the ROM with its CRC32.

**Verified:**
- `boot_quadra950`: `system_7_0_1_starts_the_quadra_950_as_itself` (box flag 20, 33 MHz, `CPUFlag` 4, mouse, keyboard, a floppy mounted at the Finder; the Finder at about frame 680 with 16 MB) and `system_7_5_3_runs_on_the_quadra_950_and_its_state_loads` (sparse 7.5.3, a state loaded on a new 950, refused by a 900).
- mac-desktop: `the_quadra_950_default_profile_boots_7_0_1_as_a_quadra_950`, the default-profile, ROM-scan, preset and `RUNNABLE` tables.

**Not verified:** the 950 in the app's window; Mac OS 8.1 on it; Restart and Shut Down on it (the 900's code, not run on the 950); what model the 700/900 ROM's box flag 18 is (Gestalt 24).
