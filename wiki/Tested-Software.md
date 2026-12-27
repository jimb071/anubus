# Tested Software

This page lists what has actually been run in Anubus: which system software starts on which model and how it was started, and which applications, installers, games and 3D programs have been tried. It is meant to show at a glance what to expect. What each model offers (ROM, memory, drives, slots) is on [Supported Machines](Supported-Machines); how to install a system is on [Installing Mac OS](Installing-Mac-OS).

Anything not listed here has not been tried. That does not mean it fails: it means nobody has confirmed it.

## How things were checked

The "Checked by" column of the tables uses these terms:

| Term | Meaning |
|---|---|
| **Automated test** | A test in the source tree starts the real ROM and the real system software without a window, runs it to a known point (usually the Finder, then some action such as a menu, a disk copy or a restart) and checks the result. These tests can be run again whenever the emulator changes, so what they cover is kept working. |
| **Automated test, through the app** | The same, but the machine is built from a configuration by the desktop application's own code, and the test presses the application's keys and buttons (F5, F9, Save State, Restart). No window is opened: the picture is checked in memory. |
| **By hand in the app** | Somebody used the Mac in the application's window, with a real mouse, keyboard, screen and sound. This is how you will use it, and it has been done for far fewer things. |

Most results below come from automated tests. A feature can pass every automated test and still have a fault that only shows in the window (a key that does not reach the Mac, a sound that crackles, a window that is placed badly). Where the tables say "not yet tested", it means exactly that.

"Finder" in the Result column means the system started all the way to the Finder's desktop.

## 68000 compact Macs

| Model | System | How it was started | Result | Checked by |
|---|---|---|---|---|
| Macintosh 128K | System 1.1 (Finder 1.0 and 1.1g) | 400K floppies | Finder. MacWrite types and quits, MacPaint draws, the Guided Tour runs, the mouse and both drives work. | Automated test |
| Macintosh 512K | System 1.1 (Finder 1.1g) | Two 400K floppies (the System Disk and the MacWrite disk) | Finder with 512 KB and both disks. A MacWrite document opened, text typed, Quit without saving. The second disk ejected with Command-E and another put in. A state saved and loaded. Reset back to the Finder. | Automated test, through the app |
| Macintosh Plus | System 6.0.3 | 800K floppy | Finder in 1 MB, on all three ROM revisions. | Automated test |
| Macintosh Plus | System 7.0.1 | SCSI hard disk | Finder. Keys, the mouse and a floppy put in at the Finder work. | Automated test |
| Macintosh SE | System 6.0.3 | 800K floppy | Finder. A window opened and dragged, the menus, the disk ejected, a blank 800K floppy initialised by the Finder, Restart and Shut Down. | Automated test, through the app |
| Macintosh SE | System 7.0.1 | SCSI hard disk | Finder. | Automated test |
| Macintosh SE FDHD | System 6.0.8 | 1.44 MB floppy, in the internal or the external drive | Finder with 1, 2, 2.5 and 4 MB. An 800K disk mounted in the second drive and ejected. Blank 800K and 1.44 MB floppies initialised. A state saved and loaded. Shut Down. | Automated test, through the app |
| Macintosh SE FDHD | System 6.0.3 | 800K floppy | Finder. 800K and 1.44 MB disks mount in the external drive. | Automated test |
| Macintosh Classic | System 6.0.8 | 1.44 MB floppy | Finder with 4 MB. The Control Panel changed the desktop pattern and saved it to the floppy. Quick save (F5) and quick load (F9). Shut Down. | Automated test, through the app |
| Macintosh Classic | System 6.0.8 | SCSI hard disk | Finder, with a second disk mounted. | Automated test |
| Macintosh Classic | System 7.0.1 | Disk Tools floppy | Finder. | Automated test |
| Macintosh Classic | System 7.0.1 | SCSI hard disk, with a second disk | Finder with both disks. A folder copied from one disk to the other and compared file by file. About This Macintosh shows 4,096K. Restart and Shut Down. | Automated test, through the app |

Also checked by automated tests on the SE and Classic: a second and a third SCSI disk, floppies changed while the Mac runs, Apple HD SC Setup initialising an unformatted SCSI disk, and a CD image mounted read-only.

Notes:

