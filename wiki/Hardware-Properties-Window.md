# Hardware Properties Window

Anubus has no menu bar. Everything you can set or do while the emulator runs is in one settings window, titled **Anubus Settings (F12)**, which opens in its own window beside the Mac's screen. This page walks through it page by page: what each control does, which changes take effect at once and which wait for a cold reboot, and what the buttons along the bottom do.

## Opening and closing it

1. Press `F12`. The window opens; if the mouse was captured by the Mac, it is released first. `F12` works from the Mac's window and from the settings window itself.
2. When you start Anubus without naming a configuration, the same window opens by itself on the **Configurations** page so you can pick a machine (see [Getting Started](Getting-Started)).
3. Close it with **OK** (keep the changes), **Cancel**, or the window's close box. Closing the window is the same as **Cancel**: any change you have not applied is dropped.

The window opens at 860 x 720 points and can be made as small as 560 x 360. It refreshes about four times a second, so counters and status lines stay current while it is open.

## How changes are applied

The window edits a *draft* of the configuration. Nothing reaches the Mac until you press **Apply**, **OK**, **Start** or **Cold Reboot**.

Changes fall into two groups:

| Takes effect at once (live) | Waits for a cold reboot |
|---|---|
| Inserting and ejecting floppies | Model, RAM, ROM, FPU, processor speed and card |
| Mounting and ejecting CDs in a drive that is already there | Hard disks, shared folders, the SCSI driver, the start-up disk |
| Name and description of the configuration | A CD in a drive that did not exist at the last start |
| Window mode, scale, Sharp, Nearest, status bar | Expansion cards and their options (except the 3D rasteriser choices) |
| Mouse sensitivity, Alt = Command, pointer follows scale | Display resolution, colour depth, monitor, video RAM |
| Emulation speed, Fast boot, Skip chime, Fast floppies | Sound and network settings |
| Printers, LocalTalk, serial port links | The JIT instruction cache size |
| The timing log | |

While the Mac is running, a page whose settings are waiting for a cold reboot shows its name in amber with a star (for example `Drives *`). The footer then says that the configuration shown doesn't match and that **a cold reboot is required** to load it, with a **Cold Reboot** button (with another model chosen it names both, for example the Macintosh 512K that is loaded and the Macintosh Plus shown; a Mac you have shut down stays loaded until then), and the main window's title adds `[cold reboot needed for some changes]`.

Choosing **Restart** inside the Mac does not apply waiting changes. Only **Cold Reboot**, **Reboot** or **Start** builds the machine again with them. A cold reboot is like switching the Mac off and on: anything unsaved inside the Mac is lost.

## The footer

The buttons along the bottom of every page:

| Button | What it does |
|---|---|
| **Reset** | Presses the Mac's reset button. Disabled before a Mac is running. |
| **Reboot** | Cold reboot with the configuration shown in the window. |
| **Quit** | Quits Anubus. If the configuration has unsaved changes you are asked **The configuration has changed. Save it before quitting?** with **Save**, **Don't Save** and **Cancel** (`Esc` cancels). |
| **Start** | Shown when nothing is running yet: boots the configuration shown. |
| **OK** | Shown while a Mac is running: applies the changes and closes the window. |
| **Apply** | Applies the changes and keeps the window open. It reads **Apply \*** when there is something to apply, and is greyed out when nothing has changed or when a problem blocks the configuration. While the Mac runs, removable media and the window, mouse and printer settings apply at once; the rest waits for a cold reboot. Before a Mac is running, Apply keeps the changes without starting it. |
| **Cancel** | Drops the changes and closes the window. |

### Problems and warnings

The settings are checked as you change them. Up to three problems are listed above the footer, with `... and N more` if there are others:

- **BLOCKED:** (red) the configuration cannot run as it is, for example a RAM size the model never took, an FPU on a model that has none, or a SCSI disk on a 128K. **Apply**, **OK** and **Start** are disabled and the footer says *Fix the problems above to apply.*
- **Warning:** (amber) the configuration runs, but something will not behave as you may expect, for example Ethernet on a model where it is not emulated.

Notes about expansion cards are summarised as one line, *N notes about the expansion cards: see Expansion Slots*, which takes you to that page.

## The pages

The pages are listed down the left side in three groups.

| Group | Pages |
|---|---|
| Settings | Quickstart, Configurations |
| Hardware | CPU, ROM & RAM; Removable Media; Drives; Expansion Slots |
| Host | Display; Sound, Network & Input; Capture & States; Advanced |

### Quickstart

The quickest way to set up a machine. It has four boxes.

**Emulated Hardware**

