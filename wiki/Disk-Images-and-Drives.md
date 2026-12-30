# Disk Images and Drives

The emulated Mac's hard disks, floppies and CDs are image files on your computer. This page lists the image formats Anubus reads, explains partitioned disks and the Apple SCSI driver, shows every way to create a new blank disk (in the app and in the Disk Manager), how to attach disks to each machine (SCSI IDs, ATA master and slave, the two SCSI buses of the 8100 and 8500), size limits, how the start-up disk is chosen, and how and when your image files are written. Floppies and CDs have their own page: [CD ROMs and Floppies](CD-ROMs-and-Floppies).

> **A running Mac writes to its disk images.** Keep a copy of any image you care about, and point a configuration at a copy when you experiment. **F12 > Drives > Disk Tools > Duplicate a Disk Image...** makes one.

## Image formats

### For the emulated drives

| Format | Usual extensions | Floppy drives | Hard disks | CD-ROM drive | Written back? |
|---|---|---|---|---|---|
| Raw (flat) image: the disk's bytes, nothing else | `.dsk`, `.img`, `.hda`, `.hfv` | Yes | Yes | Yes | Yes, for floppies and hard disks |
| Disk Copy 4.2 (84-byte header, stripped automatically) | `.image`, `.img`, `.dc42` | Yes | Yes | | **No**: the Mac can change it during the session, but nothing is saved |
| Disk Copy 4.2 inside MacBinary (how many 1984 disks are kept) | `.image.bin`, `.bin` | Yes | | | **No** |
| Anubus sparse image (header `MCSPARSE`) | usually `.hda` | | Yes | | Used in place: every write goes straight into the file |
| CD image (2048-byte sectors) | `.iso`, `.toast`, `.cdr`, `.img` | | | Yes | Read-only |
| Cue sheet with its `.bin` files (data and audio tracks) | `.cue` | | | Yes | Read-only |
| StuffIt or BinHex archive | `.sit`, `.sea`, `.hqx`, `.bin` | Expanded into a new image first | | | (the new image is raw) |

Notes:

