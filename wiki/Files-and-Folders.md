# Files and Folders

Anubus keeps everything it reads and writes under one folder, its **home**: configurations, ROMs, disk images, PRAM, save states, screenshots, recordings and printouts. This page says how the home folder is found, what each folder under it holds, when each file is written and whether it can be deleted, how paths in a configuration are read, and what to copy to back up an installation or move it to another computer.

## The home folder

At start-up Anubus chooses its home once, the first of these that applies:

1. The folder named by the environment variable `ANUBUS_HOME`, if it is set and not empty.
2. The nearest folder at or above the executable that holds a `configs/` or a `roms/` folder. A build in the checkout's own `target/` finds the checkout this way; so does a copy of `mac-desktop` in a folder with its own `configs/` or `roms/` beside it.
3. The checkout the program was built from, while that folder still exists (for a build whose output is somewhere else).
4. The executable's own folder.

For most people who build from source, the home is therefore the checkout. See [Installation and Building](Installation-and-Building#the-folders-the-app-uses) for the same list with the folders' origins.

The Anubus Disk Manager has no home folder and keeps no settings: it reads and writes only the files you open or name in it.

## At a glance

All paths are relative to the home folder. `<model>` is a model id such as `iici` or `g3beige` (listed on [Configuration Profiles](Configuration-Profiles#model-ids)).

| What | Where | Written when | Safe to delete? |
|---|---|---|---|
| Configurations | `configs/<name>.toml` | A default one per model and preset at the first start; yours when you press **Save** or **Save As...** | It is your settings: deleting one loses that Mac's setup. A deleted default is not written again. |
| The configuration used last | `configs/.last` | At start-up (not when command-line options changed the configuration for that run), and when a configuration is loaded, taken with **Start** or **Apply**, or saved | Yes. Anubus then opens on another saved configuration. |
| The list of defaults already written | `configs/.seeded` | At every start | Yes, but every default configuration that is missing is then written again. |
| The Mac OS desktop's last size | `configs/desktop-<model>.txt` | When the **Desktop (CRT)** scale detects the desktop's size | Yes. It is detected again. |
| ROMs | `roms/` and its sub-folders | Never by the emulator: you put them there | No: nothing starts without them. |
| PCI cards' expansion ROMs | `roms/PowerPC/expansion/` | Never: you put them there | No, if a card of yours needs one. |
| PRAM | `pram/pram-<model>.bin` | Within a few seconds of the Mac changing it, and when disks are written back | Yes, with Anubus closed: that is "zapping the PRAM". |
| NVRAM (G3, G4, 8500) | `pram/nvram-<model>.bin` | When disks are written back (eject, restart, quit), if it changed | Yes, with Anubus closed. Open Firmware's settings, such as the start-up device, go back to their defaults. |
| Disk images | `disks/` by convention; anywhere you like | By the running Mac (see below) | No: these are your Macs' disks. |
| Apple's SCSI driver | `disks/apple_scsi_driver.bin` | Never: you supply it | No, if you use bare volumes or shared folders on the SCSI Macs. |
| Shared host folder images | `disks/hostfolders/<folder>_ID<n>.hda` and `<image>.pack.toml` | When a shared folder is packed; the record again after each copy back | Yes, after a normal quit (see below). |
| Save states | `states/quick-<configuration name>.state`; named states where you save them | `F5`; **Save State...** | Yes. |
| Screenshots and recordings | `captures/<model>-YYYYMMDD-HHMMSS.png` and `.mp4` | **Save Screenshot to File...**, **Record Video to File...** | Yes. |
| Printouts | `prints/YYYYMMDD-HHMMSS-...` | When a print job finishes | Yes. |
| The timing log | The file you name (`timing.log` is suggested) | Once a second while the log is on | Yes. |
| The Quadra chime | `sounds/quadra_chime.wav` | Never: you supply it, if you want it | Yes. The Quadras then start silently. |

Anubus makes `configs/`, `pram/`, `states/`, `captures/`, `prints/` and `disks/hostfolders/` itself when it first needs them. `roms/`, `disks/` and `sounds/` are yours to make.

## `configs/`: configurations

Each `.toml` file is one Mac. The first start writes a default configuration for each model and one for each preset; **Save** and **Save As...** on **F12 > Configurations** write yours. A configuration that exists is never overwritten by the defaults. The keys, the presets and how the start-up configuration is chosen are on [Configuration Profiles](Configuration-Profiles).

Three kinds of small file sit beside them:

| File | Holds |
|---|---|
| `.last` | The path of the configuration used last, for `--last` and for what the chooser shows first. |
| `.seeded` | The names of the default configurations Anubus has written, so that one you delete stays deleted. |
| `.folders` | The folder last used in the dialogs for floppy, hard disk, CD-ROM and other disk images (one each). |
| `desktop-<model>.txt` | One line, `WIDTHxHEIGHT`: the Mac OS desktop's size last seen on that model, so that a window using the **Desktop (CRT)** scale opens at that size straight away (see [Display and Video](Display-and-Video#scale)). |

## `roms/`: ROM files

Put ROM files anywhere under `roms/`. The file names do not matter: a ROM is recognised by its contents. A configuration's `rom` path is tried first; when that file is not there, Anubus takes the best ROM for the model found under `roms/` and under the configuration's extra ROM folders (`rom_search`, **Extra ROM folders** on **F12 > CPU, ROM & RAM**). The rules of the scan (which file endings, how deep, the folder layout the default configurations name) are on [ROMs](ROMs#where-rom-files-go).

`roms/PowerPC/expansion/` is separate: it holds the expansion ROMs of PCI cards, and only that folder itself is read, not its sub-folders. A card that needs a ROM takes the file chosen for its slot, or else the first fitting file there. See [ROMs](ROMs#expansion-rom-files-for-pci-cards) and [Expansion Cards](Expansion-Cards#expansion-rom-files).

Anubus never writes to `roms/`. The Disk Manager's **Extract ROM...** writes a boot ROM to the file you name, which is usually one in `roms/PowerPC/` (see [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates)).

## `pram/`: PRAM and NVRAM

Each model has its own file, as each real Mac has its own chip.

| File | Models | Holds |
|---|---|---|
| `pram-<model>.bin` | All but those below | The parameter RAM, 256 bytes: the settings a Mac keeps while switched off. |
| `nvram-g3beige.bin`, `nvram-g3bw.bin`, `nvram-g4yikes.bin`, `nvram-g4sawtooth.bin`, `nvram-pm8500.bin` | Both G3s, both G4s, the Power Macintosh 8500 | The NVRAM: Open Firmware's settings and the PRAM. |

The PRAM file is written within a few seconds of the Mac changing its PRAM (a control panel, for example) and again when disks are written back. The NVRAM file is written when disks are written back (on eject, restart and quit), if it changed.

Two instances of Anubus running the same model use the same file.

To zap the PRAM, quit Anubus and delete the model's file (see [Troubleshooting and FAQ](Troubleshooting-and-FAQ#how-do-i-zap-the-pram)). Files that older versions kept in `configs/` (`pram.bin`, `pram-*.bin`, `nvram-*.bin`) are moved to `pram/` the first time the folder is needed; one already in `pram/` is kept.

## `disks/`: disk images

Disk images can live anywhere, since a configuration names each by its path; `disks/` is the conventional place, and the file dialogs for disks start there. The default configurations start with empty drives, except the SE and Classic ones named after a system, which name images in it.

**A running Mac writes to its disk images.** A sparse image takes every write as it happens; a flat image is written back on eject, restart, configuration changes and quit. CD images and Disk Copy 4.2 and MacBinary floppy images are never written. The details are on [Disk Images and Drives](Disk-Images-and-Drives#how-and-when-images-are-written). Keep copies of images you care about.

Two files in `disks/` have a special role:

- `disks/apple_scsi_driver.bin` is Apple's SCSI driver, which you supply. Anubus uses it to wrap a bare volume and to build a shared folder's disk on the SCSI Macs, unless the configuration names another file (`scsi_driver`). See [Disk Images and Drives](Disk-Images-and-Drives#partitioned-disks-bare-volumes-and-the-apple-scsi-driver).
- `disks/hostfolders/` holds the images of shared host folders (next section).

### Shared host folders: `disks/hostfolders/`

A folder shared with the Mac (see [Moving Files](Moving-Files#a-shared-host-folder-two-way)) is packed into a sparse disk image:

| File | What it is |
|---|---|
| `disks/hostfolders/<folder>_ID<n>.hda` | The image the Mac uses. `<folder>` is the folder's name fitted to a Mac volume name, with spaces and `/` replaced by `_`; `<n>` is the ID the disk sits at. Example: `Shared_Stuff_ID1.hda`. |
| `disks/hostfolders/<folder>_ID<n>.hda.pack.toml` | A record of what was packed: the folder's path, a fingerprint of its listing (names, sizes, modification times), which host file became which Mac file, and the volume's catalog when folder and image last agreed. |
| `...hda.partial` | An image still being written. It is renamed to the image's name only when it is complete, and removed when a pack is cancelled. |

With the record, an unchanged folder is not packed again at the next start: the image is reused as it is, with everything the Mac wrote to it. The folder is packed again when its listing changed on the host, when the image is missing or damaged, or when the record is missing.

Is it safe to delete them? After a normal quit, yes: what the Mac changed has been copied back to your folder, and the image is built again at the next start (which takes a while for a large folder). After a crash, do not delete them first: the Mac's changes may still be only in the image, and the next start copies them back with the help of the record. A `.partial` file left behind by a crash is an incomplete image and can be deleted while Anubus is not running.

## `states/`: save states

| File | Written by |
|---|---|
| `states/quick-<configuration name>.state` | `F5` (**Quick Save (F5)**). One per configuration; each save replaces it. |
| `<configuration name> YYYY-MM-DD HH.MM.SS.state` | **Save State...**. This is the suggested name, and `states/` the folder the dialog opens in; you can save anywhere. |

In both names, characters that Windows does not allow in file names are replaced by `-`. A state can be large: it carries the Mac's memory and its flat hard disks. States are tied to a version of Anubus and to the ROM, so they are save points, not backups. See [Save States](Save-States).

## `captures/`: screenshots and recordings

**Save Screenshot to File...** and **Record Video to File...** on **F12 > Capture & States** open their dialogs in `captures/` with the name `<model>-YYYYMMDD-HHMMSS.png` or `.mp4` (the host's local time). You can save elsewhere. **Open Captures Folder** opens the folder. See [Display and Video](Display-and-Video#screenshots).

The environment variables `MAC_SCREENSHOT=file.png` and `MAC_RECORD=file.mp4` write to exactly the file they name; a relative name there is relative to the current directory, not to the home folder.

## `prints/`: printouts

The virtual printers save each finished job here, with a time stamp in UTC:

| Files | From |
|---|---|
| `YYYYMMDD-HHMMSS-NN.imagewriter`, `YYYYMMDD-HHMMSS-NN-p1.png`, `-p2.png`... | The virtual ImageWriter: the raw bytes, and a picture of each page with ink on it. |
| `YYYYMMDD-HHMMSS-psNN.ps`, `.txt`, and `.pdf` when Ghostscript is installed | The virtual LaserWriter: the PostScript, a summary, and a PDF. |

`NN` counts the jobs of the session. **Open Prints Folder** on **F12 > Sound, Network & Input** opens the folder. See [Printing](Printing#the-files).

## The timing log

The once-a-second timing log is the only log file Anubus writes, and only when asked (see [Debug Drawer](Debug-Drawer#the-timing-log)). Where it goes depends on who asked:

| Turned on by | File |
|---|---|
| `MAC_TIMING_LOG=file` | That file; a relative name is relative to the current directory. |
| `MAC_TIMING` | No file: the lines go to standard error. |
| **Write the per-second timing log (MAC_TIMING) to a file** on **F12 > Advanced** | The file in the field beside it (`timing_log_path` in the configuration), read like the configuration's other paths: a relative name is relative to the home folder. **Browse...** starts in the home folder and suggests `timing.log`. |

The file is appended to and never emptied, so it grows for as long as the log is on. Delete it whenever you like.

Everything else Anubus reports (the renderer in use, warnings, `capture:` and `timing:` messages) goes to standard error, the terminal it was started from, and is not kept in a file.

## `sounds/`

Optional. `sounds/quadra_chime.wav` is a recording of the Quadra start-up chime that Anubus plays for the Quadras; without it they start silently. See [Sound](Sound).

## How paths in a configuration are read

- An absolute path is used as it is.
- A relative path (`disks/System_7.0.1.hda`, `roms/68040/...`) starts at the home folder, whatever the current directory is. The same holds for relative paths given on the command line (`--disk disks/x.dsk`).
- When Anubus saves a configuration, it writes a path inside the home folder as a relative one, with forward slashes, and a path outside it in full.
- `configs/.last` is kept the same way.

So a home folder whose configurations name only files inside it can be moved or copied as a whole, and every path still works. See [Configuration Profiles](Configuration-Profiles#paths).

## Backing up, and moving to another computer

What to keep, in order of importance:

| Folder | Why |
|---|---|
| `disks/` (and any image kept elsewhere) | Your Macs' disks: the installed systems, programs and documents. Nothing else can rebuild them. |
| `roms/` | Your ROM dumps, expansion ROMs and built boot ROMs. |
| `configs/` | Your configurations. |
| `pram/` | Each Mac's settings (and on the G3 and G4, Open Firmware's). Small; a Mac starts with fresh ones without it. |
| `sounds/` | The chime recording, if you have one. |
| `states/`, `captures/`, `prints/` | Only if you want them. A state loads only in the same version of Anubus with the same ROM. |

Quit Anubus before copying (or at least shut the Macs down), so that every disk image is written back and complete.

To move to another computer:

1. Build Anubus there (see [Installation and Building](Installation-and-Building)).
2. Copy the folders above into the new home folder (the new checkout, or the folder you point `ANUBUS_HOME` at).
3. Check the configurations for absolute paths: disks or ROMs kept outside the home folder, extra ROM folders, shared host folders and a timing log file are written in full and have to be changed by hand (or on the F12 pages) if they are somewhere else on the new computer.

`disks/hostfolders/` need not be copied if the shared folders were synced by a normal quit: the images are built again from the folders.

Not yet tested: carrying a save state from one computer to another.

## A second copy of the app

Running Anubus twice from the same place gives two instances with **the same home**. They share everything on this page:

- `configs/.last` holds whichever configuration either of them loaded or saved last.
- Two instances running the same model use the same PRAM or NVRAM file.
- Two instances running a configuration of the same name use the same quick state file.
- **Do not let both use the same disk image**: each would overwrite the other's changes (see [Troubleshooting and FAQ](Troubleshooting-and-FAQ#can-i-run-two-copies-of-anubus-at-once)).

A copy of the executable placed somewhere else follows the order at the top of this page:

| The copy | Its home |
|---|---|
| Has a `configs/` or `roms/` folder beside it (or in a folder above it) | That folder: a separate, portable installation with its own configurations, PRAM and states. |
| Has neither, on the computer it was built on | The checkout it was built from, while that exists: it shares everything with the original. |
| Has neither, and the checkout is gone or on another computer | Its own folder; `configs/` and the rest are made there. |
| Is started with `ANUBUS_HOME` set | The folder named, whatever is beside it. |

To make a separate installation, for example `C:\Anubus`: put `mac-desktop` there, make `roms/` beside it with your ROMs, and start it. A copied app's choice of home is covered by the automated tests; it is not yet tested by hand in a window.

## Environment variables that change locations

| Variable | Changes |
|---|---|
| `ANUBUS_HOME=folder` | The home folder, and with it every folder on this page. |
| `MAC_TIMING_LOG=file` | Where the timing log is written (and turns it on). |
| `MAC_SCREENSHOT=file.png`, `MAC_RECORD=file.mp4` | Where a scripted screenshot or recording is written. |
| `MAC_FFMPEG=path` | Which `ffmpeg` program records video, when it is not on the `PATH`. |
| `CARGO_TARGET_DIR` (Cargo's own) | Where a build puts the executables. This matters for step 2 of the home folder's order: an executable outside the checkout no longer finds the checkout by looking above itself, and falls to step 3. |

`ANUBUS_FIXTURES_DIR` concerns only the test suites; the app itself never looks there. All of the app's variables are listed on [Command Line](Command-Line#environment-variables).

## See also

- [Installation and Building](Installation-and-Building): building, and the folders' origins.
- [Configuration Profiles](Configuration-Profiles): the configuration files and their keys.
- [ROMs](ROMs): how ROMs are found and recognised.
- [Disk Images and Drives](Disk-Images-and-Drives): image formats and when they are written.
- [Troubleshooting and FAQ](Troubleshooting-and-FAQ): where a file went, and other common questions.
