# Profiles (`configs/`)

Each `.toml` file here is one machine: model, RAM, ROM, drives, display and app settings. The configuration chooser lists them; `cargo run --release -p mac-desktop -- --profile NAME` starts one. Paths are relative to the repository root.

Only these profiles are part of the repository:
- `se-6.0.3.toml`, `classic-6.0.8.toml` and `classic-7.0.1.toml`, the base profiles.
- `matrix/matrix-*.toml`, the test matrix ([docs/test-matrix.md](../docs/test-matrix.md)). The app does not list what is in a folder here, so these are not offered as configurations; `--profile matrix-05-quadra700-7.5.3` starts one.

`test/` is for profiles that try one thing (git-ignored, not listed, `--profile` finds them). F12 > Quickstart offers the app's own configurations as they ship, not these files; F12 > Configurations lists the files.

On first start the app also writes a default profile for each runnable model, and one for each runnable preset (`mac-iici-25.toml`, `g3-blue-white.toml`, `g4-sawtooth-450.toml`, ...). It also writes its own state here: the last profile used (`.last`) and the list of profiles it seeded (`.seeded`). A default profile that is deleted is not written again. All of these, and any profile you make, are ignored by git. PRAM and NVRAM (`pram-*.bin`, `nvram-*.bin`) go in [`pram/`](../pram/README.md); files older builds kept here are moved there on first start.

Paths in a profile are relative to the app's home folder, which holds `configs/`, `roms/`, `disks/` and `pram/`. The app takes the first of: the folder named by the environment variable `ANUBUS_HOME`; the nearest folder at or above the executable that holds `configs/` or `roms/` (a build in the checkout's `target/`, or a copy of the app with its folders beside it); the checkout the app was built from, while it exists; the executable's own folder.

## Default configurations

Each runnable model has a default configuration: the seeded profile, what F12 > Quickstart > Reset to Model Defaults gives, and what choosing the model there switches the hardware to. Both keep the configuration's name and drives. Quickstart shows the defaults under the Model list.

The drives are empty: the last column is a disk that starts the model, for you to mount. Only the SE's and Classic's profiles named after a system (`se-6.0.3`, `classic-6.0.8`, `classic-7.0.1`) have theirs in.

