# The NuBus Power Macintoshes: 6100, 7100, 8100 (`ppc-pdm`)

The Power Macintoshes of 1994 (Apple's "PDM" family: the 6100, the 7100 "Carl Sagan" and the 8100 "Cold Fusion") on one board model. Like the other machine docs this is a notebook: a later section corrects an earlier one. **Status now (2026-12-26):**

- The ROM (`9FEB69B3`) plays the start-up chime through AMIC's sound buffers and the AWACS, sizes RAM, runs the nanokernel and the 68k start-up, draws the grey desktop with the pointer on the on-board video (640 x 480 on the 13" monitor it senses) and, with no disk, shows the blinking "?" disk.
- **System 7.5.3 starts from a SCSI disk to the Finder** on the 7100 and the 8100, from ID 0 of the bus behind Curio's 53C94, and on the 8100 from ID 0 of its internal Fast SCSI bus (the second 53C94, since the fourth session), in 8-bit colour, about 2 billion instructions (26 emulated seconds) after the reset. The mouse works through ADB, and the Finder's alert sound plays (Erase Disk on the start-up disk, then a click outside the alert).
- The ROM's codec settings reach the AWACS (both outputs 6 dB down); until the second session they were lost and everything played 6 dB loud ("Sound", "The second session").
- No instruction the 601 lacks is met on the way to the Finder: of the 1,956 storage and program exceptions the start-up takes, every one is a DSI (the nanokernel's page faults and the ROM's probes of addresses nothing answers).
- Modelled: the 601 (`ppc_core::CpuModel::Ppc601`, docs/ppc-core.md), the RAM banks and the ROM's two places, the HMC's control register, the machine ID register, AMIC's VIA with Cuda (ADB, clock, PRAM), the SCC, its CPU interrupt register (68k mode), the pseudo VIA2 with the slot interrupts, the SCSI DMA channel and the 53C94 with its pseudo-DMA port, the 8100's second 53C94, the sound cell with the AWACS (`mac_devices::screamer::Screamer::awacs`, the 8500's), the on-board video (mode, depth, Ariel's colours, monitor sense, the VBL slot interrupt). Save states (`PDM601D\0` since 2026-12-26, with the disks; older ones do not load).
- **In the desktop app** (since the third session, "In the desktop app"; `pm6100` since 2026-12-23): `pm7100` and `pm8100` run from Quickstart with the picture, sound, ADB keyboard and mouse, SCSI disks and the CD-ROM drive (the 7100's on Curio's bus; the 8100's on its internal bus, an ID ticked External on Curio's, since the fourth session), PRAM kept in `pram/`, F5/F9 states, Restart and Shut Down. Their default profiles start System 7.5.3 to the Finder through the app's builder.
- RAM: the board's 8 MB at 0 and, on the 7100 and 8100, the SIMMs in their sockets' windows (`0x01000000 + n * 0x04000000`, up to 32 MB each, "The fourth session"; the 6100's one bank is at `0x08000000`, last section); 16, 24, 32, 40, 72 and 128 MB each start System 7.5.3 to the Finder. 32 MB stopped at "Welcome to Macintosh" until the fourth session: the old model answered the first bank at a second window and the nanokernel got the same RAM twice.
- **Start-ups after the first** (2026-12-20): with the PRAM the first start left, the 7100 and the 8100 start System 7.5.3 to the Finder again, from the disk and from the System 7.5.3 CD. The 8500's second-start bus error does not happen here ("Second start-ups and Cuda's I2C answers", last section).
- **The TV probes** (2026-12-23): Gestalt `'tv  '` is `0x3B` on these boards (Cuda answers the probes of absent TV chips without an error); the video digitizers are asked at every start and none registers or stays open, and no video-input driver is opened. **The 6100** did not start as first modelled: this ROM knows it as ID `3011`, not `3010` (the two sections after the next).
- **The 6100/60 runs** (2026-12-23, last section): with the ID `A55A 3011` and its one SIMM bank at `0x08000000` it starts System 7.5.3 to the Finder with 8 MB (the board's alone) to 264 MB, twice with the PRAM carried over, from the disk and from the CD; in the desktop app as `pm6100` (8, 16, 24, 40 or 72 MB).
- **The Mac OS knows which machine it is on** (2026-12-23, last section): `BoxFlag` is 69, 106 and 59 (Gestalt `'mach'` 75, 112, 65, as a program in the Mac reads it: the 6100/60, 7100/66 and 8100/80). The ROM picks it from the processor clock it measures with the 601's decrementer, which now counts nanoseconds; before, the measurement overflowed and all three were taken for other machines.
- **The clocks are exact** (2026-12-26, last section): the ROM measures 60, 66 and 80 MHz and stores a bus clock of 30, 33 and 40 MHz, and the 601's real-time clock keeps the emulated second the VIA and Cuda keep.
- **System 7.5.3 installs from Apple's CD** (2026-12-23): on the 6100, the 7100 and the 8100, started from the System 7.5 Version 7.5.3 CD, Installer 4.0.3's Easy Install fills a blank disk, and that disk then starts the machine on its own, twice, with the PRAM carried over ("Installing System 7.5.3 from the CD", last section).
- **Not modelled:** SWIM3 (no floppy), MACE Ethernet and the Ethernet address ROM, NuBus cards, the HPV video card, the L2 cache, AMIC's native interrupt mode, the serial DMA, sound input.

## Sources

The register map, the machine IDs, the HMC's control register and AMIC's registers and interrupt bits are as DingusPPC models them (its `machines/machinepdm.cpp`, `devices/memctrl/hmc.cpp`, `devices/ioctrl/amic.cpp`, `devices/video/pdmonboard.cpp`, `devices/common/scsi/sc53c94.cpp` and `devices/common/viacuda.cpp`, read for the facts; no code was copied). Everything below that is not attributed to it was found by running the ROM: the start-up's accesses, its 68k code (disassembled from the ROM with `scripts/dis68k.py`, which takes the PDM ROM as it is: its 68k code is at ROM offset 0, logical `0x40800000`) and its results on the screen and in PRAM.

## The ROM

`9FEB69B3`, CRC32 `A43FADBC`, 4 MB, version word `$077D`: the 6100's, 7100's and 8100's. In the fixture collection as `Macintosh/ROM/1994-03 - 9FEB69B3 - Power Mac 6100 & 7100 & 8100.ROM` and in `Old_World_Mac_Roms.zip` (`4MB ROMs/`, the same CRC32); copied to the git-ignored `roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom`, where the tests and the app look. The later 7100's `9B7A3AAD` has not been tried. The ROM is at `0x40000000` and mirrored at `0xFFC00000`, where the 601 starts (`0xFFF00100`). Its PowerPC code (the start-up, the nanokernel, the 68k emulator) runs from the top; the 68k ROM is its first 3 MB, which the nanokernel maps at logical `0x40800000`.

## Memory map

| Physical | What |
|---|---|
| `0x0000_0000` | the board's 8 MB |
| `0x0800_0000` | the 6100's SIMM bank (its two sockets, a pair), up to 256 MB (2026-12-23, last section) |
| `0x0100_0000 + n * 0x0400_0000` | the 7100's and 8100's SIMM socket n's window (n = 0 to 7), up to 32 MB from its start (the fourth session; until then the model put bank A after the board's 8 MB and again at `0x1000_0000`, which was wrong) |
| `0x4000_0000`, `0xFFC0_0000` | the ROM |
| `0x50F0_0000` | AMIC, 256 KB of registers |
| `0x50F4_0000` | the HMC |
| `0x5FFF_FFFC` | the machine ID: `A5 5A 30` and the model, `0x11` (6100), `0x12` (7100), `0x13` (8100). *(Until 2026-12-23 the model's 6100 read `0x10`, from DingusPPC; the ROM's product table has `3011`, `3012` and `3013`, nothing in it answers to `3010`, and that 6100 hung after the chime.)* |

*(Superseded by "The fourth session": the RAM is in sockets.)* The model keeps the board's RAM and bank A in one array; bank B is not modelled. The ROM probes for RAM by writing "David" past each bank's end (`0x02FFFFF8`, `0x011FFFF8`, ...: the unmapped accesses of every run) and finds the 8 MB and the SIMM's size: the 7100 reached the Finder with 8 and with 32 MB of SIMMs. The low-memory MemTop was not compared with the RAM given (the 68k's low memory is not at physical 0 under the nanokernel: `Pdm::peek_logical` reads it through the page table).

**The HMC** (`0x50F40000`): a 35-bit control register written one bit per byte write to offset 0 (bit 0 of the value) and read the same way; a write to `+8` starts over at bit 0. Bit 33 (VBASE) puts the frame buffer at 0 instead of 1 MB. The ROM leaves `0x605C0F3FC` there; nothing else in it is acted on. *(2026-12-26: bit 8 is, and the ROM now leaves `0x605C8F3FC`; last section.)*

## AMIC

By offset: VIA1 with Cuda at `+0x0000` (register n at `n << 9`), the SCC at `+0x4000` (the Mac-compatible layout), the Ethernet address ROM at `+0x8000`, MACE at `+0xA000`, the 53C94 at `+0x10000` (and the 8100's second one at `+0x11000`), the sound cell at `+0x14000`, SWIM3 at `+0x16000`, Ariel at `+0x24000`, VIA2's registers at `+0x26000`, the video registers at `+0x28000`, the CPU interrupt register at `+0x2A000`, the diagnostic register at `+0x2C000` (bit 0, the factory test pin, reads 1), the DMA base at `+0x31000` and the DMA channels' registers from `+0x32000`. Registers nothing models are kept as written and logged (`PdmBus::unmapped`); the ROM writes SWIM3's (`+0x16C00`, ...), the serial DMA channels' and MACE's that way and runs on.

**Interrupts.** The 601 has one interrupt line: AMIC's latch, bit 7 of the CPU interrupt register (`+0x2A000`), which the nanokernel clears by writing it. In 68k mode (bit 6, which the ROM sets) any change of a source (bits 0-5: VIA1, VIA2, the SCC, Ethernet, DMA, NMI) sets the latch; reading the register gives the latch, the mode and the sources' levels, from which the nanokernel works out the 68k interrupt level. VIA2 is AMIC's own: its flags (`+0x26003`, write bit 7 with the bits to clear) and enables (`+0x26013`, bit 7 sets or clears) for SCSI DRQ (`0x01`), the slots (`0x02`), the SCSI interrupt (`0x08`), sound (`0x10`) and SWIM3 (`0x20`), and the slot flags (`+0x26002`, active low; the VBL is `0x40`, cleared by writing it). AMIC pulses VIA1's CA1 at 60.15 Hz (the 68k's tick); the ROM's VIA1 enables are `0x26` (CA1, the shift register, timer 2). DMA interrupt flags: `+0x2A008` and `+0x2A00A` (sound output: bit 1 of the second).

**Cuda's PRAM through its memory commands.** The PDM ROM reads and writes PRAM with Cuda's `READ_MCU_MEM` (`0x02`) and `WRITE_MCU_MEM` (`0x08`) at the controller's addresses `$100`-`$1FF`, not with `GET_PRAM`/`SET_PRAM`; our Cuda acknowledged those two and did nothing, so the ROM's settings never stuck. Now they reach PRAM (`mac_devices::cuda`, the test in `pseudo_commands_set_and_read_the_clock_pram_and_settings`).

## SCSI

The 53C94 in Curio (registers 16 bytes apart at `+0x10000`; DingusPPC presents it as an Am53CF94), with `mac_devices::ncr53c96::Ncr53c96` and an `Ncr5380` holding the bus's disks. The start-up's SCSI Manager 4.3 drives it with programmed I/O: the CDB through the FIFO, a selection without DMA (`0x41`/`0x42`), then a DMA transfer command (`0x90`) whose data it reads through the **pseudo-DMA port** (`+0x10100`) 16 bytes at a time, each time the FIFO flags (register 7) show 16. The chip model filled its FIFO only when the DMA port was read empty, so the ROM read 16 bytes and waited for ever; now a read of the flags during a DMA data-in fills the FIFO first, as the chip would have from the bus (`the_fifo_flags_show_the_next_bytes_of_a_dma_data_in`). AMIC's own DMA channel for the chip (base `+0x32000`, 8-byte aligned; control `+0x32008`: reset `0x01`, run `0x02`, towards the device `0x40`; the address reached `+0x32010`) moves bytes while the chip asks for them (`amics_scsi_channel_reads_a_block_into_ram`); the ROM's start-up does not use it (it reads 504 bytes that way on the way to the Finder, by the counter). The chip's interrupt and request are VIA2's `0x08` and `0x01`.

**The host's SCSI ID is in PRAM.** The SCSI Manager takes its own ID from XPRAM byte 2 (`ReadInitiatorID`, ROM `$4082B67C`: the low three bits) and never selects that ID. On a fresh PRAM the ROM's initialisation (`$40811AD4`: `NuMc` at `$0C`, then `$20`-`$FF` and `$00`-`$07` cleared) leaves 0 there, and the older SCSI start-up code (`$40824F50`) then writes the default `$4F48` to bytes 2-3 when bit 3 of both is not set (ID 7 on both buses). With Cuda's memory commands dropped the write was lost, the host took ID 0, and the scan selected 7, 5, 4, 3, 2 and 1 but never the disk at 0 (the blinking "?" with a disk attached).

**The 8100's second bus.** The 8100 has a second 53C94 at `+0x11000` for its internal Fast SCSI bus; without it the ROM polled its status (`0x50F11040`) for ever. Modelled as a second chip with its own disks (`PdmBus::targets2`, `Pdm::attach_internal_disk`), on the 8100 only. With nothing on it, its selections time out and the ROM goes on to the other bus. With a disk at ID 0 on it the ROM selects it with a DMA selection (`0xC1`, transfer count 2) and waits for the chip's interrupt (`$40828860`, `$4082B188`): the command bytes are meant to come through a DMA path for this chip that is not known (the ROM's set-up for this bus names `0xF9800028` and `0xF980002A`, where the first bus's names AMIC's registers; nothing has read them yet). So a disk on the 8100's internal bus does not start yet. *(The fourth session: the chip's interrupt and DMA request were going nowhere; they are VIA2's bits 6 and 2, and it starts now.)*

## Video

The on-board video scans a frame buffer in main memory (1 MB at `0x100000`, or at 0 with the HMC's VBASE bit, which the ROM sets) through Ariel II. The mode register (`+0x28000`) selects the timing in its low five bits (1: 640 x 870 portrait, 2: 512 x 384 for the 12" display, 6: 640 x 480 for the 13" and 14", 9: 832 x 624 for the 16", `0xB`: 640 x 480 VGA) and blanks with bit 7; the depth register (`+0x28001`) gives 1, 2, 4, 8 or 16 bits (0-4); rows are the width times the depth, unpadded. Below 8 bits a pixel of n bits selects the colour whose top n bits it gives and whose other bits are ones (a one-bit pixel is colour 127 or 255: Ariel's indexed modes); 16 bits are 5:5:5. Ariel's colour index is `+0x24000`, the colour `+0x24001` (red, green, blue, then the next index; reads too), its configuration `+0x24002` (the ROM writes 8, then `0x0B` at 8 bits). The monitor sense (`+0x28002`): bits 0-2 clear drive the lines (A is bit 2) to the level in bit 3, and the lines read back in bits 4-6, Apple's standard and extended codes (`mac_devices::sense::Monitor`, moved there from `ppc-tnt` so both boards share it); the board senses the 13" display. The ROM starts at one bit (mode 6, depth 0) for the "?" screen; System 7.5.3 switches to 8 bits. Each frame raises the VBL slot interrupt while the display is on (at the emulation's 60 Hz, not the mode's own refresh rate).

## Sound

The sound cell at `+0x14000` with the AWACS behind it. The codec's registers are written three bytes at a time (`+0x14000-2`: the address in the first byte's low six bits and the second byte's top four, the 12 data bits in the rest; the word goes to the codec when the first byte is written with bit 7 set, after the other two: the ROM writes `0x40`, byte 2, byte 1, `0xC0`, then `0x40` again) and its status read at `+0x14004-6` (the AWACS revision and maker). Output plays from two buffers in RAM at AMIC's DMA base plus `0x10000` and `0x12000`, each as many 16-bit stereo frames as the size register (`+0x14008-9`) says; AMIC plays one, sets its flag in the output DMA register (`+0x14018`: `IF0` `0x40`, `IF1` `0x80`, enabled by `0x04` and `0x08`; written ones clear flags) and goes on with the other. The output control (`+0x14010`) starts playback with bit 0 and picks the rate with bits 1-2 (22,050, 29,400 or 44,100 Hz: DingusPPC's table); cleared, playback stops after buffer 1. The phase register (`+0x1400C-E`) gives the offset reached, shifted left by six. **The chime** is 88 buffers of 1,024 frames at 22,050 Hz, from 0.24 s after the reset: a chord that decays over about two seconds, strongest around 82, 437, 585, 737 and 984 Hz, stereo, peak level 24,898 of 32,767 before the codec's settings were taken (`AUDIO=` in the runner); half that since, with the ROM's 6 dB of attenuation. It was not compared with a real machine's; if the rate table were wrong every pitch would be off by the same ratio.

## The headless runner

`cargo run --release -p ppc-pdm --example pdm -- ROM [Minstr]` runs the ROM (default 200 million instructions) and prints the end state: registers, the HMC, AMIC's interrupt registers, VIA1, Ticks, whether the Finder is running, the SCSI counters, the sound and video registers, the exceptions, the first and the most frequent accesses to addresses nothing models. Options: `MODEL` (6100, 7100 or 8100), `SIMM_MB` (bank A, default 8), `DISK=0=a.hda,...` (disks on the Curio bus, read into memory), `INTDISK` (the 8100's internal bus), `SCSI_DRIVER=driver.bin` (bare HFS volumes wrapped in a partition map with that driver), `SCREEN=file.ppm`, `AUDIO=file.wav` (what the codec played, 44,100 Hz stereo), `PRAM=1`, `SCSILOG=n` (the first n accesses to the SCSI chips and AMIC's channel), `SCSIWHO=m` (single-step m million more instructions, printing the 68k PC at writes to the chips' configuration and destination ID), `WATCH68=from-to` (single-step `WATCHN` million instructions and print the first times the 68k PC, `r24`, is in the range), `PCHIST=m` (PowerPC and 68k program-counter histograms, `GRAN`/`GRAN68`), `TRACE=n` (the first n instructions), `BREAK=pc`, `DUMPVA=addr:len` (logical memory at the end), `NOJIT=1`.

## Tests

`cargo test -p ppc-pdm` (15 without files: the machine IDs, the ROM's two places, bank A's alias, the HMC's bit register, AMIC's 68k-mode latch, the 60 Hz pulse on CA1, the video's depths and Ariel's colours, the monitor sense, the sound's two buffers and their interrupt, AMIC's SCSI channel, the 8100's second chip, a state round trip, the codec's handshake, a state saved mid-buffer that plays on identically after loading, a selection of each ID on an empty bus ending in a disconnect interrupt through VIA2) and `cargo test --release -p ppc-pdm --test rom_start` (2, with the ROM; release only): `the_rom_chimes_and_shows_the_question_disk` (the chime's level and length, the ROM's codec settings, no clipping, the grey desktop at 640 x 480, the "?" disk, no access outside RAM, I/O and NuBus space, the host's SCSI ID 7 in PRAM) and `system_7_5_3_starts_to_the_finder` (the 7100, with a saved state taken at a billion instructions and restored into a new machine, and the 8100; the menu bar in 8-bit colour; on the 7100 the Finder's alert sound: a quarter of a second at 22,050 Hz, both sides, no gap, no clipping; needs `disks/apple_scsi_driver.bin` and `Startup 7.5.3.hfv`, or its copy `disks/Startup_7.5.3.hfv`, the 8500's default disk).

**Not verified:** System 7.1.2 or 7.5 (the 7100's own system; only 7.5.3 was at hand) and Mac OS 8.1; the 6100 (the same board without the 7100's slots and VRAM, model `0x10`; only its ID is modelled; *2026-12-23: and that ID is wrong, last section*); typing in the Finder; the Sound control panel's volume (it writes the codec, which now arrives, but was not tried); the 8100's internal bus; RAM beyond 40 MB.

## The second session (2026-12-17): the codec, the app's methods, the audit

- **The codec's handshake.** Logged from the ROM: `0x40` to `+0x14000`, the data to `+0x14002` and `+0x14001`, `0xC0` to `+0x14000`, `0x40` again. The model took a word when byte 2 was written with byte 0's top bits already `0xC0`, which never happens in that order, so no word reached the AWACS. Taken at the `0xC0` now: during the start-up the ROM writes register 4 and 2 (the speaker and headphones) `0x104` (4 steps, 6 dB down, on each side), register 1 `0x000` (nothing muted) and register 0 `0x499`.
- **The alert sound** from the Finder of System 7.5.3 on the 7100: 6,144 frames played at 22,050 Hz from AMIC's buffers (1,024 frames each), heard as 11,176 frames at 44,100 Hz with no gap over 20 frames. The pointer is read from `Mouse` (`$830`) through the page table: the 68k's low memory is not at physical 0.
- **The 601 on the way to the Finder** (`examples/pdm.rs` now counts the exceptions by vector): 1,956 exceptions, all DSIs; no program exception (an instruction or SPR the model lacks), no alignment exception, no ISI.
- **A state's sound:** what the codec has made for the host but the host has not taken is not saved; a state loaded plays on from where the codec was, identically to the machine it came from.

## In the desktop app (third session, 2026-12-17)

`mac-desktop/src/pdm.rs` (`PdmMachine`) puts `ppc_pdm::Pdm` behind `mac_core::Machine`, and `Mac::Pdm` holds it, as `pm8500.rs` does for the 8500:
- the picture from `render_xrgb` once a frame (black at 640 x 480 while the display is off); the AWACS's output through `drain_audio` (44,100 Hz stereo); ADB keyboard and mouse through Cuda;
- SCSI IDs 0-6 and the empty CD-ROM drive at ID 3 on Curio's bus (`PdmBus::targets`), bare HFS volumes wrapped with `disks/apple_scsi_driver.bin` by the builder; the 8100's internal bus stays empty;
- PRAM: Cuda's 256 bytes, kept in `pram/pram-pm7100.bin` or `pram/pram-pm8100.bin` like the 68k Macs' (no NVRAM); the start-up disk by SCSI ID in its record at `$78`;
- F5/F9 states (`PDM601A`; `PDM601B` since the fourth session), Restart (Cuda's reset line, `Pdm::resets`), Shut Down (Cuda's power-off);
- the 68k's low memory found through the page table (`Pdm::physical`; logical page 0 is not at physical 0), so the app's clock code finds the Mac OS's `Time` and the debug drawer's virtual reads translate, even while the processor runs with translation off.

**RAM.** The runner started System 7.5.3 with 8, 16, 24, 32, 64 and 120 MB in bank A (16 to 128 MB in all): every size reached the Finder but 24 MB in the bank (32 MB in all), which stops at "Welcome to Macintosh" with external interrupts off and `Ticks` stopped (6 billion instructions). Not investigated; on the real board 24 MB of SIMMs is two banks, which the model does not have (bank B). The app offers 16, 24, 40, 72 and 128 MB; the default is 40 MB.

**Tests:** `pdm::tests` in `mac-desktop` (6, no files: the ROM's size and the RAM, a black frame and a second of silent 44,100 Hz stereo, PRAM both ways with the start-up record, the disks and the CD-ROM drive on Curio's bus, a state round trip and a foreign one refused, a reset keeping the disks and PRAM); `pdm_tests::the_7100_and_8100_build_with_their_disks_on_curios_bus` (renamed `..._on_their_buses` in the fourth session) (no files: the builder's disks, CD-ROM drive, PRAM record, SIMMs, Restart, the sizes refused); `pdm_tests::the_7100_and_8100_default_profiles_boot_7_5_3_to_the_finder_and_quick_save` (release, the ROM and the 7.5.3 volume: the title, the Finder at 640 x 480, Cuda polling, `Time` in translated low memory within 5 s of Cuda's clock, F5 and F9).

**Not verified:** the 7100 and 8100 in the app's own window (the pages by eye, the keyboard, mouse and sound by hand, the clipboard); why 32 MB stops (*found in the fourth session*, next section).

## The fourth session (2026-12-18): the 8100's internal bus, the SIMM sockets

**The 8100's internal bus.** With a disk at ID 0 of the second 53C94 (`+0x11000`, `INTDISK` in the runner) the ROM programs a transfer count of 2 and a DMA "select without ATN" (`0xC1`), then polled the chip's status 850,000 times and gave up. MAME's `macpdm` (read for the facts) routes the second chip's interrupt to VIA2 bit 6 (`0x40`) and its DMA request to bit 2 (`0x04`), beside the first chip's bits 3 and 0; ours went nowhere. With both routed (`via2_int::SCSI2_IRQ`, `SCSI2_DRQ`) the ROM puts the first four command bytes in the FIFO and the last two through the chip's pseudo-DMA port (`+0x11100`), and reads data through that port. The System's SCSI Manager then uses a second channel of AMIC's beside the first: its base at `+0x32004`-`7` (written `+7` to `+4`, the same order as the first's `+0x32000`-`3`) and its control byte at `+0x32009` (`0x40` towards the device, then `0x42` with RUN: the same bits as the first's `+0x32008`). Its address register is taken to be `+0x32014` by the same pattern; nothing has read it. `ScsiDma` is now one type for both channels (`Scsi::dma2`, the 8100 only). **System 7.5.3 starts from ID 0 of the internal bus to the Finder** with Curio's bus empty, in under a billion instructions (from Curio's bus it takes about two).

**RAM: the SIMM sockets.** A trace of the ROM's accesses above 16 MB shows how it sizes RAM: for each socket window n at `0x01000000 + n * 0x04000000` it writes "David" in the last 8 bytes of each 2 MB step from 32 MB above the window's start down, reads them back, and takes the highest step that holds as the bank's top; it looks at eight windows on the 7100 too. MAME's `macpdm` has the same layout (sockets from `0x01000000`, 64 MB apart, at most 32 MB each). The old model kept the board's RAM and "bank A" in one array from 0, with bank A again at `0x10000000`. That put RAM in socket 0's window by accident, and at `0x11000000` (socket 4's window) it answered with the same bytes again: with 24 MB in bank A the ROM found a 16 MB bank in socket 0 and an 8 MB one in socket 4 that was the same memory, and the nanokernel stopped in its panic loop (`0x40310668`, called from `0x40313A64` after a page check) behind "Welcome to Macintosh". The other sizes overlapped less harmfully.

Now `PdmBus::sockets` holds the banks: the SIMMs fill the sockets in powers of two of at most 32 MB, largest first (`ppc_pdm::socket_sizes`: 24 MB is a 16 MB bank and an 8 MB one, as real SIMMs would be). `ram` holds the board's 8 MB and socket 0's window at their own addresses (the 8 MB between them unused), then the other sockets one after another; `PdmBus::ram_index` maps a physical address. The processor's direct view of RAM (`Bus::ram`, the JIT's and the code cache's) is that first part, so up to 40 MB in all everything is direct; the other sockets go through the bus's methods (slower; 72 and 128 MB were not timed against the old model). AMIC's SCSI channels and the sound buffers go through the same mapping; the frame buffer is in the board's RAM. The app's low-memory lookup maps the page table's physical address with `ram_index`. With 8, 16, 24, 32, 64 and 120 MB of SIMMs the 7100 starts System 7.5.3 to the Finder; `BufPtr` (`$10C`) is `0x00F05E00`, `0x01EF1E00` and `0x07E79E00` with 16, 32 and 128 MB in all. The app offers 32 MB again (16, 24, 32, 40, 72, 128).

**Save states** are `PDM601B` (the second channel and the sockets are new fields).

**In the app:** on the 8100 the profile's disks and the CD-ROM drive go on the internal bus, as on the real machine, and an ID ticked External on the Drives page (`scsi_external`, as on the 8500) moves to Curio's bus; the 7100 has one bus (Curio's), where the setting only warns. The default 8100 profile now starts from the internal bus.

**Tests:** `cargo test -p ppc-pdm` (18 without files; new: `the_8100s_internal_bus_interrupts_through_via2_bit_6` (IDs 0-6 on the empty internal bus end in a disconnect through VIA2 bit 6), `the_8100s_second_channel_reads_a_block_from_the_internal_bus` (the ROM's DMA select with the pseudo-DMA port and DRQ on bit 2, then a block through the second channel; the 7100 has neither), `the_simms_fill_their_sockets_in_powers_of_two`, `each_socket_answers_in_its_own_window` (the old alias and the hole answer nothing; replaces `simm_bank_a_follows_the_board_ram_and_answers_at_its_alias`)); `--test rom_start` (4, release): new `the_8100_starts_from_its_internal_bus` (with a state saved on the way) and `system_7_5_3_starts_with_32_mb` (two banks, the Finder, BufPtr within 30-32 MB). In `mac-desktop`: `pdm::tests::the_disks_and_the_cd_drive_go_on_the_main_bus`, `pdm_tests::the_7100_and_8100_build_with_their_disks_on_their_buses` (External on each model, 32 MB in two banks), and the default-profile Finder test checks which bus the blocks came from.

**Not verified:** the second channel's address register and its interrupt flag (nothing read them); disks at other IDs on the internal bus, a CD-ROM drive there with a disc; the 8100's internal bus at Fast SCSI's speed (transfers are instant); a real machine's socket count per model (the ROM looks at eight windows on both; the model takes up to eight 32 MB banks) and which sizes Apple sold; 64 MB or more of SIMMs in the app's window; the speed of RAM above socket 0.

## Second start-ups and Cuda's I2C answers (2026-12-20)

On the Power Mac 8500 every start-up after the first ended in a bus error (docs/power-mac-8500.md, "A bus error at every start-up after the first"): Cuda answered I2C probes of absent chips with an empty, successful reply, System 7.5.3's `'gpch'` 750 then published every TV feature in Gestalt `'tv  '`, and under the ROM's DR 68k emulator, which extended PRAM `$B1` turns on from the second start, a QuickTime video digitizer read the 68k ROM's address `0x40800012`, which nothing maps on that board. The 8500's Cuda now has `Cuda::i2c_errors` on. This board's Cuda is the same model with it off.

**Checked: two start-ups with the PRAM carried over.** Each machine started, ran to the Finder and on for 500 million instructions; its 256 bytes of PRAM (`cuda.pram`, what the desktop app keeps in `pram/`) went to a file, and a new machine started from that file and from the disk as the first start left it. Run on the 7100 and the 8100 (16 MB), each from `Startup 7.5.3.hfv` (wrapped with Apple's driver) at ID 0 and from the System 7.5.3 CD (`System753.iso`) at ID 3: all eight start-ups reached the Finder, and `DSErrCode` (`$AF0`) was 0 after each.

**The same probes, the same answers.** A temporary log in Cuda showed System 7.5.3 probing the TV models' chips here as on the 8500 (`$41`, `$4F`, `$80` with sub-addresses 4 and 5, `$C1`; the combined read of `$28`/`$29` was not seen), and a request to `$01`. Each found nothing and got the empty answer, so `'tv  '` is presumably as wrong here as it was on the 8500 (not read). Nothing faults, for two reasons, either enough: this ROM (`9FEB69B3`) has no DR emulator, the condition under which the 8500's digitizer was opened; and the nanokernel maps the 68k ROM at logical `0x40800000` (checked: the bytes at `0x40800010` are the ROM's at offset `0x10` after each start), so the digitizer's read would succeed. Nothing was changed: `i2c_errors` stays off for this board. A real PDM's Cuda presumably answers these probes with its error packet, as the 8500's now does; whether to turn it on here for accuracy is open, and would need the start-ups run again.

**Test:** `rom_start`'s `system_7_5_3_starts_again_with_the_pram_it_left` (release; the ROM, the driver, the volume and the CD): the 7100 from the disk and the 8100 from the CD, each started twice with the PRAM file; the Finder, `DSErrCode` 0, and the ROM at `0x40800000` after each start. The other two combinations ran in the check above and are not in the test, to keep its length down.

**Not verified:** Gestalt `'tv  '` on this board; whether a video digitizer is opened at all; the 6100 (`Model::Pm6100` not tried); the app's own PRAM file across two sessions (the test writes the same 256 bytes the app keeps). *(2026-12-23: the first three are answered in the next two sections.)*

## 2026-12-23: the TV probes, Gestalt `'tv  '` and the video digitizers

What System 7.5.3 asks Cuda's I2C for, what it concludes and what it opens, read from the running guest. Nothing in the emulation was changed: `Cuda::new()` keeps `i2c_errors` off.

**How.** A throwaway runner (removed) started each machine twice with the PRAM carried over, as the 2026-12-20 check did, with a temporary log of Cuda's I2C requests (removed), and wrote the 24 MB of logical memory (`Pdm::peek_logical`) to a file after each start, 500 million instructions past the Finder. Run: the 7100 from `Startup 7.5.3.hfv` (wrapped) at ID 0, the 8100 from `System753.iso` at ID 3, each with 16 MB of SIMMs, and the 6100 experiment of the next section from the disk. The Gestalt table, the unit table, the resource maps and the Component Manager's table were then read from the files.

**The I2C requests** are the same eight at every start (first and second, the three machines, disk and CD), as the packets Cuda receives:

| Packet | What |
|---|---|
| `01 21 01`, twice | command `0x21`, address `$01` |
| `01 22 41` | the video decoder and scaler probe |
| `01 22 4F` | the stereo decoder probe |
| `01 22 80 05 C0` | the sound fader probe, sub-address 5 |
| `01 22 C1` | the TV tuner probe |
| `01 22 80 04 FF`, `01 22 80 05 40` | writes to the fader's sub-addresses 4 and 5, after the first two digitizers below were loaded |

The packets for `$41`, `$4F` and `$C1` carry the address only. The combined read of `$28`/`$29` (closed captioning) is never sent here; the 8500 and the LC 580 send it. Every request gets `[1, 0, command]`: no data and no error.

**Gestalt `'tv  '` is `0x0000003B`** on the 7100, the 8100 and the 6100 experiment, at both starts. The Gestalt table is an array of 10-byte entries sorted by selector (the selector, a value or a function's address, a flag word whose bit 0 says "value"), found by searching logical memory for `'tv  '` between `'tsmv'` and `'vers'`: 100 entries after a start from the disk, 104 from the CD. The `'tv  '` entry is a function in the system heap (`$0007EE54` and `$0008AE58` at the 7100's two starts, `$00086B90` and `$000A27F8` at the 8100's), six words long: `move.l #$0000003B,d0; lea *-$22(pc),a0; jmp (a0)`. `'gpch'` 750 stores the value it worked out in the instruction. `0x3B` is bits 0, 1, 3, 4 and 5 of the 8500's table (docs/power-mac-8500.md): the TV tuner, the sound fader, the IR remote (never probed), the video decoder and scaler, the stereo decoder, each "present" because its probe got no error. Bit 2 (closed captioning) is clear and its probe is not made on this board. The same reading on the 8500 (`ppc-tnt`, `Startup 7.5.3.hfv`, two starts with the NVRAM carried over) gives `0x00000008` at both starts, what its notes expected after the fix.

**No video-input driver.** The unit table (`UTableBase` `$11C`, 96 entries) holds after each start: `.Sound`, `.Sony`, `.AIn`, `.AOut`, `.BIn`, `.BOut`, `.MPP`, `.ATP`, `.XPP`, `.EDisk`, `.SCSI00` (or `.AppleCD` from the CD), `.Display_Video_Apple_Sonora` (unit 50, the on-board video's driver, from the System), `.AppleSoundInput` and `.DSP`.

**The video digitizers are asked at every start and none registers.** They are components, not drivers. The System file has `'thng'` -16729 and -16730 (`'vdig'` `'m3tv'` `'appl'`, flags `0x80000000`: the component wants the register message; code `'vdig'` -16728 and -16730), and "System 7.5 Update" has `'thng'` -16731 (`'vdig'` `'jbtv'` `'appl'`, the same flags; code `'vdig'` -16732 for PowerPC and -16731 for the 68k), -16738 (`'i2c '` `'m3tv'`, flags 0) and -16573 (`'adio'` `'tvav'`, flags `0x80000000`). At every start (about 1.87 billion instructions after the reset on the 7100's first start from the disk, 0.58 billion on its second) the Component Manager loads `'vdig'` -16728 (`0x70A4` bytes), then -16732 (`0xD42C`), then -16730 (`0x698C`); each leaves the resource map within 7,000 instructions and runs detached. Single-stepped from the load, with the 68k program counter (`r24`) watched:

- -16728 is entered by the 68k emulator's dispatch 1,508 times (several per 68k instruction): Open (it calls Gestalt `'mach'` at `+$ACC`), the register message (Gestalt `'mach'` again at `+$125E`), Close.
- -16730 1,219 times: Open, then Close, with no Gestalt call and no register message.
- -16732 is PowerPC code; no 68k instruction runs in it.
- None of them calls Gestalt `'tv  '` (on the LC 580 the 68k `'jbtv'` code does, docs/quadra-630.md).

After the start the Component Manager's table (68-byte records with the type, subtype and manufacturer inline; found beside `'sdev'` `'awac'` `'appl'`) holds the sound components, `'i2c '` `'m3tv'` and `'adio'` `'tvav'`, and no `'vdig'`; every `'vdig'` resource's handle in the two maps is nil. So no digitizer is registered or open, at a first start or a second. The 8500's table for comparison: `'vdig'` `'tnt0'` (its own) and `'i2c '` `'m3tv'`, no `'adio'` `'tvav'`.

**What the wrong value does here.** `'adio'` `'tvav'` registers on these boards and not on the 8500, whose `'tv  '` is `0x08`; presumably it is the TV sound input, registered because `'tv  '` says a tuner is there, and the two fader writes after it are its own. Nothing else was seen to depend on `'tv  '`. With `i2c_errors` on the value would presumably be `0x08` here too.

**Seen on the way:** Gestalt `'mach'` is 61 on the 7100 and on the 6100 experiment and 66 on the 8100 (`BoxFlag`, `$CB3`: 55, 55, 60), where the ROM's product table says kinds 106, 69 and 58 (next section), and the clock Gestalts are implausible (`'bclk'` 0 or `0x34D`, `'pclk'` `0xA9000000`, `0x73C1053F`, `0x1304FF71`). Not looked into.

**Not verified:**
- Who sends `21 01`, and that the fader writes are `'adio'` `'tvav'`'s.
- Whether `'vdig'` -16732 (PowerPC) runs, and why it does not register: the PowerPC program counter was seen inside its block for 172 instructions at one start and for none at another, which settles nothing.
- What the two `'m3tv'` digitizers look for in `'mach'`.
- Whether the Sound control panel offers a TV input because `'adio'` `'tvav'` registered.
- The start-ups with `i2c_errors` on, and a real board's answers.
- The 7100 from the CD and the 8100 from the disk in this probe (they ran in the 2026-12-20 check, without it).
- Why `'mach'` and the clock Gestalts are what they are.

## 2026-12-23: the Power Macintosh 6100, a feasibility check

No board code was written. "ROM" below is read from `9FEB69B3` or seen by running it; "general knowledge" is not checked here.

**The ROM.** `9FEB69B3` is the 6100/60's as well as the 7100/66's and the 8100/80's: its product table has an entry for each (below). It is in `roms/PowerPC/` and in the collection, and `mac_core::rom_db` already lists `pm6100` among its models. The collection also has `9B7A3AAD` ("Power Mac 7100 (newer)", 4 MB, version word `$077D`, the word at `$12` is `$23F1` where this ROM has `$20F2`): the words `3011`, `3013`, `3014` and `3012` stand `$5C` apart in it (`$15298`, `$152F4`, `$15350`, `$153AC`), so its table has a fourth machine. Which ROM a 6100/66 has was not found out (general knowledge: `9FEB69B3` or a later one).

**How the ROM picks the machine (ROM).** `$4080FFFA` reads `$5FFFFFFC`, checks that writing 0 and -1 does not change it and that its top word is `A55A`. `$4080F8D6` then walks the product table (the offsets from ROM `$148A0`), comparing each entry's word at `+$54` with the register's low word, and with no match it stops at `bra.s *` (`$4080F984`). The three PDM entries:

| ID | Entry | Product kind (`+$12`) | Decoder kind (`+$13`) | Decoder table | Flags (`+$18`) | `UnivROMFlags` (`+$24`, `$DD4`) | `+$1C` |
|---|---|---|---|---|---|---|---|
| `3011` | `$15010` | `$45` (69) | `$0F` | `$154F8` | `0x0100301D` | `0xA300BF26` | 0 |
| `3012` | `$150C8` | `$6A` (106) | `$0F` | `$154F8` | `0x0100301D` | `0x8300BF26` | `$4D4` |
| `3013` | `$1506C` | `$3A` (58) | `$0F` | `$155CC` | `0x0300301D` | `0x8300BF26` | 0 |

Kinds 69 and 106 are the box flags of the 6100/60 and the 7100/66 (Gestalt 75 and 112, general knowledge), so **the 6100's ID is `A55A 3011`**. It shares the 7100's decoder table and flags; the 8100 has its own table and one more flag bit (`0x02000000`, presumably its second SCSI chip). What bit 29 of the 6100's `UnivROMFlags` and the 7100's `+$1C` are was not found out.

**`Model::Pm6100` does not start: its ID is wrong.** The model reads `A55A 3010` ("Memory map", from DingusPPC, not rechecked there), and the ROM has no entry for `3010`. `MODEL=6100` in the runner plays the chime (88 buffers) and then stays at the 68k `bra.s *` (`r24` `0x0000F984`: the ROM's 68k code runs at its ROM offset this early) with the display off (mode `0x9F`) and PRAM untouched, for 600 million instructions. Only its ID and its 60 MHz were modelled, and it was never run before.

**An experiment with the right entry (not kept).** A scratch copy of the ROM whose `3011` entry answers to `3010` (the byte at `$15065`; the ROM does not mind its checksum) and `MODEL=6100` (60 MHz, one SCSI bus, 16 MB of SIMMs): the chime, then System 7.5.3 from `Startup 7.5.3.hfv` at ID 0 to the Finder at both of two starts with the PRAM carried over (1.86 and 0.65 billion instructions), 640 x 480 in 8 bits, `DSErrCode` 0, `$DD4` `0xA300BF26`, the same drivers, I2C probes and `'tv  '` (`0x3B`) as the 7100. **But with the board's 8 MB only**: Gestalt `'ram '` is `0x00800000` and `BufPtr` `$00707E00`. On this entry the ROM does not look at the windows from `0x01000000`; it writes "David" from `0x081FFFF8` to `0x17FFFFF8` in 2 MB steps (`0x08000000`-`0x17FFFFFF`), where the model has nothing.

**The three machines in `ppc-pdm` now.** `Model` decides the ID byte (`id_byte`), the clock (`mhz`: 60, 66, 80) and the second 53C94 with its DMA channel (`has_scsi2`, the 8100 only). Everything else is one board: the 8 MB at 0, eight socket windows, the HMC's register, AMIC, Curio's 53C94, the AWACS, and the on-board video with its frame buffer in main memory and Ariel. That video is the one all three boards have, and the 6100's only one; the 7100's and 8100's VRAM cards (HPV, AV) and NuBus are not modelled.

**What the 6100 needs.**
- The ID byte `0x11` (ROM), with `tests.rs`'s ID test.
- Its SIMM windows (ROM: `0x08000000`-`0x17FFFFFF` is where the sizing looks). General knowledge: 8 MB soldered and two 72-pin sockets filled as a pair, 72 MB at most with Apple's SIMMs. How the windows divide, and whether the HMC maps them or the ROM only expects them there, needs a trace of the sizing like the fourth session's; then `SOCKET_BASE`, `SOCKET_STRIDE`, `SOCKETS`, `socket_sizes` and `ram_index` become per model, and the processor's direct view of RAM (`Bus::ram`) with them.
- Nothing new for SCSI (one bus, as the 7100), video (on-board only; general knowledge: the same modes and sense lines on its HDI-45 connector), sound, Cuda or the SCC. Its one PDS slot stays empty like the others' slots.
- General knowledge, for the names and presets: 60 MHz (6100/60) and 66 MHz (6100/66), no L2 cache as shipped, a CD-ROM drive at ID 3.

**In the desktop app** a `pm6100` needs an entry in: `pdm.rs` (`model_for`, and `RAM_MB` per model), `config.rs` (`MODELS`, `is_pdm` and the two matches on the PDM ids), `presets.rs` (a `pmac-6100-60` beside the other two), `validate.rs` (`Limits`, the RAM sizes, the External-SCSI warning the 7100 has), `defaults.rs` (the drives text, the PRAM file, the default profile and its ROM check), `compat.rs`, `builder.rs`, `ui.rs` (the two model lists), the Drives and Media pages (nothing new: they single out `pm8100`), `configs/` (a default profile and a preset profile) and `configs/README.md`; the wiki's Supported-Machines, ROMs, Tested-Software and Command-Line pages say the 6100 cannot be chosen.

**Tests** that would get a 6100: `ppc-pdm`'s ID test and the socket tests; `rom_start` (the chime and "?" disk, System 7.5.3 to the Finder, the two-start PRAM pairs from the disk and the CD); `mac-desktop`'s `pdm::tests`, `pdm_tests` (the builder's disks, the default profile to the Finder), the model lists in `config/tests.rs`, `validate/tests.rs`, `defaults.rs` and `rom_db.rs`; a `configs/matrix/matrix-*.toml` row in docs/test-matrix.md.

**Risks.**
- The SIMM windows are the unknown. If they resist, the machine has 8 MB: enough for System 7.5.3 as shipped on the start-up volume, too little to be worth offering.
- `BoxFlag` is 55 on both the 7100 and the 6100 experiment (previous section): the guest cannot tell them apart, and neither value is the product table's. Software that asks `'mach'` sees a wrong machine on all three already.
- Bit 29 of `UnivROMFlags` may switch on a path the 7100 never takes; System 7.5.3 reached the Finder with it, nothing else was run.
- System 7.1.2, the 6100's own, is still not at hand; the floppy and Ethernet are missing as on the other two.

**Recommendation: do it, the ID first.** It is the smallest machine left to add, and the board as modelled is closer to the 6100 than to the other two. In order:
1. The ID byte `0x11` with its test and a `rom_start` run to the "?" disk and the Finder in 8 MB: an hour, and it turns a model that hangs into one that starts.
2. The trace of the RAM sizing and the 6100's sockets in `ppc-pdm`, with their tests and a state check: the one piece of real work, half a session if the windows are plain.
3. Why `BoxFlag` is 55: before or with the app entry, because it decides whether the guest knows it is a 6100; of unknown size, and it concerns the 7100 and 8100 as well.
4. The app's `pm6100` (the files above), profiles, the matrix row and the wiki: half a session, mostly lists and tests.

**Not verified:** the 6100's ID on a real board or in other emulators' sources (the ROM's table is the evidence); the SIMM windows' layout; the 6100/66's ROM and `9B7A3AAD`'s fourth machine; every statement marked general knowledge; anything but System 7.5.3 from the disk on the experiment.

## 2026-12-23: installing System 7.5.3 from the CD

The first installs tried on this board, on the 7100 and then the 8100 (each 40 MB: 32 MB of SIMMs, blank PRAM): the machine started from the System 7.5 Version 7.5.3 CD (`System753.iso`) in a CD-ROM drive at ID 3, with a blank 160 MB disk from `mac_core::hda::blank_hda` (Apple's driver from `disks/apple_scsi_driver.bin`) at ID 0 of the same bus: Curio's on the 7100, the internal Fast SCSI bus on the 8100 (Curio's empty). Driven through `Pdm`'s pointer and keys with the screen read from the frame buffer, by a throwaway runner that kept the machine's state and the disk between steps. The same script, click for click, served both machines and the 8500 (docs/power-mac-8500.md).

**What was done and seen,** the same on both:
1. The CD starts to the Finder (1.95 billion instructions on the 7100, 0.9 on the 8100) with its window open and the blank disk on the desktop as "Untitled". (On the 8500 the same disk did not mount until its driver partition's map entry was marked; here it mounts unmarked. What mounts it here was not traced.)
2. The folder System Software Installers, then Install System Software (a double-click each): Installer 4.0.3 (`'vers'` 1 of `System Software:Installer` on the CD) with the script `Install System Software` 7.5.3. "Welcome to System 7.5, Version 7.5.3": Continue (Return).
3. The Installer's window: Easy Install, Destination Disk "Untitled". Install (Return). No "-127" (docs/storage-and-hfs.md): the blank disk's B-trees are as the Mac makes them.
4. "Preparing to install...", then the progress window ("Reading from: System 7.5.3 Install", "Installing onto the disk "Untitled""), which reads for the first 12 to 16 billion instructions before the first block is written. No other dialog, no error; `DSErrCode` 0 throughout.
5. "Installation was successful. If you are finished, click Quit to leave the Installer. If you wish to do additional installations, click Continue.": Quit (Return), back to the Finder; no restart is asked for.
6. Special > Shut Down: "It is now safe to switch off your Macintosh" (`DSErrCode` 42; the headless model has no power to cut).

| | 7100 | 8100 |
|---|---|---|
| Install pressed at | 4.8 billion instructions | 4.4 billion |
| Last block written by | 27.9 billion (it was still writing at 24.6) | 28.4 billion (still writing at 24.4) |
| From Install to done | 20 to 23 billion: 5 to 6 minutes of machine time at 66 instructions a microsecond | 20 to 24 billion: 4 to 5 minutes at 80 |
| Blocks written to the disk | 72,344 (35.3 MB) | 72,366 |
| Blocks read on the bus | about 77,600 from Install on | about 89,000 from the reset on (the start-up from the CD included) |

The two figures for the end are checkpoints 3,000 frames apart; the moment between them was not found. The 8500's Easy Install writes more (89,125 blocks): the Installer picks the parts by machine.

**The installed disk starts the machine.** Without the CD (the drive empty), the disk at ID 0 and the PRAM the install session left:

| | 7100 | 8100 |
|---|---|---|
| First start | the Finder after 0.95 billion instructions; the desktop with "Untitled", the clock in the menu bar; `DSErrCode` 0; then Special > Shut Down to the switch-off message | the Finder after 1.15 billion; the same desktop on the screen; Shut Down to the switch-off message (`DSErrCode` was read only after it: 42) |
| Second start, with the PRAM and the disk as the first left them | the Finder after 0.95 billion; the same desktop; `DSErrCode` 0 | the Finder after 1.10 billion; the same desktop; `DSErrCode` 0 |

No Control Strip and no Energy Saver message here (the 8500 gets both). A second start of the 7100 made without shutting the first down showed "This computer may not have been shut down properly the last time it was used" over the desktop, with the Finder current and `DSErrCode` 0, as it should.

**No test kept.** The install alone is 20 to 24 billion instructions after 4 to 5 billion to get there, and this board runs at about 25 million instructions a second in the runner and about 40 in a release test (`the_rom_chimes_and_shows_the_question_disk`: 38 s), against about 220 on the 8500: 10 to 20 minutes a machine, where the 8500's whole install test takes two and a half. Why the 601's board is five to nine times slower than the 604's was not looked into (the two machines' `run` loops have the same shape, 256 instructions and then the devices); it is the one thing the installs showed that is worth a session. *(2026-12-26: found and fixed, last section: the JIT never saw the ROM's lower address.)* The procedure above is the record; `ppc-tnt`'s `tests/install.rs` is the script to copy once the speed allows it.

**Nothing was changed in the emulator** for these installs: no hang, no system error, no device the Installer missed.

**The 6100, the same day** (after its ID and SIMM bank were right; 40 MB: a 32 MB bank; blank PRAM; the CD at ID 3 and the blank disk at ID 0 of Curio's bus): the same script in one run of a throwaway test, 1,099 s in a release build, with the same windows and dialogs and `DSErrCode` 0 throughout. The Finder from the CD after 2 to 3.2 billion instructions (the check is every 250 million, and 20 seconds follow), the disk mounted; the Installer in front by 3.8 billion; Install pressed at 5.0 billion; no block written until after 20 billion, the last by 26.6 billion; 72,415 blocks written and 80,367 read from Install on; "Installation was successful", Quit, Shut Down to the switch-off message (`DSErrCode` 42). The disk holds System 7.5.3 (`mac_core::sysver::boot_system`) and started the 6100 twice without the CD, each time with the PRAM the start before left: the Finder (2.2 billion instructions with the 20 seconds), the desktop with "Untitled" and the clock, `DSErrCode` 0, then Shut Down. Nothing was changed for it either, and no test was kept, for the same reason.

**Not verified:** Custom Install and the CD's other installers (OpenDoc, PowerTalk, QuickDraw GX); the 7100 with the disk on another ID or the 8100 with the disk on Curio's bus; less RAM than 40 MB; the exact instruction at which each install ended; whether Shut Down reaches Cuda's power-off on this board (the switch-off message was seen; `Cuda::power_off` was not read); what the installed System does beyond its first 20 seconds at the Finder (no application was opened); the same install in the desktop app's window; the 7.5.5 update on top; why an unmarked disk mounts beside the CD here and not on the 8500.

## 2026-12-23: the Power Macintosh 6100/60, and which machine the Mac OS takes each for

The four steps of the feasibility check above, in its order.

**1. The ID.** `Model::Pm6100` reads `A55A 3011` (`Model::id_byte`, `0x11`). With that alone the 6100 plays the chime and starts System 7.5.3 to the Finder in the board's 8 MB.

**2. The SIMMs.** On the `3011` entry the ROM does not look at the eight windows from `0x01000000`. It writes "David" in the last 8 bytes of each 2 MB step from `0x17FFFFF8` down to `0x081FFFF8`, one run of 128 steps with no gaps (the 7100 probes 16 steps in each of eight windows, 64 MB apart), and at the RAM test just after it holds `0x08000000` and `0x10000000` in `r24` and `r25`: one bank, from 128 MB, of at most 256 MB. The HMC's register is left at `0x604C0F3FC` on this entry (`0x605C0F3FC` on the 7100: bit 20), which nothing acts on. The model follows the ROM: `Model::sockets` gives each model its `SocketLayout` (base, stride, the most a window holds, the number of windows), `socket_sizes(model, simm_mb)` fills them, and `SocketLayout::ram_index` maps a physical address. The 6100's two sockets take a pair of equal SIMMs and are the one bank (general knowledge; the ROM's single window agrees), so its SIMM memory is one power of two, to 256 MB. `ram` keeps the physical layout for the board's RAM and the first bank, as before, so on the 6100 it has 120 MB of nothing between them and the processor's direct view (`Bus::ram`) covers all of it. **States** therefore keep `ram` as its length and the 64 KB pages that are not all zero (`sparse_ram`), and are `PDM601C`; `PDM601B` states no longer load. A 6100 state with 16 MB of SIMMs and nothing written is under 1 MB.

With 0, 2, 8, 16, 32, 64, 128 and 256 MB of SIMMs the 6100 starts System 7.5.3 from `Startup 7.5.3.hfv` at ID 0 to the Finder (the runner, `MODEL=6100 SIMM_MB=n`), and has all of it: `BufPtr` (`$10C`) is `0x00707E00`, `0x00906E00`, `0x00F05E00`, `0x016F3E00`, `0x026CFE00`, `0x04687E00`, `0x085F7E00` and `0x104D7E00`. The 7100 and 8100 are unchanged (their tests, below).

**3. `BoxFlag`.** The ROM's 68k start-up stores `BoxFlag` (`$CB3`) at `$40800194` from `d7` after calling `$4080133A`. For decoder kind `$0F` (these three boards) that routine reads the ID register again, takes its low two bits (1, 2, 3), reads the processor's clock in Hz from `+4` of the block that `$5FFFEFD8` points to (the nanokernel's hardware information, `$5FFFEF80` here), and picks a byte from a table at `$4080139C`, four to an ID, by where the clock falls among 60, 73 and 100 MHz (the limits at `$4080138C`; the first, 10 MHz, only makes a clock under it read the byte before the row):

| ID | up to 60 MHz | up to 73 MHz | up to 100 MHz | above |
|---|---|---|---|---|
| `3011` (6100) | 69 | 94 | 95 | 55 |
| `3012` (7100) | 105 | 106 | 107 | 55 |
| `3013` (8100) | 55 | 58 | 59 | 60 |

Gestalt `'mach'` is 6 more: 75, 112 and 65 are the 6100/60, the 7100/66 and the 8100/80 (general knowledge). So the product table's kind (`+$12`: 69, 106, 58) is only the start, and the 55 and 60 seen before were the "above 100 MHz" column: the clock was wrong.

**The clock** is measured by the ROM's PowerPC start-up at `$4030366C`: it clears the decrementer, runs 1,024 turns of a loop of eight `addi` and a `bdnz`, reads the decrementer, and divides `0x3BC40000 << 13` (1,002,700,800 x 8,192) by what it lost; the answer is rounded to a list of clocks at `$40303708` when within a thousandth of one, and goes to `r28` and from there to the nanokernel. The constant only makes sense if the decrementer counts nanoseconds and a turn of the loop takes eight cycles (the 601 folds the branch): 1,024 x 8 cycles x 10^9 / 8,192 = 10^9. **The 601's decrementer therefore counts as its RTCL does**, 128 for each tick of the 7.8125 MHz clock with no low seven bits; ours took 1 a tick, the division overflowed 32 bits, and `'pclk'` was whatever was left (`0x73C1053F`, `0xA9000000`, `0x1398996E`: the "implausible clock Gestalts" of the TV section). `ppc_core::DEC_STEP_601` (docs/ppc-core.md, "The 601"): `tick_time`, the JIT's accounting and `mtspr` follow it; the 750, 7400 and 604 are as they were.

With that alone the three would measure 48.7, 55.7 and 69.6 MHz (worked out from the loop and the dividers, not run): the right order of size, but the 7100 and 8100 each one column to the left (kinds 105 and 58). Two things make the measurement low: an instruction a cycle runs the loop's nine instructions in nine cycles where the 601 takes eight, and the real-time clock's divider was `mhz / 7.8125` rounded down (7, 8, 10 for 7.68, 8.448, 10.24), so the clock ran up to 10% fast. Rounded up (`Model::rtc_div`: 8, 9, 11) the clock runs 4 to 7% slow and the three measure **55.7, 62.7 and 76.6 MHz** (`0x03514346`, `0x03BC4000` after the ROM's rounding, `0x04907F15`), each in its own column: **`BoxFlag` 69, 106 and 59** at the Finder. *(2026-12-26: superseded, the clocks are exact now; last section.)* The exact clocks (60, 66, 80) would need a fractional divider and the branch's cycle, which were not done: `'pclk'` reads those three values, and the real-time clock is slow by that much against the VIA and Cuda, which the Mac OS keeps time by.

The bus clock (`+8` of the same block) is still 0: the routine after (`$40303764`) was not looked into. *(2026-12-26: it was; next section.)*

**4. The desktop app.** `pm6100` ("Power Macintosh 6100/60"): `pdm::model_for`, `pdm::RAM_MB_6100` and `validate::PM6100_RAM_KB` (8, 16, 24, 40, 72 MB: the board alone, or a pair of 4, 8, 16 or 32 MB SIMMs, the most Apple sold; the model itself takes 264), `config::MODELS` and `is_pdm`, the default profile `configs/pm6100.toml` (40 MB, the System 7.5.3 volume at ID 0, `pram-pm6100.bin`), the preset `pmac-6100-60` (no L2 cache), `compat` (System 7.1.2 to Mac OS 9.1), the CPU page's RAM list. Everything else is the 7100's: one bus, the CD-ROM drive at ID 3, External only warns, the 13-inch display, no floppy.

**Tests.**
- `ppc-core`: `the_601s_decrementer_counts_nanoseconds` (the interpreter and compiled code; the 750 still counts ticks).
- `ppc-pdm` (22 without files): the ID test reads `0x11`; `the_6100s_pair_of_simms_is_one_bank`, `the_6100s_bank_answers_at_128_mb` (the window, what answers nothing, the direct view, a state under 1 MB and back); the socket test runs for the 7100 and the 8100.
- `rom_start` (7, release): the chime and "?" disk on the 6100 as well; `system_7_5_3_starts_to_the_finder` on all three with `BoxFlag` and the measured clock's range for each; `the_6100_starts_twice_in_its_8_mb` (no SIMMs, the PRAM and the disk carried over, `BufPtr` under 8 MB, no system error); `the_6100_finds_its_simms` (16 and 64 MB of SIMMs, a state saved and loaded on the way, `BufPtr` within 2 MB of the top); the two-start PRAM pairs are six (the 6100 from the disk and the CD).
- `mac-desktop`: `pdm::tests` (the model, 8 and 72 MB, every offered size fits the sockets), `pdm_tests` (the 6100 builds with its disks on Curio's bus, refuses 32 and 128 MB, takes 8 and 72; its default profile starts System 7.5.3 to the Finder with F5 and F9), and the model lists in `config/tests.rs`, `validate/tests.rs` (the sizes offered), `presets.rs`, `defaults.rs`, `compat.rs`, `ui.rs` and `mac-core`'s `rom_db`.

**Not verified:** the 6100's ID and its bank's address on a real board or in other emulators' sources (the ROM's table and probes are the evidence); that a real 6100's HMC puts the pair at `0x08000000` (the ROM expects it there); two unequal SIMMs; sizes that are not a power of two; the 601's decrementer against the processor's manual (the ROM's constant is the evidence), and whether a write keeps the low seven bits; what else reads the decrementer (the start-up takes no decrementer interrupt before or after); the exact clocks, `'bclk'` and the bus clock (*2026-12-26: next section*); software that asks `'mach'`; the 94, 95, 105, 107, 58 and 60 kinds' machines; installing System 7.5.3 from the CD on the 6100; the 6100 in the app's window by hand; System 7.1.2; bit 29 of the 6100's `UnivROMFlags`; the 6100/66's ROM.

## 2026-12-26: the processor and bus clocks

**What the ROM measures now** (read from the nanokernel's block at `$5FFFEF80`, `+4` and `+8`, at the Finder in each case):

| | Processor | was | Bus | was | `BoxFlag` | Gestalt `'mach'` |
|---|---|---|---|---|---|---|
| 6100/60 | 60,000,000 Hz | 55.7 MHz | 30,000,000 Hz | 0 | 69 | 75 |
| 7100/66 | 66,000,000 Hz | 62.7 MHz | 33,000,000 Hz | 0 | 106 | 112 |
| 8100/80 | 80,000,000 Hz | 76.6 MHz | 40,000,000 Hz | 0 | 59 | 65 |

(`'mach'` was worked out here as `BoxFlag` plus 6; a program in the Mac has asked for it since and got the same, last section.)

**The time base.** Two things were missing: a divider that is not a whole number, and the 601's folded branch. The ROM's loop ("The clock", previous section) has nine instructions a turn and takes the 601 eight cycles; the constant allows 8,214 cycles for its 9,218 instructions. So the model runs more instructions a second than the clock has cycles, and the real-time clock ticks against that rate:
- `Model::instructions_per_second` is the clock times 4,609 / 4,107 (`CYCLE` / `INSTRUCTION`, the loop's own ratio): 67.3, 74.1 and 89.8 million.
- `Model::time_base` gives the processor `tb_div` and `ppc_core::Cpu::tb_step` (docs/ppc-core.md, "The 601"): the phase grows by `tb_step` an instruction and the real-time clock ticks once each `tb_div`, the remainder carried over. The decrementer still steps by 128 ns.
- The ROM rounds what it finds to a list of clocks when within 1/1024 of one, so the last digits are the list's. The first ratio tried, 9 to 8, measured 0.3% high: past the 60 MHz limit of the `BoxFlag` table, which made the 6100 a kind 94.
- The VIA, Cuda and the video count from the same rate, so the real-time clock no longer runs 4 to 7% slow against them.

The price: 12% more instructions make up an emulated second, so the boards run that much slower on the host. *(2026-12-26: they run compiled now and keep full speed, last section.)*

**The bus clock** (`$40303764`). The ROM times 4,096 reads of address 0 through a memory-forced I/O segment (`0x87F00000`), which the cache does not serve, twice: with the HMC's bit 8 clear and with it set. The difference, against a loop of `add`s, is one bus clock a read: the ratio of the processor's clock to the bus's comes out, 2 here, and the clock divided by it goes to `+8`. The model took no time for either, found no difference, and the ROM left 0. Now an uncached read of RAM costs one bus clock (two processor cycles, `BUS_RATIO`) more while bit 8 (`HMC_FAST_READ`) is clear; `PdmBus` counts such reads and `Cpu::stall` moves the clocks on without instructions. Nothing else about the bus is timed.

`$403038C0` uses the bus clock to choose the HMC's setting, so the register the ROM leaves is another: `0x605C8F3FC` on the 6100, `0x605C9F3FC` on the 7100, `0x205CBF2A4` on the 8100. The model acts on bits 8 and 33 of it.

**States.** Their layout is unchanged and the magic is still `PDM601C`: the divider and step come from the model when a state loads (`load_state`), so an older state also goes on at the right rate.

**Tests.** `ppc-core`: `the_time_base_can_tick_at_a_fraction_of_an_instruction`, and the random-block comparison with fractional steps. `ppc-pdm`: `the_clocks_agree_on_every_model`, `uncached_reads_wait_a_bus_clock_with_the_hmcs_slower_timing`. `rom_start`: `system_7_5_3_starts_to_the_finder` asks for the exact two clocks and `BoxFlag` on each model.

**Not verified:** the 2 to 1 ratio on a real board (general knowledge of these models; the ROM accepts what it measures); what Apple calls the HMC's bits (the meaning of bit 8 is read from the ROM's two timings); the 601's real instruction timing outside the ROM's loop; ~~Gestalt `'pclk'` and `'bclk'` read back in the Mac~~ (they are, last section); the 6100/66, 7100/80 and 8100/100 and 110, which are not modelled.

## 2026-12-26: half a pointer in motion

**Seen** on the 6100 in the app's window: the pointer whole at rest, pieces of it missing while it moved.

**Where.** In the guest's frame buffer, not in the app: `PdmMachine` reports every picture as wholly changed and the renderer gets a finished copy, and the app hands mouse counts to ADB between frames, never within one. System 7.5.3 draws its pointer in software on this board. After the vertical blank's slot interrupt it erases a pointer that has moved and draws it in the new place; the rest of the frame it is whole. Snapshots of 24 moving frames at each phase after the blank (broken ones, steps of 0.05% of a frame):

| | Broken from | to | at the worst |
|---|---|---|---|
| 6100 | 0.55% | 0.75% | 24 of 24 |
| 7100 | 0.50% | 0.65% | 24 of 24 |
| 8100 | 0.40% | 0.55% | 24 of 24 |

A display does not show this: its beam is in the blank then.

**Why the app hit it.** `step_frame` ran a fixed number of instructions and the picture was read where that ended, with nothing tying it to the blank. Until the exact clocks (previous section) the 6100's and 7100's count was exactly a frame, so every step ended at the blank, before the redraw. The new rate broke that twice: the start-up's slow reads put the end 1.2 to 1.6% of a frame past the blank, and the count, rounded down, loses a part of an instruction each frame, so the end creeps back towards it (0.03% of a frame in 1,000 frames on the 6100 and 7100). By those figures a 6100 reaches the redraw some 27,000 frames after the Finder starts, stays in it for some 6,600 (two minutes or more), and is clean again.

**The fix.** `step_frame` runs to the vertical blank itself (`PdmBus::frames` counts it) and stops before the processor takes its interrupt: the picture is the one the display has just finished, on every frame. A frame is still a sixtieth of a second on average.

**Tests.** `a_frame_ends_at_the_vertical_blank` (no files); `rom_start`'s `system_7_5_3_starts_to_the_finder` moves the pointer on all three models, beginning inside the redraw, and wants it whole in 60 frames. Both fail with the old `step_frame`.

**Not verified:** other systems than 7.5.3 (the user saw the pointer move whole on the 6100 in the app's window, 2026-12-26); whether another machine's step can end in its Mac's redraw (not looked at).

## 2026-12-26: half speed in the app; the ROM's second address

**Seen** on the 6100 in the app: 26 to 31 frames a second (43% of full speed) with a host processor at 97%, at an idle Finder.

**Why.** The JIT's counters at the Finder: 99.86% of the instructions were `step: not-cached`. The ROM answers at `0x40000000` and at `0xFFC00000`, and only the second, where the processor starts, was declared as code memory (`Cpu::set_code_memory`). The nanokernel maps the first: the 68k emulator runs at logical `0x680xxxxx`, physical `0x403xxxxx`, all but a thousandth of the time. The instruction cache did not know that memory, so each fetch went over the bus and nothing was compiled. This was so since the first PDM session, and is why these boards ran at 25 to 40 million instructions a second against the 8500's 220 ("Installing System 7.5.3 from the CD"); the exact clocks made it 12% worse.

**The fix.** `Cpu::set_code_mirror` gives the declared read-only memory a second physical address, whose pages share the cache; `declare_code` in `ppc-pdm` declares both.

| At the idle Finder, 40 MB, release, headless | before | after |
|---|---|---|
| 6100 | 28 frames a second, 32 million instructions | 393 to 407, 440 to 455 |
| 7100 | not measured | 356, 438 |
| 8100 | not measured | 291, 434 |
| 6100, reset to the Finder | 52 s | 4 s |

**Is it the same machine?** The compiled and the interpreted machine were run side by side on all three models, 2,600 frames from the reset and 900 more at the Finder with the mouse moving and clicking: processor, clocks, RAM and devices the same in every comparison (the whole saved state every 20 frames, the registers and clocks every frame; over 13 billion instructions in all). The one field that may differ in a state is the interpreter's own `next_pc`, which it sets before use.

**Tests.** `the_rom_runs_compiled_from_both_its_addresses`; `rom_start`'s `system_7_5_3_starts_to_the_finder` wants under a fiftieth of the instructions interpreted on each model.

**In the app's window** (release, `pm6100` with 40 MB, the same day): 59 to 61 frames a second, 99 to 101% speed, the status bar's CPU at 15 to 19%, from the grey desktop to an idle Finder.

**Not verified:** heavier software than the Finder; the 7100 and the 8100 in the window.

## 2026-12-26: a program asks Gestalt

The values of `'mach'` above were `BoxFlag` plus 6. Now a program in the Mac has asked: a 68k application of 13 instruction words on a second disk ("Questions", SCSI ID 1), opened from the Finder under System 7.5.3 with the keyboard (Q and Command-O for the disk, A and Command-O for the application), calls `_Gestalt` for each selector and keeps the error and the response in its own code segment, where the test reads them. Every call returned no error:

| Selector | 6100/60 | 7100/66 | 8100/80 |
|---|---|---|---|
| `'mach'` | 75 | 112 | 65 |
| `'sysv'` | `0x0753` | `0x0753` | `0x0753` |
| `'cput'` | `0x0101` (the 601) | `0x0101` | `0x0101` |
| `'pclk'` | 60,000,000 | 66,000,000 | 80,000,000 |
| `'bclk'` | 30,000,000 | 33,000,000 | 40,000,000 |
| `'tv  '` | `0x3B` | `0x3B` | `0x3B` |

The clocks are those the ROM measured, and `'tv  '` is what the Gestalt table gave on 2026-12-23.

**Tests.** `ppc-pdm` `--test gestalt` (`a_program_asks_gestalt_which_machine_it_is_on`; release; the ROM, the driver and the 7.5.3 volume): all but `'tv  '`, on the three models. It also covers the keyboard and a second disk under the Finder. `rom_start`'s alert sound is played on all three models now, not the 7100 alone; `mac-desktop`'s `pdm_tests` checks on each that the chime reaches the app and that its keys, pointer and button reach the Mac OS (`KeyMap`, `Mouse`, `MBState`).

**Not verified:** a PowerPC program's call; other systems than 7.5.3.

## 2026-12-26: later systems from CD, states with their disks, the start-up choice

**Mac OS 8.0, 8.5 and 9.0.4 start from their CDs** to the Finder on the 6100, 7100 and 8100, at the second start. At the first, with a blank PRAM (24-bit addressing), the System turns 32-bit addressing on (PRAM `$8A`, bit `$20`), ejects the disc itself (`1E` allow removal, `1B 00 00 00 02 00`) and restarts; the ROM then shows the "?" disk. A second start with the disc and that PRAM reaches the Finder. The Quadra 700 does the same with the Mac OS 8.0 CD (docs/quadra-700.md).

That restart used to hang. It is a jump into the ROM without a reset of Cuda, which was about to present a packet of its own: the Mac dropped TIP and went on sending while Cuda waited for it to back off. A Mac that insists after a collision now takes the exchange over (`cuda.rs`), and a byte just written counts as a collision. Test: `a_mac_that_ignores_a_collision_sends_its_packet_all_the_same`.

**States carry the disks.** F9 brought back RAM but left the SCSI disks as they had become, and the Finder then reported error -127. The targets of both buses are in the state now, format `PDM601D`; `PDM601C` states are refused by their header. Test: `a_state_brings_back_the_disks_as_they_were`; through the app, `states_on_the_6100`, `_7100` and `_8100`.

**Data reads from ROM are compiled inline** (docs/ppc-core.md, last section): the 68k emulator reads the Toolbox's code as data. At the idle Finder, eight machines at once: 199 to 250 frames a second on the 6100, 186 to 237 on the 7100, 155 to 197 on the 8100.

**The start-up disk.** The app's `startup_scsi_id` did nothing at a first start: it was written into the PRAM before power-on, and the ROM wipes a PRAM that is not signed (`NuMc` at `$0C`). It is now given to Cuda (`Cuda::startup_record`), which puts it at `$78` when the ROM first reads it signed. What the ROM takes there, tried with a System at IDs 0 and 1 and a CD at 3:

| Record at `$78` | Starts from |
|---|---|
| `ID<<3, 01, 00, 00` | that ID (the 8100: on its internal bus) |
| `ID<<3, 01, 00, 01` | that ID on the 8100's second bus |
| `FF FF FF DF - ID` (the 68k Macs') | that ID, about 19 seconds later on the 6100 and 7100 |
| zeros (the ROM's own default) | ID 0 |

The CD-ROM drive's ID works like a disk's. The 8500 takes the same records from its NVRAM (docs/power-mac-8500.md). Tests: `mac-desktop` `scsi_cd_start_tests`.

**The runner** (`examples/pdm`) takes `CDROM=` (a disc at ID 3) and `CUDA=1` (prints Cuda's last packets and trace).

**Not verified:** what the Startup Disk control panel writes on these machines (the record is the Beige G3's form, found to work); Mac OS 8.0 to 9.0.4 installed on a disk; the restart on a real board.

## 2026-12-27: states that do not load say why

A state from before `PDM601D` was refused with "not a save state of this emulator". `mac_core::state::strip_magic` took the first seven bytes for the machine's name, and here the seventh is the format's letter. It now knows each machine's name with its length, and says "saved by another version of the emulator (state format 12, this version reads format 13)". The 8500's states had the same fault.

One ROM serves the 6100, 7100 and 8100, and a state of one loaded into another turned the running Mac into that model, behind the configuration's back. `Pdm::load_state` now refuses it, naming both models. Tests: `a_state_round_trips_and_needs_the_same_rom`; `mac-desktop` `quick_load_explains_a_state_it_cannot_load` (F9 on all three, with the message and the Mac as it was).
