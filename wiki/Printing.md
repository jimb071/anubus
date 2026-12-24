# Printing

Anubus has two virtual printers for the 68k Macs: an **ImageWriter II** on the serial ports, whose output is saved as PNG pictures of the pages, and a **LaserWriter** on LocalTalk, whose output is saved as PostScript (and PDF when Ghostscript is installed). Both write into the `prints` folder. This page explains how to turn them on, how to set up the Mac to print, where the files go, and how far printing has been tested.

**Status:** the printers' side is built and tested on its own, but **no print job from a real Mac printer driver has been completed yet**. The Chooser with LaserWriter 8 does find the virtual LaserWriter (on a IIci). Treat printing as experimental, and please report what happens.

## Which machines

Printing uses the Mac's serial ports, so it works only where those are connected:

| Machines | Virtual ImageWriter | Virtual LaserWriter |
|---|---|---|
| The 68k Macs (Macintosh 128K to the Quadras and the LC 580) | Yes | Yes |
| Power Macintosh 6100, 7100, 8100, 8500, G3 and G4 | No | No |

On the Power Macs the serial ports are not connected in the app. There is no virtual printer over Ethernet or USB.

## The settings

All in **F12 > Sound, Network & Input**:

| Setting | Profile key | Default | What it does |
|---|---|---|---|
| **Virtual ImageWriter (printer capture)** | `printer` | on | Collects what the Mac sends to its serial ports and saves it as ImageWriter pages. |
| **Virtual LaserWriter** | `laserwriter` | on | A LaserWriter on the Mac's LocalTalk. It answers only while the Mac has AppleTalk active. |
| **Finish Print Job Now** (button) | | | Saves the job being received straight away, instead of waiting for the printer to go quiet. |
| **Open Prints Folder** (button) | | | Opens the `prints` folder in your file manager. |

The keys are at the top level of a configuration file:

```toml
printer = true
laserwriter = true
```

## The virtual ImageWriter

### How it works

With **Virtual ImageWriter** on, Anubus listens to the bytes the Mac sends out of its serial ports (an ImageWriter driver may use either port). It holds the port's CTS line on, so the driver sees a ready printer. It reads the bytes as an ImageWriter II would and draws the pages.

A job is finished, and saved, when:

- the Mac has sent nothing for **two seconds**,
- you press **Finish Print Job Now**,
- the Mac is restarted, or you quit Anubus.

The status strip shows `PRN receiving` while bytes arrive, then `PRN N saved`, and a message names the file: "Print job saved to prints/: ... (N pages)".

### Setting up the Mac