- The Classic is listed on [Supported Machines](Supported-Machines) as starting System 6.0.3 as well; how that was checked is not recorded.
- Under System 7.0.1, About This Macintosh names the Classic "Macintosh SE". The cause is not known.
- A Classic started from the System 6.0.8 floppy asks for its start-up disk again when a second floppy goes in. That is System 6.0.8 running out of system heap, not an emulator fault.
- On the Plus, Restart, Shut Down and a save state through the app are not yet tested. On the SE FDHD, System 7 and SCSI disks are not yet tested.

## 68030 Macs

| Model | System | How it was started | Result | Checked by |
|---|---|---|---|---|
| Macintosh SE/30 | System 7.0.1 | SCSI hard disk | Finder. Keyboard, mouse and a floppy work. The machine also starts with 32 and 128 MB. | Automated test |
| Macintosh SE/30 | System 6.0.3, 6.0.8 | 800K and 1.44 MB floppies | Finder. | Automated test |
| Macintosh IIx, IIcx | System 7.0.1 | SCSI hard disk | Finder on the Anubus Virtual Display card (these two have no built-in video). | Automated test |
| Macintosh IIci | System 7.0.1 | SCSI hard disk | Finder on two screens (the built-in video and the Anubus Virtual Display card). Monitors changed the depth of both. A floppy mounted and copied to a hard disk. The Chooser found the virtual LaserWriter. Restart and Shut Down. | Automated test, through the app |
| Macintosh IIci | System 7.5.3 | Installed from a System 7.5 floppy and the installer volume onto a blank disk ([Installing Mac OS](Installing-Mac-OS)) | The Installer ends with "Installation was successful"; the new disk starts the IIci by itself and shuts down. The System 7.5.5 Update was then applied from its three floppies. | The installed disks are started by an automated test |
| Macintosh IIsi | System 7.0.1 | SCSI hard disk | Finder. Keyboard, mouse and clock, 800K and 1.44 MB floppies, a saved state, Restart, Shut Down (the machine switches off), the chime, the smallest and largest memory. | Automated test (also the default configuration, through the app) |
| Macintosh IIsi | System 7.5.3 | SCSI hard disk | Finder. | Automated test |
| Macintosh Classic II | System 7.0.1 | SCSI hard disk | Finder with every memory size. A floppy, a saved state, Shut Down (the machine switches off), the chime and system beeps. | Automated test |
| Macintosh LC II | System 7.0.1 | SCSI hard disk | Finder at 640x480, and at 512x384 on the 12-inch monitor, with every memory size. A floppy, a saved state, the chime. | Automated test |
| Macintosh LC II | System 7.5.3 | SCSI hard disk | Finder in colour. | Automated test |
| Macintosh LC III | System 7.5.3 | SCSI hard disk | Finder in colour on each of the four monitors. Monitors set thousands of colours. A floppy, the chime, the smallest and largest memory. Shut Down ends at the switch-off message. | Automated test (also the configuration, through the app) |

Notes:

- The IIcx has also reached the Finder from the System 6.0.8 floppy; this was a single run, not a repeated test.
- On the IIci, Monitors 4.3 under System 7.0.1 does not keep the display card in the desktop after a restart: the card is recorded at its first size and left inactive, so the menu bar stays on the built-in screen. See [Expansion Cards](Expansion-Cards).
- Not yet tested: System 7.1 to 7.5.5 on the SE/30, IIx and IIcx; Monitors, a second card, Restart and Shut Down on the IIx and IIcx; depth changes in Monitors, Restart and Shut Down on the LC II.
- System 7.0.1 refuses the LC III, as on the real machine.

## 68040 Macs