1. **CPU**: the processor family: 68000, 68030, 68040 or PowerPC. Choosing a family switches to its usual model: the SE, the IIci, the Quadra 700 or the Power Mac G3 (Beige).
2. **Model**: the models of that family (see [Supported Machines](Supported-Machines)).
3. **Configuration**: Anubus's own configurations for that model, as they ship. Your saved ones are on the **Configurations** page; the box shows the name of the one loaded, whichever it is.

Choosing a model switches the draft to that model's defaults (RAM, ROM, display) and loads Anubus's own default configuration for it, with every drive empty. A line under the list shows the model's defaults, and another says which systems the model starts (*Starts ... (a boot disk with another system is refused).*).

**Reset to Model Defaults** puts the hardware back to the model's defaults. Disks you mounted stay, and none is added.

**Start-up Disks**

| Row | Buttons |
|---|---|
| Floppy 1 | **Insert...**, **Eject** (not shown on the models without a floppy drive: the G4 (AGP Graphics), the Blue and White G3, the G4 (PCI Graphics), the LC 580, the 8500, the 6100, 7100 and 8100) |
| Hard disk | **Mount...**, **Eject** |
| CD-ROM | **Mount...**, **Eject** (on 68k Macs the CD drive is at SCSI ID 3 unless a hard disk is there) |

More drives, and new blank disks, are on the **Drives** page.

**ROM**

- **ROM file:** the ROM to use. Empty means *the best ROM found for the model*.
- **Choose...** picks a ROM file; **Default** clears the field.
- A badge says what the file is: **Verified official ROM**, **Known alternate revision**, **Missing**, **Bad dump**, **modified checksum**, **Another model's ROM** or **Unrecognized ROM**.
- A line shows the ROM's header checksum and its CRC32.

See [ROMs](ROMs) for where Anubus looks for ROMs.

**Summary** lists the model, processor, memory, disks, cards, sound and network of the draft.

### Configurations

Saved configurations (profiles), stored as TOML files in the `configs/` folder of your Anubus checkout. The folder is shown at the top. See [Configuration Profiles](Configuration-Profiles) for the file format.

Before anything runs, the page says: *Nothing is running yet. Pick a configuration and Load it (or double-click it), change it on the other pages if you like, then Start.* Once a Mac runs it says *Running: name*.

1. Click a configuration in the list to pick it. Each row shows the name, the description and the file name; the one in the window is marked `- shown`.
2. Double-click it, or press **Load**, to load it into the window.
3. Change anything on the other pages.
4. Press **Start** (or **Reboot** if a Mac is already running).

Loading a configuration while a Mac runs only shows it in the window. The running Mac keeps going unchanged until you Apply, Reboot or Start.

| Control | What it does |
|---|---|
| **Search** | Filters the list; the **X** clears it. |
| **Name** | The configuration's name (up to 64 characters). |
| **Description** | A note of up to four lines. |
| **Load** | Loads the picked configuration. |
| **Save** | Saves the draft to its file. It reads **Save \*** when there are unsaved changes. |
| **Load From...** | Loads a `.toml` file from anywhere. |
| **Save As...** | Saves the draft to a new file. |
| **Delete** | Deletes the picked configuration's file, after asking. |
| **View...** | Shows a summary of the picked configuration without loading it. |

The page also reminds you that `mac-desktop --last` starts the configuration used last (see [Command Line](Command-Line)).

### CPU, ROM & RAM

**CPU**

- **Processor:** the model's processor, set by the model.
- **FPU (68881/68882)**: adds a floating-point coprocessor on 68k models that could take one. It is not offered on models that cannot have one here, such as the IIsi, Classic II, LC II, LC III and LC 580 (a note explains each), nor on Power Macs. On the Centris 610 (a 68LC040, which has no FPU) turning it on is refused.
- **PMMU**: on the 68030 and 68040 models it is shown as built into the processor and always present.
- **Processor clock** (Quadra 700 only): 1x, 2x or 4x (25, 50 or 100 MHz).
- On the Power Mac G4 (AGP Graphics):
  - **Configuration (drive wiring)**: one of the G4 board presets (450 MHz, 500 MHz maximum, 350 MHz minimum, G3 card).
  - **Processor clock**: 350, 400, 450 or 500 MHz.
  - **Processor card**: PowerPC 7400 (G4) or PowerPC 750 (G3).

**Memory**

**RAM** lists the sizes the model took. A few examples:

