# Troubleshooting and FAQ

Answers to the problems people meet most often, grouped by subject: ROMs, starting up, disks and CDs, the screen, sound, the mouse and keyboard, speed, save states, and Linux specifics. Each answer says what the app is telling you and what to do. If your problem is not here, open the debug drawer with **F8** (see [Debug Drawer](Debug-Drawer)): its Console & Errors tab lists SCSI and ATA errors, unanswered hardware accesses, processor faults and sound underruns.

## ROMs

### The app says "ROM image not found ... Choose a ... ROM file" when it starts

The configuration it was about to show names a ROM file that does not exist, and no other saved configuration has one. The message names the ROM it wants, with its checksum (for example "Choose a Macintosh Classic (A49F9914) ROM file"). Click OK and pick the ROM; Cancel quits.

To avoid the question: put your ROMs anywhere under `roms/`. The app recognises ROMs by their contents, not their names, and fills them into the default configurations when it writes them. See [ROMs](ROMs).

### I added a ROM, but the configuration still does not find it

The default configurations are filled from a scan when they are written. For a ROM added later:

1. Open **F12 > CPU, ROM & RAM**.
2. Click **Rescan**. It fills every default configuration whose ROM is unset or missing. A dialog lists the configurations it changed.
3. If a configuration names a file that exists but is the wrong ROM (another machine's, a bad dump), use **Apply Matched ROMs to Defaults** instead: it also replaces those.

Configurations you made yourself are never changed by these buttons; choose the ROM on **Quickstart** (**Choose...**, or **Default** for the best one found).

### What do the ROM badges mean?

| Badge | Meaning |
|---|---|
| Verified official ROM | The checksum and CRC32 match a known ROM for this model. |
| Known alternate revision | Another known revision that runs this model. It should work. |
| Bad dump / modified checksum | The header checksum does not match the contents: the dump is damaged or patched. |
| Another model's ROM | A known ROM, but for a different Mac. |
| Unrecognized ROM | Not a ROM the app knows. |
| Missing | No file at that path. |

The table on **CPU, ROM & RAM** lists every ROM found, with its status, header checksum and CRC32.

### The machine refuses to start: "the ... needs its 1 MB ROM (...)"

The builder checks the ROM's size and, for several models, its checksum before starting. The message names what is needed. Common cases:

- The Quadra 950 takes only its own ROM (`3DC27823`), not the Quadra 700/900's.
- The LC III takes only `ECBBC41C`, the LC 580 only `06684214`, the Quadra 650/800 family only `F1ACAD13` (or `F1A6F343`).
- The Blue & White G3, the G4 (PCI Graphics) and the G4 (AGP Graphics) need ROMs built from Apple's firmware updaters; there is no dump to use. See [Extracting ROMs from Firmware Updates](Extracting-ROMs-from-Firmware-Updates).

## Starting up

### Start, OK and Apply are greyed out

A setting is impossible on this model, and a message above the footer (or on the Expansion Slots page's Status box, for cards) says which. Fix it, or follow the model it names ("Requires Macintosh IIci or higher"). Amber messages are only warnings and do not block.

### "... is too old for ..." or "... requires a 68030 or later: unsupported on ..."

Before booting, the app reads the System version on the disk that would start the Mac and compares it with the range the model supports. Examples: System 7.6 and later need a 68030; Mac OS 8.0 needs a 68040 or PowerPC; 8.5 and later need a PowerPC; the LC III needs System 7.1 or later; the Quadra 650/800 family needs 7.1 or later. Use a system in the model's range ([Supported Machines](Supported-Machines) lists them) or choose another model. A disk whose System cannot be read is not checked.

### The Mac shows the flashing "?" disk

The ROM found no disk it can start from. Check, in order:

1. **Is a start-up disk attached?** See **Quickstart > Start-up Disks** or the **Drives** page. The configurations on Quickstart have no disk at all: insert a floppy, or mount a CD or a hard disk.
2. **Is the disk bootable on this machine?** A data disk, a blank disk, or a system too old for the model shows the "?".
3. **Is it a bare volume?** A `.hfv` file (an HFS volume without a partition map) needs Apple's SCSI driver to start a 68k Mac or a NuBus Power Mac. The app wraps it with `disks/apple_scsi_driver.bin` (or the profile's `scsi_driver`); without that file it cannot.
4. **On the Beige G3, a disk at ID 1 (the ATA slave)** is only seen with the later ROM `78F57389`. With `79D68D63` it stays invisible. Choose the other ROM on **CPU, ROM & RAM**, or put the disk at ID 0.

With no disk at all, some machines keep looking: a CD put into an empty drive while the "?" flashes starts the LC 580, for example.

### "Emulation stopped: the Mac keeps restarting before the Finder starts"

The Mac restarted three times without reaching the Finder. This usually means the disk at SCSI ID 0 is not a usable start-up disk (for example an uninitialized one) and no start-up floppy is inserted. Insert a start-up floppy or change the disk, then press `F12` and click **Reboot** at the foot of the settings window.

### "Emulation stopped: ..." with a processor fault

The emulated processor reached a state the emulator cannot continue from. Note what you were doing and what the debug drawer (**F8**) shows, then press **Reboot**. If it happens at the same place every time on a PowerPC Mac, try starting with `PPC_NOJIT` set (see [Command Line](Command-Line)) to see whether the JIT is involved.

### Nothing happens when I press Start while "Packing the host folder" is shown

A configuration with a shared host folder packs the folder into a disk image before the Mac starts. A large folder takes a while the first time; a progress box and the window title show how far it is. The Mac starts by itself when the packing is done. An unchanged folder is not packed again next time.

### The Mac does not start after I changed the memory, model, ROM or a hard disk

Those changes wait for a cold restart: the pages concerned are marked with an amber `*`, and the footer shows **Cold Reboot**. Press it (or **Reboot**). Floppies, CDs in watched drives and the application's own settings change at once.

### The Mac shut down. How do I start it again?

Press **Reboot** in the settings window's footer. (Machines with soft power say "The Mac has shut down, and its disks and settings are saved: it is safe to quit"; others show the Mac's own "It is now safe to switch off your Macintosh", whose Restart button also works.)

