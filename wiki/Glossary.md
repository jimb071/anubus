# Glossary

The terms a newcomer meets in this wiki and in the app, in alphabetical order, each with a short explanation of what it means when you use Anubus and a link to the page that covers it. Names of real hardware and of Apple's software are explained only as far as you need them here.

## Numbers

| Term | Meaning |
|---|---|
| **3dfx** | The maker of the Voodoo 3D cards. Anubus emulates the Voodoo2, Voodoo4 and Voodoo5 for the PCI slots of the G3 and G4; the Mac needs 3dfx's own extensions to use them. See [Expansion Cards](Expansion-Cards). |
| **68k** | Short for the Motorola 68000 family of processors (68000, 68020, 68030, 68040) used in Macs before the Power Macintosh. "The 68k Macs" are the compact Macs, the Mac II family, the LC models and the Quadras. See [Supported Machines](Supported-Machines). |

## A

| Term | Meaning |
|---|---|
| **ADB** | Apple Desktop Bus: the connector for keyboards and mice on most Macs from the SE to the Beige G3. You never set it up; it only tells you which kind of keyboard and mouse the Mac sees. See [Keyboard and Mouse](Keyboard-and-Mouse). |
| **AGP** | The graphics card slot of the later Power Mac G4. "G4 (AGP Graphics)" is the model with that slot, as against "G4 (PCI Graphics)", whose display card sits in a PCI slot. See [Supported Machines](Supported-Machines). |
| **AltiVec** | The vector instructions of the PowerPC 7400 (the G4's processor). Anubus emulates them. |
| **Anubus Virtual Display** | A display card that exists only in Anubus: a large frame buffer for the NuBus slots of the 68k Macs and the PCI slots of the Power Macs, with nothing to install. See [Expansion Cards](Expansion-Cards). |
| **Apple partition map** | The table at the start of a real Mac hard disk or CD that lists its partitions, including the one holding the disk's driver. A "partitioned" image has one; a bare volume does not. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **Apple SCSI driver** | The code a SCSI Mac's ROM loads from a hard disk before it can use it. Anubus does not include Apple's driver: you make `disks/apple_scsi_driver.bin` once from a System 7 "Disk Tools" floppy image. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **AppleDouble** | A way of keeping a Mac file on another system as two files: `name` with the data and `._name` with the resource fork and Finder information. The Disk Manager imports and exports it. See [Disk Manager](Disk-Manager). |
| **AppleTalk** | Apple's own networking protocols, used for file sharing, network printers and some games. In Anubus it works over LocalTalk between Anubus windows; the Ethernet NAT carries TCP/IP only. See [Networking and Serial](Networking-and-Serial). |
| **ATA** | The hard disk interface (also called IDE) of the LC 580, the G3s and the G4s. A new ATA disk for a G3 or G4 must be initialised with Drive Setup in the Mac. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **ATAPI** | The CD-ROM flavour of ATA: the G3's and G4's CD-ROM drive. See [CD-ROMs and Floppies](CD-ROMs-and-Floppies). |

## B

| Term | Meaning |
|---|---|
| **Bare HFS volume** | An image of just one volume, with no partition map and no driver, often named `.hfv`. On the SCSI Macs Anubus wraps it with the Apple SCSI driver each time the machine starts. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **BinHex** | A text encoding of a Mac file with both its forks (`.hqx`), common for downloads. Anubus and the Disk Manager read BinHex 4.0. See [Moving Files](Moving-Files). |
| **Boot ROM** | On the Blue & White G3 and the G4s, the 1 MB of Open Firmware the machine starts from. Anubus builds it from Apple's firmware updater; it is not a dump. See [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates). |

## C

| Term | Meaning |
|---|---|
| **Capture (the mouse)** | Clicking the Mac's screen gives it your mouse and keyboard; `Right Ctrl`, `Ctrl+Alt` or (on most machines) a middle click gives them back. See [Keyboard and Mouse](Keyboard-and-Mouse). |
| **Checksum, CRC32** | Two numbers computed from a ROM's contents. Anubus recognises ROMs by them, whatever the files are called. See [ROMs](ROMs). |
| **Chooser** | The Mac's desk accessory for picking a printer or a file server and for turning AppleTalk on. See [Printing](Printing). |
| **Cold reboot** | Switching the emulated Mac off and on again, as against restarting it from its own Special menu. Changes to the model, memory, ROM, hard disks and cards wait for one; the settings window shows a **Cold Reboot** button when one is needed. See [Hardware Properties Window](Hardware-Properties-Window). |
| **Compact Macs** | The all-in-one Macs with a 68000: the 128K, 512K, Plus, SE, SE FDHD and Classic. See [Supported Machines](Supported-Machines). |
| **Configuration** | One Mac's description: its model, memory, ROM, disks, cards, display and app settings, saved as a small TOML text file in `configs/`. Also called a profile. See [Configuration Profiles](Configuration-Profiles). |
| **Cue sheet** | A `.cue` file with its `.bin` file(s), describing a CD with audio tracks. Mount the `.cue` to hear the audio. See [CD-ROMs and Floppies](CD-ROMs-and-Floppies). |

## D

| Term | Meaning |
|---|---|
| **Data fork** | See *Fork*. |
| **DDC** | The way a monitor tells a video card which modes it can show. The Beige G3 is given a DDC monitor that reports modes up to 1600 x 1200. See [Display and Video](Display-and-Video). |
| **Debug drawer** | The panel that slides up from the bottom of the Mac's window with `F8`: a list of what the emulated hardware reports going wrong, and a view of the Mac's memory. See [Debug Drawer](Debug-Drawer). |
| **Default configuration** | The configuration Anubus writes for each model and each preset on its first start, with the ROM it found filled in. See [Configuration Profiles](Configuration-Profiles). |
| **DHCP** | How a computer is given its network address automatically. With Ethernet on, set the Mac's TCP/IP to use a DHCP server and Anubus answers. See [Networking and Serial](Networking-and-Serial). |
| **Disk Copy 4.2 image** | Apple's older disk image format (`.image`, `.dc42`), common for floppies. Anubus reads it, but changes the Mac makes are not saved back. See [CD-ROMs and Floppies](CD-ROMs-and-Floppies). |
| **Disk Copy 6 image** | See *NDIF*. |
| **Disk Explorer** | The read-only file list inside Anubus (**F12 > Drives > Disk Tools > Disk Explorer...**) that shows the files on a drive's image and copies them out to your computer. See [Moving Files](Moving-Files). |
| **Disk image** | A file on your computer that holds the contents of a floppy, hard disk or CD. The emulated drives read and write disk images. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **Disk Manager** | The Anubus Disk Manager, a separate program that comes with Anubus: a two-pane file manager for classic Mac disk images. See [Disk Manager](Disk-Manager). |
| **Drive Setup** | Apple's disk formatting program on the Mac OS 8 and 9 CDs. It writes the driver the G3 and G4 need on an ATA disk, and the one a disk on the PCI SCSI card needs. See [Disk Images and Drives](Disk-Images-and-Drives). |

## E

| Term | Meaning |
|---|---|
| **Ethernet** | The Mac's wired network. Anubus emulates the built-in Ethernet of the Centris 610 and 650, the Quadra 610, 650 and 800, and the G3s and G4s, joined to your computer's network through a built-in NAT. See [Networking and Serial](Networking-and-Serial). |
| **Expansion ROM** | The ROM on a PCI card that lets a Mac recognise and start the card. The PCI SCSI card and the PCI Rage 128 need a file of their own card's ROM, which you supply. See [ROMs](ROMs) and [Expansion Cards](Expansion-Cards). |
| **Extension** | A file in the Mac's System Folder that adds to the system at start-up, such as Apple's CD-ROM software or 3dfx's drivers. |

## F

| Term | Meaning |
|---|---|
| **Fast boot** | An Anubus setting that runs the silent part of a cold start flat out on the compact Macs and the Mac II family. See [Speed and Performance](Speed-and-Performance). |
| **FDHD** | "Floppy Disk High Density": Apple's name for the 1.44 MB floppy drive, also called the SuperDrive. The Macintosh SE FDHD is the SE with those drives; the plain SE reads 800K disks only. See [CD-ROMs and Floppies](CD-ROMs-and-Floppies). |
| **Finder** | The Mac's desktop program. "Reaching the Finder" means the system has finished starting. |
| **Firmware updater** | A program Apple published to renew a Mac's boot ROM. Anubus builds the boot ROMs of the Blue & White G3 and the G4s from these files. See [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates). |
| **Flat image** | An ordinary disk image as large as the disk it holds, as against a sparse image. It is kept in memory while the Mac runs and written back when the Mac has changed it. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **Fork** | A classic Mac file has two parts: the data fork (what other systems call the file's contents) and the resource fork (icons, menus, code and other structured pieces). Copying a Mac file as an ordinary file loses the resource fork, which is why MacBinary, BinHex and AppleDouble exist. See [Disk Manager](Disk-Manager). |
| **FPU** | A floating-point unit: the 68881 or 68882 chip beside a 68020 or 68030, built into the full 68040. An option on the 68k models that could take one. See [Hardware Properties Window](Hardware-Properties-Window). |

## G

| Term | Meaning |
|---|---|
| **Guest** | The emulated Mac and the software running in it, as against the host. |

## H

| Term | Meaning |
|---|---|
| **HD SC Setup** | Apple's SCSI disk formatting program of System 6 and 7. The Apple SCSI driver Anubus uses comes from it. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **HFS** | The Mac's file system from 1986, also called Mac OS Standard. It is the only one the Disk Manager can change. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **HFS Plus** | The later file system, also called Mac OS Extended, which needs Mac OS 8.1 or later. Anubus reads it but does not write it; Drive Setup and Disk Utility in the Mac do. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **Home folder** | The folder Anubus keeps `configs/`, `roms/`, `disks/`, `pram/` and its other folders in. Relative paths in configurations start there. See [Files and Folders](Files-and-Folders) and [Installation and Building](Installation-and-Building#the-folders-the-app-uses). |
| **Host** | Your computer and its system, on which Anubus runs, as against the guest. |
| **Host folder** | A folder on your computer. A *shared host folder* is one that Anubus packs into a disk when the Mac starts and copies the Mac's changes back from. See [Moving Files](Moving-Files). |
| **Hybrid CD** | A CD with a Mac (HFS) side and a PC (ISO 9660) side. Anubus uses such images as they are, and the Disk Manager shows both sides. See [CD-ROMs and Floppies](CD-ROMs-and-Floppies). |

## I

| Term | Meaning |
|---|---|
| **ImageWriter** | Apple's dot-matrix printer. The virtual ImageWriter saves what a 68k Mac prints as PNG pictures of the pages. See [Printing](Printing). |
| **Interpreter** | The plain way of emulating a processor: one instruction at a time. The Power Macs use it where the JIT is not available. See [Speed and Performance](Speed-and-Performance). |
| **ISO 9660** | The standard file system of PC CDs. Anubus attaches such images, but a Mac's ROM cannot mount a pure ISO 9660 disc; the Disk Manager reads them on your computer. See [CD-ROMs and Floppies](CD-ROMs-and-Floppies). |

## J

| Term | Meaning |
|---|---|
| **JIT** | Just-in-time compiler: it translates the Mac's PowerPC code into your computer's own code as it runs, which is much faster than interpreting. Used for the G3s and G4s on x86-64 hosts. See [Speed and Performance](Speed-and-Performance). |

## L

| Term | Meaning |
|---|---|
| **LaserWriter** | Apple's PostScript laser printer. The virtual LaserWriter appears on the Mac's LocalTalk and saves each job as a PostScript file. See [Printing](Printing). |
| **LocalTalk** | Apple's built-in network of the 1980s and 1990s, cabled through the printer port. Anubus joins the Macs of several Anubus windows on the same computer with a virtual LocalTalk cable. See [Networking and Serial](Networking-and-Serial). |

## M

| Term | Meaning |
|---|---|
| **MacBinary** | One ordinary file (`.bin`) that holds a Mac file's two forks and its Finder information, so it survives on other systems. Anubus reads MacBinary files, including disk images kept in MacBinary. See [Disk Manager](Disk-Manager). |
| **Mac II family** | In this wiki, the 68030 Macs: the SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II and LC III. See [Supported Machines](Supported-Machines). |
| **"Mac OS ROM" file** | A file in the System Folder that the New World Macs load at start-up. It is not a boot ROM, and a configuration never names one. See [ROMs](ROMs). |
| **MFS** | The Macintosh File System of the first 400K floppies, in which every file is at the top level. The only format the Macintosh 128K and 512K read; the Disk Manager makes and changes 400K MFS disks. See [Disk Manager](Disk-Manager). |
| **MIPS** | Millions of instructions a second: the rate the emulated processor of a G3 or G4 is paced at, shown in the status bar. See [Speed and Performance](Speed-and-Performance). |

## N

| Term | Meaning |
|---|---|
| **NAT** | Network address translation: how Anubus connects the Mac's Ethernet to your computer's network with nothing to install. The Mac can reach your computer and the internet over TCP/IP; nothing outside can reach the Mac. See [Networking and Serial](Networking-and-Serial). |
| **NDIF** | The Disk Copy 6 image format (`.img`, `.smi`), which only works with its resource fork, so it is usually found in MacBinary or BinHex. The Disk Manager and the Disk Explorer read such images; they cannot be attached to an emulated drive. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **New World, Old World** | Apple's two generations of Power Mac ROM. An Old World Mac (up to the Beige G3) has a 4 MB ROM with the Mac's Toolbox in it, which you dump from a real machine. A New World Mac (the Blue & White G3, the G4s) has a 1 MB boot ROM and loads the rest from the "Mac OS ROM" file on its start-up disk. See [ROMs](ROMs). |
| **NuBus** | The expansion card slots of the modular 68k Macs (the IIx, IIcx, IIci and the Quadras among them). In Anubus they take the Anubus Virtual Display; models whose slots take no card here say so on the Expansion Slots page. See [Expansion Cards](Expansion-Cards). |
| **NVRAM** | The Power Macs' small permanent memory, which on the G3s and G4s also holds Open Firmware's settings such as the start-up device. Kept per model in `pram/` as `nvram-<model>.bin`. See [Troubleshooting and FAQ](Troubleshooting-and-FAQ). |

## O

| Term | Meaning |
|---|---|
| **Open Firmware** | The start-up firmware of the PCI Power Macs. It finds the hardware, picks the start-up device and loads the Mac OS. See [Supported Machines](Supported-Machines) and [Disk Images and Drives](Disk-Images-and-Drives). |

## P

| Term | Meaning |
|---|---|
| **PCI** | The expansion card slots of the Power Macs from 1995 on. On the G3s and G4s Anubus offers a USB card, a SCSI card, display cards and 3D cards for them. See [Expansion Cards](Expansion-Cards). |
| **PMMU** | The paged memory management unit, built into the 68030 and 68040. Nothing to set: the settings window shows it as always present on those models. |
| **PostScript** | The page description language LaserWriters print from. The virtual LaserWriter saves the PostScript the Mac sends (and a PDF when Ghostscript is installed). See [Printing](Printing). |
| **PowerPC** | The processor family of the Power Macintosh: the 601, 604, 750 (G3) and 7400 (G4) in the machines Anubus emulates. See [Supported Machines](Supported-Machines). |
| **PRAM** | Parameter RAM: the Mac's small battery-backed memory for settings such as the start-up disk, the volume and the time zone. Kept per model in `pram/`; deleting the file "zaps" it. See [Troubleshooting and FAQ](Troubleshooting-and-FAQ). |
| **Preset** | A ready-made configuration modelled on a machine as Apple sold it, such as `mac-iici-25` or `g4-sawtooth-450`. See [Configuration Profiles](Configuration-Profiles). |
| **Profile** | Another word for a configuration. |

## Q

| Term | Meaning |
|---|---|
| **QuickDraw** | The Mac's own drawing code, which draws everything on a classic Mac's screen. QuickDraw 3D (RAVE) is its 3D counterpart, which the ATI cards' 3D engines draw for. See [Expansion Cards](Expansion-Cards). |
| **Quickstart** | The page of the settings window that is the quickest way to set up a machine: the processor family, the model, the ROM and the start-up disks. See [Hardware Properties Window](Hardware-Properties-Window). |

## R

| Term | Meaning |
|---|---|
| **Rasteriser** | What draws the triangles of an emulated 3D card: the host's processor (exact, slower) or the host's graphics card (faster). See [Expansion Cards](Expansion-Cards). |
| **Raw image** | A disk image that is just the disk's blocks, with no header (`.dsk`, `.img`, `.hda`, `.iso`). Raw floppy and hard disk images are the ones written back when the Mac changes them. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **Renderer** | What puts the Mac's picture in the window on your computer: the GPU, or a software renderer when no GPU can be used. See [Display and Video](Display-and-Video). |
| **Resource fork** | See *Fork*. |
| **ROM** | The code Apple put on a Mac's logic board, which every emulated Mac needs. Anubus ships none: you supply a dump of a Mac you own, or build a boot ROM from a firmware updater. See [ROMs](ROMs). |

## S

| Term | Meaning |
|---|---|
| **Save state** | A file holding the whole running Mac at one moment, to come back to later (`F5` and `F9` for the quick one). Tied to a version of Anubus; not a backup. See [Save States](Save-States). |
| **Sawtooth** | Apple's name for the Power Mac G4 (AGP Graphics). It appears in model ids (`g4sawtooth`), preset names and ROM file names. See [Supported Machines](Supported-Machines). |
| **SCSI** | The disk and CD-ROM interface of the Macs from the Plus to the 8500 (and an extra bus on the Beige G3). See [Disk Images and Drives](Disk-Images-and-Drives). |
| **SCSI ID** | A device's number on a SCSI bus, 0 to 6. Each disk or CD-ROM drive takes one; the CD-ROM drive is at ID 3 unless a hard disk is there. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **Self-mounting image** | A Disk Copy 6 image that is also a program (`.smi`), which is how Apple's firmware updaters come. See [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates). |
| **Serial ports** | The Mac's modem and printer ports. Anubus can join them to TCP sockets, serial devices or files on the host, and uses the printer port for LocalTalk and the virtual printers. See [Networking and Serial](Networking-and-Serial). |
| **Sparse image** | Anubus's own hard disk image format: the file grows as the Mac writes, so a 2 GB disk takes a few KB until it is filled. It is used in place (every write goes straight into the file) and is not copied into save states. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **Start-up disk** | The disk the Mac loads its system from. See [Disk Images and Drives](Disk-Images-and-Drives). |
| **Status bar** | The strip under the Mac's picture showing the speed, the host's load, the screen size and disk, network and printer activity. See [Hardware Properties Window](Hardware-Properties-Window#the-status-bar). |
| **StuffIt** | The usual archive format of classic Mac software (`.sit`, `.sea`). Anubus expands classic StuffIt (1.5 to 4) and StuffIt 5 archives on your computer, and the Disk Manager also writes classic ones. See [Moving Files](Moving-Files). |
| **System Folder** | The folder on a Mac disk that holds the system software. A disk with a usable one is a start-up disk. See [Installing Mac OS](Installing-Mac-OS). |

## T

| Term | Meaning |
|---|---|
| **TOML** | The plain text format of configuration files: `key = value` lines under `[section]` headings. See [Configuration Profiles](Configuration-Profiles). |
| **Type and creator** | Two four-character codes every classic Mac file carries: what kind of file it is (`TEXT`, `APPL`) and which program made it. They do the job file extensions do elsewhere. See [Disk Manager](Disk-Manager). |

## U

| Term | Meaning |
|---|---|
| **Unthrottled** | The speed setting that runs the Mac as fast as the host allows. See [Speed and Performance](Speed-and-Performance). |
| **USB** | The keyboard and mouse connection of the G4 (AGP Graphics). Anubus also offers a USB card for the PCI slots of the G3 and G4. See [Keyboard and Mouse](Keyboard-and-Mouse) and [Expansion Cards](Expansion-Cards). |

## V

| Term | Meaning |
|---|---|
| **Video RAM** | The memory of the Mac's video hardware. More of it allows larger screens or more colours on the models that offer the choice. See [Display and Video](Display-and-Video). |
| **Voodoo** | 3dfx's 3D cards. See *3dfx*. |

## W

| Term | Meaning |
|---|---|
| **Wombat** | Apple's name for the logic board shared by the Centris 610 and 650 and the Quadra 610, 650 and 800. One of the app's messages uses it. See [Supported Machines](Supported-Machines). |

## Y

| Term | Meaning |
|---|---|
| **Yosemite** | Apple's name for the Power Macintosh G3 (Blue & White). It appears in the names of ROMs built from the firmware updater. See [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates). |

## See also

- [Getting Started](Getting-Started): the first run, step by step.
- [Supported Machines](Supported-Machines): every model and its hardware.
- [Troubleshooting and FAQ](Troubleshooting-and-FAQ): answers to common problems.