| Model | RAM sizes offered |
|---|---|
| Macintosh 128K / 512K | 128 KB / 512 KB |
| Plus | 1, 2, 2.5 or 4 MB |
| SE, SE FDHD, Classic | 1, 2 or 4 MB |
| SE/30, IIx, IIcx | 1, 2, 4, 5, 8, 16, 32, 64 or 128 MB |
| IIci | 1, 4, 8, 16, 32 or 64 MB |
| IIsi | 2, 5, 8, 17 or 64 MB |
| Classic II | 2, 4, 6 or 10 MB |
| LC II | 4, 6, 8 or 12 MB (10 MB usable) |
| LC III | 4, 6, 8, 12, 20 or 36 MB |
| Quadra 700 | 4, 8, 16 or 68 MB |
| Quadra 900, 950 | 4 MB to 256 MB |
| Quadra 650, 800 | 8 MB to 136 MB |
| LC 580 | 4, 8, 16 or 32 MB |
| Power Mac 6100 | 8, 16, 24, 40 or 72 MB |
| Power Mac 7100, 8100 | 16, 24, 32, 40, 72 or 128 MB |
| Power Mac 8500 | 16 MB to 1 GB |
| G3 (Beige) | 32, 64, 128 or 256 MB |
| G3 (Blue & White), G4 (PCI Graphics) | 64, 128 or 256 MB |
| G4 (AGP Graphics) | 64 MB to 2 GB |

**Emulation Speed**

| Choice | Meaning |
|---|---|
| **1x Real-Time (60.15 Hz)** | The Mac runs at its own speed. Sound plays only at this setting. |
| **2x**, **4x**, **8x** | Two, four or eight Mac frames per host frame. |
| **Unthrottled** | As fast as the host allows. |

**JIT Instruction Cache** (G3 and G4 models only) sets how much host memory the PowerPC translator may use for compiled code:

| Choice | Pages | Suited to a host with |
|---|---|---|
| Low | 1024 | 4 to 8 GB |
| Balanced | 4096 | 16 GB |
| High (default) | 8192 | 32 GB or more |
| Custom | 512 to 16384 | |

Each page costs about 13 KB of host memory. The environment variable `PPC_JIT_PAGES` overrides the setting.

**ROM**

