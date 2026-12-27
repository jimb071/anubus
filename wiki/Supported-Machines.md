# Supported Machines

Anubus emulates thirty-one Macintosh models, from the 1984 Macintosh 128K to the Power Macintosh G4. This page lists every model the app offers: the model id used in profiles, the processor, the ROM it needs, the memory sizes offered, the screen, the drives, sound and networking, which systems are known to start, and the known limitations. The machines are grouped by family, as the **CPU** list on the Quickstart page groups them.

"Known to start" lists the systems that have actually been booted on the model. The "accepted" range is what the app lets you boot (it reads the System version on the start-up disk and refuses one outside the range); systems inside the range that are not listed as known have not yet been tested.

## Summary

| Model (profile `model =`) | Processor | ROM checksum | RAM offered | Known to start |
|---|---|---|---|---|
| Macintosh 128K (`mac128k`) | 68000 | `28BA61CE` (or `28BA4E50`) | 128 KB | System 1.1 |
| Macintosh 512K (`mac512k`) | 68000 | `28BA61CE` (or `28BA4E50`) | 512 KB | System 1.1 |
| Macintosh Plus (`macplus`) | 68000 | `4D1F8172` v3 (or v1 `4D1EEEE1`, v2 `4D1EEAE1`) | 1, 2, 2.5, 4 MB | System 6.0.3, 7.0.1 |
| Macintosh SE (`se`) | 68000 | `B2E362A8` | 1, 2, 4 MB | System 6.0.3 |
| Macintosh SE FDHD (`sefdhd`) | 68000 | `B306E171` | 1, 2, 2.5, 4 MB | System 6.0.3, 6.0.8 |
| Macintosh Classic (`classic`) | 68000 | `A49F9914` | 1, 2, 4 MB | System 6.0.3, 6.0.8, 7.0.1 |
| Macintosh SE/30 (`se30`) | 68030 | `97221136` | 1 to 128 MB | System 6.0.3, 6.0.8, 7.0.1 |
| Macintosh IIx (`iix`) | 68030 | `97221136` | 1 to 128 MB | System 7.0.1 |
| Macintosh IIcx (`iicx`) | 68030 | `97221136` | 1 to 128 MB | System 6.0.8, 7.0.1 |
| Macintosh IIci (`iici`) | 68030 | `368CADFE` | 1 to 64 MB | System 7.0.1, 7.5.3 |
| Macintosh IIsi (`iisi`) | 68030 | `36B7FB6C` | 2 to 64 MB | System 7.0.1, 7.5.3 |
| Macintosh Classic II (`classicii`) | 68030 | `3193670E` | 2, 4, 6, 10 MB | System 7.0.1 |
| Macintosh LC II (`lcii`) | 68030 | `35C28F5F` | 4, 6, 8, 12 MB | System 7.0.1, 7.5.3 |
| Macintosh LC III (`lciii`) | 68030 | `ECBBC41C` | 4 to 36 MB | System 7.5.3 |
| Macintosh Quadra 700 (`quadra700`) | 68040 | `420DBFF3` | 4, 8, 16, 68 MB | System 7.0.1, 7.5.3, Mac OS 8.0, 8.1 |
| Macintosh Quadra 900 (`quadra900`) | 68040 | `420DBFF3` | 4 to 256 MB | System 7.0.1, 7.5.3, Mac OS 8.1 |
| Macintosh Quadra 950 (`quadra950`) | 68040 | `3DC27823` | 4 to 256 MB | System 7.0.1, 7.5.3 |
| Macintosh Quadra 650 (`quadra650`) | 68040 | `F1ACAD13` | 8 to 136 MB | System 7.5, 7.5.3, 7.6, Mac OS 8.1 |
| Macintosh Quadra 800 (`quadra800`) | 68040 | `F1ACAD13` (or `F1A6F343`) | 8 to 136 MB | System 7.5, 7.5.3, 7.6, Mac OS 8.1 |
| Macintosh Centris 650 (`centris650`) | 68040 | `F1ACAD13` (or `F1A6F343`) | 8 to 136 MB | System 7.5.3, Mac OS 8.1 |
| Macintosh Centris 610 (`centris610`) | 68LC040 | `F1ACAD13` (or `F1A6F343`) | 4 to 68 MB | System 7.5.3, Mac OS 8.1 |
| Macintosh Quadra 610 (`quadra610`) | 68040 | `F1ACAD13` | 4 to 68 MB | System 7.5.3, Mac OS 8.1 |
| Macintosh LC 580 / Performa 580CD (`lc580`) | 68LC040 | `06684214` | 4, 8, 16, 32 MB | System 7.5.1 (Performa CD), 7.5.3 |
| Power Macintosh 6100/60 (`pm6100`) | PowerPC 601 | `9FEB69B3` | 8 to 72 MB | System 7.5.3; Mac OS 8.0, 8.5, 9.0.4 (from CD) |
| Power Macintosh 7100/66 (`pm7100`) | PowerPC 601 | `9FEB69B3` | 16 to 128 MB | System 7.5.3; Mac OS 8.0, 8.5, 9.0.4 (from CD) |
| Power Macintosh 8100/80 (`pm8100`) | PowerPC 601 | `9FEB69B3` | 16 to 128 MB | System 7.5.3; Mac OS 8.0, 8.5, 9.0.4 (from CD) |
| Power Macintosh 8500/120 (`pm8500`) | PowerPC 604 | `96CD923D` (or `9630C68B`) | 16 MB to 1 GB | System 7.5.3; Mac OS 8.0, 8.5, 9.0.4 (from CD) |
| Power Macintosh G3 (Beige) (`g3beige`) | PowerPC 750 | `79D68D63` (or `78F57389`, `78FDB784`) | 32 to 256 MB | Mac OS 8.5, 8.6, 9.0.4, 9.2.2 |
| Power Macintosh G3 (Blue & White) (`g3bw`) | PowerPC 750 | Boot ROM 1.1f4, CRC32 `35C1363F` (from the firmware updater) | 64, 128, 256 MB | Mac OS 9.2.2, Mac OS X 10.2 |
| Power Macintosh G4 (PCI Graphics) (`g4yikes`) | PowerPC 7400 | The Blue & White G3's boot ROM 1.1f4 | 64, 128, 256 MB | Mac OS 9.2.2, Mac OS X 10.2 |
| Power Macintosh G4 (AGP Graphics) (`g4sawtooth`) | PowerPC 7400 | Boot ROM 4.2.8f1, CRC32 `EF98482C` (from the firmware updater) | 64 MB to 2 GB | Mac OS 9.2.2, Mac OS X 10.2 |