| Model | Profile | RAM | Screen | Drives | PRAM / NVRAM | A disk that starts it |
|---|---|---|---|---|---|---|
| Macintosh 128K | `mac128k.toml` | 128 KB | 512x342, 1-bit | IWM, two 400K drives; no SCSI | `pram/pram-mac128k.bin` | none (insert a floppy) |
| Macintosh 512K | `mac512k.toml` | 512 KB | 512x342, 1-bit | IWM, two 400K drives; no SCSI | `pram/pram-mac512k.bin` | none (insert a floppy) |
| Macintosh Plus | `macplus.toml` | 4 MB | 512x342, 1-bit | IWM, two 800K drives; SCSI (NCR 5380), IDs 0-6 | `pram/pram-macplus.bin` | `disks/System_7.0.1.hda` |
| Macintosh SE | `se-6.0.3.toml` | 4 MB | 512x342, 1-bit | IWM, two 800K drives; SCSI (NCR 5380), IDs 0-6 | `pram/pram-se.bin` | `disks/System_6.0.3.dsk` |
| Macintosh SE FDHD | `sefdhd.toml` | 4 MB | 512x342, 1-bit | SWIM, an internal and an external SuperDrive (400K, 800K, 1.44 MB); SCSI (NCR 5380), IDs 0-6 | `pram/pram-sefdhd.bin` | none (insert a floppy) |
| Macintosh Classic | `classic-6.0.8.toml`, `classic-7.0.1.toml` | 4 MB | 512x342, 1-bit | SuperDrive (800K, 1.44 MB) and a second drive; SCSI (NCR 5380) | `pram/pram-classic.bin` | `disks/System_6.0.8.dsk`, `disks/System_7.0.1.hda` |
| Macintosh SE/30 | `se30.toml`, `mac-se30-16.toml` | 8 MB | 512x342, 1-bit | SWIM, two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 5380) | `pram/pram-se30.bin` | `disks/System_7.0.1.hda` |
| Macintosh IIx | `iix.toml` | 8 MB | 640x480, 8-bit (Anubus Virtual Display in NuBus slot $9) | SWIM, two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 5380) | `pram/pram-iix.bin` | `disks/System_7.0.1.hda` |
| Macintosh IIcx | `iicx.toml` | 8 MB | 640x480, 8-bit (Anubus Virtual Display in NuBus slot $9) | SWIM, two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 5380) | `pram/pram-iicx.bin` | `disks/System_7.0.1.hda` |
| Macintosh IIci | `iici.toml` | 8 MB | 640x480, 8-bit | two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 5380) | `pram/pram-iici.bin` | `disks/System_7.0.1.hda` |
| Macintosh IIsi | `iisi.toml`, `mac-iisi-20.toml` | 8 MB (2 to 64 MB) | 640x480, 8-bit | two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 5380) | `pram/pram-iisi.bin` | `disks/System_7.0.1.hda` |
| Macintosh Classic II | `classicii.toml`, `mac-classic-ii.toml` | 4 MB (2, 4, 6 or 10 MB) | 512x342, 1-bit | SuperDrive (400K, 800K, 1.44 MB) and an external drive; SCSI (NCR 5380), IDs 0-6 | `pram/pram-classicii.bin` | `disks/System_7.0.1.hda` |
| Macintosh LC II | `lcii.toml` | 4 MB (up to 10 MB) | 640x480, 8-bit | SuperDrive (400K, 800K, 1.44 MB) and an external drive; SCSI (NCR 5380), IDs 0-6 | `pram/pram-lcii.bin` | `disks/System_7.0.1.hda` |
| Macintosh LC III | `lciii.toml`, `mac-lc-iii.toml` | 4 MB (4, 6, 8, 12, 20 or 36 MB) | 640x480, 8-bit (the 13-inch RGB; also 512x384, 640x870 portrait in 1-bit, 832x624, chosen as the monitor) | SuperDrive (400K, 800K, 1.44 MB, SWIM); SCSI (NCR 5380), IDs 0-6 | `pram/pram-lciii.bin` | `disks/Quadra_2047MB_ID1.hda` (System 7.5.3; see below) |
| Quadra 700 | `quadra700.toml` | 8 MB | 640x480, 8-bit | two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 53C96) | `pram/pram-quadra700.bin` | `disks/System_7.0.1.hda` |
| Quadra 900 | `quadra900.toml` | 16 MB (4 to 256 MB) | 640x480, 8-bit (on-board DAFB; NuBus slots $A-$E) | two floppy drives on the SWIM IOP (400K, 800K, 1.44 MB); SCSI (two NCR 53C96), IDs 0-6 | `pram/pram-quadra900.bin` | `disks/System_7.0.1.hda` |
| Quadra 950 | `quadra950.toml` | 16 MB | as the Quadra 900 | as the Quadra 900 | `pram/pram-quadra950.bin` | `disks/System_7.0.1.hda` |
| Quadra 650 | `quadra650.toml`, `quadra-650-33.toml` | 16 MB (8 MB on the board and up to four SIMMs: 8 to 136 MB) | 640x480, 8-bit (on-board DAFB II, 1 MB; NuBus slots $C-$E) | SuperDrive (400K, 800K, 1.44 MB); SCSI (NCR 53C96), IDs 0-6; built-in Ethernet (NAT) | `pram/pram-quadra650.bin` | `disks/Quadra_2047MB_ID1.hda` (System 7.5.3) |
| Quadra 800 | `quadra800.toml`, `quadra-800-33.toml` | as the Quadra 650 | as the Quadra 650 | as the Quadra 650 | `pram/pram-quadra800.bin` | `disks/Quadra_2047MB_ID1.hda` (System 7.5.3) |
| Centris 610 | `centris610.toml` | 8 MB | 640x480, 8-bit (on-board DAFB II) | SuperDrive (400K, 800K, 1.44 MB); SCSI (NCR 53C96), IDs 0-6; built-in Ethernet (NAT) | `pram/pram-centris610.bin` | `disks/Quadra_2047MB_ID1.hda` (System 7.5.3) |
| Quadra 610 | `quadra610.toml` | 8 MB | as the Centris 610 | as the Centris 610 | `pram/pram-quadra610.bin` | `disks/Quadra_2047MB_ID1.hda` (System 7.5.3) |
| Centris 650 | `centris650.toml` | 16 MB | as the Quadra 650 | as the Quadra 650 | `pram/pram-centris650.bin` | `disks/Quadra_2047MB_ID1.hda` (System 7.5.3) |
| Macintosh LC 580 / Performa 580CD | `lc580.toml` | 8 MB (4, 8, 16 or 32 MB) | 640x480, 8-bit (Valkyrie; thousands of colours at most) | SCSI (NCR 53C96), IDs 0-6, a CD-ROM drive at ID 3; the internal ATA disk (`ata_hd`; initialize a blank one with the Performa CD's Internal HD Format); no floppy (its SWIM2 is not emulated) | `pram/pram-lc580.bin` | `disks/Quadra_2047MB_ID1.hda` (System 7.5.3) |
| Power Macintosh 6100/60 | `pm6100.toml` | 40 MB (8, 16, 24, 40 or 72 MB: the board's 8 MB and one pair of SIMMs) | as the 7100 | as the 7100 | `pram/pram-pm6100.bin` | `disks/Startup_7.5.3.hfv` (System 7.5.3) |
| Power Macintosh 7100/66 | `pm7100.toml` | 40 MB (16, 24, 32, 40, 72 or 128 MB) | 640x480, 8-bit (on-board video, the 13-inch display) | SCSI (Curio's 53C94), IDs 0-6, a CD-ROM drive at ID 3; no floppy (its SWIM3 is not emulated) | `pram/pram-pm7100.bin` | `disks/Startup_7.5.3.hfv` (System 7.5.3) |
| Power Macintosh 8100/80 | `pm8100.toml` | as the 7100 | as the 7100 | SCSI on two buses: internal (the second 53C94; the disks and the CD-ROM drive at ID 3) and external (Curio's 53C94, IDs ticked External), IDs 0-6; no floppy | `pram/pram-pm8100.bin` | `disks/Startup_7.5.3.hfv` (System 7.5.3) |
| Power Macintosh 8500/120 | `pm8500.toml` | 64 MB (16 MB to 1 GB) | 640x480, 8-bit (Control, the 13-inch display) | SCSI on two buses: internal (MESH) and external (53C94, IDs ticked External), IDs 0-6, a CD-ROM drive at ID 3; no floppy | `pram/nvram-pm8500.bin` | `disks/Startup_7.5.3.hfv` (System 7.5.3) |
| Power Macintosh G3 (Beige) | `g3beige.toml` | 64 MB | 640x480, 8-bit | ATA (two disks), SCSI disks at IDs 2 to 6 (`[scsi_extra]`), ATAPI CD-ROM; floppy (MFM, 1.44 MB) | `pram/nvram-g3beige.bin` | none (mount a disk or CD) |
| Power Macintosh G3 (Blue & White) | `g3bw.toml` | 128 MB (64, 128 or 256 MB) | 640x480, 8-bit until the Mac OS sets the card's mode (a Rage 128 card in slot J12; no built-in video; Mac OS 9.2.2 picks 1280x1024 on the emulated monitor) | Ultra ATA hard disks (master and slave, on the CMD646), ATAPI CD-ROM on the built-in ATA bus; no floppy | `pram/nvram-g3bw.bin` | none (mount a disk or CD) |
| Power Macintosh G4 (PCI Graphics) | `g4yikes.toml`, `g4-pci.toml` | 128 MB (64, 128 or 256 MB) | as the Blue & White G3 (a Rage 128 card in slot J12) | as the Blue & White G3 | `pram/nvram-g4yikes.bin` | none (mount a disk or CD) |
| Power Macintosh G4 (AGP Graphics) | `g4sawtooth.toml` | 128 MB | 800x600, 8-bit | ATA (master and slave), ATAPI CD-ROM; no floppy | `pram/nvram-g4sawtooth.bin` | none (mount a disk or CD) |

The LC III needs System 7.1 or later (System 7.0.1 says it does not work on this model), so its default profile starts from `disks/Quadra_2047MB_ID1.hda`, the sparse System 7.5.3 disk the `matrix-05` profile also uses. A sparse image is used in place: a running machine writes to that file, so point the profile at a copy to keep the original as it is. The LC III has no soft power: Shut Down ends at "It is now safe to switch off your Macintosh.", whose Restart button starts it again.

The Quadra 650 and 800 need System 7.1 with the System Enabler 040 or later (7.1 alone refuses them), so their profiles start from the System 7.5.3 disk too. The presets (`quadra-650-33`, `quadra-800-33`) have 8 MB, the machines' original memory, and no disk.

Every model in the F12 Model list is emulated. A model that is listed before it runs is greyed out there, with the reason shown when the pointer rests on it; a profile naming one is refused before any ROM is read.

## ROMs

No ROM is included: use a dump of your own machine's. The app identifies a ROM by its contents, not its name: the Apple header checksum (the first four bytes, which for a 68k ROM equal the sum of the rest), the size and the CRC32 of the whole file. It searches `roms/`, its sub-folders and the profile's extra ROM folders. A profile's `rom` path is only a first guess.

| Model (`model =`) | Kind | ROM checksum | CRC32 | Size | Path the profiles use |
|---|---|---|---|---|---|
| Macintosh 128K / 512K (`mac128k`, `mac512k`) | 68k | `28BA61CE` (or `28BA4E50`) | `6D0C8A28` (`CF759E0D`) | 64 KB | `roms/68000/Mac128-512_28BA61CE.rom` |
| Macintosh Plus (`macplus`) | 68k | `4D1F8172` v3 (or v1 `4D1EEEE1`, v2 `4D1EEAE1`) | `B2102E8E` (`4FA5B399`, `7CACD18F`) | 128 KB | `roms/68000/MacPlus_v3_4D1F8172.rom` |
| Macintosh SE (`se`) | 68k | `B2E362A8` | `0F7FF80C` | 256 KB | `roms/MacSE_B2E362A8.rom` |
| Macintosh SE FDHD (`sefdhd`; also runs the SE) | 68k | `B306E171` | `F530CB10` | 256 KB | `roms/68000/MacSEFDHD_B306E171.rom` |
| Macintosh Classic (`classic`) | 68k | `A49F9914` | `B14DDCDE` | 256 KB | `roms/MacClassic_A49F9914.rom` |
| Macintosh SE/30, IIx and IIcx (`se30`, `iix`, `iicx`) | 68k | `97221136` | `CE3B966F` | 256 KB | `roms/68020-68030/MacIIcx_97221136.rom` |
| Macintosh IIci (`iici`) | 68k | `368CADFE` | `46ADBF74` | 512 KB | `roms/68020-68030/MacIIci_368CADFE.rom` |
| Macintosh IIsi (`iisi`) | 68k | `36B7FB6C` | `F304D973` | 512 KB | `roms/68020-68030/MacIIsi_36B7FB6C.rom` |
| Macintosh Classic II (`classicii`) | 68k | `3193670E` | `96D2E1FD` | 512 KB | `roms/68020-68030/MacClassicII_3193670E.rom` |
| Macintosh LC II (`lcii`) | 68k | `35C28F5F` | `A92145B3` | 512 KB | `roms/68020-68030/MacLCII_35C28F5F.rom` |
| Macintosh LC III (`lciii`) | 68k | `ECBBC41C` | `E578F5F3` | 1 MB | `roms/68020-68030/MacLCIII_ECBBC41C.rom` |
| Quadra 700 and 900 (`quadra700`, `quadra900`) | 68k | `420DBFF3` | `88EA2081` | 1 MB | `roms/68040/Quadra700-900_420DBFF3.rom` |
| Quadra 950 (`quadra950`; the 700/900 ROM is refused) | 68k | `3DC27823` | `0E11206E` | 1 MB | `roms/68040/MacQuadra950_3DC27823.rom` |
| Quadra 610, 650 and 800, Centris 610 and 650 (`quadra610`, `quadra650`, `quadra800`, `centris610`, `centris650`) | 68k | `F1ACAD13` (the first Quadra 800s' `F1A6F343` is recognised as an older revision, not run) | `4E70E3C0` | 1 MB | `roms/68040/MacQuadra650_F1ACAD13.rom` |
| Macintosh LC 580 (`lc580`) | 68k | `06684214` | `1735E7A5` | 1 MB | `roms/68040/MacLC630-Quadra630-Performa630_06684214.rom` |
| Power Macintosh 6100, 7100 and 8100 (`pm6100`, `pm7100`, `pm8100`) | Old World | `9FEB69B3` | `A43FADBC` | 4 MB | `roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom` |
| Power Macintosh 8500 (`pm8500`) | Old World | `96CD923D` (or the later `9630C68B`, not yet tested) | `A39FB2B9` | 4 MB | `roms/PowerPC/PowerMac7300-7500-8500-9500_96CD923D.rom` |
| Power Macintosh G3 Beige (`g3beige`) | Old World | `79D68D63` (or `78F57389`, `78FDB784`) | `74A3BADF` (`A7A4DBD3`; `78FDB784` is known by its header only) | 4 MB | `roms/PowerPC/PowerMacG3_79D68D63.rom` |
| Power Macintosh G3 Blue & White and G4 PCI Graphics (`g3bw`, `g4yikes`) | New World boot ROM | Open Firmware 3.1.1, build 1.1f4 (first word `4800060C`) | `35C1363F` | 1 MB | `roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom` |
| Power Macintosh G4 Sawtooth (`g4sawtooth`) | New World boot ROM | Open Firmware 4.2.8f1 (first word `4E800020`) | `EF98482C` | 1 MB | `roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom` |

The Blue and White G3's ROM is not a dump either: it is built from Apple's G3 Firmware Update 1.1 with `cargo run --release -p mac-disk-manager -- extract-rom G3_Firmware_Update_1.1.smi.bin OUT.rom` (docs/ppc-g3.md, the last section). The G4's ROM is not a dump. It is built from Apple's Power Mac G4 Firmware Update 4.2.8 (see [docs/ppc-g4.md](../docs/ppc-g4.md), "The boot ROM from the 4.2.8 updater"), with the same command, the updater's `.smi.sit` and `--model Sawtooth`. The New World `Mac OS ROM` files (1.2.0 to 1.6, header `3C434852`) are recognised as well; the G4 loads that file from the System Folder, so a profile never names one. F12 > CPU, ROM & RAM lists every ROM found, with its status, header and CRC32.

### Filling ROMs into the default configurations

A ROM file can have any name and sit in any sub-folder: the scan matches it to every machine it runs (the 64 KB ROM to the 128K and the 512K, the `97221136` ROM to the SE/30, IIx and IIcx, the `420DBFF3` ROM to the Quadra 700 and 900). For each machine it keeps the best one: a verified primary ROM, else a known alternate revision.

- **When a default profile is written** (first start, or a default profile that has never been written), its `rom` is the canonical path in the table above if that file exists, else the ROM the scan matched to its model.
- **F12 > CPU, ROM & RAM > Rescan** (`machine.fillroms`) scans again and fills each default profile in `configs/` whose `rom` is empty or names a file that is not there; a dialog lists the profiles changed, if any. The command `machine.scanroms` does the same and lists every ROM found.
- **F12 > CPU, ROM & RAM > Apply Matched ROMs to Defaults** (`machine.applyroms`) does the same, and also replaces a `rom` that names a file that is not a usable ROM of the model: another machine's ROM, a bad dump or an unknown image.
- **F12 > Quickstart**: choosing a model, or Reset to Model Defaults, takes the ROM the last scan matched to it.

A `rom` that names a usable ROM of the model is never replaced, so a chosen alternate revision stays. Only the default profiles (the files the app seeds) are filled; a profile you made yourself keeps its `rom` as it is. A profile with no `rom` still starts with the best ROM found for its model.

## Disks

Disk images go under `disks/` (or anywhere: a profile names them by path). Supported formats:
- raw floppy and hard disk images (`.dsk`, `.img`, `.hda`, `.hfv`);
- Disk Copy 4.2 images, also inside MacBinary (`.image.bin`, as 1984 disks are often kept);
- CD images (`.iso`, `.toast`, `.cdr`);
- the app's sparse hard disk format.

**A boot writes to a raw image.** Point a profile at a copy, not at your only copy. Disk Copy and MacBinary images are never written back.

The test matrix's profiles (in `matrix/`) expect these names. Make your own images with these names, or edit the paths:

| Profile | Disks |
|---|---|
| `matrix-01-se-6.0.3` | `disks/System_6.0.3.dsk` (800K, System 6.0.3) |
| `matrix-02-classic-6.0.8` | `disks/System_6.0.8.dsk` (1.44 MB, System 6.0.8) |
| `matrix-03-classic-7.0.1-hd` | `disks/System_7.0.1.hda` (SCSI 0, System 7.0.1), `disks/20MB_Test.hda` (SCSI 1, a data disk) |
| `matrix-04-iici-7.0.1-nubus` | `disks/System_7.0.1.hda`, `disks/NetworkAccess_7.5.dsk` (a floppy to copy) |
| `matrix-05-quadra700-7.5.3` | `disks/Quadra_2047MB_ID1.hda` (SCSI 1, System 7.5.3) |
| `matrix-06-g3-9.2.2` | `disks/G3_9.2.2_Sparse_2047MB_ID0.hda` (ATA, Mac OS 9.2.2) |
| `matrix-07-g4-9.2.2` | `disks/G4_9.2.2_Sparse_2047MB_ID0.hda` (ATA, Mac OS 9.2.2) |
| `matrix-08-g4-osx-10.2`, `matrix-09-g4-osx-10.2-crt` | `disks/G4_OSX_8GB_ID0.hda` (ATA, Mac OS X 10.2) |
| `matrix-11-mac128k-1.1` | `disks/New folder/System Disk.image.bin`, `disks/New folder/Write.image.bin` (the 1984 System 1.1 and MacWrite disks) |

The boot tests (`cargo test --release`) use the same files. A test whose file is missing passes without checking anything, and prints `skipped: missing <file>`.
