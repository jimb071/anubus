# CD-ROMs and Floppies

Removable media in Anubus are image files you insert and eject while the Mac runs, much as you would handle real disks. This page covers the floppy drives of each machine, inserting, creating and ejecting floppies, the CD-ROM drive (SCSI on most Macs, ATAPI on the G3 and G4), changing discs while the Mac runs, mixed-mode CDs with audio tracks, and starting a Mac from a CD. Hard disks are on [Disk Images and Drives](Disk-Images-and-Drives).

Everything here is on **F12 > Removable Media**. Its **Insert...** and **Eject** buttons act on the running Mac at once: there is no Apply and nothing is asked. If you have chosen another model on this window and not started it yet, the disks are for that Mac: they wait in the configuration and go in when it starts (**Start** or **Cold Reboot**). A floppy without a System on it goes in once the Finder is running, when the Mac has a hard disk to start from; without one, the Mac ejects it at start-up, as a real Mac does. Anubus says so when the Mac ejects a disk itself. A disk the Mac ejects by itself (dragged to the Trash, Put Away, Special > Eject) leaves its drive on this page too.

## Floppy drives

### Which machine has what

| Machine | Floppy drives | Disks it reads |
|---|---|---|
| Macintosh 128K, 512K | Two drives (IWM) | 400K |
| Macintosh Plus | Two 800K drives | 800K |
| Macintosh SE | Two 800K drives | 800K; a 1.44 MB disk is refused, with a message |
| Macintosh SE FDHD | Two SuperDrives (a real SWIM model) | 400K, 800K, 720K, 1.44 MB |
| Macintosh Classic | SuperDrive and a second drive | 800K, 1.44 MB |
| SE/30, IIx, IIcx, IIci, IIsi, Classic II | Two drives (SuperDrives) | 400K, 800K, 1.44 MB |
| LC II, LC III | SuperDrive | 400K, 800K, 1.44 MB |
| Quadra 700 | Two drives | 400K, 800K, 1.44 MB |
| Quadra 900, 950 | Two drives, through the SWIM IOP | 400K, 800K, 1.44 MB (400K and 800K not yet tested on these) |
| Quadra 610, 650, 800; Centris 610, 650 | SuperDrive | 400K, 800K, 1.44 MB |
| LC 580 / Performa 580CD | **None**: its SWIM2 is not emulated | Software comes on CD or a hard disk |
| Power Macintosh 6100, 7100, 8100, 8500 | **None**: the SWIM3 is not emulated | Software comes on CD or a hard disk |
| Power Macintosh G3 (Beige) | One drive (PC-style controller) | 1.44 MB only (800K disks need the SWIM3, not emulated) |
| Power Macintosh G3 (Blue & White), G4 (PCI Graphics) | None | |
| Power Macintosh G4 (AGP Graphics) | None | |

### Image formats