- Anubus recognises a sparse image by its contents, not its extension.
- A hard disk image can be **partitioned** (an Apple partition map with a driver, as a real disk has) or a **bare HFS volume** (just the volume, often `.hfv`). Both work on the SCSI Macs; see [below](#partitioned-disks-bare-volumes-and-the-apple-scsi-driver).
- A `.toast` image is used only when it holds 2048-byte data sectors; Toast's own format with audio tracks is not read (convert the disc to a cue sheet instead).
- A CD image larger than an 80-minute CD is presented as a DVD-ROM on the G3 and G4 ATAPI drive. CD and DVD images are read whole into memory, so a 4 GB image costs 4 GB of RAM.

### Only in the Disk Manager and the Disk Explorer

These can be opened and read (listed, previewed, files copied out), **read-only**, but cannot be attached to an emulated drive:

- **Disk Copy 6 (NDIF)** images, raw or ADC-compressed, which only work with their resource fork: in MacBinary (`.img.bin`, `.smi.bin`), in BinHex (`.hqx`), or with an AppleDouble `._` file beside them. KenCode-compressed images are refused.
- **ISO 9660** volumes (with Joliet or Rock Ridge names and Apple's extensions), and both sides of a Mac/PC hybrid CD.
- **Segmented** Disk Copy images (`NAME_01ofNN.smi.bin` and `.part.bin` files) are not joined.

To use the contents of such an image in the Mac, create a blank image and copy the files into it with the [Disk Manager](Disk-Manager), or attach the image's folder as a host folder disk ([Moving Files](Moving-Files)).

## Partitioned disks, bare volumes and the Apple SCSI driver

A real Mac hard disk starts with a **driver descriptor map** and an **Apple partition map**, and holds the **driver** (the code the ROM loads to talk to the disk) in a partition of its own, before the HFS volume. The ROM of a SCSI Mac only starts from, and only mounts, a disk laid out that way.

Anubus does not include Apple's driver. It reads it from **`disks/apple_scsi_driver.bin`** (another file can be named with the profile's `scsi_driver` key). You make that file once, from a System 7 "Disk Tools" floppy image, which carries Apple HD SC Setup:

```
python scripts/extract_scsi_driver.py "System 7.0.1 Disk Tools.img" disks/apple_scsi_driver.bin
```

The script takes a raw or Disk Copy 4.2 image of the Disk Tools floppy and writes the driver (`'scsi'` resource 128 of Apple HD SC Setup). The Disk Manager can also take the driver from any partitioned disk image that has one (its **New Image...** dialog has **Choose...** for this).

The driver is used for:

| What | When |
|---|---|
| **Bare HFS volumes on SCSI** | A bare volume attached as a hard disk (on the 68k Macs, the 6100/7100/8100 and the 8500) is wrapped in memory with a partition map and the driver every time the machine starts, so the Mac can start from it. What the Mac writes goes back into your bare file. Without the driver file the machine refuses the disk: "a bare HFS volume needs a SCSI driver to wrap it". |
| **Bare HFS volumes on CD** | A bare HFS CD image is wrapped the same way so the ROM can mount it. Hybrid and ISO 9660 images are used as they are. |
| **New disks made in the app** | The **Blank** and **Sparse** choices of **Create** (below), and **Pack Folder to a Disk Image...** on the 68k Macs. Without the file they fail with "The Apple SCSI driver is needed: ...". |
| **New hard disks made in the Disk Manager** | Taken from the driver file or from a partitioned image. Without one the disk has no driver: the Disk Manager reads it, but a 68k Mac neither starts from nor mounts it until a driver is installed (HD SC Setup, Drive Setup). |

**The Power Macs' ATA disks are different.** The G3 and G4 ignore an ATA hard disk that does not carry Apple's **ATA** driver, which only Drive Setup (in the Mac) writes. So on those machines, initialise every new hard disk with Drive Setup (see [Initialising a new disk in the Mac](#initialising-a-new-disk-in-the-mac)). A host folder disk for a G3 or G4 copies the ATA driver from a hard disk of the same configuration that Drive Setup initialised: mount such a disk at ID 0 first.

**A disk on a PCI SCSI card** (`scsi-53c875`, on the G3 and G4) needs a SCSI Manager 4.3 driver: initialise a blank disk on the card with Drive Setup from a Mac OS 9 CD. Disks made with Apple HD SC Setup or Pack Folder carry an older driver and are not mounted there. See [Expansion Cards](Expansion-Cards).

## Creating a new disk

### In the app: F12 > Drives > Create

Open **F12 > Drives**. Each hard disk row (each SCSI ID on the SCSI Macs; **Hard disk** and **Hard disk 2** on the G3 and G4, and SCSI IDs 2 to 6 on the Beige G3) has **Mount...**, **Create** and **Eject**. **Create** opens this menu:

| Section of the menu | Choices | What you get |
|---|---|---|
| Blank, partitioned and formatted | 20 MB, 40 MB, 80 MB, 250 MB | A flat `.hda` with a partition map, the Apple SCSI driver and an empty HFS volume named "Untitled". It mounts on the Finder's desktop at once on a SCSI Mac. Default name `disks/Blank_<size>MB_ID<n>.hda`. |
| Sparse (the file grows as it is written) | 512 MB, 1024 MB, 2047 MB, 4000 MB | The same layout in a sparse image: a 2 GB disk takes a few KB on your computer until the Mac fills it. Default name `disks/Sparse_<size>MB_ID<n>.hda`. |
| Large and blank (initialize it with Drive Setup) | 8 GB, 32 GB, 128 GB | **G3 and G4 only, Hard disk and Hard disk 2 only.** An empty sparse image with no partition map. Drive Setup lists it as "<not initialized>" and makes it a Mac OS Extended (HFS Plus) volume. A blank 128 GB image is about 528 KB on your computer. Default name `disks/Blank_<size>GB_ID<n>.hda`. |
| Unformatted (the Mac offers to initialize it) | 20 MB, 40 MB | The partition map and driver with an all-zero volume: the Finder offers to initialise it. Default name `disks/Blank_<size>MB_unformatted_ID<n>.hda`. |
| From a host folder | Pack Folder to a Disk Image... | A new disk holding a copy of a folder on your computer (one way). See [Moving Files](Moving-Files). |
| | Mount Folder (two-way)... | A folder on your computer shared as a disk, with the Mac's changes copied back. See [Moving Files](Moving-Files). |

Each choice asks where to save the file (in `disks/` by default), creates it and puts it at that ID in the configuration. Hard disk changes take effect at the Mac's next cold restart; the page title is marked `*` while one is pending.

On the G3 and G4 the Blank and Sparse choices still write the Apple **SCSI** layout, which the Mac OS ignores on an ATA disk. Use the **Large and blank** choices on those machines and initialise the disk with Drive Setup. (Whether Drive Setup re-initialises a Blank or Sparse disk there has not yet been tested.)

**The LC 580 / Performa 580CD** also has an internal ATA disk: **F12 > Drives > Internal Hard Disk (ATA)** with **Mount...**, **Create** (blank sparse images of 250, 500, 1024 or 2047 MB, default name `disks/Blank_<size>MB_ATA.hda`) and **Eject**. Initialise a blank one with the Performa CD's **Internal HD Format** (then **Restore All Software**), or with Drive Setup from the Mac OS 8 CD.

**A disk for a PCI SCSI card** is created on **F12 > Expansion Slots** (a "New disk size" field from 20 MB to 128 GB, and **Create...** on each SCSI ID's row); see [Expansion Cards](Expansion-Cards).

### In the Disk Manager: New Image...

The [Disk Manager](Disk-Manager)'s toolbar (and each pane's row) has **New Image...**:

| Kind | Sizes | Formats |
|---|---|---|
| Floppy | 400K (single-sided), 800K (double-sided), 1.44 MB (high density) | Raw sectors (`.dsk`) or Disk Copy 4.2 (`.image`); an empty HFS volume, or MFS on a 400K disk (the default there: the 128K and 512K read nothing else) |
| Hard disk | Presets of 20, 40, 80, 250, 500 MB, 1 GB and 2 GB, or any size from 1 to 2000 MB | An Apple-partitioned `.hda` with an empty HFS volume, with the driver from a file or another image, or none |

The image is created as a flat file and opens in the pane, ready for files to be copied in. To turn a flat image into a sparse one, use **Convert to Sparse...** (below).

A blank floppy has no boot blocks, as Apple's own initialisation leaves it. A floppy without boot blocks in the internal drive at power-on is tried as a start-up disk and ejected by the ROM, as on a real Mac. Anubus therefore holds such a floppy back while the configuration has a hard disk, and puts it in once the Finder runs.

### Initialising a new disk in the Mac

| Mac and system | Tool | Notes |
|---|---|---|
| 68k Macs, System 6 and 7 | The Finder | A disk made with **Unformatted** is offered for initialisation when it mounts. A disk made with **Blank** is already initialised; erase it with **Special > Erase Disk** if you want a fresh volume. |
| 68k Macs | Apple HD SC Setup (System 7 Disk Tools), Drive Setup (System 7.5 and later) | Not needed for disks the app makes, which already carry Apple's driver. |
| LC 580 internal ATA disk | Internal HD Format (Performa CD), or Drive Setup (Mac OS 8 CD, Utilities) | Both tried. |
| Beige G3, Blue & White G3, G4 | **Drive Setup** from a Mac OS CD (Utilities folder) | Select the disk listed as "<not initialized>" and press **Initialize**. Tried with Mac OS 9.2.2's Drive Setup on 2 GB and 128 GB sparse disks. |
| G4 under Mac OS X 10.2 | Disk Utility (from the install CD) | Used to erase an 8 GB disk before installing Mac OS X; see [Installing Mac OS](Installing-Mac-OS). |

Known issue, now fixed: an older Anubus wrote blank HFS volumes that the System 7.5.3 Installer rejected with "An unknown error #-127 has occurred". A disk created by an older build can be fixed with **Special > Erase Disk** in the Finder before installing.

## Attaching disks to each machine

| Machine | Where hard disks go | How many | CD-ROM drive |
|---|---|---|---|
| Macintosh 128K, 512K | Nowhere: no SCSI port | | |
| Plus, SE, SE FDHD, Classic, SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III | SCSI (NCR 5380), IDs 0 to 6 | Up to 7 (one ID is taken by the CD drive unless a disk is there) | SCSI ID 3 |
| Quadra 700, 900, 950; 610, 650, 800; Centris 610, 650 | SCSI (53C96), IDs 0 to 6 | as above | SCSI ID 3 |
| LC 580 / Performa 580CD | SCSI IDs 0 to 6, and the internal ATA disk | 7 + 1 | SCSI ID 3 |
| Power Macintosh 6100, 7100 | SCSI IDs 0 to 6, on its one bus | 7 | SCSI ID 3 |
| Power Macintosh 8100 | SCSI IDs 0 to 6 on the **internal** bus; tick **External** to put an ID on the external bus | 7 per bus | SCSI ID 3 (internal bus) |
| Power Macintosh 8500 | SCSI IDs 0 to 6 on the **internal** bus (MESH); tick **External** to put an ID on the external bus (53C94) | 7 per bus | SCSI ID 3 (internal bus) |
| Power Macintosh G3 (Beige) | ATA: **Hard disk** (master) and **Hard disk 2** (slave); SCSI IDs 2 to 6 on the built-in SCSI bus | 2 + 5 | ATAPI, its own bus |
| Power Macintosh G3 (Blue & White), G4 (PCI Graphics) | Ultra ATA: **Hard disk** (master) and **Hard disk 2** (slave) | 2 | ATAPI, on the built-in ATA bus |
| Power Macintosh G4 (AGP Graphics) | ATA: **Hard disk** (master) and **Hard disk 2** | 2 | ATAPI |

Details:

- **The External checkbox** (8100 and 8500 only) sits on each SCSI row of **F12 > Drives** and takes effect at the next start. The 6100 and 7100 have one bus; the setting only gives a warning there. An ID ticked External with nothing at it does nothing (the F12 window warns). On the 8100 and 8500, System 7.5.3 has started from ID 0 of either bus; disks at other IDs and CD-ROM drives on these buses have not yet been tested.
- **The Beige G3's second hard disk** is only looked for by the Mac OS with the later G3 ROM (`78F57389`). With the first ROM (`79D68D63`) it stays unseen, and the F12 window says so.
- **The Beige G3's SCSI bus**: the rows **SCSI 2** to **SCSI 6** on **F12 > Drives** are disks on the G3's built-in SCSI controller (`[scsi_extra]` in a profile). They are handled like the 68k Macs' SCSI disks: a volume without a partition map is wrapped with the Apple SCSI driver, a flat image is written back when the Mac changed it, a sparse image is used in place. Mac OS 9.2.2 has started to the Finder from a disk at SCSI ID 2 with no ATA disk present. The row whose ID the profile keeps the CD-ROM drive's disc under (ID 3 unless you chose another) is not available for a disk. Not yet tested: several SCSI disks at once, a SCSI disk beside an ATA start-up disk, and the later ROM (`78F57389`) with a SCSI disk.
- **Choosing between the Beige G3's disks**: set **Start-up disk** on the Drives page to the internal hard disk, the CD-ROM drive, a SCSI ID or a disk on a PCI SCSI card. The choice is made again at every start, so a different one made with the Startup Disk control panel in the Mac lasts only until the next power-on; leave the setting on **Automatic** to let the control panel decide. With neither, the G3 starts from a SCSI disk with a System before the ATA one. A disk made with **Create** by an older Anubus mounts on this bus, and on the Power Macintosh 8500, only as the start-up disk: its partition map lacks a mark Apple's driver looks for. Disks created now have it. To add it to an older image, use `mac-disk-manager mark-driver IMAGE` (see [Command Line](Command-Line)).
- On the Blue & White G3 and the G4s, IDs 2 to 6 are not used (the F12 window warns about a disk there); disks on a PCI SCSI card are set on **F12 > Expansion Slots**.
- A path can be typed into a row, or chosen with **Mount...** (`.hda`, `.hfv`, `.img`, `.image`). In a profile, the keys are `scsi_hd` (ID 0), `scsi_hd2` (ID 1) and `[scsi_extra]` (IDs 2 to 6); see [Configuration Profiles](Configuration-Profiles).
- Dropping an image file on the window attaches it at the first free ID (only IDs 0 and 1 on the G3 and G4); a file of 1.44 MB or less goes to floppy drive 1 instead, and a CD image to the CD drive. A dropped folder becomes a host folder disk.

## Size limits

| Limit | Value |
|---|---|
| Formatted HFS disks made by the app | Up to 4,000 MB (HFS has at most 65,535 allocation blocks, so large volumes have large blocks: 32 KB at 2 GB) |
| Hard disks made by the Disk Manager | 1 to 2000 MB |
| Sparse images | Up to 128 GB (what an ATA disk addressed with 28 bits holds) |
| Disks over 4 GB on the 68k Macs' SCSI bus | Not offered |
| Host folder disks | HFS, up to 2 GB |
| HFS Plus (Mac OS Extended) | Needs Mac OS 8.1 or later; Anubus does not write HFS Plus volumes itself, Drive Setup and Disk Utility in the Mac do |

Tried: Mac OS 9.2.2 on the G4 initialised a blank 128 GB disk with Drive Setup. Not yet tested: filling such a disk, files stored past 4 GB on it, starting Mac OS from a volume that large, and the Beige G3's rule that Mac OS start from within the first 8 GB of an ATA disk.

The app also refuses a start-up disk whose System is outside what the model can run (for example System 7.0.1 on an LC III, or an HFS Plus disk on a Mac that stops before Mac OS 8.1), with the reason, instead of letting the Mac hang.

## The start-up disk

**68k Macs, the 6100, 7100, 8100 and 8500:** **F12 > Drives > Start-up Disk** lists "The Mac's own choice", each SCSI ID that has a disk, and the CD-ROM drive's ID while a disc is in it.

- **The Mac's own choice** uses the parameter RAM's choice (what the Startup Disk control panel set). With none, the ROM starts from the disk with the **highest** SCSI ID that has a System. So with two system disks, the one at the higher ID wins. The 6100, 7100, 8100 and 8500 start from ID 0 instead when nothing was chosen.
- **SCSI ID n** is written into parameter RAM at each power-on, as the Startup Disk control panel would. A different choice made in the Mac lasts until the next power-on.
- Profile key: `startup_scsi_id`.

**G3 and G4:** **F12 > Drives > Start-up Disk** offers **Automatic (as the Mac left it)**, **Internal hard disk**, **CD-ROM drive**, on the Beige G3 each SCSI ID (2 to 6) that has a disk, on the Beige G3 and the G4 (AGP Graphics) each disk on a PCI SCSI card, and an **Open Firmware path** you type.

- **G4 (AGP Graphics):** the choice is written into Open Firmware's `boot-device` at each start. **Automatic** leaves `boot-device` as the NVRAM has it (the Startup Disk control panel, or Mac OS X's installer, sets it).
- **Beige G3:** the choice is put into the PRAM at each power-on, as the Startup Disk control panel in the Mac would write it. On **Automatic** the Mac's own choice holds; with none, the ROM starts from the SCSI disk with the highest ID that has a System, then from the internal disk.
- Profile key: `boot_device`.

## How and when images are written

- **Sparse images** are the disk: each write the Mac makes goes straight into the file. Nothing is held in memory.
- **Flat (raw) hard disk images** are read whole into memory when the machine is built, and what changed is written back on eject, restart, configuration changes and quit. Images of 64 MB or more are compared and rewritten in 4 MB pieces, only the pieces that changed.
- **Large flat images** cost their size in RAM. **F12 > Drives** shows a note for each flat hard disk image of 256 MB or more; the Disk Manager's **Convert to Sparse...** makes a sparse copy that is used in place (the original is not changed; point the drive at the copy).
- **Floppies**: raw images are written back on eject and quit. Disk Copy 4.2 and MacBinary images are never written back.
- **CD images** are never written.
- **Crashes:** a flat image's changes since the last write-back are lost if the app is killed. A sparse image has every write already.
- Put a disk away (or shut the Mac down) before relying on its file: the Mac itself may keep changes in memory until it flushes them.

### Two programs, one image

Do not open an image that a running Mac uses in another program that writes to it. The Disk Manager protects you on its side: it never writes into an image in place. It saves into a copy, reads the copy back to check it, keeps the previous file as `<name>.bak`, and refuses to save at all when the file was changed by another program (such as Anubus) since it opened it. Close the image in the Disk Manager, or reopen it, after the Mac has used it.

### Backups and copies

- **F12 > Drives > Disk Tools > Duplicate a Disk Image...** copies any image (a sparse image stays sparse).
- **F12 > Drives > Disk Tools > Disk Explorer...** lists the files on a drive's image (read-only), writing the Mac's changes back first, and copies files out to your computer. See [Moving Files](Moving-Files).

## Host folders as disks

A folder on your computer can be shared with the Mac as a disk: **F12 > Drives > Shared Folder > Share a host folder with the Mac**, **Create > Mount Folder (two-way)...** on a hard disk row, or by dropping a folder on the window. The folder is packed into an HFS disk image at each start (reused when nothing changed), and what the Mac changes is copied back into the folder on eject, restart and quit. On the G3 and G4 it takes the second hard disk slot. The details, limits and the one-way **Pack Folder to a Disk Image...** are on [Moving Files](Moving-Files).