ROM sizes, CRC32s and where to put the files are on [ROMs](ROMs). The two New World boot ROMs are not dumps: they are built from Apple's firmware updaters ([Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates)).

A ROM's file name never matters: the app identifies ROMs by their contents and matches each one to every model it runs. One ROM file is enough for all the models sharing it (for example `97221136` for the SE/30, IIx and IIcx, or `F1ACAD13` for the five Quadra/Centris models on that board).

## Common to all models

- **Save states** (F5 / F9, or the Capture & States page) exist on every model. See [Save States](Save-States).
- **PRAM** (and NVRAM on the Power Macs) is kept per model in `pram/`.
- **The guest clock** follows the host's local time, including the time zone, at any emulation speed.
- **Copy and paste** of text with F6 (Mac to host) and F7 (host to Mac) is available on every model. It has been checked on the IIci and the G4; on the other models it has not yet been tested.
- **Serial ports** (modem and printer) can be joined to host TCP sockets or files; see [Networking and Serial](Networking-and-Serial). This has been tested at the device level, not yet with a terminal or modem program in a Mac.

---

## 68000 compact Macs

### Macintosh 128K and 512K

| | |
|---|---|
| Model ids | `mac128k` (128 KB), `mac512k` (512 KB) |
| Processor | 68000 |
| ROM | 64 KB, `28BA61CE` (or the `28BA4E50` revision) |
| Screen | Built-in 512x342, black and white |
| Floppy | Two 400K drives (internal and external) |
| Hard disk / CD | None: no SCSI port. A profile with a hard disk or CD is refused ("no SCSI port") |
| Keyboard, mouse | The original keyboard and mouse wired to the logic board (no ADB). The keyboard has no arrow keys, keypad, function keys or Control key, so those host keys do nothing. The mouse is accelerated by the ROM, as on the real machine |
| Known to start | System 1.1 (Finder 1.0, 1.1g); MacWrite and MacPaint run |

Floppies may be raw images, Disk Copy 4.2 images, or either inside MacBinary (`.image.bin`, the form many 1984 disks are kept in). A MacBinary or Disk Copy image is never written back.

### Macintosh Plus

