# Disk Manager

The **Anubus Disk Manager** (`mac-disk-manager`) is a separate program that comes with Anubus: a two-pane file manager for classic Macintosh disk images. Each pane shows a volume of a disk image or a folder on your computer, and you copy, move, rename, delete and edit files between them, with undo, and with saving that never damages the original image. It also makes blank floppy and hard disk images, packs and unpacks StuffIt archives, previews Mac pictures, text and resources, converts disk images to Anubus's space-saving sparse format, and builds boot ROMs from Apple's firmware updaters. It works on image files directly; the emulator does not need to be running.

## Contents

- [Starting the Disk Manager](#starting-the-disk-manager)
- [The window](#the-window)
- [What it can open](#what-it-can-open)
- [Moving around a pane](#moving-around-a-pane)
- [Copying and moving files](#copying-and-moving-files)
- [Editing a volume](#editing-a-volume)
- [Get Info](#get-info)
- [Exporting to your computer](#exporting-to-your-computer)
- [Importing from your computer](#importing-from-your-computer)
- [StuffIt and BinHex archives](#stuffit-and-binhex-archives)
- [Preview and Inspect](#preview-and-inspect)
- [Undo, redo and saving](#undo-redo-and-saving)
- [New blank disk images](#new-blank-disk-images)
- [Convert to Sparse](#convert-to-sparse)
- [Extract ROM](#extract-rom)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Limitations](#limitations)

## Starting the Disk Manager

From the source folder (see [Installation and Building](Installation-and-Building)):

```
cargo run --release -p mac-disk-manager
cargo run --release -p mac-disk-manager -- LEFT RIGHT
```

Or run the built program directly (`mac-disk-manager`, or `mac-disk-manager.exe` on Windows, in Cargo's `release` output folder).

| Command line | What it does |
|---|---|
| `mac-disk-manager` | Opens the window with both panes empty. |
| `mac-disk-manager LEFT` | Opens `LEFT` (a disk image or a folder) in the left pane. |
| `mac-disk-manager LEFT RIGHT` | Opens `LEFT` in the left pane and `RIGHT` in the right pane. Anything after the second path is ignored. |
| `mac-disk-manager --help` (or `-h`) | Prints the usage and exits. |
| `mac-disk-manager extract-rom UPDATE [OUT.rom] [--model NAME] [--force]` | Builds a boot ROM from an Apple firmware updater without opening a window. See [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates). |
| `mac-disk-manager mark-driver IMAGE [--check]` | Repairs a SCSI disk image made by an older Anubus so that it mounts beside another start-up disk. See [Command Line](Command-Line). |

You can also **drag files and folders from your computer's file manager onto the window**. A drop goes to the pane under the pointer (or to the active pane if the pointer's position is not known):

- dropped on a pane showing a disk image, the files are **copied onto the disk** (into the folder the pane shows);
- dropped on an empty pane or a pane showing a host folder, the first item is **opened** in that pane: a folder as a host folder, a file as a disk image.

Closing the window asks about any unsaved changes (Save, Don't Save, Cancel) for each pane that has them.

## The window

The window has two panes side by side, a row of commands under them, and a status line at the bottom.

**Each pane** has its own buttons along the top:

| Button | What it does |
|---|---|
| **Open Image...** | Pick a disk image file to show in this pane. |
| **Open Folder...** | Pick a folder on your computer to show in this pane. |
| **New Image...** | Make a blank floppy or hard disk image and open it in this pane (see [New blank disk images](#new-blank-disk-images)). |
| **Save** | Write this pane's changes to its image (enabled only when there are unsaved changes). Ctrl+S. |
| **Undo** / **Redo** | Step back or forward through this pane's changes. The tooltip names the step. |
| **Volume...** | Only for images with more than one volume (a partitioned disk, or a hybrid CD): open another volume of the same image. |
| **Close** | Close the pane (asks about unsaved changes). |

Under the buttons each pane shows its title (the image's folder and file name, or the host folder), a line such as `HFS, 1.2 MB of 40 MB free, 312 files, 25 folders`, and, in amber, **Read-only:** and the reason if the volume cannot be changed. Then come **Up**, the breadcrumb path (click any part to go there), and the file list.

The **active pane** has a highlighted border. Clicking in a pane makes it active, and Tab switches to the other one. The commands at the bottom always act **from the active pane**, and Copy and Move go **into the other pane**.

**The file list** has the columns Name, Size, Type, Creator and Modified. Click a column header to sort by it (click again to reverse); folders always come first. On a Mac volume, names sort in the order the Mac itself uses; host folders sort without regard to case. The Type column says `folder` for folders and `image` for disk image files on the host. Hidden host files are not listed.

Selecting: click selects one item, Ctrl-click adds or removes one, Shift-click selects a range. Double-click:

| Double-click on | Does |
|---|---|
| a folder | goes into it |
| a disk image file (in a host folder), or a `.bin`/`.hqx` that holds a disk image | opens that image in the same pane |
| a text file | opens the Preview window on its Text tab |
| a MacPaint or PICT picture | opens the Preview window on its Picture tab |
| any other file | opens Get Info |

**Right-click** on an item for a menu: Preview / Inspect..., View Text (text files), Get Info..., Rename..., Duplicate, Delete... (these four only on a disk image that can be changed), Export..., Extract Here and Extract to Other Pane (archives), Expand to Disk Image... (archives), Archive (StuffIt).... Archives also get a small **Expand...** button in their row.

**The command row** (it acts on the active pane's selection):

| Command | What it does | Key |
|---|---|---|
| **New Image...** | Make a blank disk image; it opens in the active pane. | |
| **Convert to Sparse...** | Copy a flat disk image into a sparse image (see [Convert to Sparse](#convert-to-sparse)). | |
| **Extract ROM...** | Build a boot ROM from an Apple firmware updater (see [Extract ROM](#extract-rom)). | |
| **Copy >>** / **<< Copy** | Copy the selection into the folder the other pane shows. The arrows point at the other pane. | F5 |
| **Move >>** / **<< Move** | Move the selection into the other pane. | F6 |
| **New Folder** | Make a folder in the folder the pane shows (asks for a name). | F7 |
| **Rename...** | Rename the selected item. | F2 |
| **Duplicate** | Copy the selection beside itself, named "name copy", "name copy 2" and so on, as the Finder does. | |
| **Delete...** | Delete the selection (asks first). | Delete |
| **Extract Here** | Unpack the selected archive into the folder this pane shows. | |
| **Archive...** | Pack the selection into a StuffIt archive. | |
| **Preview...** | Open the Preview / Inspect window on the selected file. | |
| **Get Info...** | Edit the selected item's Finder information. | Ctrl+I |
| **Export...** | Write the selection to a host folder you choose, in the export format. | |
| **Export as:** | The format used when files go from a disk image to your computer (see [Exporting to your computer](#exporting-to-your-computer)). The default is MacBinary II. | |

Buttons that cannot be used right now are greyed out (for example, New Folder on a host folder or a read-only volume).

The **status line** at the bottom says what the last command did ("Copied 3 file(s) and 1 folder(s) onto the disk.", "Saved ...", or what went wrong). Errors also appear in a small dialog with an OK button.

The window title lists both panes and starts with `*` when any pane has unsaved changes.

## What it can open

### Image files

The **Open Image...** dialog lists these extensions: `.dsk`, `.img`, `.image`, `.dc42`, `.hda`, `.hdv`, `.hfv`, `.iso`, `.toast`, `.cdr`, and, under "Wrapped disk images", `.bin` and `.hqx`. "All files" shows everything; the program decides what a file is from its contents, not its name (except for CDs, below).

| Container | Read | Write | Notes |
|---|---|---|---|
| Raw image (sectors only: `.dsk`, `.img`, `.hda`, `.hfv`...) | Yes | Yes | Bare volumes and Apple-partitioned disks. |
| Disk Copy 4.2 (`.image`, `.dc42`, many `.img`) | Yes | Yes | The 84-byte header is kept and its checksum recomputed when saving. |
| Anubus sparse image | Yes | Yes | The emulator's own format (see [Convert to Sparse](#convert-to-sparse)); saved through its chunk table, so it stays sparse. |
| Disk Copy 6 (NDIF) in MacBinary (`.img.bin`, `.smi.bin`), BinHex (`.hqx`), or as a data file with its AppleDouble `._` file | Yes | No (read-only) | Raw and ADC-compressed images. Images compressed with Apple's "KenCode" are refused with a message telling you to convert them. |
| A raw or Disk Copy 4.2 image wrapped in MacBinary or BinHex | Yes | No (read-only) | |
| CD images: `.iso`, `.toast`, `.cdr` | Yes | No (always read-only) | By extension: a CD image is never written. |
| `.dmg` | Only when it is a plain, uncompressed image, opened through "All files" | | Mac OS X disk images (UDIF) are not read, so `.dmg` files are not listed as images and a double-click in a pane does not open one. |

### File systems

| File system | Read | Write |
|---|---|---|
| HFS ("Mac OS Standard") | Yes | **Yes** |
| HFS Plus ("Mac OS Extended"), also inside an HFS wrapper | Yes | No: "HFS Plus volumes are read-only" |
| MFS (the original 400K floppy format; every file in the root) | Yes | **Yes**, on 400K floppies (no folders) |
| ISO 9660, with Joliet or Rock Ridge names and Apple's extensions (type, creator and resource forks) | Yes | No: "ISO 9660 volumes are read-only" |

Only HFS volumes can be changed. A read-only volume can still be browsed, previewed, exported and copied *from*.

### Partitioned disks and hybrid CDs

When an image holds more than one volume, opening it shows **Choose a Volume**, a list of its volumes, for example:

- `1: "MacOS" (Apple_HFS, 500 MB)` for each partition of an Apple-partitioned hard disk (the number is the partition's place in the map);
- `HFS (the Mac side): "MyCD", 600 MB` and `ISO 9660 (the PC side): "MYCD", 600 MB` for a Mac/PC hybrid CD.

Click one to open it, or Cancel. Later, the pane's **Volume...** button opens another volume of the same image. An image with a single volume opens straight away.

**An image can be open in only one pane at a time.** Opening it in the second pane is refused, with a message naming the pane that has it.

### Host folders

**Open Folder...** shows a folder of your computer. You can browse it, preview files in it, copy files from it onto a disk image, and copy from a disk image into it, but you cannot rename, delete or make folders in it here: "Host folders are changed with your file manager; copy files onto a disk image to edit them."

## Moving around a pane

- **Double-click** a folder to go into it.
- **Up** (or Backspace) goes up one folder.
- Click a name in the **breadcrumb path** to jump there. Deep host paths show the top and the last four levels.

## Copying and moving files

Select items in the active pane, make sure the other pane shows the folder you want them in, then press **Copy** (F5) or **Move** (F6). What happens depends on what the two panes show:

| From | To | Copy | Move |
|---|---|---|---|
| Disk image | Disk image | Everything is kept: both forks, type, creator, Finder flags, icon position, dates, lock. Folders go with their contents. | Copied, then deleted from the source volume. Save both disks to keep the result. |
| Disk image | Host folder | Written in the **Export as:** format (see below). Folders become host folders. | Exported, then deleted from the volume (save the volume to make the deletion permanent). |
| Host folder | Disk image | Read in, recognising MacBinary, BinHex and AppleDouble files (see [Importing](#importing-from-your-computer)). | Same as Copy: the host files are **left where they are**, because the volume is not saved yet. |
| Host folder | Host folder | Not done here: "Use your file manager to copy between host folders." | |

Names that already exist in the destination folder are given a number (`name 2`, `name 3`...) rather than replacing anything.

Copies between two images are linked until saved: the copied files' contents are still read from the source image when the destination is saved. So:

- **Save the destination before you change and save the source.** If the source image was saved in between, saving the destination is refused ("changed since files were copied from it: copy them again") and the destination file is left as it was.
- When you save a pane whose files were copied into the other, still unsaved, pane, the Disk Manager saves that other pane first, so the copy is never lost.

## Editing a volume

These commands need a volume that can be changed (an HFS volume in a writable image):

- **New Folder** (F7): asks for a name (default "untitled folder").
- **Rename...** (F2): select exactly one item.
- **Duplicate**: copies get new names ("name copy", "name copy 2").
- **Delete...**: asks "Delete N item(s) and everything in them? Undo brings them back until you save." Deleting a folder deletes everything inside it. Deleting the System Folder also clears the volume's "blessed" mark, so the disk no longer looks like a start-up disk.

**Names** you type must be valid Mac names: 1 to 31 characters (27 for a volume name), Mac Roman characters only, no colon, and not already used in that folder (the Mac compares names without regard to case and some accents). An invalid name keeps the dialog open so you can fix it.

Names that arrive from elsewhere (imports, copies, archives) are fitted instead: characters Mac Roman cannot hold become `_`, a colon becomes `-`, control characters are dropped, and the name is cut to 31 bytes keeping an extension of up to 8 characters.

Every change can be undone (see [Undo, redo and saving](#undo-redo-and-saving)). Nothing is written to the image file until you press **Save**.

## Get Info

Select one item on a disk image and press **Get Info...** (Ctrl+I), or double-click a file that is neither a folder, an image, text nor a picture. The dialog shows the item's name and these fields:

| Field | Meaning |
|---|---|
| **Type** | The four-character file type, such as `TEXT` or `APPL` (files only). Shorter codes are padded with spaces. Must be Mac Roman characters. |
| **Creator** | The four-character creator code, such as `ttxt` (files only). |
| **Label** | The Finder label: None, Essential, Hot, In Progress, Cool, Personal, Project 1, Project 2. |
| **Icon position** | Where the Finder draws the icon in its window: `v` (vertical) and `h` (horizontal). |
| **Created**, **Modified** | Dates as `YYYY-MM-DD HH:MM`, in **UTC**. A date that does not parse keeps the dialog open. |
| **Locked** | The file's lock (files only). |
| **Invisible** | Hidden by the Finder. |
| **Inited (the Finder has placed it)** | The Finder has given the item a position. |
| **Has bundle** | The file has a `BNDL` resource (applications and some documents). Turning it on can make the Finder read new icons. |
| **Custom icon** | The item uses its own icon resource. |
| **Alias** | The file is an alias. |
| **Stationery** | The document opens as a template. |
| **Name locked** | The Finder will not let the name be changed. |
| **Shared** | The application can run more than once on a server. |

Press OK to apply (the change can be undone) or Cancel. Folders have no type, creator or lock; their other fields work as for files.

## Exporting to your computer

Files leave a disk image in the format chosen in **Export as:** (the same list is in the Disk Explorer inside the emulator). The format matters because Mac files have two forks and Finder information that ordinary files on Windows and Linux cannot hold.

| Format | Files written | What is kept |
|---|---|---|
| **MacBinary II (.bin)** (default) | `name.bin` | Everything: both forks, type, creator, Finder flags, icon position, dates, lock. |
| **MacBinary III (.bin)** | `name.bin` | As MacBinary II; marked as version III. |
| **BinHex 4.0 (.hqx)** | `name.hqx` (a text file) | Name, type, creator, Finder flags and both forks. No dates or icon position. |
| **AppleDouble (name + ._name)** | `name` (the data fork) and `._name` (the rest) | Everything, including the backup date. Matches what macOS writes on non-Mac disks. |
| **Data fork only** | `name` | The data fork only. Resource forks are dropped (the status line counts how many). Use this for plain text, pictures and other files you want to open on your computer. |

Folders become host folders. Names are made safe for Windows and Linux: characters Windows forbids become `_`, trailing dots and spaces are removed, and device names such as `CON` or `COM1` get a `_` in front. If a file of the same name with **different** contents is already there, the new one is written as `name (2)`; if one with the **same** contents is there, it is left alone, so exporting twice changes nothing.

Ways to export:

- **Export...** (command row or right-click): choose a host folder and the selection is written there.
- **Copy** or **Move** with a host folder in the other pane.

## Importing from your computer

When files go from a host folder (or a drop from your file manager) onto a disk image, each file is recognised:

| Host file | Becomes |
|---|---|
| MacBinary II or III (any name), MacBinary I (only when named `.bin` or `.macbin`) | The Mac file inside, with both forks and its Finder information. |
| BinHex (`.hqx`, or any file with the BinHex line near its start) | The Mac file inside. |
| An AppleDouble pair, `name` with `._name` | One Mac file with both forks. A lone `._name` becomes a file with only a resource fork. |
| Any other file | A file holding the data as its data fork, typed by its extension where known (`.txt` becomes `TEXT`/`ttxt`, `.sit` becomes `SIT!`/`SIT!`, and so on), else `????`/`????`. Dated by its host modification time. |

Folders are read with everything in them. `.DS_Store`, `Thumbs.db` and `desktop.ini` are skipped. Names are fitted to HFS as described above, and numbered when taken.

## StuffIt and BinHex archives

The Disk Manager reads StuffIt archives itself, so you do not need StuffIt Expander inside the Mac.

**Reading.** Classic StuffIt (1.5 to 4) and StuffIt 5 archives, including folders, `.sea` self-extracting StuffIt archives, and archives wrapped in BinHex (`.sit.hqx`) or MacBinary (`.sit.bin`). Compression methods 0, 1, 2, 3, 13 and 15 (Arsenic) are supported, and every fork's checksum is checked. Methods 5, 8 and 14, encrypted archives, and StuffIt X (`.sitx`) are not read: the message names the reason. DiskDoubler and Compact Pro archives are not read.

An item counts as an archive when its name ends `.sit`, `.hqx`, `.sea` or `.bin`, or its type is `SIT!`, `SITD` or `SIT5`; whether it really is one is found out when you use it.

**Extract Here** (command row or right-click) unpacks the selected archive into the folder its pane shows:

- on a disk image, the items go in with all their Finder information (undoable; save to keep them);
- in a host folder, they are written in the **Export as:** format.

**Extract to Other Pane** (right-click) unpacks into the folder the other pane shows.

**Expand to Disk Image...** (right-click, or the **Expand...** button in the row) makes a **new disk image** from an archive, for when you want a disk the emulator can mount:

- if the archive carries exactly one disk image (a Disk Copy image inside a `.sit`, for example), that image is what you get;
- otherwise the files go on a new HFS volume named after the archive; a single top folder becomes the volume itself.

A save dialog suggests a name in the archive's folder that is not taken (`name.dsk`, then `name-expanded.dsk`, `name-expanded 2.dsk`). The new image opens in the **other** pane. It refuses to write over an image either pane has open.

**Archive...** packs the selection (items on a disk image, or host files and folders) into a **classic StuffIt** archive that StuffIt 1.5 and later and every StuffIt Expander can open, from System 6 to Mac OS 9. The dialog asks for:

| Setting | Choices |
|---|---|
| **Name** | The archive's name (`.sit` is added). |
| **Compression** | LZW (method 2), or None (method 0). A fork is stored uncompressed when compressing would not make it smaller. |
| **Save as** | `.sit`, `.sit.bin (MacBinary)` or `.sit.hqx (BinHex)`. |

The archive goes into the folder the other pane shows (onto a disk image, undoable, or into a host folder); when the other pane is empty, a save dialog asks where. Every archive is read back and compared before it is written. The format keeps type, creator, Finder flags and the two dates, but not icon positions, the lock or the backup date. Host files that are MacBinary, BinHex or AppleDouble go in as the Mac files they hold.

## Preview and Inspect

Select one file and press **Preview...**, choose **Preview / Inspect...** from the right-click menu, or double-click a text or picture file. The Preview window shows the file (both forks are read into memory) with these tabs:

| Tab | Shows |
|---|---|
| **Picture** | MacPaint documents (`PNTG`, `.mac`, `.pntg`) and PICT files (`PICT`, `.pict`, `.pct`), versions 1 and 2. |
| **Text** | The data fork as text: Mac Roman with Mac line endings for files on a volume; UTF-8 (or Mac Roman if not valid UTF-8) for host files. At most 4 MB is shown. The text can be selected and copied. |
| **Resources** | The resource fork's map: every resource's type, ID, name and attributes. Pick one to see it drawn (if it is a picture or icon) above its hex dump. `*` marks resources that are pictures. **Pictures only** hides the rest. |
| **Data fork (hex)** | The data fork as a hex dump. |
| **Resource fork (hex)** | The resource fork as a hex dump. |

The window opens on the most useful tab: an application, for example, opens on Resources with its first icon picked.

**Pictures** can be zoomed (1x to 8x, over a grey backing so transparent pixels show) and saved with **Export PNG...**. Drawn resource types: `ICON`, `ICN#`, `ics#`, `icl4`, `icl8`, `ics4`, `ics8`, `SICN`, `cicn`, `PICT` and `PNTG`. PICT drawing covers bitmaps and pixmaps (1 to 32 bits a pixel); lines, shapes, text, patterns and QuickTime-compressed images are skipped, and a note says how many things were not drawn.

**Resource attributes** are shown as letters: S system heap, P purgeable, K locked, R protected, L preload, C changed, Z compressed. System 7's compressed resources are listed and shown as stored; they are not decompressed.

Host files are decoded first: previewing a `.bin`, `.hqx` or AppleDouble pair shows the Mac file inside, resources and all. The Preview window does not block the main window; close it with **Close**.

## Undo, redo and saving

**Undo and redo** are per pane and per volume: up to 100 steps. Each step's tooltip names it ("Undo Rename"). A change that fails leaves the volume as it was. **Saving clears the history** of that pane.

**Saving** never writes into the image in place. When you press Save (Ctrl+S):

1. The Disk Manager checks that the image file is exactly as it was when opened (same length and modification time). If another program (for example Anubus, with the disk mounted in a running Mac) has changed it, the save is refused: "the image file was changed by another program since it was opened". Close the pane, and reopen the image to start again from what is on disk.
2. It copies the image to `<file>.tmp` and writes the volume again into the copy. The partition map, drivers and other partitions are untouched.
3. It reads the copy back and checks every folder and file (names, types, fork lengths) against what it meant to write. If anything differs, the copy is deleted and the original is untouched ("the written volume didn't check out").
4. It renames the original to `<file>.bak` (replacing an older `.bak`) and the copy to the original's name.

So after a save **the previous version is always in `<file>.bak`**. The status line reports the number of files and folders, the free space, and the backup's name.

Because the whole volume is written again, saving a large disk takes seconds, not an instant.

**Do not edit an image the emulator is using.** Shut down the Mac (or eject the disk) first. The Disk Manager refuses to save over a file that changed after it opened it, but it cannot stop the emulator writing to a file it has saved.

Closing a pane, opening something else in it, or quitting with unsaved changes asks **Save**, **Don't Save** or **Cancel**.

## New blank disk images

**New Image...** (in the command row, or in a pane's own row to open the result in that pane) opens the **New Disk Image** dialog:

| Setting | Choices |
|---|---|
| **Volume name** | The new volume's name (default "Untitled"). |
| **Size** | 400K floppy (single-sided), 800K floppy (double-sided), 1.44 MB floppy (high density), 20 MB, 40 MB, 80 MB, 250 MB, 500 MB, 1 GB or 2 GB hard disk, or **Hard disk of** any size from 1 to 2000 MB. |
| **File system** (400K floppies) | **MFS (Macintosh 128K, 512K)**, the default, or **HFS (Plus and later)**. The 128K and 512K read MFS only. Every other size is HFS. |
| **File** (floppies) | Raw sectors (`.dsk`) or Disk Copy 4.2 (`.image`). Anubus's drives and Disk Copy read both. |
| **Driver** (hard disks) | The SCSI driver to put on the disk: **Choose...** a driver file (such as `apple_scsi_driver.bin`) or a partitioned disk image to take the driver from, or **None**. |

A line in the dialog says which Macs the disk you chose is for, and which cannot read it.

Press **Create...**, choose where to save, and the new image opens in the pane. A new image never replaces an existing file: pick a new name if asked.

**What you get:**

- **Floppies:** an empty volume, HFS or (400K) MFS. A blank floppy has no boot blocks, as Apple's own initialisation leaves it; the Mac writes boot blocks when a System Folder is installed. (On a 68k Mac that also has a hard disk, Anubus holds a blank floppy in drive 1 back until the Finder is running, so the ROM does not eject it as a failed start-up disk.)
- **Hard disks:** an Apple-partitioned disk (`.hda`): a partition map, the driver partition and one HFS partition named after the volume. Only the volume's structures are written, so even a 2 GB disk is made at once.

**The driver.** The driver is Apple's code; the Disk Manager does not contain one. It looks for `disks/apple_scsi_driver.bin` next to where it was started or built and fills it in when found; otherwise **Driver:** says "none". Without a driver, the Disk Manager can still read the disk, but **a 68k Mac will neither start from nor mount it** until a driver is installed with Apple HD SC Setup or Drive Setup. [Disk Images and Drives](Disk-Images-and-Drives) explains where the driver comes from.

**Sizes.** HFS addresses at most 65,535 allocation blocks, so the blocks get larger as the disk does. Above 2 GB the blocks pass 32 KB, which classic Mac OS before System 7.5 cannot use; that is why 2000 MB is the largest size here. For bigger disks for the Power Macs, use the emulator's **Large and blank** disks and initialise them with Drive Setup (see [Disk Images and Drives](Disk-Images-and-Drives)).

**Power Macs.** These blank disks carry a SCSI driver. The Beige G3 and the G4 start from ATA disks, which need Apple's ATA driver from Drive Setup; a disk on the PCI SCSI card needs a SCSI Manager 4.3 driver from Drive Setup. For those, make the disk in the emulator and initialise it in the Mac (see [Disk Images and Drives](Disk-Images-and-Drives) and [Expansion Cards](Expansion-Cards)).

## Convert to Sparse

Anubus reads a **flat** (raw) hard disk image whole into memory at every start, and writes it back when it changed: a 10 GB image costs 10 GB of RAM. A **sparse** image is used in place: only the parts the Mac reads are read, and its writes go straight to the file. Sparse files also leave out empty space, so a mostly empty disk takes little room on your drive.

**Convert to Sparse...** copies a flat image into a new sparse image:

1. Show the image in the active pane (or have nothing open there, and you will be asked to pick one).
2. Press **Convert to Sparse...** and choose where to save. The default is `<name>.sparse.hda` beside the original.
3. A progress window shows the copy; **Cancel** stops it and writes nothing.
4. At the end, a message gives the disk size, the size of the new file, the space saved, and how many 1 MB chunks hold data.

The original is never changed. Point your configuration's drive at the new file to use it (F12 > **Drives**).

It refuses: a pane with unsaved changes (save or discard first), a destination that exists, is the original, or is open in a pane, an image that is already sparse, and images that are not flat (Disk Copy 4.2, NDIF, CD images). A source whose size is not a whole number of 512-byte blocks is not a disk image and is refused.

The space saved is the part of the disk that was never written (or is all zeros). A flat image that a Mac has filled and then freed keeps its old bytes, so converting does not shrink it much; what converting always saves is the memory and the write-back at each start.

The emulator's **Drives** page points out every flat hard disk image larger than 256 MB and suggests this command.

## Extract ROM

**Extract ROM...** builds the boot ROM held in one of Apple's Open Firmware updaters (for example the G3 Firmware Update 1.1 for the Blue and White G3, or the G4 Firmware Update 4.2.8 for the Power Mac G4). You choose the updater (the `.smi` as downloaded in MacBinary or BinHex, its `.sit`, the decoded image, or the firmware file itself); if it holds the ROMs of several machines a list asks which; every section's checksum is verified; then you choose where to save the `.rom`. The suggested name is the machine's name and the ROM's CRC32. Nothing is written if any check fails.

The full procedure, the command-line form and the updaters known to work are on [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates).

## Keyboard shortcuts

The shortcuts act on the active pane. They are ignored while a dialog is open or a text field has the keyboard. Ctrl is the Command key on macOS.

| Key | Action |
|---|---|
| Ctrl+S | Save |
| Ctrl+Z | Undo |
| Ctrl+Y | Redo |
| Ctrl+I | Get Info |
| F2 | Rename |
| F5 | Copy to the other pane |
| F6 | Move to the other pane |
| F7 | New Folder |
| Delete | Delete |
| Backspace | Up one folder |
| Tab | Make the other pane active |
| Enter | OK in the name dialog |

## Limitations

- **Only HFS volumes and 400K MFS floppies can be changed.** An MFS disk has no folders: copy the files themselves. HFS Plus and ISO 9660 volumes, CD images (`.iso`, `.toast`, `.cdr`) and wrapped images (Disk Copy 6 NDIF, MacBinary or BinHex) are read-only. Nothing in Anubus writes HFS Plus.
- Volumes are rewritten whole when saved, so saving a big disk takes a while. A rewritten volume has no bad-block records.
- Host folders are read-only here: use your file manager to change them.
- An image can be open in only one pane at a time.
- Disk images are opened by reading them; very large images need the memory for it.
- Disk Copy 6 images compressed with KenCode, StuffIt X, DiskDoubler and Compact Pro archives, and compressed Mac OS X `.dmg` files are not read.
- Segmented Disk Copy images (`NAME_01ofNN.smi.bin` followed by `.part.bin` files) are not joined.
- Host file names that Mac Roman cannot hold come in with `_` in place of those characters.
- Not yet tested: a `.bin` or `.hqx` written here opened by StuffIt Expander or BinHex 4 inside an emulated Mac (an archive made by **Archive...** was opened by StuffIt Expander 4.0.2 in a IIci); AppleDouble files from a real macOS volume; a real Mac/PC hybrid CD; a rewritten HFS volume starting a Power Mac.

See also: [Moving Files](Moving-Files) for every other way to get files in and out of an emulated Mac, and [Disk Images and Drives](Disk-Images-and-Drives) for using images in the emulator.