| Model | System | How it was started | Result | Checked by |
|---|---|---|---|---|
| Quadra 700 | System 7.0.1 | SCSI hard disk | Finder. | Automated test |
| Quadra 700 | System 7.5.3 | SCSI hard disk, with a second disk | Finder. 32-bit addressing turned on in the Memory control panel, then 68 MB shown after a restart. Monitors set 256 colours and millions. Files copied between the disks and compared. Restart and Shut Down. | Automated test, through the app |
| Quadra 700 | Mac OS 8.0 | Its install CD, nothing else on the bus | Finder, at the second start: on a new machine Mac OS 8 turns on 32-bit addressing, ejects the CD and restarts. | Automated test |
| Quadra 700 | Mac OS 8.1 | SCSI volume prepared beforehand | Finder with 68 MB. | Automated test |
| Quadra 900 | System 7.0.1 | SCSI hard disk | Finder. Keyboard, mouse, clock and a floppy. | Automated test |
| Quadra 900 | System 7.5.3 | SCSI hard disk | Finder. A saved state, Restart, Shut Down (the machine switches off). | Automated test (also the default configuration, through the app) |
| Quadra 900 | Mac OS 8.1 | SCSI volume prepared beforehand | Finder. | Automated test |
| Quadra 950 | System 7.0.1 | SCSI hard disk | Finder; the system identifies the machine as a Quadra 950. | Automated test |
| Quadra 950 | System 7.5.3 | SCSI hard disk | Runs, and its saved state loads. | Automated test |
| Quadra 650, 800 | System 7.5.3 | SCSI hard disk | Finder. On the 800: keyboard, mouse and clock, and 136 MB in 32-bit mode. | Automated test (also the presets, through the app) |
| Quadra 650 | System 7.5, System 7.6 | Floppies | Starts from each. A saved state loads and restarts. | Automated test |
| Quadra 800 | Mac OS 8.1 | SCSI volume prepared beforehand | Finder. | Automated test |
| Centris 650, Centris 610, Quadra 610 | System 7.5.3 | SCSI hard disk | Finder on each. A program is told that the Centris 610 has no FPU. | Automated test |
| Centris 650, Centris 610, Quadra 610 | Mac OS 8.1 | SCSI volume prepared beforehand | Finder, in 32-bit mode. | Automated test |
| LC 580 / Performa 580CD | System 7.5.3 | SCSI hard disk | Finder in colour, with 4 and 32 MB. Starts again with the parameter RAM the first start left. Through the app, the default configuration starts and Shut Down switches the machine off. | Automated test (also through the app) |
| LC 580 / Performa 580CD | System 7.5.1 (the Performa CD) | CD-ROM drive | Finder. A disc put in while the Mac shows the question mark starts it. | Automated test |
| LC 580 / Performa 580CD | System 7.5.3 | Its CD | Finder, twice in a row with the parameter RAM kept. | Automated test |
| LC 580 / Performa 580CD | Mac OS 8.0 | Its install CD | Starts from the CD; Drive Setup then initialises the internal ATA disk. | Automated test |

Notes:

- Under System 7.5.3, About This Macintosh names the Quadra 700 "Macintosh". The cause is not known.
- The Quadra 700's built-in video offers 256 colours and millions, not thousands, as on the real machine.
- System 7.1 refuses the Quadra 650 without its System Enabler; System 7.1 with the enabler is not yet tested.
- Not yet tested: Mac OS 8.0 on the Quadra 700 in the application's window; Restart, Shut Down and Mac OS 8.1 on the Quadra 950; the serial ports, the second SCSI bus and 400K and 800K floppies on the Quadra 900 and 950.

## NuBus Power Macs

| Model | System | How it was started | Result | Checked by |
|---|---|---|---|---|
| Power Macintosh 6100/60 | System 7.5.3 | SCSI hard disk at ID 0 | Finder with 8, 24, 40 and 72 MB, and twice in a row with the parameter RAM kept. | Automated test |
| Power Macintosh 6100/60 | System 7.5.3 | Its CD, at SCSI ID 3 | Finder. | Automated test |
| Power Macintosh 7100/66 | System 7.5.3 | SCSI hard disk at ID 0 | Finder with 16, 24, 32, 40, 72 and 128 MB. The mouse works and the Finder's alert sound plays. A saved state carries on. Starts again with the parameter RAM the first start left. | Automated test (also the default configuration, through the app, with a quick save) |
| Power Macintosh 8100/80 | System 7.5.3 | SCSI hard disk at ID 0 of the internal bus, or of the external bus | Finder from either bus. | Automated test (also the default configuration, through the app) |
| Power Macintosh 8100/80 | System 7.5.3 | Its CD, at SCSI ID 3 | Finder, twice in a row with the parameter RAM kept. | Automated test |
| Power Macintosh 7100/66 | System 7.5.3 | Its CD, at SCSI ID 3 | Finder, twice in a row. | A single run, not a repeated test |
| Power Macintosh 6100/60, 7100/66 and 8100/80 | Mac OS 8.0, 8.5 and 9.0.4 | Their CDs, at SCSI ID 3 | Finder at the second start. At the first, the System turns 32-bit addressing on, ejects the disc and restarts: mount the disc again and reboot. | Automated test |