| | |
|---|---|
| Model id | `macplus` |
| Processor | 68000 |
| ROM | 128 KB, `4D1F8172` (v3); v1 `4D1EEEE1` and v2 `4D1EEAE1` also run |
| RAM | 1, 2, 2.5 or 4 MB |
| Screen | Built-in 512x342, black and white |
| Floppy | Two 800K drives |
| SCSI | NCR 5380, IDs 0 to 6, plus a CD-ROM drive at ID 3 |
| Accepted systems | System 3.0 to 7.5.5 |
| Known to start | System 6.0.3 from a floppy, System 7.0.1 from SCSI |

Its default configuration starts `disks/System_7.0.1.hda` at SCSI ID 0.

### Macintosh SE

| | |
|---|---|
| Model id | `se` |
| ROM | 256 KB, `B2E362A8` |
| RAM | 1, 2 or 4 MB |
| Screen | Built-in 512x342, black and white |
| Floppy | Two 800K drives (no 1.44 MB disks) |
| SCSI | NCR 5380, IDs 0 to 6, CD-ROM drive at ID 3 |
| Keyboard, mouse | ADB |
| Accepted systems | System 6.0.3 to 7.5.5 |
| Known to start | System 6.0.3 from a floppy |

The base profile `se-6.0.3.toml` starts `disks/System_6.0.3.dsk`.

### Macintosh SE FDHD

| | |
|---|---|
| Model id | `sefdhd` |
| ROM | 256 KB, `B306E171` (it also runs the plain SE) |
| RAM | 1, 2, 2.5 or 4 MB |
| Floppy | Two SuperDrives (internal and external): 400K, 800K and 1.44 MB. The floppy controller (SWIM) is emulated at the register level |
| SCSI | NCR 5380, IDs 0 to 6 |
| Accepted systems | System 6.0.3 to 7.5.5 |
| Known to start | System 6.0.8 from its 1.44 MB disk, System 6.0.3 from 800K |

Its default configuration starts `disks/System_6.0.8.dsk` in the internal drive.

### Macintosh Classic

| | |
|---|---|
| Model id | `classic` |
| ROM | 256 KB, `A49F9914` |
| RAM | 1, 2 or 4 MB |
| Floppy | SuperDrive (800K and 1.44 MB) and an external drive |
| SCSI | NCR 5380, IDs 0 to 6, CD-ROM drive at ID 3 |
| Accepted systems | System 6.0.3 to 7.5.5 (Apple lists 6.0.7 as the minimum, but 6.0.3 starts) |
| Known to start | System 6.0.3, 6.0.8 (floppy), 7.0.1 (SCSI) |

The base profiles `classic-6.0.8.toml` and `classic-7.0.1.toml` start `disks/System_6.0.8.dsk` and `disks/System_7.0.1.hda`.

Known behaviour: a Classic started from the System 6.0.8 floppy asks for the start-up disk again when a second floppy is inserted. This is System 6.0.8 running out of system heap on that floppy (the File Manager takes the boot volume offline to make room), not an emulator fault; starting from a hard disk avoids it.

**Common to the compact Macs:** LocalTalk on the printer port (between Anubus instances on the same host), a virtual ImageWriter and LaserWriter ([Printing](Printing)), and a CD-ROM drive at SCSI ID 3 on the SCSI models. Changing a CD in a running SE or Classic needs Apple's CD-ROM software in the System Folder and has not yet been tested with a guest.

---

## 68030 Macs

### Macintosh SE/30, IIx and IIcx

These three share one ROM and one logic-board design.

| | SE/30 (`se30`) | IIx (`iix`) | IIcx (`iicx`) |
|---|---|---|---|
| Processor | 68030 with 68882 FPU | same | same |
| ROM | 256 KB, `97221136` | same | same |
| RAM | 1, 2, 4, 5, 8, 16, 32, 64 or 128 MB | same | same |
| Screen | Built-in 512x342, black and white | No built-in video: the Anubus Virtual Display card in NuBus slot `$9`, 640x480, 8-bit | same |
| NuBus slots | None | `$9` to `$E` | `$9` to `$B` |
| Floppy | Two drives: 400K, 800K, 1.44 MB | same | same |
| SCSI | NCR 5380, IDs 0 to 6 | same | same |
| Accepted systems | System 6.0.3 to 7.5.5 | 6.0.2 to 7.5.5 | 6.0.3 to 7.5.5 |