### How do I zap the PRAM?

Quit the app, then delete the model's file in `pram/`: `pram-<model>.bin` for most models, `nvram-<model>.bin` for the G3, G4 and 8500. The next start uses fresh PRAM, as Command-Option-P-R does on a real Mac. On the G3 and G4 this also resets Open Firmware's settings, including the start-up device.

## Disks, floppies and CDs

### A hard disk I attached while the Mac runs does not appear

On the 68k Macs and the NuBus Power Macs, the Mac reads its SCSI drivers only at start-up, so a new hard disk appears after a cold restart (**Cold Reboot**). Floppies, and CDs in drives the Mac watches, can be changed at any time.

### A CD is not seen on a 68k Mac

The 68k Macs need Apple's CD-ROM software in the System Folder (System 7.5 includes it) to use a CD-ROM drive. Without it a CD is not mounted. With it, a disc can also be changed while the Mac runs. The CD-ROM drive is always at SCSI ID 3 unless a hard disk is there.

### A floppy is refused or ejected at once

- The Macintosh SE and the Plus read 800K disks only (and the 128K/512K 400K only); a 1.44 MB image is refused. Use a Classic, SE FDHD or a later Mac for 1.44 MB disks.
- The Power Macintosh 6100, 7100, 8100, 8500, the LC 580, the Blue & White G3 and both G4 models have no emulated floppy drive.

### A Classic started from the System 6.0.8 floppy asks for "System Startup" when I insert a second floppy

System 6.0.8 on that floppy leaves almost no room in its system heap, so mounting the second disk makes the File Manager take the start-up floppy offline. The emulator behaves as the real Mac would. Start from a hard disk, or from System 6.0.3, to use two floppies.

### The System 7.5.3 installer fails with "An unknown error #-127" on a blank disk

Blank disks made by older versions of Anubus had a fault in their catalog that the Installer trips over. Disks created now are fine. For an old one, erase it in the Finder (**Special > Erase Disk**) before installing.

### Mac OS Install 9.2.2 stops at "Big System Morsels"

The message is "Problems were encountered reading the source file 'Big System Morsels'. Installation cannot continue." Neither the CD image nor the disk is damaged: Apple's Installer has run out of the memory it gives itself, which depends on the timing of the run. Quit it and run **Mac OS Install** again onto the same disk. If it stops again, start the app with another fixed speed (for example `MAC_MIPS=120`, see "Speed" below) for the install.

### A disk on the PCI SCSI card is not seen

