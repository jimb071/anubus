# Moving Files

This page covers every way to get files from your computer into an emulated Mac and back out: sharing a host folder as a disk, packing a folder into a disk image, the Disk Explorer inside Anubus, the standalone Disk Manager, archives, copying text through the clipboard, and the network. It starts with a table to help you choose, then explains each method step by step.

## Which method should I use?

| You want to... | Use | Direction | Mac must be... |
|---|---|---|---|
| Work on a folder of files from both sides over many sessions | [A shared host folder](#a-shared-host-folder-two-way) | Both ways | Any state; changes reach the host on eject, restart or quit |
| Put a folder of files onto a disk image once | [Pack Folder to a Disk Image](#pack-folder-to-a-disk-image-one-way) | Host to Mac | Restarted to see the new disk |
| Copy a few files out of a disk the Mac is using | [The Disk Explorer](#the-disk-explorer) | Mac to host | Running or not (read only) |
| Copy files into or out of a disk image, edit Finder info, organise folders | [The Disk Manager](#the-disk-manager) | Both ways | **Not** using that disk (shut down or ejected) |
| Install a `.sit` or `.hqx` download | [Archives](#archives-sit-hqx-sea-bin) | Host to Mac | Any |
| Copy a few lines of text | [The clipboard](#text-through-the-clipboard-f6-and-f7) | Both ways | Running |
| Use FTP, a web server or a file server on your computer | [The network](#the-network) | Both ways | Running, with Ethernet |
| Make a backup copy of a disk image | [Duplicate a Disk Image](#duplicate-a-disk-image) | | Any (Anubus writes the Mac's changes first) |

A note on Mac files: a classic Mac file has a **data fork**, a **resource fork** and Finder information (type, creator, flags). Windows and Linux files have only the data. Programs, fonts, many documents and most installers keep important parts in the resource fork, so when Mac files are stored on your computer they must be wrapped: **MacBinary** (`.bin`), **BinHex** (`.hqx`) or **AppleDouble** (a `._name` file beside `name`). Every method below that writes Mac files to your computer can use these, and every method that reads files from your computer recognises them.

## A shared host folder (two-way)

A folder on your computer appears in the Mac as a hard disk. Anubus builds a disk image from the folder when the Mac starts, and copies what the Mac changed back into the folder.

### Setting it up

Any of these does it:

- **F12 > Drives > Shared Folder**: tick **Share a host folder with the Mac** and choose the folder. **Choose...** picks another one; untick to stop sharing.
- **F12 > Drives > Hard Disks**, on one ID's row: **Create > Mount Folder (two-way)...**, then choose the folder. This puts it at that particular ID.
- **Drag a folder from your file manager onto the Anubus window.** It is shared at the first free ID.

Where it goes:

| Machine | Where the shared folder appears |
|---|---|
| 68k Macs, Power Macintosh 6100, 7100, 8100, 8500 | The first free SCSI ID (0 to 6) with neither a disk nor a CD. If all seven are taken: "All seven SCSI IDs are in use. Eject a disk or a CD-ROM to share a folder." |
| Power Macintosh G3 and G4 | The second hard disk (ID 1), replacing a disk there. |

The change takes effect at the Mac's next cold reboot, like every hard disk change on the Drives page. The Drives page shows the ID as "(the shared host folder)".

**What it needs.** The disk Anubus builds must carry a driver, which is Apple's code:

- On the 68k Macs (and the 6100, 7100, 8100 and 8500), Apple's SCSI driver, `disks/apple_scsi_driver.bin` (or the file the configuration names). Without it: "The Apple SCSI driver is needed for a host folder disk".
- On the G3 and G4, Apple's ATA driver, which Anubus copies from one of your hard disks that Drive Setup initialised. Mount such a disk at ID 0 first; otherwise the folder is left out with a warning.

See [Disk Images and Drives](Disk-Images-and-Drives) for both drivers.

### How it works

1. **When the Mac starts**, Anubus packs the folder into a disk image in `disks/hostfolders/` (named after the folder and the ID, for example `Shared_Stuff_ID1.hda`). Packing a large folder can take a while: it runs behind the window, which shows a "Preparing the host folder" box with a progress bar, and the Mac starts when it is done.
   - Plain files become data forks, with a type and creator from their extension (`.txt` is `TEXT`/`ttxt`, `.sit` is `SIT!`, `.hqx` is a BinHex text file, otherwise `????`).
   - **MacBinary files are unwrapped** into the Mac files they hold, with both forks, type, creator and flags.
   - Files and folders whose names start with a dot are left out.
   - Names are fitted to the Mac: at most 31 characters, `:` becomes `-`, characters outside plain ASCII become `_`, and duplicates are made unique.
   - The volume gets free room for the Mac to write into: as much again as the folder holds, at least 64 MB and at most 1 GB.
2. **While the Mac runs**, the disk is an ordinary hard disk to it. Copy files onto it, edit them, delete them.
3. **On eject, restart and quit**, Anubus compares the volume with what it packed and copies back every file the Mac changed or added. New files that have a resource fork are written as **MacBinary**. A message says how many files were copied back.
4. **Files deleted in the Mac** go to your computer's **Recycle Bin** (Trash) at that same moment, unless you changed the host copy since; then the host file is kept and the message says so. A file renamed or moved in the Mac is written under its new name and the old one goes to the Recycle Bin.
5. **Next start**, Anubus reuses the image as it is, with everything the Mac wrote, as long as nothing in the folder changed on your computer. If something did, the folder is packed again, after first copying back anything the Mac had changed.

The Mac's own bookkeeping files stay out of your folder: `Desktop DB`, `Desktop DF`, `Desktop`, `.VolumeIcon.icns`, `.hidden`, anything in `TheVolumeSettingsFolder`, `TheFindByContentFolder`, `Trash`, `Temporary Items`, `Network Trash Folder`, `.Trashes`, `.TemporaryItems`, `.fseventsd`, `.Spotlight-V100`, and `.DS_Store` anywhere.

### Things to know

- **Only what the Mac has written to the disk is copied back.** The Mac keeps some changes in memory. Before you quit Anubus or switch configurations, drag the disk to the Trash in the Mac, or shut the Mac down, so everything is on the disk.
- **Changes you make on your computer while the Mac runs appear at the next start**, not straight away. The folder is read when the machine is built.
- If Anubus or the computer crashes before the copy back, the Mac's changes are still in the image, and the next start copies them back before repacking.
- A folder deleted in the Mac leaves its host folder behind (empty once its files have gone).
- Putting another disk at that ID ends the link.
- Very large folders work (folders of about 9 GB have been shared with a G4), but the whole volume is built in memory when the folder is packed, so packing needs that much RAM once. Old systems (before System 7.5) cannot use HFS volumes larger than 2 GB.

Not yet tested: a file copied onto a shared folder in the Finder and then synced back (the sync is tested on volumes built by Anubus, not on one where the Mac added a new file); the Recycle Bin move in a live session.

## Pack Folder to a Disk Image (one-way)

This makes a **separate disk image** from a folder, once. The folder and the image are not linked afterwards: nothing is copied back. Use it to hand a set of files to the Mac as a disk you keep.

1. Open **F12 > Drives**.
2. On the row of a free ID, choose **Create > Pack Folder to a Disk Image...**.
3. Choose the folder.
4. Choose where to save the image (the default is `disks/<folder name>_ID<n>.hda`).
5. Anubus packs it and reports "Packed N files in M folders (K decoded from MacBinary) into volume "..." (... KB)", then puts the image at that ID.

Packing follows the same rules as the shared folder above (MacBinary unwrapped, types by extension, names fitted). The volume is named after the folder and has no extra free room. On the G3 and G4 the IDs are 0 and 1 only, and the image carries the ATA driver copied from a Drive Setup disk of the configuration. A self-mounting installer made of several parts (`.smi.bin` and `.part.bin` files) arrives as the Mac files it was: run it inside the Mac.

## The Disk Explorer

The Disk Explorer is a window inside Anubus that shows the volumes in the running machine's drives, or any disk image file, and copies files out of them. It **only reads**: the Mac may be using the disk, so nothing on it is changed.

1. Open **F12 > Drives > Disk Tools > Disk Explorer...**.
2. Under **Drive:** click one of the machine's drives (floppies, hard disks, the shared folder's disk, CDs), or press **Open Image File...** for any image on your computer. Anubus writes the Mac's changes to the image file first.
3. If the image holds several volumes (partitions, or the two sides of a hybrid CD), a **Volume:** row lets you choose.
4. Browse with double-click, **Up** and the breadcrumb path. Columns sort as in the Disk Manager.
5. Select files and folders, choose the format after **as** (MacBinary II, MacBinary III, BinHex 4.0, AppleDouble, or Data fork only; see [Disk Manager: Exporting](Disk-Manager#exporting-to-your-computer)), then press **Export N Selected...** and choose a host folder. **Export Everything...** exports the whole volume.

Also in the Disk Explorer:

- **Duplicate Image...** copies the whole image file.
- **Preview / Inspect** (double-click a file, or right-click): the same Preview window as the Disk Manager (pictures, text, resources, hex), with **Export PNG...** for pictures.
- **Expand to Disk Image...** (right-click, or the **Expand...** button beside an archive): see [Archives](#archives-sit-hqx-sea-bin).

HFS, HFS Plus, MFS and ISO 9660 volumes are shown, on floppies, hard disks and CDs.

## The Disk Manager

The **Anubus Disk Manager** is a separate program for working on disk images: two panes (disk images or host folders), copy and move between them, rename, delete, new folders, Get Info (type, creator, Finder flags, dates), export and import in MacBinary, BinHex and AppleDouble, StuffIt archives, previews, undo, and safe saving with a `.bak` backup. It is the tool for organising files on a disk image, and the only one that writes into an existing image from outside the Mac.

**Shut the Mac down or eject the disk before you change an image in the Disk Manager.** If Anubus writes to the image after the Disk Manager opened it, the Disk Manager refuses to save.

Everything about it is on [Disk Manager](Disk-Manager).

## Archives (.sit, .hqx, .sea, .bin)

Most classic Mac software on the internet comes as StuffIt (`.sit`, `.sea`) or BinHex (`.hqx`) archives, often both (`.sit.hqx`), or in MacBinary (`.bin`). Anubus expands them **on your computer**, so the Mac needs no StuffIt Expander (which may not run on the oldest Macs anyway).

Supported: StuffIt 1.5 to 5 archives (compression methods 0, 1, 2, 3, 13 and 15 "Arsenic"), self-extracting StuffIt `.sea`, BinHex 4.0, and any of those in MacBinary. Not supported: StuffIt X (`.sitx`), encrypted archives, StuffIt methods 5, 8 and 14, DiskDoubler and Compact Pro.

What expanding gives:

- If the archive holds exactly **one disk image** (a Disk Copy image in a `.sit`, for example), you get that image.
- Otherwise the files go onto a **new HFS volume** named after the archive: a floppy image (`.dsk`) when they fit in 1.44 MB, else, in Anubus, a hard disk image (`.hda`, which needs the Apple SCSI driver). A single top-level folder becomes the volume itself.

Ways to do it:

| Where | How | Result |
|---|---|---|
| **F12 > Removable Media > Floppy n > Insert...** | Pick a `.sit`, `.hqx`, `.sea` or `.bin` | Expanded, saved where you choose (default in `disks/`), and inserted in the floppy drive. If the files are too big for a floppy, a hard disk image is saved and you are told to mount it on a free ID from the Drives page. |
| **Disk Explorer** | **Expand to Disk Image...** beside an archive that is on a Mac disk | Saved where you choose, and shown in the Disk Explorer. |
| **Disk Manager** | **Expand to Disk Image...**, **Extract Here**, **Extract to Other Pane** | A new image, or the files unpacked straight into a disk image or a host folder. See [Disk Manager: StuffIt and BinHex archives](Disk-Manager#stuffit-and-binhex-archives). |

Names from archives are fitted to the Mac (characters outside ASCII become `_`, so "™" is lost when an archive is expanded into a new disk image by Anubus; the Disk Manager's Extract keeps Mac Roman names).

Dragging an archive (`.sit`, `.hqx`, `.sea`, or one in MacBinary) onto the Anubus window expands it too: Anubus asks where to save the disk image it makes, then places that image as it would any image dropped (below): a floppy-sized one in floppy drive 1, a larger one on a free SCSI ID.

## Dropping disk images and folders on the window

Drag a file or folder from your file manager onto the Anubus window:

| What you drop | Where it goes |
|---|---|
| A folder | Shared as a [host folder disk](#a-shared-host-folder-two-way) at the first free ID. |
| A CD image (`.iso`, `.toast`, `.cdr`, `.cue`) | The CD-ROM drive in use (it replaces the disc), else the CD-ROM drive's ID (3) or a free ID. On the G3 and G4, the ATAPI CD drive. |
| An image of 1.44 MB or less (`.dsk`, `.img`, `.image`, `.dc42`, `.bin`, or no extension), not on the G4 | Floppy drive 1 (whatever is there is ejected). |
| Any other image | The first free SCSI ID (0 or 1 on the G3 and G4), as a hard disk. |

If nothing is free: "No free drive for that". Floppies and CDs go in at once; hard disks come in at the next cold reboot. More on drives: [Disk Images and Drives](Disk-Images-and-Drives) and [CD-ROMs and Floppies](CD-ROMs-and-Floppies).

## Duplicate a Disk Image

**F12 > Drives > Disk Tools > Duplicate a Disk Image...** copies an image file to a new file (default name `<name> copy.<ext>` beside it). Anubus first writes everything the Mac has changed to the files, so the copy is current. Sparse images are copied as they are. The Disk Explorer's **Duplicate Image...** does the same for the image it shows. Use it to keep a backup before an install or an experiment.

## Text through the clipboard (F6 and F7)

Anubus carries **text** (not pictures or files) between your computer's clipboard and the Mac. The keys work whether or not the Mac has the mouse, and the Mac never sees them. The same commands are in **F12 > Capture & States > Clipboard (text)**: **Copy from the Mac (F6)** and **Paste into the Mac (F7)**.

**F7: your computer to the Mac.** Anubus **types** your clipboard's text on the Mac's keyboard, wherever the Mac's insertion point is. No software is needed in the Mac, and it works on every machine and system.

- Click in the Mac where the text should go (a document, a dialog's text field), then press F7.
- It types about 30 characters a second. Press F7 again to stop.
- At most 10,000 characters per paste.
- It types as a US keyboard: every printable ASCII character, Return for line ends, Tab. Curly quotes, dashes, the ellipsis and the no-break space become their plain forms. Other characters (accented letters, other scripts) are left out, and a note says how many.
- The Mac's own keyboard layout and Caps Lock apply: a Mac set to another keyboard layout types other characters.

**F6: the Mac to your computer.** Copy text in the Mac (Command-C), then press F6: Anubus reads the Mac's clipboard from its memory and puts the text on your computer's clipboard, converted from Mac Roman to Unicode, with the Mac's carriage returns turned into line feeds. If the Mac's clipboard has no text, the text of the last TextEdit copy is used.

- Text only. If the Mac has moved its clipboard to the Clipboard file on disk, Anubus says so but cannot read it.
- Some programs keep their own clipboard until you switch to another program; switch to the Finder first if F6 finds nothing.
- Checked on a IIci (System 7.0.1) and a G4 (Mac OS 9.2.2). Not yet tested: the Beige G3, the compact Macs and the Quadra with a real copy and paste; Mac OS X.

## The network

On machines with Ethernet, the Mac can reach your computer and the internet through Anubus's built-in NAT, with no setup on your computer. From inside the Mac, **10.0.2.2 is your computer**: a web or FTP server running on your computer is reachable at that address, and so is a file server reached over TCP/IP. The Mac cannot be reached from outside (there is no port forwarding), so the Mac must be the client.

Machines with Ethernet: the Centris 610 and 650, the Quadra 610, 650 and 800, the Power Macintosh G3 and G4. Settings, what works and what does not: [Networking and Serial](Networking-and-Serial).

On the 68k Macs, the serial ports can also be carried to TCP sockets on your computer, for a terminal program or a serial file transfer; see the same page.

## See also

- [Disk Manager](Disk-Manager): the standalone disk image tool.
- [Disk Images and Drives](Disk-Images-and-Drives): drives, blank disks and the drivers.
- [CD-ROMs and Floppies](CD-ROMs-and-Floppies): inserting and ejecting removable media.
- [Installing Mac OS](Installing-Mac-OS): getting a system onto a blank disk.
