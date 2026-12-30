# Getting Started

This page walks through the first launch of Anubus: the configuration chooser, picking a model, giving it a ROM and a disk, starting it, and taking control of the mouse and keyboard. It ends with two complete first boots: a Macintosh Classic from a System 6 floppy, and a Power Macintosh G3 from a Mac OS 9 CD. It assumes you have built the program ([Installation and Building](Installation-and-Building)).

## What you need

- **A ROM image** for the Mac you want to run, dumped from a machine you own. Put it anywhere under `roms/` in the checkout; its name does not matter. See [ROMs](ROMs) for the checksum each model needs. The Blue & White G3 and both G4 models use a ROM built from Apple's firmware updater: see [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates).
- **A disk with a system on it**: a floppy image, a hard disk image or a CD image. `disks/` is the usual place. See [Disk Images and Drives](Disk-Images-and-Drives). If you only have installer disks, see [Installing Mac OS](Installing-Mac-OS).

**A raw disk image is written to while the Mac runs.** Keep a copy of any image you care about, and point the emulator at the copy.

## The first launch

Start the emulator:

```
cargo run --release -p mac-desktop
```

1. On its first start the app scans `roms/` and writes a **default configuration** (a profile) for every model into `configs/`, and one for every preset (for example `mac-iici-25.toml` or `g4-sawtooth-450.toml`). Each default profile names the ROM the scan matched to its model. The scan's findings are also printed to the terminal as `ROM scan: ...` lines.
2. Two windows open: the Mac's window (black, idle, titled "Anubus — <machine> — choose a configuration to start") and the settings window, **Anubus Settings (F12)**, on its **Configurations** page. Nothing runs yet: this is the configuration chooser.
3. The configuration shown is the one you used last, or on the very first start a saved one whose ROM was found (the Classic with System 7.0.1, if its ROM is there).

If no configuration has a ROM that exists, the app asks for a ROM file before opening: "ROM image not found: ... Choose a <model> ROM file." Click OK and pick the ROM, or Cancel to quit.

## The settings window in brief

The settings window has a page list on the left, grouped in three:

| Group | Pages |
|---|---|
| Settings | **Quickstart**, **Configurations** |
| Hardware | **CPU, ROM & RAM**, **Removable Media**, **Drives**, **Expansion Slots** |
| Host | **Display**, **Sound, Network & Input**, **Capture & States**, **Advanced** |

The footer holds **Reset**, **Reboot** and **Quit** on the left, and **Start** (before the Mac runs; **OK** afterwards), **Apply** and **Cancel** on the right. Every page is described on [Hardware Properties Window](Hardware-Properties-Window).

There is no menu bar: every command is a button on one of these pages. **F12** opens and closes the window at any time.

## Starting a configuration

### The quick way: an existing configuration

1. On **Configurations**, click a configuration in the list (the search box filters it). Double-click, or click **Load**, to show it in the window.
2. Press **Start** in the footer.

### Building your own: Quickstart

1. Open **Quickstart**.
2. In **Emulated Hardware**, choose the **CPU** family (68000, 68030, 68040 or PowerPC), then the **Model**. Choosing a model switches the draft to that model's default hardware (memory, ROM, screen, FPU, network) and loads the first saved configuration for it, if there is one. A line under the Model list shows the model's defaults and the range of systems it starts.
3. The **Configuration** list shows Anubus's own configurations for that model; pick one. Those you save are on **Configurations**.
4. In **ROM**, check the badge. "Verified official ROM" means the right ROM was found. Otherwise click **Choose...** and pick the file, or **Default** to use the best ROM the scan found for the model. "Missing" means the model has no ROM yet: the Mac cannot start until you choose one.
5. In **Start-up Disks**, use **Insert...** (floppy 1), **Mount...** (the hard disk at ID 0) or the CD-ROM line's **Mount...** to attach a disk. More drives, and new blank disks, are on the **Drives** and **Removable Media** pages.
6. Check **Summary** (model, processor, memory, disks, cards, sound, network).
7. Press **Start**.

**Reset to Model Defaults** (under the Model list) restores the model's default hardware while keeping the configuration's name and its drives.

### Problems before the start

If a setting is impossible on the chosen model (too much memory, a slot the model lacks, a ROM for another Mac), a message appears above the footer, and **Start**, **OK** and **Apply** stay disabled until it is fixed. Warnings (in amber) do not block the start. The message names the model that would allow the setting, such as "Requires Macintosh IIci or higher".

The app also reads the System version on the start-up disk before it boots. A system too new or too old for the model is refused with the reason (for example "System 7.6 requires a 68030 or later: unsupported on the Macintosh SE").

## While the Mac runs

### Mouse and keyboard

1. **Click the Mac's screen** to capture the mouse and keyboard. The host pointer disappears and all mouse movement and keys go to the Mac.
2. To release them: **Right Ctrl**, or **Ctrl+Alt**, or (on every machine except the G4) the **middle mouse button**. Switching to another window also releases them.

While captured:

| Host key | Mac key |
|---|---|
| Left Alt, Windows key | Command |
| Right Alt | Option |
| Ctrl | Control |

The application keeps a few function keys for itself, captured or not, so the Mac never sees them:

| Key | Does |
|---|---|
| **F12** | Opens or closes the settings window (releasing the mouse first). |
| **F11** | Window or full screen. |
| **F5** / **F9** | Quick save / quick load of the machine's state. |
| **F6** | Copies the text on the Mac's clipboard to the host's clipboard. |
| **F7** | Types the host's clipboard text into the Mac. |
| **F8** | Opens the debug drawer. |

