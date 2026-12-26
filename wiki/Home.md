# Anubus

Anubus is an emulator of classic Macintosh computers, written in Rust. It runs Apple's own ROMs and system software unmodified, on machines from the 1984 Macintosh 128K to the Power Macintosh G4, and from System 1.1 to Mac OS 9.2.2 and Mac OS X 10.2. This wiki explains how to build it, how to get a Mac running, and how to use every part of the application. It is written for people who want to run old Mac software, not for people reading the source.

## What is included

| Part | Program | What it is |
|---|---|---|
| **Anubus** | `mac-desktop` | The emulator: a native desktop application for Windows and Linux (macOS is not yet tested). One window shows the Mac's screen; **F12** opens the settings window, where everything is configured. See [Getting Started](Getting-Started). |
| **Anubus Disk Manager** | `mac-disk-manager` | A two-pane file manager for Macintosh disk images: copy files in and out, create blank floppies and hard disks, edit Finder info, and build boot ROMs from Apple's firmware updaters. See [Disk Manager](Disk-Manager). |
| **Web frontend** | `mac-web` | A WebAssembly build of the Macintosh SE and Classic that runs in a browser. See [Web Frontend](Web-Frontend). |

The Cargo packages keep their working names: `mac-desktop` is Anubus and `mac-disk-manager` is the Anubus Disk Manager. Window titles say "Anubus" and "Anubus Disk Manager".

## The machines at a glance

Thirty-one models can be chosen in the app. The full list, with each model's ROM, memory sizes, drives and known limits, is on [Supported Machines](Supported-Machines).

| Family | Models | Systems known to start |
|---|---|---|
| 68000 compact Macs | Macintosh 128K, 512K, Plus, SE, SE FDHD, Classic | System 1.1 (128K/512K); System 6.0.3 to 7.0.1 and later on the others |
| 68030 Macs | SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III | System 6.0.3 to 7.5.3, depending on the model |
| 68040 Macs | Quadra 700, 900, 950, 650, 800, 610; Centris 610, 650; LC 580 / Performa 580CD | System 7.0.1 to Mac OS 8.1, depending on the model |
| NuBus Power Macs | Power Macintosh 6100/60, 7100/66, 8100/80 | System 7.5.3 |
| PCI Power Macs | Power Macintosh 8500/120 | System 7.5.3 |
| G3 | Power Macintosh G3 (Beige), G3 (Blue & White) | Mac OS 8.5 to 9.2.2; Mac OS X 10.2 on the Blue & White (not yet tried by hand in the app) |
| G4 | Power Macintosh G4 (PCI Graphics), G4 (AGP Graphics, "Sawtooth") | Mac OS 9.2.2; Mac OS X 10.2 (on the PCI Graphics model not yet tried by hand in the app) |

## Start here

If you are new, read these pages in order:

1. [Installation and Building](Installation-and-Building): install Rust and build the two programs.
2. [Getting Started](Getting-Started): the first launch, the configuration chooser, and your first boot.
3. [ROMs](ROMs): which ROM file each Mac needs and where to put it. For the Blue & White G3 and the G4, see [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates).
4. [Disk Images and Drives](Disk-Images-and-Drives): floppy and hard disk images, creating blank disks.
5. [Installing Mac OS](Installing-Mac-OS): putting a system onto a blank disk.

If something goes wrong, look at [Troubleshooting and FAQ](Troubleshooting-and-FAQ), and if that does not settle it, [Reporting Problems](Reporting-Problems) says what to send and where. Unfamiliar words are in the [Glossary](Glossary).

## All pages

**Getting going**
- [Installation and Building](Installation-and-Building)
- [Getting Started](Getting-Started)
- [Supported Machines](Supported-Machines)
- [Tested Software](Tested-Software)
- [Command Line](Command-Line)
- [Troubleshooting and FAQ](Troubleshooting-and-FAQ)
- [Web Frontend](Web-Frontend)
- [Glossary](Glossary)
- [Reporting Problems](Reporting-Problems)

**ROMs**
- [ROMs](ROMs)
- [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates)

**Disks and system software**
- [Disk Images and Drives](Disk-Images-and-Drives)
- [CD-ROMs and Floppies](CD-ROMs-and-Floppies)
- [Installing Mac OS](Installing-Mac-OS)
- [Disk Manager](Disk-Manager)
- [Moving Files](Moving-Files)

**Using the emulator**
- [Hardware Properties Window](Hardware-Properties-Window) (the F12 settings window)
- [Keyboard and Mouse](Keyboard-and-Mouse)
- [Display and Video](Display-and-Video)
- [Sound](Sound)
- [Save States](Save-States)
- [Configuration Profiles](Configuration-Profiles)
- [Files and Folders](Files-and-Folders)
- [Speed and Performance](Speed-and-Performance)
- [Debug Drawer](Debug-Drawer)

**Connecting the Mac**
- [Networking and Serial](Networking-and-Serial)
- [Printing](Printing)
- [Expansion Cards](Expansion-Cards)

## A word on what has been tested

Each machine was brought up and checked with automated tests that boot real system software. Much of the desktop application, however, is covered by tests that drive it without a window, and has had less hands-on use. Where this wiki says something is "not yet tested", it means exactly that: it may well work, but nobody has confirmed it. [Tested Software](Tested-Software) lists what has been run on each machine.

## Legal note

Anubus contains no Apple software. No ROMs, system software or disk images are included in the repository or in a build. You must supply your own: dump the ROM of a Macintosh you own, and use system software you are entitled to use. Apple's ROMs and system software remain Apple's property. Anubus itself is released under the MIT license.