System 7.0.1 needs at least 2 MB, as on the real SE/30. Mac OS 7.6 refuses these machines (their ROM is not 32-bit clean). System 7.1 to 7.5.5 have not yet been tested on these boards.

### Macintosh IIci

| | |
|---|---|
| Model id | `iici` |
| Processor | 68030 at 25 MHz, 68882 FPU |
| ROM | 512 KB, `368CADFE` |
| RAM | 1, 4, 8, 16, 32 or 64 MB |
| Screen | On-board video, 640x480, up to 8-bit; or a NuBus display card |
| NuBus slots | `$C`, `$D`, `$E` |
| Floppy | Two drives: 400K, 800K, 1.44 MB |
| SCSI | NCR 5380, IDs 0 to 6, CD-ROM drive at ID 3 |
| Sound | The ASC, with the start-up chime |
| Accepted systems | System 6.0.4 to 7.6.1 |
| Known to start | System 7.0.1, 7.5.3 |

With a display card in a slot, the card is the main screen and the on-board video is off unless you keep it (then the Mac has two screens, the card in a second window). Depths other than 1-bit on the on-board video have only been checked by synthetic tests.

### Macintosh IIsi

| | |
|---|---|
| Model id | `iisi` |
| Processor | 68030 at 20 MHz, no FPU (the real one sat on a slot adapter card) |
| ROM | 512 KB, `36B7FB6C` |
| RAM | 2, 5, 8, 17 or 64 MB offered (any whole number of MB from 2 to 64 is accepted in a profile) |
| Screen | On-board video, 640x480, 8-bit |
| Slot | No cards |
| Floppy, SCSI | Two floppy drives (400K, 800K, 1.44 MB); NCR 5380 |
| Power | Soft power: Shut Down switches the machine off |
| Accepted systems | System 6.0.7 to 7.6.1 |
| Known to start | System 7.0.1, 7.5.3 |

### Macintosh Classic II

| | |
|---|---|
| Model id | `classicii` |
| Processor | 68030 at 16 MHz, no FPU |
| ROM | 512 KB, `3193670E` |
| RAM | 2, 4, 6 or 10 MB |
| Screen | Built-in 512x342, black and white |
| Floppy | SuperDrive (400K, 800K, 1.44 MB) and an external drive |
| SCSI | NCR 5380, IDs 0 to 6 |
| Power | Soft power |
| Accepted systems | System 7.0.1 to 7.6.1 |
| Known to start | System 7.0.1 |

### Macintosh LC II

| | |
|---|---|
| Model id | `lcii` |
| Processor | 68030 at 16 MHz, no FPU |
| ROM | 512 KB, `35C28F5F` |
| RAM | 4, 6, 8 or 12 MB (12 MB shows as 10 MB usable, as on the real machine) |
| Screen | Built-in video; the **Display** page's Monitor list: 12-inch 512x384 or 13-inch 640x480. Up to 256 colours (thousands at 512x384) |
| Accepted systems | System 7.0.1 to 7.6.1 |
| Known to start | System 7.0.1, 7.5.3 |

No soft power (Shut Down and Restart have not been checked on this model).

### Macintosh LC III

| | |
|---|---|
| Model id | `lciii` |
| Processor | 68030 at 25 MHz, no FPU |
| ROM | 1 MB, `ECBBC41C` |
| RAM | 4, 6, 8, 12, 20 or 36 MB |
| Screen | Built-in video; Monitor list: 12-inch 512x384, 13-inch 640x480, 15-inch Portrait 640x870 (black and white), 16-inch 832x624. Up to 256 colours (thousands at 640x480 only) |
| Floppy | SuperDrive (400K, 800K, 1.44 MB) |
| SCSI | NCR 5380, IDs 0 to 6 |
| Power | No soft power: Shut Down ends at "It is now safe to switch off your Macintosh." |
| Accepted systems | System 7.1 to 7.6.1 (System 7.0.1 says it does not work on this model) |
| Known to start | System 7.5.3 |

The default configuration starts `disks/Quadra_2047MB_ID1.hda`, a sparse System 7.5.3 disk used in place. A monitor change takes effect at the next start.

---

## 68040 Macs

### Macintosh Quadra 700

