# Macintosh Quadra 650 and Quadra 800, Centris 650, Centris 610 and Quadra 610 (the Wombat board, shares `Quadra700`)

**Status (2026-12-14): both machines start from their shared ROM and run System 7.5.3, System 7.6 (floppy), System 7.5 (Disk Tools floppy) and Mac OS 8.1 to the Finder, in colour, with keyboard, mouse, clock, floppy, SCSI, save states and the built-in Ethernet (to the host through the NAT). Available in the desktop app as models `quadra650` and `quadra800`, presets `quadra-650-33` and `quadra-800-33`.** System 7.1 refuses the machines without the System Enabler 040 (no fixture has it).

**Status (2026-12-15): the Centris 650, Centris 610 and Quadra 610 run on the same board and ROM** (`Wombat::Centris650`, `Centris610`, `Quadra610`; models `centris650`, `centris610`, `quadra610`; presets `centris-650-25`, `centris-610-20`, `quadra-610-25`). System 7.5.3 and Mac OS 8.1 (with 32-bit mode) reach the Finder on each, the Centris 610 without an FPU; the first ROM revision, `F1A6F343`, starts all five machines (2026-12-16, last section).

## Current state

`Quadra700::new_wombat(rom, ram, Wombat::Quadra650 | Wombat::Quadra800)` builds the machine on the Quadra 700's board model, with the Wombat board's own decode in `crates/mac-classic/src/quadra700/wombat.rs` (`WombatState`, kept in `QuadraBus::wombat`). The board's layout follows MAME's `macquadra800.cpp`, `iosb.cpp`, `djmemc.cpp` and `dafb.cpp`; the Ethernet chip follows National's DP83932 register set (Linux's `sonic.h` names) and is `mac_devices::sonic::Sonic`.

**The ROM** is `MacQuadra650_F1ACAD13.rom` (1 MB, checksum `F1ACAD13`, CRC32 `4E70E3C0`). One image serves both machines: it reads the board ID on VIA1 port A (bits 0-6; bit 7 is high). The Quadra 800 answers `$12` (port A `$92`), the Quadra 650 `$52` (`$D2`). The ROM then sets the box flag (`$CB3`): 29 on the Quadra 800 (Gestalt machine type 35), 30 on the Quadra 650 (36). The first Quadra 800s' ROM, `F1A6F343`, is in the registry as an alternate revision of the 800; it starts all five Wombat machines (2026-12-16, last section).

