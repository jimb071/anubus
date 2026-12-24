# Macintosh LC 580 / Performa 580CD (the Quadra 630 family): `mac_classic::q630`

**Status (2026-12-14): System 7.5.3 starts from SCSI to the Finder in 256 colours at 640x480, with keyboard, mouse, Restart, Shut Down (soft power) and save states. The Performa CD (System 7.5.1 for the 580) starts from a SCSI CD-ROM drive to its own Finder and Launcher. Available in the desktop app as model `lc580`. No floppy drive (SWIM2 is not emulated). The internal ATA disk works with the ROM's own ATA driver. A blank one takes the Performa CD's Internal HD Format and Restore All Software (System 7.5.1 with the Performa software), then starts the machine on its own, through warm restarts. Drive Setup (Mac OS 8 CD) also initializes one, and a disk partitioned for SCSI starts it from ATA. The desktop's profile has the setting (`ata_hd`).** The sections after "Current state" are the bring-up notes in the order they were written; where they disagree with "Current state", "Current state" is right.

## Current state

`Quadra630::new_lc580(rom, ram)` (or `with_id` for another machine ID) builds the machine; `Q630Bus` is its bus. The ROM is the 630 family's `06684214` (1 MB, CRC32 `1735E7A5`, "Version 32F1", the one that boots from a SCSI CD-ROM; the 32F2 revision `064DC91D` cannot, per MAME). The map and the device wiring follow MAME's `macquadra630.cpp`, `f108.cpp`, `iosb.cpp` (PrimeTime II) and `valkyrie.cpp`.