System 7.5.3 has been installed from its CD onto a blank disk on the 6100, 7100 and 8100 (Easy Install), and the new disk then started each machine twice: a run without a window, not a repeated test. Not yet tested: Mac OS 8 and 9 on a hard disk, changing a disc while the Mac runs, and the later 7100 ROM. There is no floppy drive and no Ethernet on these machines in Anubus.

## Power Macintosh 8500

| Model | System | How it was started | Result | Checked by |
|---|---|---|---|---|
| Power Macintosh 8500/120 | System 7.5.3 | SCSI hard disk at ID 0 of the internal bus, or of the external bus | Finder from either bus. The start-up chime and the alert sound play. Starts again with the NVRAM the last session kept. | Automated test (also the default configuration, through the app, with a quick save) |
| Power Macintosh 8500/120 | System 7.5.3 | Its CD | Finder, twice in a row with the NVRAM kept. An earlier fault (a bus error at every start after the first) was found by hand in the app and fixed. | A single run, not a repeated test |
| Power Macintosh 8500/120 | Mac OS 8.0, 8.5 and 9.0.4 | Their CDs, at SCSI ID 3 | Finder. The Mac OS 9.2.2 CD refuses this model, as it does a real one. | Automated test |
| Power Macintosh 8500/120 | Open Firmware 1.0.5 | The serial port | Reaches its prompt and lists the board. | Automated test |

System 7.5.3 has been installed from its CD onto a blank disk (Easy Install), and the new disk then starts the machine twice: an automated test. Not yet tested: Mac OS 8 and 9 on a hard disk, and the later ROM revision. There is no floppy drive and no Ethernet on this machine in Anubus.

## G3

| Model | System | How it was started | Result | Checked by |
|---|---|---|---|---|
| Power Macintosh G3 (Beige) | Mac OS 8.5 | Its CD | Finder. | Automated test |
| Power Macintosh G3 (Beige) | Mac OS 8.5 | ATA or SCSI hard disk, installed from the CD ([Installing Mac OS](Installing-Mac-OS)) | The Mac OS Setup Assistant and the Finder. | Automated test |
| Power Macintosh G3 (Beige) | Mac OS 8.6 | The Mac OS 8.6 Update run on an installed 8.5, on an ATA and on a SCSI hard disk | Finder. | Automated test |
| Power Macintosh G3 (Beige) | Mac OS 9.0.4 | Its CD; an ATA disk prepared beforehand | Finder. Resolution and depth changed in the Mac. | Automated test |
| Power Macintosh G3 (Beige) | Mac OS 9.2.2 | Its CD | Finder. Drive Setup initialises a blank ATA disk. | Automated test |
| Power Macintosh G3 (Beige) | Mac OS 9.2.2 | ATA hard disk, installed from the CD ([Installing Mac OS](Installing-Mac-OS)) | Finder, with virtual memory on and off. Monitors changed resolution and depth. The chime. A web page loaded. Restart came back to the same desktop; Shut Down switched the machine off. | Automated test, through the app |
| Power Macintosh G3 (Beige) | Mac OS 9.2.2 | SCSI hard disk at ID 2 of the built-in SCSI bus, no ATA disk | Finder. | Automated test (also through the app) |
| Power Macintosh G3 (Blue & White) | Mac OS 9.2.2 | ATA hard disk on either ATA controller (a copy of a disk installed on the G4) | Finder. A second Ultra ATA disk mounts. Monitors switches the Rage 128's modes and depths. Sounds play. | Automated test (also the configuration, through the app) |
| Power Macintosh G3 (Blue & White), G4 (PCI Graphics) | Mac OS X 10.2 | Installed from its two CDs onto a blank 4 GB disk ([Installing Mac OS](Installing-Mac-OS)); also a disk installed on the G4 (AGP Graphics) | The install runs to the Setup Assistant; from the other disk the Setup Assistant runs through to the Finder, with its music, the network, the volume, a restart and Shut Down. | The install: runs without a window. From the Setup Assistant on: automated test |
| Power Macintosh G3 (Blue & White) | Mac OS 9.0.4 | Its CD, with the Anubus Virtual Display as the screen | Finder. | Automated test |
| Power Macintosh G4 (PCI Graphics) | Mac OS 9.2.2 | ATA hard disk | Finder. A second Ultra ATA disk mounts. | Automated test (also the configuration, through the app) |