| | |
|---|---|
| Model id | `quadra700` |
| Processor | 68040 at 25 MHz (FPU and MMU built in). A processor-clock multiplier (1x, 2x, 4x) on the CPU page makes it faster |
| ROM | 1 MB, `420DBFF3` |
| RAM | 4, 8, 16 or 68 MB |
| Screen | On-board DAFB, 640x480, 2 MB of video RAM: 1 to 8-bit, 16 and 24-bit. Or a NuBus display card |
| NuBus slots | `$D`, `$E` |
| Floppy | Two drives: 400K, 800K, 1.44 MB |
| SCSI | NCR 53C96, IDs 0 to 6, CD-ROM drive at ID 3 |
| Sound | The Enhanced ASC. Its start-up chime is hardware-compressed and not reproduced: the app plays `sounds/quadra_chime.wav` instead if you provide one, otherwise the Mac starts silently |
| Ethernet | No (its SONIC chip is not emulated on this board) |
| Accepted systems | System 7.0.1 to Mac OS 8.1 |
| Known to start | System 7.0.1, 7.5.3 (24- and 32-bit addressing), Mac OS 8.0 from its install CD, Mac OS 8.1 from a volume prepared beforehand |

### Macintosh Quadra 900 and 950

| | Quadra 900 (`quadra900`) | Quadra 950 (`quadra950`) |
|---|---|---|
| Processor | 68040 at 25 MHz | 68040 at 33 MHz |
| ROM | 1 MB, `420DBFF3` (the Quadra 700's) | 1 MB, `3DC27823` (its own; any other is refused) |
| RAM | 4, 8, 16, 32, 64, 128 or 256 MB | same |
| Screen | On-board DAFB, 640x480, 1 to 24-bit | same |
| NuBus slots | `$A` to `$E` | same |
| Floppy | Two drives behind the SWIM I/O processor | same |
| SCSI | Two 53C96 buses; the disks go on the first, the second is empty | same |
| Power | Soft power (Egret): Shut Down switches the machine off | same |
| Accepted systems | System 7.0.1 to Mac OS 8.1 | same |
| Known to start | System 7.0.1, 7.5.3, Mac OS 8.1 | System 7.0.1, 7.5.3 |

The processor-clock multiplier is not offered on these two. A larger memory makes the ROM's start-up memory test longer (at 256 MB the Finder comes at about frame 4,000 against 460 at 16 MB).

### Macintosh Quadra 650, 800, 610 and Centris 610, 650 (one board)

These five share one logic-board design and one ROM, which reads a board ID to know which machine it is in.

| | Quadra 650 (`quadra650`) | Quadra 800 (`quadra800`) | Centris 650 (`centris650`) | Centris 610 (`centris610`) | Quadra 610 (`quadra610`) |
|---|---|---|---|---|---|
| Processor | 68040, 33 MHz | 68040, 33 MHz | 68040, 25 MHz | 68LC040 (no FPU), 20 MHz | 68040, 25 MHz |
| RAM | 8 to 136 MB (8 MB on the board and up to four SIMMs) | same | same | 4 to 68 MB (4 MB on the board and two SIMMs) | same as Centris 610 |
| NuBus slots | `$C`, `$D`, `$E` | same | same | `$E` (one slot, with an adapter) | same |

Common to all five:

| | |
|---|---|
| ROM | 1 MB, `F1ACAD13`. The first Quadra 800s' `F1A6F343` is recognised as an older revision and starts all five |
| Screen | On-board DAFB II, 640x480, 1 MB of video RAM: 1 to 8-bit and 16-bit |
| Floppy | SuperDrive (400K, 800K, 1.44 MB) |
| SCSI | One 53C96, IDs 0 to 6, CD-ROM drive at ID 3 |
| Ethernet | Built-in Ethernet (Sonic), connected to the host's network through the built-in NAT |
| Power | No soft power |
| Accepted systems | System 7.1 to Mac OS 8.1. System 7.1 itself needs the System Enabler 040 (not tested); System 7.0.1 refuses these machines |
| Known to start | System 7.5.3 and Mac OS 8.1 on all five; also System 7.5 (Disk Tools floppy) and 7.6 (floppy) on the Quadra 650 and 800 |

The memory offered on the 650/800 class is 8, 12, 16, 20, 24, 32, 40, 48, 56, 72, 88, 104 and 136 MB; on the 610 class 4, 8, 12, 16, 20, 24, 36, 40 and 68 MB. The default configurations start `disks/Quadra_2047MB_ID1.hda` (System 7.5.3).

### Macintosh LC 580 / Performa 580CD

| | |
|---|---|
| Model id | `lc580` |
| Processor | 68LC040 at 33 MHz, no FPU |
| ROM | 1 MB, `06684214` (the 630 family's "Version 32F1") |
| RAM | 4, 8, 16 or 32 MB |
| Screen | Valkyrie video, 640x480, 256 colours (thousands at most) |
| Floppy | None: the SWIM2 floppy controller is not emulated |
| SCSI | NCR 53C96, IDs 0 to 6, a CD-ROM drive at ID 3 |
| Internal ATA disk | Yes: the **Drives** page's "Internal Hard Disk (ATA)" (profile `ata_hd`). A blank one is initialized with the Performa CD's Internal HD Format or with Drive Setup |
| Sound | The Enhanced ASC. The start-up chime is not audible; system beeps have not yet been tested |
| Power | Soft power: Shut Down switches the machine off |
| Accepted systems | System 7.5.1 to Mac OS 8.1 |
| Known to start | System 7.5.3 from SCSI; the Performa CD's System 7.5.1 from the CD-ROM drive, including Restore All Software onto a blank ATA disk |

---

## NuBus Power Macs

### Power Macintosh 6100/60, 7100/66 and 8100/80

| | 6100/60 (`pm6100`) | 7100/66 (`pm7100`) | 8100/80 (`pm8100`) |
|---|---|---|---|
| Processor | PowerPC 601, 60 MHz | PowerPC 601, 66 MHz | PowerPC 601, 80 MHz |
| ROM | 4 MB, `9FEB69B3` (the 6100/7100/8100 ROM) | same. The later 7100's `9B7A3AAD` has not been tried | same as the 6100 |
| RAM | 8, 16, 24, 40 or 72 MB: the board's 8 MB alone, or with one pair of SIMMs in its two sockets (default 40 MB) | 16, 24, 32, 40, 72 or 128 MB (default 40 MB) | same as the 7100 |
| Screen | On-board video on the 13-inch display, 640x480 | On-board video on the 13-inch display, 640x480, up to thousands of colours | same as the 7100 |
| SCSI | One bus (the 53C94), IDs 0 to 6, CD-ROM drive at ID 3 | same | Two buses: the internal Fast SCSI bus (the default) and the external one. Tick **External** beside an ID on the **Drives** page to put that disk on the external bus |
| Sound | AWACS: the start-up chime and alert sounds | same | same |
| Accepted systems | System 7.1.2 to Mac OS 9.1 | same | same |
| Known to start | System 7.5.3 (8, 24, 40 and 72 MB); Mac OS 8.0, 8.5 and 9.0.4 from their CDs | System 7.5.3 (16 to 128 MB); the same CDs | System 7.5.3 from either bus; the same CDs |

Not emulated yet: the floppy drive (SWIM3), Ethernet, NuBus cards and the HPV video card. The 6100's one processor-direct slot takes no card. A floppy in a profile is ignored with a warning. Their default configurations start `disks/Startup_7.5.3.hfv`, a bare System 7.5.3 volume that the app wraps with Apple's SCSI driver when the machine is built.

The Mac OS identifies each of the three as itself (Gestalt machine type 75 on the 6100/60, 112 on the 7100/66, 65 on the 8100/80). Earlier versions of Anubus reported a wrong machine type on the 7100 and 8100.

---

## PCI Power Macs (1995)

### Power Macintosh 8500/120

| | |
|---|---|
| Model id | `pm8500` |
| Processor | PowerPC 604, 120 MHz, at a fixed 120 million instructions a second |
| ROM | 4 MB, `96CD923D`; `9630C68B` is recognised as a later revision (only `96CD923D` has been run) |
| RAM | 16, 32, 64, 128, 256, 512 MB or 1 GB (default 64 MB) |
| Screen | Control video. **Display** page: Monitor (12-inch 512x384, 13-inch 640x480, 17-inch multiple-scan 832x624) and Video RAM (2 or 4 MB). Millions of colours |
| SCSI | Two buses: internal (MESH) and external (53C94), IDs 0 to 6 each, CD-ROM drive at ID 3. Tick **External** on the **Drives** page to put an ID on the external bus |
| Sound | AWACS: the start-up chime and alert sounds |
| Accepted systems | System 7.5.2 to Mac OS 9.1 |
| Known to start | System 7.5.3, from either bus; Mac OS 8.0, 8.5 and 9.0.4 from their CDs |

Not emulated yet: the floppy drive (SWIM3), Ethernet (MACE), video input. Its Open Firmware (1.0.5) can be reached on the serial port.

---

## G3 and G4

### Power Macintosh G3 (Beige)

| | |
|---|---|
| Model id | `g3beige` |
| Processor | PowerPC 750, with the JIT on x86-64 hosts |
| ROM | 4 MB: `79D68D63` (Open Firmware 2.0f1) or `78F57389` (2.4). `78FDB784` is recognised by its header alone |
| RAM | 32, 64, 128 or 256 MB |
| Screen | ATI Rage II+ on board, with a DDC monitor up to 1600x1200 |
| PCI slots | `A1`, `B1`, `C1` |
| Drives | Two ATA hard disks (master and slave), SCSI hard disks at IDs 2 to 6 of the built-in SCSI bus, an ATAPI CD-ROM drive (discs can be changed while running), a 1.44 MB floppy drive |
| Sound | Screamer: the start-up chime and alert sounds |
| Ethernet | Built-in, connected to the host's network through the NAT (DHCP gives the Mac 10.0.2.15) |
| Accepted systems | Mac OS 8.0 to 9.2.2 |
| Known to start | Mac OS 8.5, 9.0.4 and 9.2.2, from CD and from an ATA hard disk; Mac OS 8.6 (the update to 8.5) from an ATA hard disk; Mac OS 8.5, 8.6 and 9.2.2 also from a SCSI hard disk |

Limitations: the second ATA disk (the slave) is only seen with the later ROM, `78F57389`. 800K floppies (SWIM3), sound input, 1920x1080 and the Rage Pro are not supported. A USB card in a slot is found by Open Firmware, but Mac OS 9.2.2 has no USB support for this machine.

### Power Macintosh G3 (Blue & White)

| | |
|---|---|
| Model id | `g3bw` |
| Processor | PowerPC 750 |
| ROM | The New World boot ROM 1.1f4 (CRC32 `35C1363F`), built from Apple's G3 Firmware Update 1.1 |
| RAM | 64, 128 or 256 MB |
| Screen | No built-in video: a Rage 128 card in slot `J12` (the default configuration has one; a configuration without a display card is refused). Mac OS 9.2.2 sets 1280x1024 and offers 640x480 to 1600x1200 |
| PCI slots | `J12`, `J11`, `J10`, `J9` |
| Drives | Two Ultra ATA hard disks (master and slave); an ATAPI CD-ROM drive on the built-in ATA bus. No floppy |
| Accepted systems | Mac OS 8.5.1 to 9.2.2 |
| Known to start | Mac OS 9.2.2; Mac OS 9.0.4 from its CD with the Anubus Virtual Display; Mac OS X 10.2 installed from its two CDs (run without a window, not yet by hand in the app) |

The built-in Ethernet works under Mac OS 9.2.2 and Mac OS X 10.2, through the NAT. Not yet tested: Mac OS 8.5.1 to 9.1 from a hard disk, and Mac OS X by hand in the app. No FireWire.

### Power Macintosh G4 (PCI Graphics)

| | |
|---|---|
| Model id | `g4yikes` |
| Processor | PowerPC 7400 (AltiVec) |
| ROM | The Blue & White G3's boot ROM (1.1f4), which the app adapts for this machine at start-up (no boot ROM of the G4 (PCI Graphics) itself is known) |
| Everything else | As the Blue & White G3: 64, 128 or 256 MB, a Rage 128 card in `J12`, the same slots and drives |
| Accepted systems | Mac OS 8.6 to 9.2.2 |
| Known to start | Mac OS 9.2.2; Mac OS X 10.2 installed from its two CDs (run without a window, not yet by hand in the app) |

### Power Macintosh G4 (AGP Graphics, "Sawtooth")

| | |
|---|---|
| Model id | `g4sawtooth` |
| Processor | PowerPC 7400 (AltiVec), 350 to 500 MHz (set on the CPU page; presets at 350, 450 and 500 MHz, and one with a 750 processor card at 400 MHz) |
| ROM | The New World boot ROM 4.2.8f1 (CRC32 `EF98482C`), built from Apple's Power Mac G4 Firmware Update 4.2.8 with the model `Sawtooth` |
| RAM | 64, 128, 256, 512, 768 MB, 1, 1.5 or 2 GB. Mac OS 9.2.2 uses at most 1.5 GB; Mac OS X uses all of it |
| Screen | An AGP Rage 128 (the default) or an ATI Radeon 7500 (`[slots] gpu = "radeon7500"`). The Mac OS picks the mode: 640x480 to 1280x1024 in 256, thousands or millions of colours. The AGP card can be removed so that a PCI display card is the only screen |
| PCI slots | `2`, `3`, `4` |
| Drives | Two ATA hard disks (master and slave), an ATAPI CD-ROM drive. No floppy drive |
| Keyboard, mouse | USB. The mouse has three buttons and a wheel (Mac OS X uses the right button and the wheel) |
| Sound | Screamer: the chime, alert sounds, and sound under Mac OS X |
| Ethernet | Built-in (GMAC), connected to the host's network through the NAT |
| Accepted systems | Mac OS 8.6 to 9.2.2, and Mac OS X (HFS Plus disks are accepted) |
| Known to start | Mac OS 9.2.2 from CD and hard disk; Mac OS X 10.2 installed from its CDs onto a hard disk, and started from it |

Expansion cards known to work here: a USB card, an ATTO SCSI card (53C875) with its ROM, a PCI Rage 128 as a second screen, 3dfx Voodoo2, Voodoo4 and Voodoo5 cards, and the Anubus Virtual Display. See [Expansion Cards](Expansion-Cards).

---

## Presets

Besides one default configuration per model, the app seeds presets describing specific real configurations. They appear on the Configurations page and in the Quickstart Configuration list under their model.

| Preset file | Name |
|---|---|
| `mac-se-8.toml` | Macintosh SE FDHD (8 MHz, 4 MB) |
| `mac-se30-16.toml` | Macintosh SE/30 (16 MHz, 8 MB) |
| `mac-iici-25.toml` | Macintosh IIci (25 MHz, 8 MB, System 7) |
| `mac-iisi-20.toml` | Macintosh IIsi (20 MHz, 8 MB, System 7) |
| `mac-classic-ii.toml` | Macintosh Classic II (16 MHz, 4 MB, System 7) |
| `mac-lc-ii.toml` | Macintosh LC II (16 MHz, 4 MB, System 7) |
| `mac-lc-iii.toml` | Macintosh LC III (25 MHz, 4 MB, System 7.5) |
| `quadra-700-25.toml` | Macintosh Quadra 700 (25 MHz, 8 MB) |
| `quadra-900-25.toml` | Macintosh Quadra 900 (25 MHz, 16 MB) |
| `quadra-950-33.toml` | Macintosh Quadra 950 (33 MHz, 16 MB) |
| `quadra-650-33.toml` | Macintosh Quadra 650 (33 MHz, 8 MB) |
| `quadra-800-33.toml` | Macintosh Quadra 800 (33 MHz, 8 MB) |
| `centris-610-20.toml` | Macintosh Centris 610 (20 MHz, 8 MB) |
| `quadra-610-25.toml` | Macintosh Quadra 610 (25 MHz, 8 MB) |
| `centris-650-25.toml` | Macintosh Centris 650 (25 MHz, 8 MB) |
| `pmac-6100-60.toml` | Power Macintosh 6100/60 (60 MHz, 40 MB, 13-inch display) |
| `pmac-7100-66.toml` | Power Macintosh 7100/66 (66 MHz, 40 MB, 13-inch display) |
| `pmac-8100-80.toml` | Power Macintosh 8100/80 (80 MHz, 40 MB, 13-inch display) |
| `pmac-8500-120.toml` | Power Macintosh 8500/120 (120 MHz, 64 MB, 13-inch display) |
| `g3-beige-desktop.toml` | Power Macintosh G3 Desktop (64 MB, DDC monitor, Ethernet) |
| `g3-blue-white.toml` | Power Macintosh G3 Blue & White (128 MB, Rage 128 card) |
| `g4-pci.toml` | Power Macintosh G4/400 (PCI Graphics, 128 MB) |
| `g4-sawtooth-450.toml` | Power Macintosh G4/450 (AGP Graphics, 128 MB) |
| `g4-sawtooth-500-max.toml` | Power Macintosh G4/500 (AGP Graphics, 512 MB, two hard disks) |
| `g4-sawtooth-350-min.toml` | Power Macintosh G4/350 (AGP Graphics, 64 MB, CD only) |
| `g4-sawtooth-750-compat.toml` | Power Macintosh G4 board with a G3 (750) card, 400 MHz |

The presets with a model's original memory size and no disk are a starting point: add your disks and save.

## Not emulated

ROMs of a few other machines are recognised by the ROM scan (for example the Macintosh LC, Quadra 605, LC 475/575, Performa 450/550 and Power Macintosh 7300), but those machines cannot be chosen.
