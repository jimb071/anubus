# Installing Mac OS

This page walks through getting a working system onto an emulated Mac, family by family: the compact Macs from floppies, the 68k Macs from floppies or a CD, the NuBus and PCI Power Macs with System 7.5.3, the Beige G3 with Mac OS 8 and 9, and the G4 with Mac OS 9.2.2 and Mac OS X 10.2. Each walkthrough says what has actually been tried in Anubus and flags what has not. You supply the system software (Apple's floppy and CD images); Anubus includes none.

Before you start:

- Have the machine's ROM in place ([ROMs](ROMs)).
- For the SCSI Macs, have the Apple SCSI driver in `disks/apple_scsi_driver.bin` (made once from a System 7 Disk Tools floppy image; see [Disk Images and Drives](Disk-Images-and-Drives#partitioned-disks-bare-volumes-and-the-apple-scsi-driver)). The app needs it to create blank SCSI disks.
- Know where things are: **F12 > Quickstart** chooses the model, **F12 > Drives** holds the hard disks and the start-up disk, **F12 > Removable Media** the floppies and CDs. See [Getting Started](Getting-Started) and [Hardware Properties Window](Hardware-Properties-Window).
- Work on copies. A running Mac writes to its disk images.

## Which systems each model runs

Before it starts a machine, the app reads which System is on the disk the Mac would start from, and refuses one the model cannot run, with the reason (for example System 7.0.1 on an LC III, which needs System 7.1 or later). The ranges it uses are Apple's:

| Model | Systems |
|---|---|
| Macintosh Plus | System 3.0 to System 7.5.5 |
| Macintosh SE, SE FDHD, Classic | System 6.0.3 to System 7.5.5 |
| Macintosh SE/30, IIcx | System 6.0.3 to System 7.5.5 |
| Macintosh IIx | System 6.0.2 to System 7.5.5 |
| Macintosh IIci | System 6.0.4 to System 7.6.1 |
| Macintosh IIsi | System 6.0.7 to System 7.6.1 |
| Macintosh Classic II, LC II | System 7.0.1 to System 7.6.1 |
| Macintosh LC III | System 7.1 to System 7.6.1 |
| Quadra 700, 900, 950 | System 7.0.1 to Mac OS 8.1 |
| Quadra 610, 650, 800; Centris 610, 650 | System 7.1 (with System Enabler 040) to Mac OS 8.1 |
| LC 580 / Performa 580CD | System 7.5.1 to Mac OS 8.1 |
| Power Macintosh 6100, 7100, 8100 | System 7.1.2 to Mac OS 9.1 |
| Power Macintosh 8500 | System 7.5.2 to Mac OS 9.1 |
| Power Macintosh G3 (Beige) | Mac OS 8.0 to Mac OS 9.2.2 |
| Power Macintosh G3 (Blue & White) | Mac OS 8.5.1 to Mac OS 9.2.2 |
| Power Mac G4 (PCI Graphics), G4 (AGP Graphics) | Mac OS 8.6 to Mac OS 9.2.2 (and Mac OS X 10.2, see below) |

These are the systems Apple supported; what has been run in Anubus is narrower, as the sections below say.

## Compact Macs from floppies

### Macintosh 128K and 512K (System 1.1 to 4.0)

These have no SCSI port: everything runs from floppies.

1. Choose **Macintosh 128K** or **Macintosh 512K** in **F12 > Quickstart**.
2. On **F12 > Removable Media**, **Insert...** the System Disk into **Floppy 1**, and an application disk (for example the MacWrite disk) into **Floppy 2**. The 1984 disks are often kept as Disk Copy 4.2 images in MacBinary (`.image.bin`); Anubus reads those directly.
3. Start. The Mac beeps and the Finder appears with both disks.

A hard disk image (anything over 1.44 MB) cannot be used on these two: use a Macintosh Plus or later for it, or copy the application to a 400K disk.

Tried: Systems 3.1 (Finder 5.2) and 4.0 (Finder 5.4) on the 512K, with Microsoft Excel 1.03 on a 400K disk in Floppy 2; System 1.1 with Finder 1.1g on the 512K, MacWrite and MacPaint, ejecting with Command-E. System 1.1 has no Restart command: use the app's reset. Disk Copy images are never written back, so changes to them last only for the session.

### Plus, SE, SE FDHD and Classic (System 6 and 7)

Starting from a floppy:

1. Choose the model in **F12 > Quickstart**.
2. **Insert...** a System start-up floppy into **Floppy 1** (800K for the Plus and SE, 800K or 1.44 MB for the SE FDHD and Classic).
3. Start. The Mac starts to the Finder from the floppy.

Tried: System 6.0.3 from an 800K floppy on the Plus and SE, System 6.0.8 from a 1.44 MB floppy on the Classic and SE FDHD.

Getting a system onto a hard disk:

1. On **F12 > Drives**, on the **SCSI 0** row, choose **Create > Blank, partitioned and formatted > 40 MB...** (or another size) and save the file.
2. Keep the start-up floppy in **Floppy 1**, and start the Mac: it starts from the floppy (the blank disk has no System) and mounts the new disk as "Untitled".
3. Run Apple's Installer from your install floppies, choosing the hard disk as the destination, and swap the floppies on **F12 > Removable Media** as it asks.
4. Shut down, eject the floppy, and start again: the Mac starts from the hard disk.

Running Apple's Installer for System 6 or 7.0.1 on a compact Mac has **not yet been tested** in Anubus; the walkthrough is the procedure the real machines use. What has been tried is starting System 7.0.1 from a SCSI disk prepared beforehand, on the Plus and the Classic.

Notes:

- With two disks that both hold a System, the ROM starts from the one at the **higher** SCSI ID (the 6100 to 8500: from ID 0) unless you choose one in **F12 > Drives > Start-up Disk**.
- Restart from the Special menu ejects the floppy on these machines; put it back if you still need it.
- System 7.5.3 on a compact Mac has not been tested.

## 68k Macs from floppies: System 7.5.3 on the IIci

This clean install has been done and verified on a IIci with 8 MB.

You need: a System 7.5 start-up floppy image (the walkthrough used the "Network Access Disk" of the System 7.5 set), and the **System 7.5.3 Installer as a single volume image**. Apple distributed it as 19 segments (`..._01of19.smi.bin` and `.part.bin` files). Anubus does not join segmented images; the installer volume has to be one image first.

1. Choose **Macintosh IIci** in **F12 > Quickstart**.
2. On **F12 > Drives**: on **SCSI 0**, **Create > Blank, partitioned and formatted > 80 MB...**; on **SCSI 1**, **Mount...** the installer volume (a bare `.hfv` volume is fine: Anubus wraps it with the driver).
3. On **F12 > Removable Media**, **Insert...** the start-up floppy into **Floppy 1**.
4. Start. The Mac starts from the floppy, and the blank disk and the installer volume appear on the desktop.
5. Open the installer volume, open **Install System Software**, choose **Easy Install**, choose the 80 MB disk as the destination, and install. It ends with "Installation was successful".
6. Shut down. Eject the floppy, and remove the installer from **SCSI 1** (Eject on its row).
7. Start again: the IIci chimes and starts System 7.5.3 from the new disk.

Then, optionally, the **System 7.5.5 Update** from its three floppies: the Installer asks for disk 1, 2, 3, then 1 again. When it asks for a disk the second time, insert the copy already in that drive's row (the copy the Mac wrote to), not a fresh copy of the original file.

Notes:

- If the Installer stops at once with "An unknown error #-127 has occurred", the blank disk was made by an older Anubus. Erase it with **Special > Erase Disk** in the Finder, or create a new one, and install again.
- System 7.5.3 Revision 2 refuses the IIci ("This system can not be updated"); its Read Me lists only some PowerBooks and the 7200/7500/7600/8500/9500. System 7.5.5 includes it.
- The same procedure on other 68k Macs, and installs of System 6.0.8, 7.6 and 8.x onto a blank disk, have not yet been tested.
- An install onto a blank disk made by the Disk Manager (rather than the app's **Create**) has not yet been tested.

The resulting disk also starts other 68k Macs that System 7.5.3 supports: the boot tests of the Quadra 650/800 and the LC 580 start from it.

## 68k Macs from a CD

### Quadra 700 and the Mac OS 8.0 CD

1. Choose **Macintosh Quadra 700** in **F12 > Quickstart**.
2. Remove the hard disk from **SCSI 0** (or any other disk with a System), so the ROM picks the CD.
3. On **F12 > Removable Media**, **Mount...** the Mac OS 8.0 CD image into the drive at **SCSI 3**.
4. Start. On a new machine Mac OS 8 turns on 32-bit addressing, ejects the CD and restarts, which leaves the Mac at the flashing question mark. **Mount...** the CD again; the Mac finds it (or restart it). The second start goes through to the Finder, with the "Mac OS 8" window.

Tried: the Quadra 700 starting Mac OS 8.0 from its CD to the Finder with nothing else on the bus. **Installing** Mac OS 8.0 from the CD onto a blank SCSI disk has **not yet been tested**: the steps would be to create a blank disk on **SCSI 0** (**Create > Sparse > 2047 MB...**), start from the CD as above (the blank disk has no System, so the ROM still picks the CD), run Mac OS Install onto it, then eject the CD and restart.

Mac OS 8.1 has been started on the Quadra 700, the Quadra 900 and the Quadra 650/800 from a volume prepared beforehand; installing it in Anubus has not been tested. The 68040 Quadras stop at Mac OS 8.1.

### LC 580 / Performa 580CD and the Performa CD

The LC 580 has no floppy drive (its SWIM2 is not emulated), and its own internal ATA disk. This has been tried:

1. Choose **Macintosh LC 580 / Performa 580CD** in **F12 > Quickstart**.
2. On **F12 > Drives > Internal Hard Disk (ATA)**, **Create** a blank disk (250, 500, 1024 or 2047 MB) and save it. Remove the SCSI disk if you want the CD to be the start-up disk.
3. On **F12 > Removable Media**, **Mount...** the Performa CD (a `.toast` image works) at **SCSI 3**.
4. Start. The Mac starts from the Performa CD to its Finder. (You can also put the disc in while the Mac shows the question mark: it starts from it.)
5. Run **Internal HD Format** from the CD to initialise the ATA disk, then **Restore All Software**.
6. Shut down, eject the CD, and start: the Mac starts from its ATA disk.

Drive Setup from the Mac OS 8 CD also initialises an ATA disk that the LC 580 then mounts.

## Power Macintosh 6100, 7100, 8100 and 8500 (System 7.5.3)

These machines start System 7.5.3 to the Finder from a SCSI disk at ID 0 (on either bus of the 8100 and 8500). They have no floppy drive in Anubus (the SWIM3 is not emulated).

Their default configurations expect `disks/Startup_7.5.3.hfv`: a bare System 7.5.3 start-up volume, which Anubus wraps with the Apple SCSI driver when the machine starts. With such a volume:

1. Put the volume (or a copy) at `disks/Startup_7.5.3.hfv`, or **Mount...** it on **SCSI 0** of **F12 > Drives**.
2. On the 8100 the disk is on the internal bus; tick **External** on its row to put it on the external bus instead. On the 8500 likewise (internal: MESH; external: the 53C94).
3. Choose the model in **F12 > Quickstart** and start.

**System 7.5.3 installs from its CD on the 6100, 7100, 8100 and 8500.** Attach the CD and create a blank formatted disk at SCSI ID 0 (**F12 > Drives > Create**, 250 MB for example), start from the CD, open the Installer and choose Easy Install onto the new disk ("Untitled"), **Quit** at "Installation was successful", shut down, eject the CD and start again. This was run without a window (with 40 MB on the 7100 and 8100, 64 MB on the 8500), not yet by hand in the app; the 7100 and 8100 take several minutes of the Mac's time over it. Mac OS 8.1 and the CD's other installers have not been tried. A blank disk made by an older Anubus does not mount beside the CD on the 8500: create a new one.

## Power Macintosh G3 (Beige): Mac OS 8.5 to 9.2.2

The Beige G3 starts Mac OS 8.5, 9.0.4 and 9.2.2 from their CDs. Mac OS 8.5 and 9.2.2 have each been installed from its CD onto a blank ATA disk, which then starts the machine with its extensions (9.2.2 also with virtual memory).

1. Choose **Power Macintosh G3 (Beige)** in **F12 > Quickstart**. Its default configuration has 64 MB and no disk; 128 MB is what the test matrix uses (**F12 > CPU, ROM & RAM > RAM**).
2. On **F12 > Drives**, on **Hard disk**, choose **Create > Large and blank > 8 GB...** (an empty sparse image). The install that was tried used a blank 2,047 MB sparse image of the same kind.
3. On **F12 > Removable Media**, **Mount CD-ROM...** the Mac OS 9.2.2 CD image.
4. Leave **F12 > Drives > Start-up Disk** on **Automatic**: with a blank hard disk the Beige G3 starts from the CD. (If another disk already holds a System, choose **CD-ROM drive** for the install and go back afterwards.)
5. Start. Mac OS 9.2.2 starts from the CD to the Finder (in thousands of colours).
6. Open **Utilities > Drive Setup** on the CD. Select the disk listed as "<not initialized>" and click **Initialize**. The new volume "untitled" appears.
7. Run **Mac OS Install** from the CD and install onto "untitled".
8. When it is done, choose **Special > Shut Down**. **Eject** the CD on **F12 > Removable Media**.
9. Start again: the G3 starts Mac OS 9.2.2 from the hard disk.

Notes:

- A **second hard disk** (**Hard disk 2**, the ATA slave) is only seen by the Mac OS with the later G3 ROM, `78F57389`. Choose it on **F12 > CPU, ROM & RAM** if you have it.
- A disk on the Beige G3's built-in SCSI bus goes on the rows **SCSI 2** to **SCSI 6** of **F12 > Drives**; **Hard disk** and **Hard disk 2** are ATA. Mac OS 8.5, 8.6 and 9.2.2 have started from a SCSI disk there. See [Disk Images and Drives](Disk-Images-and-Drives).
- Mac OS 9.2.2 on the Beige G3 has no USB support from its CD, so a USB card in a PCI slot does nothing there.
- **Mac OS 8.5** installs from its CD in the same way. Versions of Anubus from before this was fixed stopped in the middle with "Problems were encountered reading the source file". Mac OS 8.5 also installs onto a disk on the SCSI rows; if it says that the disk's driver cannot be updated, choose **Continue**.
- **Mac OS 8.6** comes as an update to an installed 8.5: attach the Mac OS 8.6 Update's disk image, open **Update to Mac OS 8.6** and choose **Continue** if it says that a disk's driver cannot be updated. The Mac restarts in Mac OS 8.6. This works on an ATA and on a SCSI disk.
- Both were run without a window, not yet by hand in the app.
- Installing Mac OS 9.0.4 onto a disk has not been tried (it has been started from its CD, and from a disk prepared beforehand).

## Power Macintosh G4 (AGP Graphics): Mac OS 9.2.2

1. Choose **Power Macintosh G4 (AGP Graphics)** in **F12 > Quickstart** (or one of its presets). 256 MB is what the test matrix uses.
2. On **F12 > Drives**, on **Hard disk**, **Create > Large and blank** (8, 32 or 128 GB).
3. On **F12 > Removable Media**, **Mount CD-ROM...** the Mac OS 9.2.2 CD.
4. On **F12 > Drives > Start-up Disk**, choose **CD-ROM drive**.
5. Start. Mac OS 9.2.2 starts from the CD to the Finder.
6. Open **Utilities > Drive Setup**, select the "<not initialized>" disk and **Initialize**.
7. Run **Mac OS Install** from the CD onto the new volume.
8. Shut down. Set **Start-up Disk** to **Internal hard disk** (or **Automatic**), eject the CD, and start: the G4 starts from its disk.

Tried: Drive Setup initialising blank disks up to 128 GB; Mac OS Install from the 9.2.2 CD onto a disk (on a PCI SCSI card, which then started the G4); Mac OS 9.2.2 starting from an installed ATA disk with sound, Ethernet and Monitors' modes.

Do not copy the CD's System Folder to the disk in the Finder instead of installing: the CD's system then stops at "Welcome to Mac OS" with "The system software on the startup disk only functions on the original media, not if copied to another drive."

Now and then (in about one install of ten) Mac OS Install stops with "Problems were encountered reading the source file 'Big System Morsels'": see [Troubleshooting](Troubleshooting-and-FAQ#mac-os-install-922-stops-at-big-system-morsels).

On the first start after an unclean shut-down, Mac OS 9.2.2 shows Disk First Aid's notice; sound is set up only once it is dismissed.

## Power Macintosh G4 (AGP Graphics): Mac OS X 10.2

Mac OS X 10.2 (build 6C115) has been installed in the app onto an 8 GB sparse disk, and the installed system runs past the Setup Assistant to the Finder.

1. Choose **Power Macintosh G4 (AGP Graphics)** and set **RAM** to 512 MB (the install that was done used 512 MB).
2. On **F12 > Drives**, on **Hard disk**, **Create > Large and blank > 8 GB...**.
3. **Mount CD-ROM...** Mac OS X 10.2 Install Disc 1, and set **Start-up Disk** to **CD-ROM drive**.
4. Start. The Installer starts by itself to its "Select Language" window.
5. From the Installer's menu, open **Disk Utility** and erase the new disk as Mac OS Extended.
6. Back in the Installer, choose the disk and install.
   - If the Installer refuses the disk ("Couldn't prepare volume for installation"), open Disk Utility again and run **Repair Disk** on the volume, repeating until it reports no problems; then continue. (This happened once; the cause was not found.)
7. The Installer restarts the Mac. Set **Start-up Disk** back to **Automatic**: the Installer has written the new disk into Open Firmware's NVRAM, which **Automatic** keeps.
8. After that first restart the installation continues from **Install Disc 2**: put Disc 2 in the drive (**Mount CD-ROM...**). A window asking for it may not appear; put it in anyway.
9. When the second disc is done, the Setup Assistant runs. Then the Finder.

Notes:

- The installed system draws through ATI's Rage 128 drivers. With older Anubus builds the screen stayed blue after the install, and only safe mode (`-x`) worked; update if you see that.
- To check every disk write during an install, set the environment variable `ANUBUS_VERIFY_WRITES` before starting the app: the G4's ATA drives then read back each write and report any difference on the console.
- Mac OS X 10.2 on an ATI Radeon 7500 in the AGP slot (Quartz Extreme) has also been run, from the same installed disk.

## Blue & White G3 and Power Mac G4 (PCI Graphics)

**Mac OS 9.2.2 installs from its CD on both**, with the steps of the G4 (AGP Graphics) above: the CD in the CD-ROM drive, a blank sparse disk as **Hard disk**, Drive Setup to initialise it, Mac OS Install, Shut Down, then a start from the new disk (the Mac OS Setup Assistant appears at the first). This was run without a window, at 640x480 with 128 MB, not yet by hand in the app. Also run:

- Mac OS 9.2.2 starts to the Finder on both, from a copy of a disk on which Mac OS 9.2.2 was installed on the G4 (AGP Graphics), attached to either ATA controller. So one way to get a system there is to install it on the G4 (AGP Graphics) as above and give the Blue & White a copy of the disk.
- **Mac OS X 10.2 installs from its two CDs on both**, onto a blank 4 GB disk with 256 MB of memory, with the steps of "Power Macintosh G4 (AGP Graphics): Mac OS X 10.2" above: set **Start-up Disk** to **CD-ROM drive** for disc 1, erase the disk in Disk Utility, install, and set it back to **Automatic** when the Installer restarts the Mac. This was run without a window, not yet by hand in the app.
- The Mac OS 9.0.4 CD starts the Blue & White G3 when the screen is the `anubus-gfx` card; with the `rage128-pci` card it shows no picture. The G4 (PCI Graphics) refuses that CD, which was made before the machine; a real one does too. Use the 9.2.2 CD there.

Both machines need a display card: by default a `rage128-pci` card, which needs its Mac expansion ROM in `roms/PowerPC/expansion/`; the `anubus-gfx` card needs nothing. See [ROMs](ROMs#expansion-rom-files-for-pci-cards) and [Expansion Cards](Expansion-Cards).

## Moving a system between disks and machines

- A host folder shared with the Mac ([Moving Files](Moving-Files)) is the easiest way to bring installers, updates and applications in.
- StuffIt and BinHex archives can be expanded by the app into floppy or disk images ([CD ROMs and Floppies](CD-ROMs-and-Floppies#archives-as-floppies)).
- Large flat images can be converted to sparse ones with the Disk Manager's **Convert to Sparse...**: the Mac starts from the converted disk as before, and the app no longer reads it whole into memory ([Disk Images and Drives](Disk-Images-and-Drives#how-and-when-images-are-written)).