1. Install an **ImageWriter** printer driver in the System Folder (from the system's install disks; the System 6.0.8 floppy and the Disk Tools floppies used for testing have none).
2. Open the **Chooser**, click **ImageWriter**, and choose the **printer port** or the **modem port**.
3. Print from any program.

If AppleTalk is active, the printer port carries LocalTalk instead; choose the modem port for the ImageWriter, or make AppleTalk inactive.

### The files

For each job, in `prints/`:

| File | What it is |
|---|---|
| `YYYYMMDD-HHMMSS-NN.imagewriter` | The raw bytes the Mac sent, exactly. |
| `YYYYMMDD-HHMMSS-NN-p1.png`, `-p2.png`... | One picture per page that has ink on it, in 8-bit grey. |

The time stamp is in **UTC**, and `NN` counts the jobs of the session. A page is US Letter, 1360 x 1584 dots (160 dots per inch across, 144 down).

### What the ImageWriter understands

Printable text (drawn with a simple 8x8 font), carriage return, line feed, form feed, backspace and tab; bit images (`ESC G` at 80 dpi, `ESC g` at 160 dpi, `ESC K`); line feed distance (`ESC T`), left margin (`ESC L`), 6 or 8 lines per inch (`ESC A`, `ESC B`), and the 10, 12, 15 and 17 characters-per-inch pitches. Other escape codes are skipped. Text does not use the ImageWriter's real fonts, and pages printed in the driver's graphics mode come out as the bit images the driver sends.

Not yet tested: output from Apple's ImageWriter driver. The pin order of bit images, the pitch arithmetic and the character shapes have not been checked against real driver output.

## The virtual LaserWriter

### How it works

With **Virtual LaserWriter** on, each Anubus window has its own PostScript printer named **Virtual LaserWriter** on its Mac's LocalTalk (the printer port). It speaks the AppleTalk printing protocols (it takes a node number, answers the Chooser's name lookup, accepts the print job's connection) and collects the PostScript the driver sends. It does not run the PostScript: it answers the driver's questions about the printer with their default answers, which is what lets the driver finish.

It answers only while the Mac's AppleTalk is active on LocalTalk. It is heard by its own Mac only: with [LocalTalk between instances](Networking-and-Serial#localtalk-between-instances) on, other windows' Macs do not see it (each has its own).

### Setting up the Mac

1. Install a **LaserWriter** driver (LaserWriter 8 has been used; it needs System 7).
2. Open the **Chooser** and click **AppleTalk Active** (or set AppleTalk to the printer port in its control panel).
3. Click **LaserWriter 8** (or your LaserWriter driver). **Virtual LaserWriter** appears in the list of printers. Select it. LaserWriter 8 may ask you to set it up; the automatic setup is not yet tested.
4. Print from any program.

### The files

For each job, in `prints/`:

| File | What it is |
|---|---|
| `YYYYMMDD-HHMMSS-psNN.ps` | The PostScript the driver sent. Open it with a PostScript viewer, or convert it. |
| `YYYYMMDD-HHMMSS-psNN.txt` | A summary: size, title, creator, page count, and how many `showpage`s it has. |
| `YYYYMMDD-HHMMSS-psNN.pdf` | A PDF, made only when **Ghostscript** is installed and on your PATH (`gswin64c`, `gswin32c` or `gs`). |

A message says "PostScript job saved to prints/: ...". Anubus has no PostScript renderer of its own, so without Ghostscript there is no picture of the pages.

### What has been checked

- On a IIci with System 7.0.1, the Chooser with LaserWriter 8 (from System 7.5.3), with AppleTalk made active, lists **Virtual LaserWriter**: the first real printer driver to find it.
- The protocols were built from Inside AppleTalk and are tested against a scripted client; the printer shares the cable with a starting Mac without disturbing it.

Not yet tested: a complete print from a LaserWriter driver; the System 6 LaserWriter driver (none was available).

## The prints folder

`prints/` is in the Anubus folder (see [Files and Folders](Files-and-Folders)), next to `configs/` and `disks/`. It is made when the first job is saved or when **Open Prints Folder** is used, which opens it.

Print jobs are not part of a [save state](Save-States).

## Printing to a real printer

There is no direct path to a printer on your computer. Print the saved PNG or PDF files from your computer instead. Alternatively, a serial printer on a real serial port can be reached by carrying the Mac's port to your computer with a [serial link](Networking-and-Serial#the-serial-ports) (`file:COM1`, for example); a linked printer port is taken away from the virtual ImageWriter. This is not yet tested.

## Troubleshooting

| Problem | Try |
|---|---|
| The Chooser shows no printer types | The System Folder has no printer drivers: install them from the system's disks. |
| Nothing is saved | Check that **Virtual ImageWriter** is on and the Chooser's port matches; wait two seconds after the Mac finishes, or press **Finish Print Job Now**. |
| The LaserWriter does not appear in the Chooser | Make AppleTalk active, and use the printer port for AppleTalk; check that **Virtual LaserWriter** is on. |
| The printer port is not captured | A **Printer port link** is set (it takes the port), or the port carries AppleTalk. |
| No PDF | Install Ghostscript and make sure `gswin64c`, `gswin32c` or `gs` runs from a command prompt. |

## See also

- [Networking and Serial](Networking-and-Serial): LocalTalk and the serial ports.
- [Hardware Properties Window](Hardware-Properties-Window): where the settings are.