Also checked by automated tests on the Beige G3 under Mac OS 9: the alert sound, a 1.44 MB floppy, a monitor that offers the large modes, and a disk on a PCI SCSI card.

Mac OS 9.2.2 has been installed from its CD on the Blue & White G3 and on the G4 (PCI Graphics) (Drive Setup, then Mac OS Install), and the new disk starts each twice: an automated test. The Mac OS 9.0.4 CD shows no picture on the Blue & White G3 with the Rage 128 card (the card's ROM file that is in circulation is incomplete and lacks the driver; use the Anubus Virtual Display), and Open Firmware refuses it on the G4 (PCI Graphics), which that CD does not support. Not yet tested: installing Mac OS 9.0.4 onto a disk; Mac OS 8.5.1 to 9.1 on those two apart from the 9.0.4 CD; Ethernet and save states in the app on the Blue & White G3; Mac OS X on these two by hand in the app.

## G4

All rows are the Power Macintosh G4 (AGP Graphics, "Sawtooth").

| System | How it was started | Result | Checked by |
|---|---|---|---|
| Mac OS 9.2.2 | Its CD | Finder, with the USB keyboard and mouse. | Automated test |
| Mac OS 9.2.2 | Installed ATA hard disk | Finder. Monitors switched 256 colours, thousands and millions, and the resolution. Restart came back to the same desktop. A web page loaded. A state saved, the app's machine dropped, the state loaded: the same picture. | Automated test, through the app |
| Mac OS 9.2.2 | A disk on a PCI SCSI card, installed with Mac OS Install from the CD | Finder. | Automated test |
| Mac OS 9.2.2 | Installed hard disk, 2 GB of memory | Finder (Mac OS 9.2.2 uses at most 1.5 GB). | Automated test |
| Mac OS 9.2.2 | Installed hard disk, ATI Radeon 7500 in the AGP slot | Finder, drawn by the card's 2D engine. Monitors switched depths and resolutions. | Automated test for the desktop; Monitors in a run without a window |
| Mac OS X 10.2 | Install Disc 1 | The Installer starts. | Automated test |
| Mac OS X 10.2 | Installed onto an 8 GB disk from its two CDs ([Installing Mac OS](Installing-Mac-OS)) | The Setup Assistant runs through to the Finder. A window dragged, Restart, Shut Down (the volume is unmounted cleanly). Finder views scroll at 1024x768 in millions; 256 colours and thousands work. | Automated test and runs without a window; also by hand in the app (see below) |
| Mac OS X 10.2 | Installed hard disk, 2 GB of memory | Starts and sees 2 GB. | Automated test |
| Mac OS X 10.2 | Installed hard disk, ATI Radeon 7500 in the AGP slot | The Aqua desktop at 1600x1200 with Quartz Extreme: window shadows, the Dock's genie effect, menus, resolution and depth changes, with 256 MB, 1 GB and 2 GB. A saved state loads and carries on. | Automated test for the desktop; the rest in runs without a window |

**By hand in the app, Mac OS X 10.2:** the desktop ran at about 60 frames a second on a 1280x1024 monitor. Built-in Ethernet took a DHCP lease, a name was resolved, the gateway answered a ping and `curl` fetched a web page's headers. Several ATA volumes and the CD were in use at once, and StuffIt Expander expanded an archive on a second volume.

Not yet tested: Mac OS 8.6 to 9.1, and a Mac OS X 10.4 DVD.

## Applications, installers, games and 3D software

### Installers and disk utilities

| Software | Machine | What was observed | Known problems |
|---|---|---|---|
| System 7.5.3 Installer (Easy Install) | IIci, 8 MB | Installs onto a blank 80 MB disk, which then starts the IIci. | Disks made by an older Anubus were rejected with "An unknown error #-127"; disks created now are fine. System 7.5.3 Revision 2 refuses the IIci. |
| System 7.5.5 Update, from three floppies | IIci | Updates the installed System 7.5.3. | When the Installer asks for a disk a second time, it must be the copy the Mac already wrote to. |
| Apple HD SC Setup (System 7.0.1 Disk Tools) | Classic | Initialises an unformatted SCSI disk, and the new volume mounts. | |
| Internal HD Format and Restore All Software (Performa CD) | LC 580 | Make an internal ATA disk that starts the machine. | |
| Drive Setup (Mac OS 8.0 CD) | LC 580 | Initialises an internal ATA disk that the machine mounts. | |
| Drive Setup (Mac OS 9.2.2 CD) | Beige G3, G4 | Initialises blank ATA disks from 2 GB to 128 GB, and disks on a PCI SCSI card. | Filling a 128 GB disk, and starting from a volume that large, are not yet tested. |
| Mac OS Install (Mac OS 9.2.2 CD) | Beige G3, G4 | Installs onto an ATA disk (Beige G3) and onto a disk on a PCI SCSI card (G4, Beige G3); the machine then starts from it. | A System Folder copied from the CD in the Finder does not start: the CD's system works only from the original disc. |
| Mac OS X 10.2 Installer, Disk Utility, Setup Assistant | G4 (both models), G3 (Blue & White) | Disk Utility erases the disk, the Installer installs from both discs, the Setup Assistant runs to the Finder, including its network pages. | Once the Installer refused the disk ("Couldn't prepare volume for installation") until Disk Utility's Repair Disk had been run; the cause was not found. |

Not yet tested: Apple's Installer for System 6 or 7.0.1 on a compact Mac; installs of System 6.0.8, 7.6 and Mac OS 8.x onto a blank disk; installing Mac OS 8.0 from its CD on the Quadra 700. See [Installing Mac OS](Installing-Mac-OS).

### Applications and system features

| Software | Machine | What was observed | Known problems |
|---|---|---|---|
| MacWrite, MacPaint, the Guided Tour (1984 disks) | 128K, 512K | MacWrite opens a document, takes typing and quits; MacPaint draws; the Guided Tour runs. | After MacWrite, the Finder runs from the application disk's System: that is how System 1.x behaves. |
| StuffIt Expander 4.0.2 | IIci, System 7.0.1 | Unpacks an archive made by the Disk Manager's **Archive...** command. | A `.bin` or `.hqx` file written by the Disk Manager has not yet been opened by StuffIt Expander or BinHex 4 in a Mac. |
| StuffIt Expander | G4, Mac OS X 10.2 | Expanded a large archive on a second volume without error (by hand in the app). | |
| Monitors and the Display Manager | IIci, Quadra 700, LC III, Beige G3, Blue & White G3, G4 | Depth and resolution changes take effect. On the Anubus Virtual Display, System 7.5.3 switches every size from 640x480 to 2560x1440, and each is kept after a restart. | Monitors 4.3 under System 7.0.1 on the IIci: see the 68030 notes above. |
| QuickTime Player | G4, Mac OS 9.2.2, Radeon 7500 | Plays its sample movie through ATI's video driver (in a run without a window). | Other movies are not yet tested. |
| SimpleText with QuickDraw 3D models | G4 (Radeon 7500) and Blue & White G3 (Rage 128), Mac OS 9.2.2 | The models draw lit and shaded through ATI's 3D driver, on the CPU or the host's graphics card. | Textured 3D, OpenGL and games on the Rage 128's 3D engine are not yet tested. |
| Copy and paste of text with F6 and F7 | IIci (System 7.0.1), G4 (Mac OS 9.2.2) | Text goes both ways. | Not yet tested on the other models, or under Mac OS X. See [Moving Files](Moving-Files). |
| Apple's CD-ROM software and CD audio | Quadra 700, System 7.5.3 | A mixed-mode game CD mounts and Apple's driver plays an audio track correctly. | The AppleCD Audio Player and games playing their own music are not yet tested. See [CD-ROMs and Floppies](CD-ROMs-and-Floppies). |

### Games and 3D software

| Software | Machine and card | What was observed | Known problems |
|---|---|---|---|
| Cap'n Magneto (the 1985 original) | Classic, System 6.0.8 and 7.0.1 | Plays under System 6.0.8 (by hand in the app). | Under System 7.0.1 the playfield shows stray bars and marks: this is the Finder painting over the game, not an emulator fault. A frozen pointer was reported once and could not be reproduced. Cap'n Magneto 2.1 refuses the Classic ("Sorry, more powerful system required"). |
| Alpha Centauri | G4, Mac OS 9.2.2, AGP Rage 128 | The logos and the intro movie play, and the main menu and the game run (by hand in the app; the intro also without a window). | How fast the game plays depends on the host. |
| Quake II | G4, Mac OS 9.2.2, 3dfx Voodoo2 | The demo and the game draw through the 3dfx OpenGL renderer at 640x480 (automated test, and by hand in the app, where it was played textured and lightmapped). | **With 3dfx's renderer as shipped, Quake II draws untextured** (white walls). The textured runs used a patched renderer, which the app does not apply to your disk. See [Expansion Cards](Expansion-Cards). |
| Quake II | G4, Mac OS 9.2.2, 3dfx Voodoo4 and Voodoo5 with MacVoodoo's drivers | Textured through MacVoodoo's renderer, patched in the same way (automated test; the Voodoo4 also by hand in the app, where Save State and Load State bring the game back in mid-play). | With the AGP card present, Quake II asks which display to use after it has hidden the pointer: pick the Voodoo. The Voodoo5's second chip is not used by the renderer. With an Anubus Virtual Display as well, the Voodoo5 must be in the lower slot. |
| Quake II | G4, Mac OS 9.2.2, the Anubus Virtual Display's built-in 3D | Draws through the built-in Voodoo2 engine with no 3dfx card, at 640x480 and, with the pair option, at 1024x768 (automated test). | Untextured with the renderer as shipped; the patched renderer was not run on this card. Not yet tested on the Beige G3. |
| Quake III Arena 1.30 | G4, Mac OS 9.2.2, Radeon 7500 | Switches to 640x480 in thousands, plays its films and loads a level: the level, sky, weapon and HUD draw through ATI's OpenGL renderer. | Run without a window: mouse input in the game, and long play, are not yet tested. |
| Warcraft III | G4, Mac OS X 10.2, Radeon 7500 | Films, the game's view, panels and pointer draw correctly; the selection box and the right mouse button work (by hand in the app). | Slow: the game is short of processor at the rates the app reaches, so the view overshoots when it scrolls at the screen's edge, and the sound can be scratchy. |

The three rasterisers of the 3dfx cards (CPU, GPU compute, GPU render) are described on [Expansion Cards](Expansion-Cards). Other games on any of these cards are not yet tested.

### Networking, AppleTalk and printing

| What | Machine | What was observed | Known problems |
|---|---|---|---|
| A web page through the NAT | Every G3 and G4, Mac OS 9.2.2 | Internet Explorer 5 takes a DHCP lease (the Mac becomes 10.0.2.15) and shows a page from a server on the host computer. On the Beige G3 it also resolved a name and connected to a real web server. | Browsers of the time cannot follow today's HTTPS, so most modern sites do not open. |
| TCP/IP under Mac OS X 10.2 | G4 (both), G3 (Blue & White) | DHCP on all three. On the G4 (AGP Graphics) also name lookup, a ping to the gateway and an HTTP request with `curl` (by hand in the app); on the other two the Finder's Connect to Server reaches a server on the host. | Pings to other hosts go unanswered by design. Internet Explorer 5.2 shows no sites that redirect to HTTPS. |
| AppleTalk on Ethernet | G4, Mac OS 9.2.2 | Starts without an error. | It finds nobody: the NAT carries TCP/IP only. |
| Built-in Ethernet | Quadra 650, 800 | The Ethernet driver sends and receives through the host network. | MacTCP and Open Transport carrying real traffic are not yet tested. |
| LocalTalk between two instances | Classic | The two Macs' LocalTalk drivers negotiate different node numbers over the virtual cable. | An AppleShare server mounted from another Mac, and a game over the cable, are not yet tested. |
| The virtual LaserWriter | IIci, System 7.0.1 with LaserWriter 8 | With AppleTalk active, the Chooser lists "Virtual LaserWriter". | **No print job from a real printer driver has been completed yet.** |
| The virtual ImageWriter | 68k Macs | Tested on its own, without a Mac's driver. | Output from Apple's ImageWriter driver is not yet tested. |
| The serial port links | 68k Macs | The links pass bytes both ways over real sockets, with the carrier signal. | Not yet tested with a terminal or modem program in a Mac. |

Details: [Networking and Serial](Networking-and-Serial) and [Printing](Printing).

## Known not to work, or not yet tested

Not emulated, so it cannot work:

- The floppy drive of the LC 580, the 6100, 7100, 8100 and 8500 (their controllers are not emulated), and 800K floppies on the Beige G3.
- Ethernet on the Quadra 700, 900 and 950, the LC 580, the 6100, 7100, 8100 and 8500, and a NuBus Ethernet card on any model.
- A card in the 6100's processor-direct slot, NuBus cards on the 7100 and 8100, PCI cards on the 8500, and video input on the 8500.
- FireWire devices, and USB devices plugged into a USB card.
- Sound input.
- The start-up chime of the Quadras (a recording can be played instead; see [Sound](Sound)) and of the LC 580.
- The serial ports, LocalTalk and the virtual printers on every Power Mac.
- Connections from outside into the Mac (the NAT has no port forwarding), and AppleTalk between machines over Ethernet.
- The Macintosh LC, the Quadra 605 and LC 475/575, the Performa 450/550 and the Power Macintosh 7300: their ROMs are recognised, but the machines cannot be chosen.

Refused, as on the real machines:

- Mac OS 7.6 on the SE/30, IIx and IIcx; System 7.0.1 on the LC III and on the Quadra 610, 650 and 800 and the Centris models; Mac OS 8.0 on a 68030 Mac; Mac OS 8.5 and later on a 68040 Mac. The app reads the System version on the start-up disk and says why before the Mac starts.

Known problems:

- Quake II draws untextured on the 3dfx cards with the renderers as shipped.
- Mac OS 9.2.2 has no USB support for the Beige G3 from its CD, so a USB card does nothing there.
- The Beige G3's second ATA disk is seen only with the later ROM (`78F57389`).
- Monitors 4.3 under System 7.0.1 on the IIci leaves a display card out of the desktop after a restart.
- Under Mac OS 9.2.2 on the Radeon 7500, a column of wrong colour was left on the screen once after a switch from 256 colours to millions.
- A state loaded after the Mac has written to a sparse disk runs on the disk as it is now. See [Save States](Save-States).

Not yet tested (it may work):

- Most of the application's window in live use: the tests drive the application without one.
- System 7.1 to 7.5.5 on the compact Macs and on the SE/30, IIx and IIcx; System 7.1 with its enabler on the Quadra 610, 650 and 800 and the Centris models.
- Mac OS 8.5.1 to 9.1 on the Blue & White G3, the G4 (PCI Graphics) and the G4 (AGP Graphics).
- Any install by hand in the application's window on the 7100, 8100, 8500, Blue & White G3 and G4 (PCI Graphics) (they were run without one).
- Display cards in the slots of the Quadra 900, 950, 610, 650 and 800 and the Centris models.
- A complete print job from a Mac's printer driver.
- A terminal, modem, SLIP or PPP program on a serial link; two Macs joined by a serial link.
- AppleShare or a game over LocalTalk between instances.
- Games other than those listed above, on any machine.
- Building and running on macOS.

If you try something that is not on this page, a report of what happened is welcome: see [Reporting Problems](Reporting-Problems).

## See also

- [Supported Machines](Supported-Machines): every model, its hardware and its limits.
- [Installing Mac OS](Installing-Mac-OS): the install walkthroughs behind the tables above.
- [Expansion Cards](Expansion-Cards): what was tested with each card.
- [Networking and Serial](Networking-and-Serial) and [Printing](Printing): what was checked on the network and with the printers.
- [Speed and Performance](Speed-and-Performance): how fast to expect things to run.
- [Troubleshooting and FAQ](Troubleshooting-and-FAQ): when something does not work.