The title bar says "F12: menu" while the mouse is free. More on keys, the mouse speed and the G4's three-button mouse on [Keyboard and Mouse](Keyboard-and-Mouse).

### The status strip

The strip under the picture shows the speed, the processor load, the emulated screen size, the floppy (`FD1`, `FD2`) and disk (`HD`, `CD`) activity, and the network, printer and serial state. The **Show status bar** check box on the **Display** page turns it off.

### Changing things while the Mac runs

Open the settings window with **F12**, change what you need, and press **Apply** or **OK**:

- Floppies, and discs in CD drives that the Mac watches, change at once.
- The window's scale, the speed and other application settings change at once.
- Everything else (model, memory, ROM, hard disks, cards) waits for a cold reboot. The pages concerned are marked with an amber `*`, a note says that the configuration shown doesn't match the one the Mac is using and that a cold reboot is required (with another model chosen, it names both Macs), and a **Cold Reboot** button appears in the footer. Nothing is restarted until you press it (or **Reboot**).

You can also **drag and drop** onto the Mac's window: a folder becomes a shared host-folder disk, a CD image (`.iso`, `.toast`, `.cdr`, `.cue`) goes into the CD-ROM drive, a floppy-sized image into floppy drive 1, and any other image onto the first free SCSI ID.

### Saving the configuration

Your changes live in the window until you save them:

- **Configurations > Save** writes the configuration shown to its file in `configs/`.
- **Save As...** writes it to a new file (Save As is also how to duplicate a configuration).
- **Name** and **Description** on the same page label it in the list.

Quitting with unsaved changes asks first. See [Configuration Profiles](Configuration-Profiles) for the file format.

### Stopping

- Shut the Mac down from its own Special menu. Machines with soft power (most of the later ones) switch themselves off; the app then writes the disks and PRAM and says "The Mac has shut down, and its disks and settings are saved: it is safe to quit." Others end at "It is now safe to switch off your Macintosh."
- **Quit** in the footer (or closing the window) ends the app. Changed raw disk images are written back on eject, reboot and quit in any case.
- **Reset** is the Mac's reset button; **Reboot** is a cold restart that also takes any waiting configuration changes.

## Next time: `--last`

`cargo run --release -p mac-desktop -- --last` boots the configuration you used last at once, without the chooser. `-- --profile NAME` starts a named one (`configs/NAME.toml`). See [Command Line](Command-Line).

## Your first boot: a Macintosh Classic with a System 6 floppy

The repository's base profile `classic-6.0.8.toml` is set up for this.

1. Put the Classic ROM (checksum `A49F9914`, 256 KB) anywhere under `roms/`.
2. Put a System 6.0.8 start-up floppy image at `disks/System_6.0.8.dsk`. A raw image or a Disk Copy 4.2 image both work; the Classic's SuperDrive reads 800K and 1.44 MB disks.
3. Run `cargo run --release -p mac-desktop`.
4. On **Configurations**, pick "Macintosh Classic (4 MB, System 6.0.8)" and press **Load**.
5. Check on **Quickstart** that the ROM badge says "Verified official ROM", and that Floppy 1 shows the disk. If your floppy has another name, click **Insert...** and choose it.
6. Press **Start**. The Classic chimes, runs its memory test (fast-forwarded: the app runs the silent part of a cold start unthrottled), shows the happy Mac and starts the Finder.
7. Click the screen to use the mouse. Press **Right Ctrl** to get the host pointer back.
8. When done, choose **Special > Shut Down** in the Finder, then **Quit**.

For a Macintosh SE, the base profile `se-6.0.3.toml` expects `disks/System_6.0.3.dsk` (800K; the SE's drives do not read 1.44 MB disks). For a Macintosh 128K or 512K, choose the model on Quickstart and insert a System 1.1 400K disk with **Insert...**: they have no SCSI port and start only from floppies.

## Your first boot: a Power Macintosh G3 from a Mac OS 9 CD

1. Put the Beige G3 ROM (checksum `79D68D63` or `78F57389`, 4 MB) under `roms/`.
2. Have a Mac OS 8.5 to 9.2.2 CD image (`.iso`, `.toast` or `.cdr`) ready.
3. Run the app. On **Quickstart**, choose CPU **PowerPC**, then **Power Macintosh G3 (Beige)**. Its default configuration has 64 MB and no disk.
4. In **Start-up Disks**, click the CD-ROM line's **Mount...** and choose the CD image.
5. Press **Start**. The G3 chimes, Open Firmware starts the Mac OS from the CD, and the Finder appears.
6. To install onto a hard disk: on **Drives**, use **Create** under Hard Disks to make a blank disk, cold-reboot so the Mac sees it, then initialize it with Drive Setup from the CD and run the installer. [Installing Mac OS](Installing-Mac-OS) has the details.
7. Save the configuration (**Configurations > Save As...**) so the disk is attached next time.

The Power Mac G4 (AGP Graphics) works the same way with a Mac OS 9.2.2 or Mac OS X 10.2 CD, once you have built its ROM from Apple's G4 Firmware Update 4.2.8 ([Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates)).

## Where next

- [Supported Machines](Supported-Machines): what each model offers and which systems it starts.
- [Hardware Properties Window](Hardware-Properties-Window): every page and setting.
- [Moving Files](Moving-Files): getting files into and out of the Mac.
- [Troubleshooting and FAQ](Troubleshooting-and-FAQ): when something does not work.