| Part | Model |
|---|---|
| Processor | 68040 with FPU at 33 MHz (`WOMBAT_HZ`; `Quadra700::hz`). |
| RAM | djMEMC: 8 MB on the board and four SIMM slots of 4, 8, 16 or 32 MB, 8 to 136 MB (`wombat_banks`, `wombat_ram_sizes_mb`). See "Memory" below. |
| Video | DAFB II: registers at `$F980_0000`, 1 MB of video RAM at `$F900_0000`. The version field of register `$2C` reads 3 (`Dafb::version`; 1 on the 700 and 900). No Turbo SCSI. 640x480. |
| I/O block | `$50xx_xxxx`, mirrored every `$4_0000`. The offsets are in the next table. |
| `$5FFF_xxxx` | Reads `A55A_2BAD` (`IOSB_ID`), the IOSB's identification. |
| ADB, clock, PRAM | ADB through VIA1's shift register, as on the Quadra 700 (the ADB modem; there is no Egret or Cuda on this board). The RTC and PRAM are on VIA1 PB0-2. No soft power. |
| SCSI | One 53C96: its DRQ is VIA2 CA2, its interrupt VIA2 CB2. |
| Floppy | The SWIM at `$1_E000` (served by the `.Sony` driver emulation as on the 700; the driver's code is at the same offsets in both ROMs). |
| Sound | The EASC at `$1_4000` (VIA2 CB1). |
| Serial | The SCC at `$C000`, the same chip model and host links as the Quadra 700. |
| NuBus | Slots $C, $D and $E (`QuadraBus::first_slot`). |
| Interrupts | SCC at level 4, VIA2 at 2, VIA1 at 1. VIA1 CA1 is a 60.15 Hz tick from the board (raised at each frame). VIA2 port A carries the slot lines: `$01` the Sonic, `$08`/`$10`/`$20` NuBus $C/$D/$E, `$40` the built-in video's VBL. |

| I/O offset | Device |
|---|---|
| `$0000` | VIA1 |
| `$2000` | The pseudo-VIA2 (modelled as a VIA; its timers are not used) |
| `$8000` | The Ethernet address PROM |
| `$A000` | The Sonic: register *n* in the low 16 bits of the long word at `4n` |
| `$C000` | SCC |
| `$E000`-`$FFFF` | djMEMC (14 long-word registers) |
| `$1_0000` | 53C96 (registers 16 bytes apart) |
| `$1_0100` | 53C96 pseudo-DMA |
| `$1_4000` | EASC |
| `$1_8000`-`$1_9FFF` | IOSB (16-bit registers, index `offset >> 7`) |
| `$1_E000` | SWIM |

The djMEMC, IOSB and Sonic registers are wider than a byte: a word or long-word access to them is passed through whole (`QuadraBus::is_wombat_wide`), not byte-replicated as the VIA and SCC accesses are.

## Memory

djMEMC places each bank with a register at `$E004 + 4k`: `$100 | base`, with the base in 4 MB units. Register `$E02C` is the top of memory in the same units.

The ROM first puts bank *k* at *k* x 64 MB (`$100 + $10k`) and sizes each bank. The sizing loop at `$408A_0220` doubles a size until the bank's end is found, so it never ends on a bank whose size is not a power of two. With RAM modelled as one flat block, 12, 24, 40 and 48 MB hung there. The ROM then packs the banks one after another and writes the top.

`WombatState` keeps the banks as the board would have them: the 8 MB on the board first, then the SIMMs, largest first, at most four (`wombat_banks`; `None` when no four SIMMs make the size, as for 100 MB). An address is decoded through the bank registers until the ROM has packed them (`packed`); from then on RAM is flat from 0 again and the fast paths apply. With 72 MB, for example, the ROM leaves bank 0 at 0, bank 1 at `$10` and the rest at `$12`, with the top at `$12`.

Sizes verified to the Finder with System 7.5.3: 12, 24, 40, 48 and 136 MB with the bank model, and 8, 16, 64, 72, 128 and 136 MB on the flat block before it. With 136 MB in 32-bit mode (set through the guest's `_WriteXPRam`, then a restart), `BufPtr` is above 128 MB. The desktop offers 8, 12, 16, 20, 24, 32, 40, 48, 56, 72, 88, 104 and 136 MB (`validate::WOMBAT_RAM_KB`); the builder takes any size `wombat_banks` accepts.

The Quadra 650 shipped with 4 or 8 MB on its board; the model always has 8 MB there.

## The Ethernet

**The address PROM** at `$8000`: bytes 0-5 are the station address with each byte's bits reversed, byte 6 is 0, and byte 7 is the inverse of the XOR of the six reversed bytes (`wombat_mac_prom`). The ROM's `.ENET` driver checks byte 7. Without the inversion its open fails with -23. The address is `08:00:07:12:34:56` (`WOMBAT_MAC`, in Apple's block).

The Quadra 700's board model has a PROM at the same offset with the older layout (`ethernet_prom`). It is left as it was: a valid PROM there would make the ROM look for a Sonic, which the 700 model does not have.

**The Sonic** (`mac_devices::sonic`): the registers, the CAM, the transmit descriptor list, the receive resource area and descriptors, loopback, and the interrupt status and mask. In 32-bit mode (DCR `DW`), each 16-bit descriptor field is the low half (bytes 2-3) of a big-endian long word. Frames go out through `take_sent` and come in through `receive`, which pads them to 60 bytes and appends the CRC-32. `Quadra700::pump_ethernet` joins the chip to the host through `mac_devices::slirp::Nat` once a frame (`Quadra700::nat`; the desktop sets it when the profile's Ethernet is on). The Sonic's interrupt is VIA2 port A bit 0.

Two details the Mac driver depends on:

- **The general-purpose timer.** The driver's open writes WT1:WT0 (`$0200_00FA`) and CR `ST` together with `RXEN`, then runs its loopback self-tests (MAC, ENDEC and transceiver loopback, by RCR's `LB` bits). The model counts the timer down at 5 MHz (half the 10 MHz transmit clock) from the device clock. At zero it sets ISR `TC` (`$0080`), clears `ST` and sets `STP` (`Sonic::advance`). The 5 MHz rate is the datasheet's, not measured on a Quadra.
- **`HTX` reads back.** The driver's stop routine writes CR `HTX`, then waits until CR reads exactly `ST | RXDIS | HTX` (`$0025`). The bit stays set until the next `TXP`. When it read as 0, the open spun on CR (3.5 million reads) and the receiver was never turned on.

**Verified** through the guest's own calls:
- the `sNextTypeSRsrc` call (category network, type Ethernet) finds slot 0, sResource `$FD`;
- `OpenSlot` opens `.ENET` (result 0);
- `ENetGetInfo` returns the PROM's address, which the driver also loaded into the CAM;
- `ENetAttachPH` for ARP;
- `ENetWrite` sends an ARP request for 10.0.2.2;
- `ENetRead` returns the NAT gateway's reply, addressed to the station.

## What runs

**Verified** (`cargo test --release -p mac-classic --test boot_quadra800`; skipped without the ROM or a disk):

- `the_shared_rom_tells_the_quadra_650_from_the_quadra_800`: on each model, the box flag (29 or 30), the 68040 `CPUFlag`, DAFB version 3, the banks packed, a 640x480 picture.
- `system_7_5_3_runs_on_the_quadra_800_with_its_keyboard_mouse_and_clock`: `System 7.5.3 - IIci 80MB.hda`, 40 MB.
- `the_quadra_800_uses_136_mb_in_32_bit_mode`.
- `a_quadra_650_state_loads_and_restarts_and_other_models_refuse_it`. A state saved at the Finder loads on a new Quadra 650, saves byte-identical, runs, and restarts to the Finder; a Quadra 800 and a Quadra 700 refuse it.
- `the_quadra_650_starts_from_7_6_and_7_5_floppies`: `System 7.6.dsk` and `SSW750_DiskTools.img` with no hard disk.
- `system_7_1_refuses_the_quadra_650_without_its_enabler`: the 7.1 Disk Tools floppy is read, and the System shows its "will not work on this Macintosh" alert. (Seen on screen during bring-up; the test checks that no Finder starts and the machine does not halt.)
- `mac_os_8_1_reaches_the_finder_on_the_quadra_800`: `Mac OS 8.1.hfv` behind Apple's SCSI driver, 32 MB.
- `the_built_in_ethernet_sends_and_receives_through_the_host_network`.
- In `mac-desktop`:
  - `the_quadra_650_and_800_presets_build_the_wombat_board` (a stand-in ROM; no fixture needed): the model, 33 MHz, the NAT, the RAM rule, a state round trip;
  - `the_quadra_800_preset_boots_7_5_3_and_saves_state`: through the app, the window title, the Finder, a quick save and load.
- Unit tests in `quadra700::wombat` (PROM, board ID, banks and their decode, register lanes) and `mac_devices::sonic` (reset, CAM and filter, the transmit list, receive with buffers and descriptors, loopback, CRC, the timer).

**Save states** add the postcard of `WombatState` after the NuBus cards; Quadra 700 and 900 states end at the cards and still load (their format, `QD700SV6`, is unchanged). A state from another model is refused ("the state was saved on another model").

**Not verified:**

- The Sonic's frames in normal use (MacTCP or Open Transport on the network): only the driver calls above were made.
- The DAFB II above 640x480 or 16 bits; the desktop offers 640x480 up to 16 bits.
- NuBus cards in slots $C-$E (the slot decode is shared with the 700, which is tested).
- The SCC's host links (the same chip and code as the Quadra 700; not run on these machines).
- 400K and 800K floppies, and the second floppy drive.
- The `F1A6F343` ROM (run since: see the last section).
- The `$A07A_xxxx` unmapped accesses seen with 7.5.3: the Quadra 700 makes the same ones with the same disk.

## Bring-up notes

- With RAM as one flat block, the ROM hung in its bank sizing for any size that is not a power of two (12, 24, 40, 48 MB). The banks above fixed it. 100 MB stayed refused: it needs five SIMMs.
- The driver's open returned -23 until the PROM's check byte was inverted.
- With the ENET parameter offsets wrong (the pointer is at 30, the buffer size at 34), `ENetGetInfo` returned zeros and `ENetWrite` -92: a test bug, not the model's.
- PRAM presets passed on the command line are reset by the ROM's PRAM check. 32-bit addressing is set as the Memory control panel does it: through the guest's `_WriteXPRam` (`Quadra700::guest_xpram`), then a restart.
- `Quadra700::guest_pb_call` runs a trap with a parameter block and a buffer on the guest's stack. The tests use it for the Slot Manager and the `.ENET` calls.

## The Centris 650, Centris 610 and Quadra 610 (2026-12-15)

**The ROM's ProductInfo table.** `F1ACAD13` has a 64-byte record per machine of the board from `$0D2B24` on: the box flag at offset 18, the decoder kind at 19 (13 for every Wombat record), the VIA ID mask at `$20` and the value to match at `$24`. Every Wombat record masks VIA1 port A with `$56`:

| Match | Box flag | Gestalt | Machine |
|---|---|---|---|
| `$46` | 24 | 30 | Centris 650 |
| `$52` | 30 | 36 | Quadra 650 |
| `$12` | 29 | 35 | Quadra 800 |
| `$40` | 46 | 52 | Centris 610 |
| `$44` | 47 | 53 | Quadra 610 |
| `$42`, `$56`, `$16`, `$04`, `$50` | 52, 45, 53, 51, 57 | 58, 51, 59, 57, 63 | not identified here |

A record at `$0D2DA4` (decoder kind 12) also matches `$12`, with box flag 27.

**The machines** (`Wombat::hz`, `has_fpu`, `onboard`, `simm_slots`, `max_ram`, `gestalt`):

| Machine | Clock | Processor | On the board | SIMM slots | Most RAM | NuBus |
|---|---|---|---|---|---|---|
| Centris 650 | 25 MHz | 68040 | 8 MB | 4 | 136 MB | $C-$E |
| Centris 610 | 20 MHz | 68LC040 (no FPU) | 4 MB | 2 | 68 MB | $E (one adapter slot) |
| Quadra 610 | 25 MHz | 68040 | 4 MB | 2 | 68 MB | $E (one adapter slot) |

The clocks, memory and slots are Apple's published specifications, not read from the ROM. Some Centris 650s shipped with a 68LC040 and 4 MB on the board; the model here is the one with the FPU and 8 MB. The NuBus limit is the desktop's validation (`validate::limits`); the bus itself still decodes $C-$E on every Wombat machine. The 610s' video RAM is 1 MB here, as on the others (512 KB came standard on some).

**The 68LC040** is the 68040 core with no FPU attached (`Quadra700::with_bus` leaves `cpu.fpu` absent for `Wombat::Centris610`). Floating-point opcodes take the F-line trap (vector 11). Apple's System has no FPU emulator for the 68LC040 (that was third-party software, such as SoftwareFPU): Gestalt `'fpu '` answers 0 and programs built for an FPU refuse to start (2026-12-16, last section); CINV, CPUSH, PFLUSH, PTEST and MOVE16 still run (`mac_cpu_68k::fpu` test `a_68lc040_traps_fpu_opcodes_but_runs_its_cache_instructions`).

**Verified** (`boot_quadra800`):
- `the_shared_rom_tells_every_wombat_machine_by_its_board_id`: all five machines, each box flag (Gestalt less 6), the clock, the FPU present or not, `CPUFlag` 4, the banks (4 MB + 8 MB on the 610s, 8 MB + 16 MB on the others) sized and packed, a 640x480 picture.
- `system_7_5_3_reaches_the_finder_on_the_centris_and_the_610s`: the Centris 610 with 8 MB, the Quadra 610 with 68 MB (24-bit mode, so the System uses 8 MB of it), the Centris 650 with 16 MB.
- In `mac-desktop`, `the_wombat_presets_build_the_wombat_board` covers all five presets with a stand-in ROM: model, clock, FPU, the NAT, the SIMM rule (72 MB refused on the 610s, 100 MB on the others), a state round trip.

**Not verified:** the Centris and the 610s in the app's window; Mac OS 8.1 and 32-bit mode on them; a floating-point program on the Centris 610 (the System's emulator catching the F-line traps); the unidentified records above; the `F1A6F343` ROM on any of them (the registry lists it for the Centris 610 and 650 and the Quadra 800).

## 2026-12-16: Mac OS 8.1 and 32-bit mode on the Centris and 610s; the first ROM; no FPU on the Centris 610

**Mac OS 8.1 and 32-bit mode.** `Mac OS 8.1.hfv` (behind Apple's SCSI driver) reaches the Finder on the Centris 650 (24 MB), the Centris 610 (20 MB) and the Quadra 610 (36 MB). 32-bit addressing, switched on through the guest's `_WriteXPRam` and a restart, then shows all the memory (`BufPtr` in the last 4 MB). The Finder of 8.1 is busy for some 25 million instructions after it starts, so its first event call (which `guest_xpram` waits for) comes later than under 7.5.3: the test gives it 200 million.

**No FPU on the Centris 610.** `Quadra700::guest_gestalt` runs `_Gestalt` in the guest. With System 7.5.3, `'fpu '` answers 0 on the Centris 610 and 3 (the 68040's own) on the Centris 650. Apple shipped no FPU emulator for the 68LC040, so the earlier note that "the System's FPU emulation" catches the F-line traps was wrong: a program built for the FPU checks Gestalt and refuses, and one that does not takes the F-line trap.

**The first ROM revision, `F1A6F343`** (CRC32 `3318A935`; February 1993), has the same ten Wombat ProductInfo records as `F1ACAD13` (the same matches and box flags) and starts all five machines to the Finder with System 7.5.3, the Quadra 650 and 610 included, each with its own box flag. The registry still lists it for the Quadra 800 and the Centris 610 and 650 only, by header (the tests forge images of it). The copy used is `roms/68040/MacQuadra800-Centris610-650_F1A6F343.rom`, taken from the collection's `Old_World_Mac_Roms.zip`.

**The collection's loose ROM files were misnamed** (corrected 2026-12-17, end of this paragraph). In `Macintosh/ROM/` of the fixture collection, each dated file holds a different ROM from the one its name gives, by one or more places: the contents follow a longer list in date order (with the 512K, Plus v3, IIcx, Classic, LC III (older) and Power Mac 6100 ROMs) and the names a shorter one. "F1A6F343 - Quadra, Centris 610,650" holds `4957EB49` (the IIvx's), "Color Classic" holds `3DC27823` (the Quadra 950's) and "Quadra 950" holds the IIsi's, which is why the Quadra 950 was dropped. Every 68k file's checksum is valid for what it holds. `Old_World_Mac_Roms.zip` beside them is named correctly (each name matches its header, and every sum is valid but the Classic's, whose sum covers only its first 256 KB). Trusting the loose `F1A6F343` file first sent this work after a boot failure that was the IIvx's ROM on the wrong board. Since 2026-12-17 they are renamed: each loose dated file carries the name of the zip entry with the same bytes (CRC32), so every name now matches its header. The six ROMs the old names had no label for got the zip's names (`28BA4E50` 512K, `4D1F8172` Plus v3, `97221136` II FDHD/IIx/IIcx, `A49F9914` Classic, `EC904829` LC III (older), `9FEB69B3` Power Mac 6100/7100/8100); the six labels with no such ROM in the folder (`064DC91D`, `06684214`, `4D27039C`, `5BF10FD1`, `B6909089`, `FDA22562`) are gone, as those ROMs are not in it.

**Verified** (`boot_quadra800`, release, with the files):
- `mac_os_8_1_and_32_bit_mode_on_the_centris_and_the_610s`;
- `gestalt_tells_a_program_the_centris_610_has_no_fpu`;
- `the_first_rom_revision_starts_every_wombat_machine`.

**Not verified:** a real floating-point program on the Centris 610 (only Gestalt's answer was read); the records matching `$42`, `$56`, `$16`, `$04` and `$50` are still unidentified (Gestalt 58, 51, 59, 57 and 63; no list of those IDs was found); Mac OS 8.1 on the Quadra 650; the Quadra 950 on its real ROM (now on hand, in the zip).