Disks on the ATTO SCSI card (53C875) need a SCSI Manager 4.3 driver: make a blank disk on the Expansion Slots page and initialize it with Drive Setup (from the Mac OS 9 CD). Disks prepared with HD SC Setup or by packing a folder do not work there. Only sparse images can go on the card.

### My disk image changed even though I only looked at it

Raw images are written back whenever the Mac writes to them: a boot updates the desktop database and dates. Always work on copies of images you care about. Disk Copy 4.2 and MacBinary images are never written back.

## The screen

### The window is black

- **IIx and IIcx**: they have no built-in video and need the Anubus Virtual Display card in a NuBus slot (their default configurations have one in slot `$9`).
- **A NuBus Mac with the on-board video turned off** and no display card would have no screen; such a configuration is refused.
- **Beige G3 with its on-board video off**: Open Firmware shows nothing (its console moves to the serial port), so the screen stays black until the Mac OS opens the PCI card's driver.
- **G4 with the AGP card removed**: the picture comes from a PCI display card; without one the window is black at 800x600 (the configuration is refused unless a display card is in a slot).
- **Blue & White G3 and G4 (PCI Graphics)**: they need the Rage 128 card in slot `J12`.
- **The picture is drawn on the GPU and stays black**: try `--renderer software` (or `MAC_RENDERER=software`) to rule out the GPU path. If that shows the picture, update your Vulkan driver.

### The window keeps changing size when a game switches resolution

That is the **1:1 Native** or **2x** scale, which size the window for each mode. Choose **Fit (Keep Aspect Ratio)** (the default for new configurations), **Integer Scale** or **Stretch to Fill** on the **Display** page and save the configuration. Profiles saved by older versions keep their `scale = "2x"` until you change it.

### The picture looks soft

At a fractional scale the picture is filtered. On the **Display** page, tick **Sharp** (crisp pixels at any size, blending only the edge pixels) or **Nearest** (no smoothing at all), or choose **Integer Scale**. A tiling window manager sizes the window itself, so this matters there most. Hiding the status strip can also let a picture fit at 1x.

### The second screen does not appear

A second window opens only for a display card in a PCI slot beside the machine's own video (a PCI Rage 128, a Voodoo4/5, the Anubus Virtual Display), once the Mac OS has given the card a mode. On a NuBus Mac, the on-board video has to be kept on for the card to be a second screen. See [Display and Video](Display-and-Video).

## Sound

### There is no sound

- **The speed is above 1x.** The app plays sound only at 1x real time. During fast boot, while an SE FDHD reads a floppy (**Fast floppies**) and at 2x to 8x or Unthrottled it is silent; it resumes a few frames after returning to 1x.
- **Quadra 700 and 900 start-up chime**: this chime is hardware-compressed and is not reproduced. Put a recording at `sounds/quadra_chime.wav` (16-bit PCM WAV) to hear one; without it these Macs start silently. Later sounds play normally.
- **LC 580 start-up chime**: not audible, and no recording stands in for it.
- **The Mac's own volume** may be at zero (Sound control panel).
- **The host's audio device**: check the debug drawer's Video/Audio filter for underruns.

### The sound crackles

When the emulation cannot keep a steady pace (a heavy game, a slow host), the sound queue runs dry. The app then keeps more sound in reserve, up to 125 ms, and gives it back after thirty seconds without trouble, so crackling at the start often settles. If it persists, the host is not keeping up: see "Speed" below.

## Mouse and keyboard

### How do I get my mouse pointer back?

Press **Right Ctrl**, or **Ctrl+Alt**, or click the **middle mouse button** (not on the G4, whose USB mouse uses the middle button). Switching to another window also releases it.

### Clicking the Mac's screen does not capture the mouse

The settings window is open: close it (**F12**, OK or Cancel) first. A click on the second screen's window also releases the mouse.

### The Windows key opens the Start menu