A floppy image can be raw (`.dsk`, `.img`), Disk Copy 4.2 (`.image`, `.dc42`), or Disk Copy 4.2 inside MacBinary (`.bin`, as many 1984 disks are kept). **Insert...** also takes a StuffIt or BinHex archive (`.sit`, `.sea`, `.hqx`, or a MacBinary `.bin` holding one): see [below](#archives-as-floppies).

Only raw images are written back. A Disk Copy 4.2 or MacBinary image can be changed by the Mac during the session, but those changes are not saved. To keep changes, use a raw `.dsk` (the [Disk Manager](Disk-Manager) can make one and copy files across).

There is no write-protect switch for a floppy. To protect a disk, insert a copy, or use a Disk Copy 4.2 image (whose changes are never saved).

Disk Copy 6 (NDIF) images (`.img.bin`, `.smi.bin`) cannot be inserted: open them in the Disk Manager and copy their files onto a blank floppy image.

### Inserting and ejecting

On **F12 > Removable Media > Floppy Drives**, each of **Floppy 1** and **Floppy 2** shows the image in the drive and has:

| Button | What it does |
|---|---|
| **Insert...** | Choose an image. A disk already in the drive is ejected first (the Mac unmounts it at its next chance; if it cannot, the disk is forced out after a moment), then the new disk goes in. The dialog opens in the folder you last chose a floppy from, in later sessions too. |
| **Create** | Make a new floppy image and insert it: **Blank ...** (an empty volume named "Untitled") or **Unformatted ...** (all zeros: the Mac offers to initialise it), in the sizes this Mac's drives take: 400K (MFS) on the 128K and 512K, 800K on the Plus and SE, 1.44 MB on the Beige G3, 800K and 1.44 MB on the others. The default names are `disks/Blank_<size>K.dsk` and `disks/Unformatted_<size>K.dsk`. |
| **Eject** | Eject the disk, writing a raw image back first. |

Other ways:

- **Drag and drop**: drop a file of 1.44 MB or less (`.dsk`, `.img`, `.image`, `.dc42`, `.bin`) on the window: it goes into floppy drive 1. (On the G4, which has no floppy drive, it is treated as a hard disk.)
- **In the configuration**: `floppy1` and `floppy2` in the profile. A start-up floppy in drive 1 goes in at power-on. A floppy that is not a start-up disk is held back while the configuration has a hard disk, and goes in once the Finder runs; a real ROM would try it as a start-up disk and eject it.
- **Ejecting from the Mac**: drag the disk to the Trash, use Put Away or Special > Eject (Command-E in System 6's Finder). The drive then shows empty in the F12 window and the configuration, and the disk's last changes are written to the file.

Things to know:

- **An HFS disk in a Macintosh 128K or 512K**: these read the older MFS format only. Anubus warns you when you insert one. The Mac then says "This is not a Macintosh disk"; choose **Eject**, since **Initialize** erases the disk and its file. Make disks for these Macs with **New Image...** in the [Disk Manager](Disk-Manager), as 400K, MFS.
- **Restart from the Special menu** ejects the floppy on the compact Macs, and the ROM then shows the question-mark disk until a start-up disk goes back in. Insert it again.
- **Installers that ask for the same disk twice** (the System 7.5.5 Update asks for disk 1, 2, 3, then 1 again): put back the copy the Mac already wrote to, which is the file in the drive's row. A fresh copy of the original file is ejected again.

### Archives as floppies

Many downloads are a `.sit` or `.hqx` file that the Mac could only open with StuffIt Expander, which may not run on a 68000. Anubus expands them on your computer:

1. Choose **Insert...** and pick the archive (`.sit`, `.sea`, `.hqx`, or a MacBinary `.bin` holding one).
2. Anubus expands it (classic StuffIt 1.5 to 4 and StuffIt 5, BinHex 4.0; every fork is checked against its CRC).
3. A save dialog asks where to keep the result: an archive that carries exactly one disk image gives that image; otherwise the files go onto a new HFS floppy named after the archive, or onto a hard disk image (`.hda`) when they do not fit on 1.44 MB.
4. A floppy-sized result goes into the drive. A larger one is a hard disk image: the app says so, and you mount it on a free SCSI ID on **F12 > Drives**.

StuffIt X (`.sitx`), encrypted archives and a few rare compression methods are refused with a message naming them. DiskDoubler self-extracting archives are not read.

## The CD-ROM drive

### Where it is

| Machine | CD-ROM drive |
|---|---|
| Macintosh 128K, 512K | None (no SCSI) |
| Every other 68k Mac | A SCSI drive at **ID 3**, always present (empty unless a disc is in it), unless a hard disk is at ID 3. A disc can also go in at any free ID. |
| Power Macintosh 6100, 7100 | SCSI ID 3 on its bus |
| Power Macintosh 8100, 8500 | SCSI ID 3 on the internal bus |
| Power Macintosh G3, G4 | One ATAPI drive (shown as ID 3 in the profile) |

The drive answers as an Apple CD-ROM drive (`APPLE CD-ROM CD 300`) on the SCSI Macs.

### Inserting and ejecting a disc

On **F12 > Removable Media > CD-ROM**:

- **68k Macs, 6100, 7100, 8100, 8500:** a row per drive (**SCSI 3:** by default) with **Mount...** and **Eject**. **Mount a disc at another ID** adds a drive at a free ID.
- **G3 and G4:** **CD-ROM drive** with **Mount CD-ROM...**, **Eject** and the disc's name. A disc put in replaces the one there. Disks on PCI SCSI cards are listed below it for reference (they are changed on **F12 > Expansion Slots**).

**Mount...** takes `.iso`, `.toast`, `.cdr`, `.img` and `.cue` files. You can also drop a CD image on the window: it goes into the drive in use (ID 3, or the ATAPI drive on the G3 and G4).

To eject from the Mac, drag the disc to the Trash or use Put Away; the app sees the drive go empty, removes the disc from the configuration and says "The Mac ejected the disc".

### Changing discs while the Mac runs

| Situation | What happens |
|---|---|
| **G3 and G4** (ATAPI) | The disc changes at once. |
| **68k Mac, empty drive** | The disc goes in at once, as into a real drive. A Mac waiting at the flashing question mark finds it and starts from it (tried on the LC 580 with its Performa CD). Without CD-ROM software in the Mac, it sees the disc at its next start-up, and the app says so. |
| **68k Mac, a disc in a drive that Apple's CD-ROM software watches** | The app ejects the old disc (the Mac unmounts it), waits up to 8 seconds for the Mac to let it go, and puts the new one in. A volume the Mac cannot unmount keeps its disc. |
| **68k Mac, a disc in a drive nothing in the Mac watches** | The app asks about restarting the Mac. |

**The Mac needs Apple's CD-ROM software** (the "Apple CD-ROM" extension and its companions) to notice disc changes and to mount most discs. System 7.5.3 includes it; the System 7.0.1 disk used in testing did not have it. While a disc's volume is mounted, that software locks the tray, so the app's Eject asks the Mac to unmount it first.

Disc changes on the 6100, 7100, 8100 and 8500 have not yet been tested.

### Which discs mount

- **Discs with an Apple partition map and driver** (Mac OS install CDs, most Mac HFS CDs, hybrid Mac/PC discs): the ROM and the Mac mount them, even without the CD-ROM extension.
- **A bare HFS volume** (an image of just the volume): Anubus wraps it with the Apple SCSI driver (`disks/apple_scsi_driver.bin`, see [Disk Images and Drives](Disk-Images-and-Drives)) so it mounts like a hard disk image.
- **HFS discs made by Toast without a driver in their map** (games often are): mount with Apple's CD-ROM software (tried with System 7.5.3 and the Quake II CD).
- **Pure ISO 9660 discs** (PC CDs): attached, but the ROM cannot mount them; mounting them through Apple's CD-ROM software and its ISO 9660 support has not yet been tested. The [Disk Manager](Disk-Manager) reads them on your computer.
- **DVD images** (larger than an 80-minute CD) on the G3 and G4 make the drive a DVD-ROM drive. A real Mac OS X 10.4 DVD has not yet been tested. Disc images are read whole into memory: a 4 GB image costs 4 GB of RAM.

## CDs with audio tracks

A mixed-mode disc (a data track followed by CD audio, as many games are) comes as a **cue sheet**: a `.cue` file with its `.bin` file(s). Mount the `.cue` wherever a CD image goes (Mount..., drag and drop, the profile's `scsi_cd`).

- The drive gets the data track; the audio tracks stay in their files and are read as they play.
- The audio commands Apple's CD-ROM driver sends (play by track or by time, pause, resume, stop, position, volume per channel) are answered, and what the drive plays is mixed into the Mac's own sound at the host's output.
- Tried: on a Quadra 700 with System 7.5.3, the Quake II CD mounts and Apple's driver plays an audio track, which comes out exactly as in the `.bin` file.
- Not yet tested: the AppleCD Audio Player application and games playing their music; the G3 and G4 ATAPI drive with a real Mac OS; audio-only discs; multi-session discs; reading digital audio from the disc into a program.
- A cue sheet with only audio tracks is refused (the drive needs a data track to mount). `.toast` images with audio tracks are not read: convert them to a cue sheet.

## Starting from a CD

What has been tried, by machine:

| Machine | Disc | Result |
|---|---|---|
| Quadra 700 | Mac OS 8.0 install CD, nothing else on the bus | Starts to the Finder. On the very first start Mac OS 8 turns on 32-bit addressing, ejects the CD and restarts; mount the disc again and restart the Mac (the parameter RAM is kept, so the second start goes through). |
| LC 580 / Performa 580CD | Its Performa CD | Starts to its Finder; a disc put in at the question mark starts the machine. |
| Power Macintosh G3 (Beige) | Mac OS 8.5, 9.0.4 and 9.2.2 CDs | Start to the Finder. |
| Power Macintosh G4 (AGP Graphics) | Mac OS 9.2.2 CD; Mac OS X 10.2 install CD | 9.2.2 starts to the Finder; the 10.2 CD starts its Installer. |
| Power Macintosh 6100, 7100, 8100, 8500 | The System 7.5.3, Mac OS 8.0, 8.5 and 9.0.4 CDs start all four to the Finder (see [Tested Software](Tested-Software)). | The Mac OS 9.2.2 CD refuses the 8500, as it does a real one. |

How the Mac chooses the CD:

- **68k Macs:** with no other start-up disk (no hard disk with a System), the ROM starts from the CD. With a bootable hard disk present, set **F12 > Drives > Start-up Disk** to the CD-ROM drive's SCSI ID (**SCSI ID 3 (CD-ROM)**), and back afterwards. The 6100, 7100, 8100 and 8500 have the same choice.
- **6100, 7100 and 8100 with a Mac OS 8 or 9 CD:** the first start on a new configuration ends at the question mark, with the disc ejected: the System has just turned 32-bit addressing on. Mount the disc again and reboot (**F12 > Reboot**): it starts.
- **G4:** set **F12 > Drives > Start-up Disk** to **CD-ROM drive**, and back to **Automatic** or **Internal hard disk** after an install.
- **Beige G3:** the Mac OS in the ROM chooses; with no hard disk carrying a system, it starts from the CD.

For full walkthroughs, see [Installing Mac OS](Installing-Mac-OS).
