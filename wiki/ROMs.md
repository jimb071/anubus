# ROMs

Every emulated Macintosh needs the ROM of the real machine: the code Apple put on the logic board. Anubus ships no ROMs, so you supply your own, dumped from a Mac you own or (for the two New World machines) built from Apple's firmware updaters. This page explains where ROM files go, how the app recognises them, which ROMs it knows, what each status message means, and which expansion-card ROMs some PCI cards need.

## In short

1. Put your ROM files anywhere under the `roms/` folder of the Anubus checkout (sub-folders are fine).
2. Give each file the extension `.rom` or `.bin`. The rest of the name does not matter.
3. Start the app. Open **F12 > CPU, ROM & RAM** and look at the ROM table: each file should say **Verified** (or **Alternate**).
4. Choose a model in **F12 > Quickstart**. The app picks the best ROM it found for that model by itself.

If the app starts and finds no ROM at all for the configuration it is about to run, it shows a dialog "ROM image not found ... Choose a ... ROM file." naming the ROM it wants, and lets you pick the file.

## Where ROM files go

- **`roms/`** at the root of the Anubus folder is searched, with its sub-folders, up to six levels deep.
- **Extra folders:** **F12 > CPU, ROM & RAM > ROM > Extra ROM folders** takes more folders, separated by `;`. They are searched the same way. In a profile this is the `rom_search` list.
- Only files ending in `.rom` or `.bin` (any case) of at most 8 MB are looked at.
- A folder named `expansion` is skipped by this scan: it is where PCI cards' expansion ROMs live (see [below](#expansion-rom-files-for-pci-cards)).

The folder layout the stock profiles and documentation use is:

```
roms/
  MacSE_B2E362A8.rom
  MacClassic_A49F9914.rom
  68000/            128K, 512K, Plus, SE FDHD
  68020-68030/      SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III
  68040/            Quadras, Centrises, LC 580
  PowerPC/          Power Macintosh ROMs and boot ROMs
    expansion/      PCI cards' expansion ROMs
```

You do not have to follow it: a ROM is recognised by its contents wherever it sits.

## How a ROM is recognised

The app never trusts a file name. It reads each candidate file and computes:

- **The header checksum**: the first four bytes of the file. On a 68k ROM those four bytes are Apple's checksum, and they must equal the sum of all the 16-bit words after them. A dump whose words do not add up is incomplete or corrupt.
- **The size**: each known ROM has one size (64 KB, 128 KB, 256 KB, 512 KB, 1 MB or 4 MB).
- **The CRC32** of the whole file. Two dumps can share a header (for example the first half of a larger ROM keeps the full ROM's header); the CRC32 tells them apart.

Power Macintosh ROMs do not use the word-sum rule, so they are matched by their first word and the CRC32 only.

Each file then gets one of these results:

| Status (ROM table) | Badge on the ROM group | Meaning | Can the model run it? |
|---|---|---|---|
| Verified | Verified official ROM | Header, size, internal sum and CRC32 all match the model's main ROM. | Yes |
| Alternate | Known alternate revision | A genuine ROM of the model, but another revision than the main one. | Yes |
| Bad checksum | Bad dump / modified checksum | The internal sum fails, the size is wrong, or the CRC32 differs from the known one: truncated, corrupted or modified. | Not recommended |
| Wrong model | Another model's ROM | A good ROM, but of another Mac. | No |
| Unknown | Unrecognized ROM | The file is self-consistent but is in no list the app has. | Not guaranteed |
| Missing | Missing | No file. | No |

When a machine is built with a ROM whose status is neither usable nor "Unrecognized", the app shows a warning such as `ROM check (Bad checksum / corrupt): ... Header XXXXXXXX, CRC32 XXXXXXXX.` Several models also refuse a ROM of the wrong size or kind outright with a message such as "the Macintosh IIci needs its 512 KB ROM" or "the Power Macintosh G4 needs its 1 MB boot ROM (4.2.8f1)".

## The ROM page of the F12 window

**F12 > CPU, ROM & RAM** has a **ROM** group:

| Control | What it does |
|---|---|
| **ROM file:** | The file this configuration uses. Empty means "the best ROM found for the model" (the hint text says so). Type a path, or use **Choose...**. |
| **Choose...** | Opens a file dialog for `.rom` and `.bin` files. |
| **Default** | Clears the field: the configuration then uses the best ROM found for its model. |
| Status badge | The result of checking the ROM in use (see the table above), with the computed header checksum and CRC32 on the line below, to compare with a published ROM list. |
| **Extra ROM folders:** | More folders to search, separated by `;`. |
| **Rescan** | Scans the ROM folders again, and fills the default configurations whose ROM is not set or names a file that is not there. A dialog lists the profiles it changed. |
| **Apply Matched ROMs to Defaults** | The same, and it also replaces a ROM in a default configuration when that file is not a usable ROM of the machine (another machine's ROM, a bad dump, an unknown image). A ROM you chose on purpose that is usable for the model is kept. |
| ROM table | Every ROM file found, with **File**, **Status**, **Header** and **CRC32**. Click a file name to use that file in this configuration. |

Notes:

- The scan matches a file to every model it runs. The 64 KB ROM goes to both the 128K and the 512K; the `97221136` ROM to the SE/30, IIx and IIcx; the `420DBFF3` ROM to the Quadra 700 and 900; and so on.
- For each model the app keeps the best file: a verified main ROM, else a known alternate revision.
- Only the **default configurations** (the profiles the app writes on first start, one per model and preset) are filled in by Rescan and Apply. A profile you made yourself keeps its `rom` exactly as you set it. A profile with no `rom` at all still starts with the best ROM found for its model.
- **F12 > Quickstart**: choosing a model, or **Reset to Model Defaults**, takes the ROM the last scan matched to that model.

See [Configuration Profiles](Configuration-Profiles) for the `rom` and `rom_search` keys of a profile, and [Hardware Properties Window](Hardware-Properties-Window) for the rest of the F12 window.

## Every ROM the app knows

"File under `roms/`" is the conventional path the default profiles name. Any name and place work. Sizes: KB = 1,024 bytes, MB = 1,048,576 bytes.

### 68k Macintoshes

| Machine(s) | Header checksum | CRC32 | Size | File under `roms/` | Notes |
|---|---|---|---|---|---|
| Macintosh 128K, 512K | `28BA61CE` | `6D0C8A28` | 64 KB | `68000/Mac128-512_28BA61CE.rom` | Main ROM |
| Macintosh 128K, 512K | `28BA4E50` | `CF759E0D` | 64 KB | (any) | Alternate revision |
| Macintosh Plus | `4D1F8172` (v3) | `B2102E8E` | 128 KB | `68000/MacPlus_v3_4D1F8172.rom` | Main ROM |
| Macintosh Plus | `4D1EEEE1` (v1) | `4FA5B399` | 128 KB | (any) | Alternate revision |
| Macintosh Plus | `4D1EEAE1` (v2) | `7CACD18F` | 128 KB | (any) | Alternate revision |
| Macintosh SE | `B2E362A8` | `0F7FF80C` | 256 KB | `MacSE_B2E362A8.rom` | Main ROM |
| Macintosh SE FDHD (also runs the SE) | `B306E171` | `F530CB10` | 256 KB | `68000/MacSEFDHD_B306E171.rom` | The SE FDHD's own ROM; an alternate revision for the SE |
| Macintosh Classic | `A49F9914` | `B14DDCDE` | 256 KB | `MacClassic_A49F9914.rom` | See the note below |
| Macintosh SE/30, IIx, IIcx | `97221136` | `CE3B966F` | 256 KB | `68020-68030/MacIIcx_97221136.rom` | One ROM for all three |
| Macintosh IIci | `368CADFE` | `46ADBF74` | 512 KB | `68020-68030/MacIIci_368CADFE.rom` | |
| Macintosh IIsi | `36B7FB6C` | `F304D973` | 512 KB | `68020-68030/MacIIsi_36B7FB6C.rom` | |
| Macintosh Classic II | `3193670E` | `96D2E1FD` | 512 KB | `68020-68030/MacClassicII_3193670E.rom` | |
| Macintosh LC II | `35C28F5F` | `A92145B3` | 512 KB | `68020-68030/MacLCII_35C28F5F.rom` | |
| Macintosh LC III | `ECBBC41C` | `E578F5F3` | 1 MB | `68020-68030/MacLCIII_ECBBC41C.rom` | |
| Quadra 700, Quadra 900 | `420DBFF3` | `88EA2081` | 1 MB | `68040/Quadra700-900_420DBFF3.rom` | One ROM for both |
| Quadra 950 | `3DC27823` | `0E11206E` | 1 MB | `68040/MacQuadra950_3DC27823.rom` | The 950 refuses the 700/900 ROM |
| Quadra 610, 650, 800; Centris 610, 650 | `F1ACAD13` | `4E70E3C0` | 1 MB | `68040/MacQuadra650_F1ACAD13.rom` | One ROM for all five |
| Quadra 800, Centris 610, 650 (first revision) | `F1A6F343` | not listed | 1 MB | `68040/MacQuadra800-Centris610-650_F1A6F343.rom` | Alternate revision, known by its header only |
| LC 580 / Performa 580CD | `06684214` | `1735E7A5` | 1 MB | `68040/MacLC630-Quadra630-Performa630_06684214.rom` | The Quadra 630 family's ROM |

### Power Macintoshes

| Machine(s) | First word | CRC32 | Size | File under `roms/` | Notes |
|---|---|---|---|---|---|
| Power Macintosh 7100, 8100 (and 6100) | `9FEB69B3` | `A43FADBC` | 4 MB | `PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom` | The 6100 itself is not emulated |
| Power Macintosh 8500 (and 7500, 9500) | `96CD923D` | `A39FB2B9` | 4 MB | `PowerPC/PowerMac7300-7500-8500-9500_96CD923D.rom` | Main ROM; the "7300" in the file name is historical, the 7300's ROM is another one |
| Power Macintosh 8500 (and 7500, 9500) | `9630C68B` | `FDAD904D` | 4 MB | (any) | Later ROM, an alternate revision; not yet tested |
| Power Macintosh G3 (Beige) | `79D68D63` | `74A3BADF` | 4 MB | `PowerPC/PowerMacG3_79D68D63.rom` | Main ROM |
| Power Macintosh G3 (Beige) | `78F57389` | `A7A4DBD3` | 4 MB | (any) | Alternate revision; needed for a second ATA hard disk (see [Disk Images and Drives](Disk-Images-and-Drives)) |
| Power Macintosh G3 (Beige) | `78FDB784` | not listed | 4 MB | (any) | Alternate revision, known by its header only |
| Power Macintosh G3 (Blue & White), Power Mac G4 (PCI Graphics) | `4800060C` (Open Firmware 3.1.1, build 1.1f4) | `35C1363F` | 1 MB | `PowerPC/PowerMacG3_BlueWhite_1.1f4.rom` | Built from Apple's G3 Firmware Update 1.1: [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates) |
| Power Macintosh G4 (AGP Graphics, "Sawtooth") | `4E800020` (Open Firmware 4.2.8f1) | `EF98482C` | 1 MB | `PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom` | Built from Apple's Power Mac G4 Firmware Update 4.2.8: [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates) |

### Recognised, but no emulated machine uses them

The scan names these files correctly, but there is no machine to run them on (yet):

| ROM | Header | CRC32 | Size |
|---|---|---|---|
| Macintosh LC | `350EACF0` | `71681726` | 512 KB |
| Macintosh Quadra 605 / LC 475 / LC 575 | `FF7439EE` | `B8514689` | 1 MB |
| Macintosh Performa 450 / 550 | `EDE66CBD` | `A893CB0F` | 1 MB |
| Power Macintosh 7300 | `960E4BE9` | `7910CDF9` | 4 MB |
| New World "Mac OS ROM" file 1.2.0 (Mac OS 8.5.1) | `3C434852` | `CEACE951` | 2,064,564 bytes |
| New World "Mac OS ROM" file 1.2.1 (iMac Update 1.1) | `3C434852` | `A30D6A58` | 2,064,548 bytes |
| New World "Mac OS ROM" file 1.4 (Mac OS 8.6) | `3C434852` | `FCCE2265` | 1,945,332 bytes |
| New World "Mac OS ROM" file 1.6 (Mac OS ROM Update 1.0) | `3C434852` | `2F6572B4` | 1,945,746 bytes |

The LC's ROM does not start on the LC II's board, so the LC is not offered. The New World "Mac OS ROM" files are not boot ROMs: the G3 (Blue & White) and G4 load that file from the System Folder of the disk they start from, so a profile never names one.

### Models that share a ROM

| One ROM file | Runs |
|---|---|
| `28BA61CE` (64 KB) | Macintosh 128K and 512K |
| `B306E171` (256 KB) | Macintosh SE FDHD; also the SE (as an alternate revision) |
| `97221136` (256 KB) | Macintosh SE/30, IIx and IIcx |
| `420DBFF3` (1 MB) | Quadra 700 and 900 |
| `F1ACAD13` (1 MB) | Quadra 610, 650 and 800; Centris 610 and 650 (the board tells the machines apart) |
| `9FEB69B3` (4 MB) | Power Macintosh 7100 and 8100 |
| `35C1363F` boot ROM (1 MB) | Power Macintosh G3 (Blue & White) and Power Mac G4 (PCI Graphics). No boot ROM of the G4 (PCI Graphics) itself is known; the app lets the Blue & White's firmware start on the G4's processor when it loads it, without changing your file. |

## Common problems

- **"Bad checksum" on a 68k ROM.** The file is truncated, padded, byte-swapped, or modified. Dump it again. A ROM of the right size whose header does not match the sum of its words is never a clean dump.
- **The Classic's ROM.** The Classic's ROM chips hold 512 KB, the upper half being its ROM disk. The app registers the 256 KB form (`A49F9914`, CRC32 `B14DDCDE`); the first 256 KB of a 512 KB dump is that image. A 512 KB dump is not recognised as the Classic's ROM as it is.
- **"Wrong model".** You picked a good ROM of another Mac. Use **Default**, or click the right file in the ROM table.
- **The Quadra 950.** It needs its own ROM (`3DC27823`); the Quadra 700/900 ROM is refused ("the Macintosh Quadra 950 needs its 1 MB ROM (3DC27823)").
- **"Unknown".** A self-consistent ROM that is not in the lists above: perhaps another Mac's, or a revision nobody has registered. It may or may not start the model.
- **A Blue & White G3 boot ROM dumped from a real machine** differs from the one built from the updater in an area the updater leaves to the machine, so its CRC32 differs from `35C1363F` and the app reports it as a bad checksum. Dumps from real machines have not been tried; build the ROM from the updater instead.
- **A file in the wrong place.** Files in a folder named `expansion` are not looked at by the main ROM scan, and files whose extension is not `.rom` or `.bin` are ignored.

## Expansion ROM files for PCI cards

Some PCI cards for the Power Macs carry their own ROM (an "expansion" or "option" ROM): Open Firmware code that builds the card's entry in the device tree and holds the Mac OS driver. The Mac OS has no driver of its own for these chips, so the card does nothing without its ROM.

**Where they go:** `roms/PowerPC/expansion/`. Only that folder itself is read (not its sub-folders), and only `.rom` and `.bin` files.

**How one is chosen:** for a card that needs a ROM, the app takes the first file in that folder that is a PCI expansion ROM with an Open Firmware image for one of the card's PCI IDs, preferring a file whose name contains the card's name (so name a Voodoo4 ROM with `voodoo4` in it and a Voodoo5 ROM with `voodoo5`: both cards have the same PCI IDs). You can also choose a file per slot on **F12 > Expansion Slots** with **Choose ROM...** (and go back with **Automatic**); the profile keeps it under `[slots.pci_rom]`.

| Card (profile name) | Needs a ROM? | PCI IDs the ROM must name | Tried with |
|---|---|---|---|
| `scsi-53c875`: SCSI card, Symbios 53C875 | Yes | `1000:000F` or `1000:008F` | ATTO ExpressPCI firmware 1.66 (the card's whole 256 KB flash) |
| `rage128-pci`: ATI Rage 128 PCI, Mac edition | Yes | `1002:5245`, `1002:5246` or `1002:5046` | ATI Rage 128 GL PCI, Mac edition (FCode 1.65) |
| `voodoo4`: 3dfx Voodoo4 4500 | Yes | `121A:0009` | The MacVoodoo project's Voodoo4 ROM |
| `voodoo5`: 3dfx Voodoo5 5500 | Yes | `121A:0009` | The MacVoodoo project's Voodoo5 ROM |
| `voodoo2`: 3dfx Voodoo2 | No (a 3D-only card) | | |
| `usb`: USB card (OPTi OHCI) | No | | |
| `anubus-gfx`: Anubus Virtual Display | No: its ROM and Mac OS driver are built in | | |

Important:

- **The Blue & White G3 and the Power Mac G4 (PCI Graphics) have no video on the board.** Their default configuration puts a `rage128-pci` card in slot J12, which needs the Rage 128 Mac ROM above. Without that file, put the `anubus-gfx` card in J12 instead (it needs no file). See [Expansion Cards](Expansion-Cards).
- A ROM must contain an Open Firmware image. A card ROM for PCs (x86 code only) is refused: "the ROM has no Open Firmware image (a PC card's ROM?)".
- A ROM made for other PCI IDs is refused with the IDs it names, for example "the ROM is for PCI 1002:5245, not the scsi-53c875 (1000:000F/008F)".
- A dump that is cut short or whose FCode checksum does not match is shown in amber with the problem, and the F12 window warns; it may still work.
- The F12 footer blocks starting the machine while a card that needs a ROM has none usable; the message reads like "the SCSI card (Symbios 53C875, needs the card's Mac expansion ROM) needs its expansion ROM: put a dump in roms/PowerPC/expansion or choose the file".
- Cards go in the PCI slots of the Beige G3 (A1, B1, C1), the Blue & White G3 and G4 (PCI Graphics) (J12 to J9) and the G4 Sawtooth (2, 3, 4). The Power Macintosh 8500's PCI slots take no card in Anubus yet.
- **NuBus cards** need no ROM file: the only NuBus card, the Anubus Virtual Display, builds its own Declaration ROM.
- The ATI Radeon 7500 offered for the G4's AGP slot uses a ROM written for Anubus; no ATI ROM file is needed.

Some of these ROMs exist only inside the vendor's firmware updater or driver package (for example ATTO's ExpressPCI updater keeps the flash image inside its application's resources). Anubus does not extract those; use a dump of your own card or a tool that can read the updater's resources.

## Dumping the ROM of your own Mac

The cleanest ROM is one you read out of your own machine. General guidance:

1. On the real Mac, run a ROM-dumping utility (several classic freeware utilities exist for this; other classic Mac emulators document them). It copies the ROM from memory into a file. Save the file to a disk you can move to your computer (a floppy, a Zip disk, a network share, or a serial transfer).
2. Move the file to your computer **as a plain file**. If it arrives inside a MacBinary or BinHex wrapper, or with a resource fork, keep only the data fork. The [Disk Manager](Disk-Manager) can copy files out of Mac disk images.
3. Check the size: it must be exactly the size in the tables above (for example 262,144 bytes for an SE, 524,288 for a IIci, 1,048,576 for a Quadra 700, 4,194,304 for an Old World Power Mac).
4. Name it with a `.rom` extension and put it under `roms/`.
5. Open **F12 > CPU, ROM & RAM** and press **Rescan**. The file should show **Verified** or **Alternate**. If it shows **Bad checksum**, compare its header and CRC32 with the tables: a wrong size usually means the utility saved too much or too little.

The Blue & White G3 and the G4 Sawtooth boot ROMs are not dumped: build them from Apple's updaters, as [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates) explains.