While the mouse is captured, the app swallows the Windows key (it is Command). If the Start menu still opens (Windows sometimes removes the app's keyboard hook), the window loses the focus and the capture; click the Mac's screen again. The hook is put back every two seconds while captured.

### Function keys F5 to F9, F11 and F12 do not reach the Mac

They are the application's keys (quick save and load, clipboard, debug drawer, full screen, settings window), captured or not. A Mac program cannot be given those keys from the host keyboard.

### Letters are typed twice, or a held key does not repeat

Above 1x, every ordinary key is released by the app after three of the Mac's frames, so that the Mac does not see a long press and repeat it; a held key therefore does not repeat at those speeds. Modifier keys stay down as long as you hold them. At 1x keys behave normally.

### F7 typed the wrong characters

F7 types the host's clipboard as key presses on a US keyboard layout. A Mac set to another keyboard layout, or with Caps Lock on, gets other characters. Accented letters and other scripts are left out.

## Speed

### The emulator is slow

1. **Use a release build**: `cargo run --release -p mac-desktop`. A debug build is far too slow.
2. **Check the speed setting**: the status strip shows the speed and the processor load. 1x is real time.
3. **PowerPC Macs**: the JIT works only on x86-64 hosts; elsewhere the interpreter runs. On the G3 and G4, the app raises the emulated processor's rate (shown as `MIPS` in the status strip) while the host has time to spare, and lowers it when it does not. `MAC_MIPS=n` holds it at a fixed value.
4. **The JIT's instruction cache** (CPU, ROM & RAM page, G3 and G4): Low (1,024 pages) for hosts with 4 to 8 GB of RAM, Balanced (4,096) for 16 GB, High (8,192, the default) for 32 GB or more. A cache that is too small makes the JIT recompile code again and again.
5. **The Power Macintosh 6100, 7100, 8100 and 8500** run at a fixed rate that is not adjusted to the host (the 8500: 120 MIPS).
6. **3D cards**: choose a GPU rasteriser on the Expansion Slots page (see [Expansion Cards](Expansion-Cards)).
7. `MAC_TIMING=1` prints, once a second, where the time goes (see [Command Line](Command-Line)).

[Speed and Performance](Speed-and-Performance) covers all of this in full.

### The Mac's clock is wrong

The app sets the Mac's clock to the host's local time and time zone, and keeps it in step about once a second, at any speed. A time you set yourself in the Mac (Date & Time) is kept as an offset. Mac OS X reads the clock only at start-up and keeps its own time, so above 1x it drifts: turn on "Set date & time automatically" in its Date & Time preferences (the built-in NAT passes network time through).

## Save states

### "this state was saved by another version of the emulator"

The machine's save-state format changed in an update (new hardware state was added), and older states of that machine can no longer be loaded. The message gives both format numbers. Start the Mac from its disks instead. See [Save States](Save-States).

### "this is a saved state of a ...; the running machine is a ..."

A state can only be loaded into the same kind of machine. Load the configuration of that machine first.

### After loading a state my disk is not updated

A state carries its own copy of the flat hard disks, and those are no longer written back to the image files after a load (the app says "State loaded (its disks are not written back to the image files)"). Sparse disks are not part of the state and keep being written in place.

## Linux

### Open and Save dialogs do not appear

The file dialogs use the XDG desktop portal. Make sure `xdg-desktop-portal` and a backend for your desktop are installed and running.

### The program crashes inside the Vulkan loader

Implicit Vulkan layers (Steam's overlay, MangoHud, Fossilize, gamescope's) are loaded into every Vulkan program and have crashed the GPU rasterisers when several started at once. Start the app with `VK_LOADER_LAYERS_DISABLE=~implicit~` to turn them off. As a fallback, `--renderer software` avoids the GPU for presentation, and the 3D cards can be set to their CPU rasteriser.

### Building fails for missing libraries

Install the development packages listed on [Installation and Building](Installation-and-Building) (ALSA, udev, xkbcommon, Wayland, Vulkan loader, pkg-config).

## Files

### Where did my screenshot, recording, printout or save state go?

| What | Folder |
|---|---|
| Screenshots and videos | `captures/` (the save dialog starts there) |
| Save states | `states/`; the quick state is `states/quick-<configuration name>.state` |
| Printouts | `prints/` (the Sound, Network & Input page has **Open Prints Folder**) |
| PRAM and NVRAM | `pram/` |
| Configurations | `configs/` |

[Files and Folders](Files-and-Folders) has the full list. All are inside the app's home folder: normally the checkout it was built from, or the folder of a copied app with its own `roms/` or `configs/`, or `ANUBUS_HOME`. See [Installation and Building: The folders the app uses](Installation-and-Building#the-folders-the-app-uses).

### Can I run two copies of Anubus at once?

Yes. Two instances with LocalTalk turned on can even talk to each other over the printer port (see [Networking and Serial](Networking-and-Serial)). Do not let both use the same disk image: each would overwrite the other's changes.