- The ROM picker and badge, as on Quickstart.
- **Extra ROM folders:** more folders to search, separated by `;`.
- **Rescan** searches again and fills in the ROM of each default configuration whose ROM is empty or missing.
- **Apply Matched ROMs to Defaults** does the same, and also replaces a ROM that is not usable for its model (another model's ROM, a bad dump, an unknown file).
- A table lists every ROM found, with its status (Verified, Alternate, Bad checksum, Wrong model, Unknown, Missing), header checksum and CRC32. Click a file to use it.

### Removable Media

Floppies and CDs. Inserting and ejecting here takes effect at once.

**Floppy Drives** (not shown on the G4 (AGP Graphics), the Blue and White G3 and the G4 (PCI Graphics), which have no floppy drive, nor on the LC 580, the 8500, or the 6100, 7100 and 8100, whose floppy controllers are not emulated)

| Row | Buttons |
|---|---|
| Floppy 1, Floppy 2 | **Insert...**, **Create** (a menu: **Blank 800K...**, **Blank 1.44 MB...**, **Unformatted 800K...**, **Unformatted 1.44 MB...**), **Eject** |

**CD-ROM**

- On 68k Macs a CD-ROM drive is at SCSI ID 3 unless a hard disk is there; a disc can go in at any free ID with **Mount a disc at another ID**. Each drive has **Mount...** and **Eject**.
- On the G3 and G4 there is one **CD-ROM drive** with **Mount CD-ROM...** and **Eject**, and a list of the disks on any PCI SCSI card.

See [CD-ROMs and Floppies](CD-ROMs-and-Floppies).

### Drives

Hard disks and shared folders. They come in at the next cold reboot.

**Start-up Disk**

- On 68k Macs, the 6100, 7100, 8100 and 8500: **The Mac's own choice** (whatever the Startup Disk control panel left in PRAM) or a SCSI ID.
- On the G3 and G4: **Automatic (as the Mac left it)**, **Internal hard disk**, **CD-ROM drive**, a SCSI ID (Beige G3), a disk on a PCI SCSI card (Beige G3 and G4 (AGP Graphics)), or an Open Firmware path typed in.

**Hard Disks**

- SCSI models list IDs 0 to 6; ATA models list **Hard disk:** and **Hard disk 2:**. The Beige G3 lists both: its two ATA disks, then SCSI IDs 2 to 6 of its built-in SCSI bus.
- Each row has a path field, **Mount...**, **Create** and **Eject**.
- **Create** offers blank formatted disks (20, 40, 80 or 250 MB), sparse disks (512, 1024, 2047 or 4000 MB), large blank disks (8, 32 or 128 GB, on Power Macs), unformatted disks (20 or 40 MB), and two ways to use a host folder: **Pack Folder to a Disk Image...** and **Mount Folder (two-way)...**.
- On the 8500 and 8100 an **External** checkbox puts the ID on the external SCSI bus.
- The LC 580 has an **Internal Hard Disk (ATA)** box of its own.

**Shared Folder**: **Share a host folder with the Mac** with **Choose...**.

**Disk Tools**: **Disk Explorer...** browses the files on a disk image; **Duplicate a Disk Image...** copies one.

Details: [Disk Images and Drives](Disk-Images-and-Drives) and [Moving Files](Moving-Files).

### Expansion Slots

NuBus and PCI cards, the on-board video switch, and the G4's AGP card. See [Expansion Cards](Expansion-Cards).

### Display

Resolution, colour depth, monitor, window mode, scale and smoothing. See [Display and Video](Display-and-Video).

### Sound, Network & Input

| Control | What it does | See |
|---|---|---|
| **Sound output** | Off: the host hears nothing from this Mac. Taken at once. | [Sound](Sound) |
| **Virtual ImageWriter (printer capture)**, **Virtual LaserWriter**, **Finish Print Job Now**, **Open Prints Folder** | Printing to files. | [Printing](Printing) |
| **LocalTalk over UDP (127.0.0.1)** | LocalTalk between Anubus instances. | [Networking and Serial](Networking-and-Serial) |
| **Modem port link**, **Printer port link** | Join a serial port to a TCP socket or a file. | [Networking and Serial](Networking-and-Serial) |
| **Ethernet** | Built-in Ethernet with NAT, on the models that have it. | [Networking and Serial](Networking-and-Serial) |
| **Mouse sensitivity** | 0.25x to 1.0x. | [Keyboard and Mouse](Keyboard-and-Mouse) |
| **Pointer speed follows the picture's scale** | | [Keyboard and Mouse](Keyboard-and-Mouse) |
| **Alt = Command** | | [Keyboard and Mouse](Keyboard-and-Mouse) |
| **Fast boot**, **Skip chime** | Speed up the start. Shown on the compact Macs and the Mac II family only; Skip chime needs Fast boot. | [Sound](Sound) |
| **Fast floppies** | Runs the Mac flat out while a floppy is read or written. Shown on the SE FDHD only. | [Speed and Performance](Speed-and-Performance#the-se-fdhds-floppies) |

### Capture & States

| Control | What it does | See |
|---|---|---|
| **Save Screenshot to File...** | A PNG of the Mac's screen. | [Display and Video](Display-and-Video) |
| **Record Video to File...** / **Stop Recording**, **Open Captures Folder** | An MP4 of the screen. | [Display and Video](Display-and-Video) |
| **Copy from the Mac (F6)**, **Paste into the Mac (F7)** | Text between the host's clipboard and the Mac's. | [Keyboard and Mouse](Keyboard-and-Mouse) |
| **Save State...**, **Load State...**, **Quick Save (F5)**, **Quick Load (F9)** | Save states. | [Save States](Save-States) |

### Advanced

- **Write the per-second timing log (MAC_TIMING) to a file**, with a file field and **Browse...**. See [Debug Drawer](Debug-Drawer).
- **Debug Console & Memory (F8)** opens the debug drawer.

## The status bar

The strip under the Mac's screen (turn it off with **Show status bar** on the Display page). Each segment lights green while it is active.

| Segment | Meaning |
|---|---|
| `60fps 100%` | Frames per second and the speed against a real Mac. `STOPPED` if emulation has stopped; `SHUT DOWN - safe to quit` once the Mac has shut down. |
| `CPU 45%` | How busy the host thread running the Mac is. The G3s and G4s also show the instruction rate they are paced at, in MIPS. |
| `640x480` | The Mac's screen size. |
| `FD1 R`, `FD2 W`, `FD1 -` | Floppy drive activity (reading, writing, idle). Not shown on models without a floppy drive. |
| `HD R12/W3` | Hard disk reads and writes. |
| `CD R5` | CD-ROM reads (ATAPI drives). |
| `NET off`, `NET ↑x ↓y` | Ethernet traffic. `LT` means LocalTalk. |
| `PRN off`, `PRN idle`, `PRN receiving`, `PRN 2 saved` | The virtual printer. |
| `SER A tx12` | Serial port traffic. |

On a window 1500 pixels wide or more the text is drawn twice as large. In fullscreen the bar is hidden while the mouse is captured.

## The window title

The Mac's window title reads `Anubus — machine — configuration`, followed by:

- `*` when the configuration has unsaved changes;
- `[cold reboot needed for some changes]`;
- `[REC]` while recording video;
- `[click to capture the mouse; F12: menu]` or `[Captured — Middle-Click, Right Ctrl, Ctrl+Alt or Alt-Tab to release]`;
- `[shut down: safe to quit]` after the Mac has shut down.

## When emulation stops

If the emulated processor hits a fault it cannot recover from, or the Mac restarts three times without reaching the Finder, emulation stops and a dialog says why. The status bar shows `STOPPED`. Use **Reboot** to try again, or change the configuration first. See [Troubleshooting and FAQ](Troubleshooting-and-FAQ).

When you shut the Mac down from its Special menu, Anubus saves the disks and says it is safe to quit.
