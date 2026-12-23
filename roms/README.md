# ROMs (`roms/`)

Put your Macintosh ROM images here. None is included, and git ignores everything in this folder except this file: use dumps of machines you own.

A file's name and sub-folder do not matter. The app identifies a ROM by its contents (header checksum, size and CRC32) and searches this folder and its sub-folders. The base profiles and the tests use these paths:

| Machine | Path |
|---|---|
| Macintosh 128K / 512K | `roms/68000/Mac128-512_28BA61CE.rom` |
| Macintosh SE | `roms/MacSE_B2E362A8.rom` |
| Macintosh Classic | `roms/MacClassic_A49F9914.rom` |
| Macintosh IIci | `roms/68020-68030/MacIIci_368CADFE.rom` |
| Quadra 700 and 900 | `roms/68040/Quadra700-900_420DBFF3.rom` |
| Power Macintosh G3 (Beige) | `roms/PowerPC/PowerMacG3_79D68D63.rom` |
| Power Macintosh G4 (Sawtooth) | `roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom` |

PCI cards' expansion ROMs go in `roms/PowerPC/expansion/`. [configs/README.md](../configs/README.md) lists every model's checksum, CRC32 and path, and says how the Blue & White G3's and the G4's boot ROMs are built from Apple's firmware updaters (also in the wiki: [Extracting ROMs from Firmware Updates](../wiki/Extracting-ROMs-from-Firmware-Updates.md)).

Tests that need a ROM that is not here look for it under `ANUBUS_FIXTURES_DIR`, if that is set (see [disks/README.md](../disks/README.md)). Otherwise they skip.