| Part | Model |
|---|---|
| Processor | 68040 core without an FPU (the 580's 68LC040), counted as 33 MHz. |
| Machine ID | `$5FFF_FFFC` reads `A55A_225A` (LC 580; `A55A_2252` is the Quadra 630's, `ID_QUADRA_630`). The rest of `$5FFF_0000`-`$5FFF_FFFF` reads `A55A_2BAD`. The ROM picks its machine from this word. |
| RAM | One flat block from 0. The ROM overlays address 0 until the first access to `$4xxx_xxxx` (F108). 4, 8, 16 and 32 MB reach the Finder; 12, 20, 36 and 52 MB do not (the real board is 4 MB soldered plus one SIMM, in banks the flat block does not reproduce). The ROM leaves the top of RAM at `$1EF8`. |
| I/O | `$50xx_xxxx`, decoded on the low 18 address bits: VIA1 `$0000` (registers `$200` apart), the pseudo-VIA2 `$2000` (modelled as a full `Via6522`), SCC `$C000`, 53C96 `$1_0000` (registers 16 bytes apart) with pseudo-DMA at `$1_0100`, EASC `$1_4000`, ATA `$1_A000`, PrimeTime's ATA status `$1_A100`, Valkyrie's DAC `$2_4000` and registers `$2_A000`. |
| Video | Valkyrie (`mac_devices::valkyrie`): 1 MB of video RAM at `$F900_0000`, the picture from offset `$1000`; the monitor sense reads the 13-inch RGB, so the ROM sets 640x480 and the Mac OS runs in 256 colours. |
| ADB, PRAM, clock, power | Cuda (`mac_devices::cuda`, moved from `ppc-g3`) on VIA1: PB3 TREQ, PB4 TACK (BYTEACK), PB5 TIP, and the shift register. The 256 bytes of PRAM are Cuda's, in the classic order. Restart is Cuda's reset; Shut Down is Cuda's power-off. |
| SCSI | The 53C96 (`Ncr53c96`) in front of `Ncr5380`'s targets: disks and CD-ROM drives. The boot mounts only its own volume; the others mount two seconds after the Finder starts (a disk-inserted event, as on the Quadra 700), and again after each restart. |
| ATA | `AtaChannel`, unit 0 and 1. The 8-bit registers are 4 bytes apart (CS0 `$1_A000`-`$1_A01F`, the alternate status and device control at `$1_A038`). The ROM has an ATA disk driver of its own: it starts from a bare HFS volume (what Internal HD Format writes) and from a disk partitioned for SCSI. `ATALOAD` (`$408D2BBC`) loads the driver from an `Apple_Driver_ATA` partition instead when the disk has one (Drive Setup's). The ROM tests the drive's data path with WRITE and READ BUFFER (`$E8`/`$E4`) at start-up; a drive that aborts them is passed over. The disk's contents are in save states (after the machine; states without them still load). |
| Interrupts | SCC at level 4, the pseudo-VIA2 at 2, VIA1 at 1. VIA1 CA1 is the 60.15 Hz tick. Pseudo-VIA2: CA1 the slot lines (port A bit 6 Valkyrie's blanking, bit 4 ATA, active low), CA2 the 53C96's DRQ (a level), CB1 the EASC, CB2 the 53C96's interrupt. |
| Floppy | None. The ROM's accesses to SWIM2 (`$1_E000`-`$1_FFFF`) read 0. |
| Sound | EASC (`Asc::new_easc`). The ROM's chime fills FIFOs A and B with 49,320 bytes each, but nothing audible comes out, as with the Quadra 700's hardware-compressed chime (docs/quadra-700.md). The Quadra's recorded stand-in, `sounds/quadra_chime.wav`, is not used here. System beeps were not tried. |

The desktop: model `lc580`, "Macintosh LC 580 / Performa 580CD" (docs/desktop-app.md, last section).

Tests (release, fixtures): `cargo test --release -p mac-classic --test boot_lc580`:

- `system_7_5_3_starts_on_the_lc_580_in_colour_from_scsi`: the collection's `System 7.5.3 - IIci 80MB.hda` at SCSI ID 0. Checks the Finder, the volume, colour, the keyboard, the mouse, and a save state that loads and runs on.
- `the_lc_580_starts_with_4_and_32_mb`.
- `the_performa_cd_starts_to_its_finder_and_mounts_a_blank_disk`: `Performa CD.toast` at ID 3 and a blank 8 MB disk at ID 0. The CD starts; the disk mounts after the Finder starts, and the Finder writes to it. Then a reset while Cuda has an answer waiting: the Mac starts again to the Finder and the disk mounts again.
- `a_cd_put_in_while_the_lc_580_waits_for_a_disk_starts_it`: no disk; the ROM shows the flashing question mark and keeps looking; the Performa CD put into the empty drive at frame 900 starts the Mac to its Finder.
- `an_ata_disk_without_an_ata_driver_is_read_and_passed_over`.
- `a_scsi_partitioned_disk_on_the_ata_bus_starts_the_lc_580` (the 7.5.3 disk on ATA, to the Finder).
- `internal_hd_format_and_restore_all_software_make_an_ata_disk_that_starts_the_lc_580`: the 580's install path on a blank 250 MB ATA disk (last section), about 140 s.
- `drive_setup_from_the_mac_os_8_cd_initializes_an_ata_disk_the_lc_580_mounts`.

The desktop's `the_lc580_default_profile_boots_7_5_3_and_switches_itself_off` covers the default profile: the sparse System 7.5.3 disk, the Finder, and Special > Shut Down to power-off.

The headless runner is `cargo run --release -p mac-classic --example q630 -- [ROM] [frames]`. Its environment variables are in the file's doc: `SCSI`, `HDA` (ATA), `CD`, `CD2` (ID 4), `PPM`, `STOP`, `IOLOG`, `STATE`/`RESET`. `SCRIPT` drives it with the mouse and keyboard (click, drag, type, pictures, states, discs in and out, the ATA disk written out).

**Not verified:**
- The chime (silent, above) and system beeps.
- Thousands of colours, and the other Valkyrie modes (512x384, 800x600, 832x624).
- Why Internal HD Format refuses a disk Drive Setup 1.3 initialized ("This application can not be used with this system. Please use the 'Apple HD SC Setup' application"). Probably the loaded driver's name differs from the ROM driver's, which it compares; not checked.
- Disks over 2 GB on the ATA bus.
- Restore System Software (only Restore All Software was run).
- Two ATA devices (the 630 family takes one).
- The comm slot (Ethernet), the PDS, TV and video input.
- The IOSB registers at `$1_8000`-`$1_9FFF`: the ROM writes `$1_8000`, `$1_8100`, `$1_8200`, `$1_8500`/`$1_8501` and `$1_8600`/`$1_8601`, and reads them back as 0.
- The pseudo-VIA2's own register layout: MAME's `pseudovia.cpp` could not be read. A full VIA at `$2000` with registers `$200` apart works for everything the ROM and System 7.5 do.

## Bring-up (2026-12-14)

First run: the ROM ran its start-up tests, set Valkyrie's 640x480 mode in 8 bits by frame 240, and drew the grey desktop with the pointer. With no disk it waits for one.

**SCSI: the 53C96's DRQ is the pseudo-VIA2's CA2 flag.** With a disk at ID 0, the ROM selected the target with DMA (53C96 commands `$C1`/`$C2`). It then looped at `$408D_1982` until either the pseudo-VIA2's IFR showed the bit the driver keeps at `$160(a4)`, or the chip's status had bit 7 (INT) set. Nothing set the IFR bit, so selection timed out. Making CA2 follow `esp.drq()` as a level (set or cleared on each read of the pseudo-VIA2) lets the ROM send the command through pseudo-DMA. System 7.5.3 then reached the Finder at about frame 1,700.

**ATA: the data register under the MMU.** With the same disk on ATA, the machine showed a Sad Mac `0000000F 00000004` after the drive's IDENTIFY. The ROM reads the data register with `move.l (a4),(a3)+` at `$408C_FFEC`. While the MMU is on, the 68040 core performs every data access a byte at a time (`read_mem_020` translates each byte), so the long word arrived as four byte reads at offsets 0 to 3. Only offsets 0 and 1 were data at first: half of each long word was lost, and the ROM got 256 of IDENTIFY's 512 bytes. Every byte of the data register's long word is now a data byte. This matches the two 16-bit transfers (upper word first) of a long-word access with the MMU off.

**ATA: no ATA driver, no boot (as on the real machine).** *Corrected 2026-12-14 (last section): the disk was passed over because the drive aborted WRITE BUFFER. With that command answered, the ROM's own driver starts the same disk to the Finder.* With IDENTIFY whole, the ROM:
- reads the drive's block 0 (`READ SECTORS`);
- finds Apple's SCSI driver (`Apple_Driver`, DDM type 1) and no ATA driver;
- passes the disk over and shows the blinking-question-mark floppy.

The G3's ROM does the same (docs/ppc-g3.md). The CD's Internal HD Format is the 580's tool for initializing the internal disk.

**PrimeTime's ATA status.** The ROM writes `$0C` to `$50F1_A101` and polls the same byte:
- bit 7 is "any" and bit 6 the blanking interrupt; the read alternates `$C0`/`$00` with the frames;
- bit 5 is ATA's interrupt.

The meaning of the written bits is not known. The ATA interrupt reaches the slot line whenever the drive raises it (bit 4 of the pseudo-VIA2's port A).

**The Performa CD.** `Performa CD.toast` at SCSI ID 3, with no disk, starts System 7.5.1 to the Finder: the "Performa CD" volume, a desktop picture, and the Launcher with About This CD, Restore All Software, Restore System Software, Disk First Aid and Internal HD Format.

## Disk First Aid hung; a second disk not on the desktop (2026-12-14)

The user started from the Performa CD with a blank 250 MB disk ("Untitled") at SCSI ID 0. They reported two faults.

**1. The disk did not appear in the Finder.** The ROM's boot mounts only the start-up volume; mounting the others is the job of the 7.x SCSI Manager's scan, and that scan did not mount them here. The Quadra 700 had the same fault and was given a delayed mount. `Quadra630` now has it too:
- two seconds after the Finder starts, at the program's next event call, it posts a disk-inserted event for each fixed drive with no volume (`_PostEvent` 7, message `$FFFF0000 + drive`), one drive per pass, retried eight times at most;
- it marks a CD-ROM drive's queue element locked first;
- it runs again after each restart.

The state is not saved; a loaded state looks again and finds nothing left to mount. Without the delayed mount, `boot_lc580`'s blank disk stays off the desktop (checked by turning it off).

**2. Disk First Aid hung at "Rechecking catalog file."** This was a 53C96 bug, and it affects every machine with that chip.

The ROM's SCSI write loop is at `$408D2060`-`$408D2146`. When the buffer is not long aligned (`a2 & 3`), it writes 1 to 3 bytes into the FIFO through `$20(a3)` (`$408D2124`). It then sets the transfer count to the rest and issues DMA Transfer Information (`$90`). It writes longs to the pseudo-DMA port, 16 bytes at a time, and after each group waits for the FIFO count (register 7, low 5 bits) to read 0.

The model left the FIFO's bytes in place for a DMA data-out, so the count stayed at 2 and the loop never ended. The real chip sends the FIFO's bytes first. The transfer count covers only the DMA bytes: the ROM set 510 with 2 in the FIFO for a 512-byte block.

Fix: `Ncr53c96::transfer_info` (DMA, data out) moves the FIFO into the block first and completes it if that is all. Test: `ncr53c96::tests::fifo_bytes_go_out_before_a_dma_write`.

The Finder's own writes never take this path: `boot_lc580` passes with or without the fix. The user's save state cannot be recovered. It was saved with the transfer already started in the wrong order (12 DMA bytes queued ahead of the 2 FIFO bytes), so resuming it still hangs; Disk First Aid has to be run again from a fresh start. Disk First Aid itself completing was **not verified**.

## A disc put in at the question mark (2026-12-14)

With no start-up disk the ROM shows the flashing question mark and keeps scanning the drives. A disc put into the empty CD-ROM drive is found, and the Mac starts from it: headless (`boot_lc580`, and the example's `CD_AT=n`), and from the user's own save state at the question mark, which reached the Performa CD's Launcher with the "Untitled" disk on the desktop.

The app did not allow this. It changed a disc live only when a CD-ROM driver in the Mac was watching the drive (`cd_driver_seen`). At the question mark no driver runs, so Mount CD-ROM Image became a configuration change behind the restart prompt. Now an empty drive always takes a disc at once (`Mac::cd_hot`; docs/storage-and-hfs.md). Test: `mac-desktop` `a_disc_put_in_at_the_lc580s_question_mark_starts_it`.

## Black screen after a restart: Cuda kept its answer (2026-12-14)

The user restarted from the Performa CD's restore software, and the screen stayed black. The app's Reset, with the CD out, stayed black too. Their state (`states/Macintosh LC III ... 15.46.02.state`) showed two things:

- **The ROM:** at `$408B3BC2`, in its early packet-sending routine (`$408B3B12`). The routine sets the shift register to output, writes the packet type, drops TIP, and then for each byte writes the shift register, toggles TACK and waits for the shift-register interrupt (VIA1 IFR bit 2). It never looks at TREQ first and does not synchronise.
- **Cuda:** in `ToMac`, with TREQ asserted and an answer to GET_TIME (`[01 00 03 ...]`) never collected. It took the ROM's first byte as a collision and clocked nothing after it.

The processor's reset (`Q630Bus::reset`) left Cuda's exchange as it was. Fix: `Cuda::host_reset`, called by the bus reset. It drops a half-sent packet or an uncollected answer, releases TREQ, and stops autopoll and the one-second packets until the ROM asks for them again. The clock, the PRAM and the ADB devices stay.

From the user's state, a reset now starts the ROM again, to the question mark (no CD, blank disk). Tests:
- `cuda::tests::a_reset_of_the_mac_drops_a_waiting_reply`;
- `boot_lc580`'s Performa CD test, which resets while TREQ is low, fails without the fix and passes with it.

Which restart the restore software used (Cuda's restart command or a jump to the ROM) was not checked. Both go through `Machine::reset`.

**Internal HD Format and Restore.** Internal HD Format would not initialise "Untitled", and the restore software found none of its files and asked to restart. On the real 580 the internal disk is the ATA drive, and the CD's tools are for that drive; "Untitled" is a SCSI disk at ID 0. The desktop has no ATA disk setting yet, so the 580's real install path cannot be tried. Not verified in the emulator.

## The internal ATA disk: Internal HD Format, Restore All Software, a start from ATA (2026-12-14)

The Performa 580CD's install path, run headless with the `q630` runner's `SCRIPT` mode on a blank 250 MB ATA disk (all zeros), then made a test (`internal_hd_format_and_restore_all_software_make_an_ata_disk_that_starts_the_lc_580`).

**WRITE BUFFER and READ BUFFER.**
- `AtaChannel` aborted WRITE BUFFER (`$E8`). It now takes WRITE BUFFER and READ BUFFER (`$E4`): one sector in a buffer that is not saved. Test `ata::tests::write_buffer_and_read_buffer_return_the_sector`.
- The LC 580's ROM sends WRITE BUFFER, then READ BUFFER, after IDENTIFY (and IDENTIFY DEVICE PARAMETERS, `$91`), before its own driver takes the drive. With the command aborted, the ROM passed every ATA disk over. That was the cause of the earlier findings: Internal HD Format's "No ATA device found in the drive queue" on a blank disk, and the "no ATA driver, no boot" section above.
- **The ROM has an ATA disk driver.** With the commands answered:
  - The System 7.5.3 disk partitioned for SCSI (no ATA driver) starts the Mac from ATA to the Finder.
  - The Performa CD's System (7.5.1) puts a blank drive in the drive queue, and the Finder offers to initialize it ("Macintosh 250 MB").
- An earlier reading of the ROM's strings (`ATA_MGR`, `ATALOAD`, `APPLE_DRIVER_ATA`, no `.ATADisk`-style DRVR name) had suggested there was no driver. That was wrong.

**The 580's own path.**
1. **Internal HD Format.** Put the blank disk on the ATA bus with the Performa CD at ID 3. Cancel the Finder's offer to initialize. Run Internal HD Format (the window says version 1.1), then Initialize, OK. "Initialization has completed successfully", and "Untitled" mounts. It writes a bare HFS volume: the master directory block at block 2 and no partition map. The ROM's driver needs none.
2. **Restore All Software** (Continue on its first screen) reinstalls the software in about 2,500 frames, says "You have successfully restored your files", and restarts on its Restart button.
   - **That restart is the processor's RESET instruction and a jump into the ROM, not Cuda's restart command.** `Q630Bus::reset_devices` only counted it. Cuda went on autopolling with a clock answer waiting, and the ROM's polled first packet hung at `$408B3BC2` (the black screen the user saw after Restore). Now the RESET instruction calls `Cuda::host_reset` too.
3. **From the ATA disk alone.** With the CD taken out, the Mac starts from the ATA disk to the Finder (it rebuilds the desktop the first time), with the Performa Launcher and only "Untitled" mounted. Special > Restart (a RESET instruction again) comes back to the Finder.
   - The restored System is System 7.5 with System 7.5 Update 1.0, i.e. 7.5.1 (from the `vers` resources), not 7.5.3.

**Drive Setup 1.3** (the Mac OS 8.0 CD's Utilities; it carries `AppleATADriver`, MDVR 200, and `Old_ATADriver`, MDVR 201) is the other route. Test `drive_setup_from_the_mac_os_8_cd_initializes_an_ata_disk_the_lc_580_mounts`.
- Mac OS 8.0 starts the LC 580 from its CD at SCSI ID 3. The Finder offers to initialize the blank drive: Cancel, then Drive Setup.
- Its data-path test also uses WRITE BUFFER; with the command aborted, it said "Initialization failed".
- It writes a partition map: `Apple_partition_map`; two `Apple_Driver_ATA` partitions, the patch chain driver (`ptDR`) and the driver; `Apple_Patches`; the HFS volume "untitled"; `Apple_Free`.
- With the Performa CD, `ATALOAD` loads that driver and "untitled" mounts (READ and WRITE MULTIPLE, `$C4`/`$C5`).
- Internal HD Format refuses such a disk: "This application can not be used with this system. Please use the 'Apple HD SC Setup' application."
- With the Performa CD at ID 3 and the Mac OS 8 CD at ID 4, the Mac started from the Mac OS 8 CD and then asked for "Mac OS 8" again. Two CD-ROM drives were not pursued.
- Owners of the real machine report that the Internal HD Format shipped before 7.5.2 does not see some later drives, and use Drive Setup instead (68kmla, "This 630 is killing me", 2007). The emulated drive is not one of those.

**Desktop.**
- The profile's `ata_hd` is the internal ATA disk (Drives page, "Internal Hard Disk (ATA)": Mount; Create blank sparse images of 250 MB to 2 GB; Eject).
- Raw images are written back like the SCSI disks; sparse ones are used in place.
- The Disk Explorer lists it. Another model with `ata_hd` gets a warning.
- Save states carry the disk's contents.

**Not verified:**
- Booting with both an ATA and a SCSI start-up disk (which one the ROM prefers).
- The ROM driver's name in the unit table.
- Restore System Software.
- The install path in the app's window.

## CD audio (2026-12-14)

The LC 580's SCSI CD-ROM drive is the same model (`scsi.rs`) as the other 68k Macs', so a mixed-mode disc given as a cue sheet plays its audio tracks here too ([storage-and-hfs.md](storage-and-hfs.md), "CD audio"). **Not verified on this machine:** the test that plays a track runs on the Quadra 700; no audio track has been played on the LC 580.

## Second start-ups and Cuda's I2C answers (2026-12-20)

On the Power Mac 8500 every start-up after the first ended in a bus error: Cuda answered I2C probes of absent chips with an empty, successful reply, System 7.5.3 then thought the TV models' chips were present, and under that ROM's DR 68k emulator a video digitizer read the 68k ROM's address `0x40800012`, which nothing maps there (docs/power-mac-8500.md). The LC 580's Cuda is the same model with `Cuda::i2c_errors` off.

**Checked: two start-ups with the PRAM carried over** (8 MB): System 7.5.3 from `System 7.5.3 - IIci 80MB.hda` at SCSI ID 0, and the System 7.5.3 CD (`System753.iso`) at ID 3. Each start ran to the Finder and 600 frames on; its 256 bytes of PRAM (what the desktop app keeps) went to a file, and the second machine started from that file and from the disk as the first left it. All four start-ups reached the Finder (about 1,340 frames from the disk and 1,050 from the CD, the same at both starts), with `DSErrCode` 0, no fault and the processor not halted.

**The probes.** A temporary log in Cuda showed the same TV probes as on the 8500 (`$41`, `$4F`, `$80`, `$C1`, the combined read of `$28`/`$29`) and others the 8500 did not make (`$DE`, `$DF`, `$50`, `$4D`, `$28` with sub-address `$81`). All of them found nothing and got the empty answer. Nothing faults: a 68040 runs the 68k code, with no DR emulator, and the ROM is at `0x40800000` on this machine, so the digitizer's read of `0x40800012` would read the ROM. Nothing was changed: `i2c_errors` stays off for this board. Whether a real LC 580's Cuda answers with its error packet, and whether the System's view of TV hardware is wrong here (the LC 580 family had a TV tuner option), were not checked. *(2026-12-23: the System's view was read, last section.)*

**Test:** `boot_lc580`'s `system_7_5_3_starts_the_lc_580_again_with_the_pram_it_left` (release; the ROM, the IIci 7.5.3 image and the CD): both media, two starts each.

## 2026-12-23: the TV probes, Gestalt `'tv  '` and the video digitizers

What System 7.5.3 asks Cuda's I2C for on the LC 580, what it concludes and what it opens, read from the running guest. Nothing in the emulation was changed: `Cuda::new()` keeps `i2c_errors` off.

**How.** A throwaway runner (removed) started the machine twice with the PRAM carried over, as the 2026-12-20 check did (8 MB; `System 7.5.3 - IIci 80MB.hda` at SCSI ID 0, and `System753.iso` at ID 3), with a temporary log of Cuda's I2C requests (removed). It stepped the 68040 one instruction at a time, watched the `'vdig'` resources of every open resource file and the program counter inside their code, and wrote the 8 MB of memory to a file 300 million instructions past the Finder. The Gestalt table, the unit table, the resource maps and the Component Manager's table were read from the files.

**The I2C requests** are the same 21 at every start (first and second, disk and CD), in this order, as the packets Cuda receives:

| Packets | What |
|---|---|
| `01 22 DE 0C 47`, `01 22 DE 0F 41`, `01 22 DE 0E 07` | writes to `$DE`, sub-addresses `$0C`, `$0F`, `$0E` |
| `01 22 80 05 80` | a write to `$80`, sub-address 5 |
| `01 22 50 00 00`, `01 22 50 02 1B`, `01 22 50 01 0E`, `01 22 50 03 02` | writes to `$50`, sub-addresses 0 to 3 (the 8500 gets the last three too) |
| `01 21 01`, twice | command `0x21`, address `$01` (as on the Power Macs) |
| `01 22 DF 02`, `01 22 DE 02 80`, `01 22 4D 02` | |
| `01 25 28 81 28 02` | a combined read of `$28`, sub-address `$81` |
| `01 22 41`, `01 22 4F`, `01 22 80 05 C0`, `01 22 C1`, `01 25 28 00 29` | the five TV probes of `'gpch'` 750 (docs/power-mac-8500.md): decoder and scaler, stereo decoder, sound fader, tuner, closed captioning |
| `01 22 80 04 FF`, `01 22 80 05 40` | writes to the fader's sub-addresses 4 and 5, after the digitizers below |

The packets for `$41`, `$4F` and `$C1` carry the address only. Every request gets `[1, 0, command]`: no data and no error.

**Gestalt `'tv  '` is `0x0000003F`**, at both starts from the disk and from the CD: all six bits, the TV tuner, the sound fader, closed captioning, the IR remote, the video decoder and scaler and the stereo decoder, each "present" because its probe got no error (the PDM Power Macs do not make the closed-captioning probe and have `0x3B`, docs/power-mac-pdm.md). The Gestalt table is an array of 10-byte entries sorted by selector (the selector, a value or a function's address, a flag word whose bit 0 says "value"), found by searching memory for `'tv  '` between its neighbours: 118 entries after a start from the disk, 93 from the CD. The `'tv  '` entry is a function in the system heap (`$00099C52` from the disk, `$000A58D2` from the CD): `move.l #$0000003F,d0; lea *-$22(pc),a0; jmp (a0)`, with the value `'gpch'` 750 worked out stored in the instruction. Gestalt `'mach'` is 99 (`BoxFlag`, `$CB3`: 93).

**No video-input driver.** The unit table after a start from the disk: `.Sony`, `.Sound`, `.AIn`, `.AOut`, `.BIn`, `.BOut`, `.MPP`, `.ATP`, `.XPP`, `.AFPTranslator`, `.SCSI00`, `.Display_Video_Apple_Valkyrie` (unit 48), `.GCDriver`, `.AppleSoundInput`, `.EDisk`, `.BCScreen` and `.ATDrvr` (both in the ROM), `.DSP`, `.ipp`, `.PartDriver`, `.PrinterShare`. From the CD: the ROM's, `.AppleCD`, `.Display_Video_Apple_Valkyrie`, `.AppleSoundInput`. (`.ATDrvr`, at `$408600B0` in the ROM, is presumably its ATA driver, the name the 2026-12-14 section left open; it is open with no ATA disk attached.)

**One video digitizer registers.** The digitizers are components. The System file has `'thng'` -16729 and -16730 (`'vdig'` `'m3tv'` `'appl'`; code `'vdig'` -16728 and -16730) and "System 7.5 Update" has `'thng'` -16731 (`'vdig'` `'jbtv'` `'appl'`; code `'vdig'` -16731 for the 68k), each with the flag that asks for the register message. At every start, about 180 million instructions after the reset from the disk (155 million from the CD; the Finder comes at 210 and 164 million), the Component Manager loads them one after another, and each leaves the resource map before it runs:

- `'vdig'` -16728 (`'m3tv'`): Open (Gestalt `'mach'` at `+$ACC`), the register message (Gestalt `'mach'` at `+$125E`), Close. It does not register.
- `'vdig'` -16731 (`'jbtv'`): Open calls Gestalt `'tv  '` at `+$B62`, gets `0x3F` and goes on (presumably the path that on the 8500 read `0x40800012`, which is the ROM here); then the register message, then Close. **It registers.**
- `'vdig'` -16730 (`'m3tv'`): Open, then Close, with no Gestalt call and no register message.

These three ran about 530 instructions in all. After the start the Component Manager's table (records with the type, subtype and manufacturer inline) holds `'vdig'` `'jbtv'` `'appl'`, `'i2c '` `'m3tv'` and `'adio'` `'tvav'`, with the sound components; every `'vdig'` resource's handle is nil again, so the code is not loaded and no instance is open. This is the one use of `'tv  '` seen: the function was called once in each start, by that Open.

**So the System's view is wrong here**, as the 2026-12-20 section suspected: Mac OS takes this LC 580 to have the TV tuner and the video-input card with all their chips, and offers their digitizer to any program that asks the Component Manager for one. Nothing at start-up opens it. A program that does (the Apple Video Player) would talk to chips Cuda says are there and that answer nothing; not tried. A machine without the cards presumably reports `0x08`, as the 8500 does now, and registers no digitizer; that needs `i2c_errors` on for this board, with the start-ups and the PRAM test run again.

**Not verified:**
- What the requests to `$DE`, `$DF`, `$50`, `$4D` and `$28` sub-address `$81` are for, and who sends them and `21 01` (the first eight come before the System's TV probes).
- What the `'jbtv'` digitizer checks between Gestalt `'tv  '` and registering, and what the `'m3tv'` ones look for in `'mach'`.
- The Apple Video Player, or anything else that opens the digitizer or the `'adio'` `'tvav'` sound input.
- The start-ups with `i2c_errors` on, and a real LC 580's answers with and without the cards.
- The Performa CD's System 7.5.1 (only System 7.5.3 was read).
