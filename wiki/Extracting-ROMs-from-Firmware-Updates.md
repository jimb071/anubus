# Extracting ROMs from Firmware Updates

The Power Macintosh G3 (Blue & White), the Power Mac G4 (PCI Graphics) and the Power Mac G4 (AGP Graphics, "Sawtooth") start from a 1 MB boot ROM: Apple's Open Firmware in flash memory. Anubus does not use dumps of these. It uses the exact image Apple's own firmware updater would write into the flash, built on your computer from the updater file and checked against every checksum the updater carries. This page shows how to do that with the Anubus Disk Manager, from its window or from the command line, for each machine.

## What you need

| Machine in Anubus | Apple updater to use | Result |
|---|---|---|
| Power Macintosh G3 (Blue & White) | **G3 Firmware Update 1.1** | Open Firmware 3.1.1, build 1.1f4, 1,048,576 bytes, CRC32 `35C1363F` |
| Power Mac G4 (PCI Graphics) | the same **G3 Firmware Update 1.1** | the same file (see [below](#the-power-mac-g4-pci-graphics)) |
| Power Mac G4 (AGP Graphics, "Sawtooth") | **Power Mac G4 Firmware Update 4.2.8** | Open Firmware 4.2.8f1, 1,048,576 bytes, CRC32 `EF98482C` (the `Sawtooth` machine in the updater) |

You also need the Anubus Disk Manager (`mac-disk-manager`), which is built with the rest of Anubus (see [Installation and Building](Installation-and-Building)).

Nothing here runs on a Mac or needs one: the updater is read on your computer.

## Which forms of the updater are accepted

Apple distributed these updaters as self-mounting disk images (`.smi`), and they usually reach you wrapped in something else. The tool takes any of these:

| What you have | Example | Accepted? |
|---|---|---|
| The `.smi` in MacBinary | `G3_Firmware_Update_1.1.smi.bin` | Yes |
| The `.smi` in BinHex | `....smi.hqx` | Yes |
| The `.smi` inside a StuffIt archive | `G4 FW Update 4.2.8.smi.sit` | Yes (classic StuffIt and StuffIt 5, including the "Arsenic" method) |
| The `.smi` (or `.img`/`.dmg`) with its AppleDouble `._` file beside it | `X.smi` and `._X.smi` | Yes |
| A decoded disk image (raw or Disk Copy 4.2) holding the updater's volume | `update.img` | Yes |
| The firmware file itself, copied out of the updater | the file of type `fmwr` (G3) or `fw99` (G4) | Yes |
| A bare `.smi`, `.img` or `.dmg` data fork with no resource fork | | No: a Disk Copy image needs its resource fork; the error says to use the MacBinary file, the archive it came in, or keep the `._` file beside it |
| StuffIt X (`.sitx`) | | No |

Inside the image, the tool finds the firmware file by its Mac file type (`fmwr` or `fw99`), whatever it is called.

## With the Disk Manager window

1. Start the Disk Manager: `cargo run --release -p mac-disk-manager` (or run the built `mac-disk-manager` program).
2. Click **Extract ROM...** in the toolbar at the bottom of the window.
3. In the file dialog ("Choose an Open Firmware Updater"), pick the updater. The dialog lists `.smi`, `.bin`, `.hqx`, `.sit`, `.img` and `.dmg` files; switch to "All files" for anything else.
4. **If the updater builds the ROM of several machines** (the G4 Firmware Update 4.2.8 has 26), a dialog titled **Extract ROM** lists them. Choose **Sawtooth** for Anubus's Power Mac G4 (AGP Graphics). The G3 Firmware Update 1.1 builds one machine's ROM, so this step is skipped.
5. The ROM is built and every checksum is verified. A save dialog then suggests the name `<machine>_<CRC32>.rom` beside the updater, for example `Sawtooth_EF98482C.rom` or `Yosemite_35C1363F.rom` ("Yosemite" is Apple's name for the Blue & White G3). Choose where to save it.
6. A report is shown: the machine, the version, the size, the CRC32, each section with its Adler-32 marked "verified", and the name the ROM registry knows the build by.

Cancelling the save writes nothing ("Extract ROM: not saved."). The native save dialog asks before it replaces an existing file.

## From the command line

```
mac-disk-manager extract-rom UPDATE [OUT.rom] [--model NAME] [--force]
```

From the Anubus folder, through cargo:

```
cargo run --release -p mac-disk-manager -- extract-rom UPDATE [OUT.rom] [--model NAME] [--force]
```

| Argument | Meaning |
|---|---|
| `UPDATE` | The updater, in any form from the table above. |
| `OUT.rom` | Where to write the ROM. Leave it out to only build, check and describe the ROM. |
| `--model NAME` | Which machine to build, for an updater that holds several (case does not matter). For the G4 Firmware Update 4.2.8, `--model Sawtooth`. |
| `--force` | Replace `OUT.rom` if it already exists. Without it an existing file is kept and the command fails. |

The command prints the report on standard output and exits with status 0. On any error it prints `mac-disk-manager: <reason>` on standard error, exits with status 1, and writes nothing. `mac-disk-manager --help` prints the usage line.

## Step by step: the Blue & White G3

1. Obtain Apple's **G3 Firmware Update 1.1** (for example as `G3_Firmware_Update_1.1.smi.bin`).
2. Build the ROM straight into the folder the app expects:

   ```
   cargo run --release -p mac-disk-manager -- extract-rom G3_Firmware_Update_1.1.smi.bin roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom
   ```

3. The report starts with

   ```
   BootROM for Yosemite, $0001.11f4 (19990409), 1048576 bytes, CRC32 35C1363F
   ```

   followed by three sections (the boot block and the two copies of Open Firmware, each "verified") and a `registry:` line naming "Power Macintosh G3 (Blue & White) Boot ROM 1.1f4", then `written to ...`.
4. Start Anubus and open **F12 > CPU, ROM & RAM**: the file shows **Verified**.
5. Choose **Power Macintosh G3 (Blue & White)** in **F12 > Quickstart**.

This updater is not a binary image but a script that the old firmware runs to build the new ROM in memory; the tool does the same and checks the script's own checksum and each section's. The area from `0x4000` to `0x7FFF`, which the updater leaves to the machine, is zero in the result.

## Step by step: the Power Mac G4 (AGP Graphics, "Sawtooth")

1. Obtain Apple's **Power Mac G4 Firmware Update 4.2.8** (for example as `G4 FW Update 4.2.8.smi.sit` or its MacBinary `.smi.bin`).
2. To see the machines it can build, run it without `--model`:

   ```
   cargo run --release -p mac-disk-manager -- extract-rom "G4 FW Update 4.2.8.smi.sit"
   ```

   It fails with `the file builds the ROM of several models: choose one of ...` and lists their names.
3. Build the Sawtooth's ROM:

   ```
   cargo run --release -p mac-disk-manager -- extract-rom "G4 FW Update 4.2.8.smi.sit" roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom --model Sawtooth
   ```

4. Check that the report gives CRC32 `EF98482C` and a `registry:` line naming "Power Macintosh G4 (AGP) Boot ROM 4.2.8f1".
5. In Anubus, **F12 > CPU, ROM & RAM** shows the file as **Verified**. Choose **Power Macintosh G4 (AGP Graphics)** in **F12 > Quickstart**.

The ROM file is left exactly as built. When the app loads it, the emulated G4 presents the board identification that makes Open Firmware describe the machine's USB ports; you do not need to change anything.

### The other machines in the G4 updater

The same updater holds configuration records for other machines of its time. The tool will build any of them with `--model NAME`, but the report then says `registry: not known (the same build as the Power Macintosh G4 (AGP) Boot ROM 4.2.8f1, another model's image)`. Anubus emulates none of those machines, so such a file is of no use to it.

## The Power Mac G4 (PCI Graphics)

No boot ROM of the Power Mac G4 (PCI Graphics) itself is known to Anubus. It runs the Blue & White G3's boot ROM (the same `35C1363F` file): the two machines share a logic board, and when the app loads that ROM for the G4 it widens the firmware's processor check so that it accepts the G4's PowerPC 7400 (what G4 upgrade cards did for the Blue & White G3). Your ROM file is not changed. So:

1. Build the Blue & White G3's ROM as above.
2. Choose **Power Macintosh G4 (PCI Graphics)** in **F12 > Quickstart**. The ROM scan matches the same file to it.

## Where the result goes and how the app finds it

- Put the `.rom` anywhere under `roms/` (or in a folder listed in **Extra ROM folders**). The conventional paths are `roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom` and `roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom`, which the default profiles name.
- The app recognises the ROM by its first word and CRC32, not by its name (see [ROMs](ROMs)). The suggested name `Sawtooth_EF98482C.rom` works just as well.
- Press **Rescan** on **F12 > CPU, ROM & RAM** if the app was already running.
- If the app cannot find a ROM for a G4 or Blue & White configuration at start-up, its dialog asks for "Power Macintosh G4 Sawtooth (CRC32 EF98482C)" or "Power Macintosh G3 Blue & White boot (1.1f4, CRC32 35C1363F)".

## What the error messages mean

| Message | Meaning |
|---|---|
| `already exists (--force replaces it)` | `OUT.rom` is there; nothing was written. Add `--force`, or choose another name. |
| `the file builds the ROM of several models: choose one of ...` | Give `--model` (or pick a machine in the window's dialog). |
| `no configuration record for X; the file has ...` | The name given to `--model` is not in this updater; the list shows the names it has. |
| `no firmware file (type 'fmwr' or 'fw99') on the updater's volume` | The disk image opened, but holds no firmware file: not an Open Firmware updater, or the wrong image. |
| `... (a Disk Copy image needs its resource fork: use the MacBinary .smi.bin, the archive it came in, or keep its ._ AppleDouble file beside it)` | The `.smi`/`.img`/`.dmg` lost its resource fork when it was copied to your computer, so the compressed image cannot be decoded. |
| `no updater disk image in the archive` | A StuffIt archive that holds no updater image or firmware file. |
| `not an Open Firmware updater's firmware file` | The file is neither a firmware script nor a binary firmware file. |
| `the script is damaged: Adler-32 ..., it says ...` / `the firmware file is damaged: ...` | The file was corrupted (a bad download or a broken transfer). Get a clean copy. |
| `the section at ... sums to ..., the file wants ...` / `the configuration record for ... is damaged` | A part of the image fails its checksum: the file is damaged. Nothing is written. |
| `No boot ROM was built from <file>: <reason> ... Nothing was written.` | The Disk Manager window's form of any of the errors above. |

Nothing is ever written unless every checksum matches.
