# Expansion Cards

Many emulated Macs have expansion slots, and Anubus can put cards in them: on the 68k Macs, NuBus slots take the **Anubus Virtual Display**, a display card of Anubus's own; on the Power Macintosh G3 and G4, PCI slots take a USB card, a SCSI card, an ATI Rage 128 graphics card, 3dfx Voodoo2, Voodoo4 and Voodoo5 3D cards, and the PCI Anubus Virtual Display with its built-in 3D. This page lists every card, the machines and slots that take it, what files and Mac OS drivers it needs, its settings, and what has been tested.

All of it is on the **Expansion Slots** page of the settings window (**F12 > Expansion Slots**). Cards go in when the Mac next starts (a cold reboot), except where a setting says it applies at once.

## Contents

- [The Expansion Slots page](#the-expansion-slots-page)
- [NuBus: the 68k Macs](#nubus-the-68k-macs)
- [PCI: the G3 and G4](#pci-the-g3-and-g4)
- [Expansion ROM files](#expansion-rom-files)
- [usb: USB card](#usb-usb-card)
- [scsi-53c875: SCSI card](#scsi-53c875-scsi-card)
- [rage128-pci: ATI Rage 128 PCI](#rage128-pci-ati-rage-128-pci)
- [voodoo2: 3dfx Voodoo2](#voodoo2-3dfx-voodoo2)
- [voodoo4 and voodoo5: 3dfx Voodoo4 4500 and Voodoo5 5500](#voodoo4-and-voodoo5-3dfx-voodoo4-4500-and-voodoo5-5500)
- [anubus-gfx: the Anubus Virtual Display (PCI)](#anubus-gfx-the-anubus-virtual-display-pci)
- [The 3D rasteriser: CPU or GPU](#the-3d-rasteriser-cpu-or-gpu)
- [Built-in cards that are not in a slot](#built-in-cards-that-are-not-in-a-slot)
- [Second screens](#second-screens)

## The Expansion Slots page

The page shows the model's slots, each with a **Card:** menu. Choose a card, or **(empty)**. Under the slots, a **Status** box lists what the cards need or cannot do: lines marked **Warning:** are advice, lines marked **BLOCKED:** stop the configuration from starting until fixed. The other pages show only a count ("N notes about the expansion cards: see Expansion Slots").

For machines with PCI slots, **The cards** (a collapsible list at the top) gives a one-line description of each card.

In a configuration file, cards are in the `[slots]` table:

```toml
[slots]
nubus = { C = "anubus-gfx" }          # 68k Macs: NuBus slot name = card

[slots.pci]                           # G3 and G4: PCI slot name = card
"2" = "usb"
"4" = "voodoo2"
```

Models with no card slots in Anubus show "This model has no NuBus slots." These include the compact Macs, the IIsi, Classic II, LC II, LC III and SE/30 (their processor-direct slots take no card here), the LC 580, and the Power Macintosh 6100, 7100, 8100 and 8500.

## NuBus: the 68k Macs

| Model | NuBus slots |
|---|---|
| Macintosh IIx | `9`, `A`, `B`, `C`, `D`, `E` |
| Macintosh IIcx | `9`, `A`, `B` |
| Macintosh IIci | `C`, `D`, `E` (the on-board video is the virtual slot `B`) |
| Quadra 700 | `D`, `E` (the on-board video is slot `9`) |
| Quadra 900, 950 | `A`, `B`, `C`, `D`, `E` |
| Quadra 650, 800; Centris 650 | `C`, `D`, `E` |
| Quadra 610; Centris 610 | `E` (through a NuBus adapter card) |

A slot's menu offers **anubus-gfx** and **ethernet**:

- **anubus-gfx** is the Anubus Virtual Display's NuBus card, described below.
- **ethernet** is not emulated yet: the Status box says "is not emulated yet (only anubus-gfx is)". For Ethernet on the Quadra 610/650/800 and Centris use the built-in one (see [Networking and Serial](Networking-and-Serial)).

Profiles made with an older version may say `color-video`: that is the same card under its old name, and it keeps working.

### anubus-gfx on NuBus: the Anubus Virtual Display

A display card that exists only in Anubus, with its own Declaration ROM and a 68k Mac OS video driver built in. It needs no ROM file and no driver installation.

- **Sizes:** 512x384 up to 5120x1440, including 640x480, 832x624, 1024x768, 1280x1024, 1920x1080, 2560x1440 and 3440x1440, at 1, 2, 4 and 8 bits (up to 256 colours), thousands and millions of colours, as far as the width allows: QuickDraw limits a row, so screens wider than 4095 pixels stop at thousands, and 3440 is the widest in millions.
- **Choosing the size:** the size the card starts at comes from the **Display** page (see [Display and Video](Display-and-Video)). Inside the Mac, the **Monitors** control panel changes colours and size at once (System 7.5 and later, with the Display Manager), and the Mac keeps its choice across restarts; Anubus copies a size chosen in the Mac into the configuration.
- **On the IIx and IIcx** the card works within the older ROM's limits: it offers only the modes that fit in the memory below its registers.

**On-board Graphics.** Machines with on-board video (the IIci, the Quadras, the Centris) show an **On-board Graphics** box on the page with **On-board video (the built-in display)**:

| Card in a slot | On-board video | Result |
|---|---|---|
| Yes | Off (the default with a card) | The card is the Mac's only screen, in the main window. |
| Yes | On | Two screens: the on-board video in the main window, the card in a second window. |
| No | Off | "No display card is in a slot: the Mac would have no screen." |
| No | On (the default) | The on-board video only. |

The IIx and IIcx have no on-board video: their screen is always a card. In the configuration file, `[slots] onboard_video = true` keeps the on-board video beside a card.

**Tested:** the IIci, IIx, IIcx and Quadra 700. System 7.5.3's Monitors switches every size from 640x480 to 2560x1440 in 256 colours, thousands and millions, and each is kept after a restart and after switching the Mac off and on; Mac OS 8.0 (from its CD on the Quadra 700) switches it to 1024x768, 1920x1080 and 2560x1440 and has it as a second screen beside the on-board video; the IIci has it as a second screen beside its built-in video under System 7.0.1; the IIx and IIcx start System 7.0.1 on it. Not yet tested: cards on the Quadra 900, 950, 610, 650 and 800 and the Centris (only the slots' addressing was checked); a size chosen in System 7.1 to 7.5's Monitors before the Display Manager. One open problem: Monitors 4.3 under System 7.0.1 on the IIci records the card at its first size after a restart and leaves it out of the desktop.

## PCI: the G3 and G4

| Model | PCI slots | Built-in display |
|---|---|---|
| Power Macintosh G3 (Beige) | `A1`, `B1`, `C1` | On-board ATI Rage II+ |
| Power Macintosh G3 (Blue & White) | `J12`, `J11`, `J10`, `J9` | None: the screen is a card. The default is `rage128-pci` in `J12`. |
| Power Macintosh G4 (PCI Graphics) | `J12`, `J11`, `J10`, `J9` | None, as the Blue & White (it is the same board). |
| Power Macintosh G4 (AGP Graphics, "Sawtooth") | `2`, `3`, `4` | The ATI Rage 128 (or a Radeon 7500) in the AGP slot |

Every PCI slot takes any card in the list below, with these rules:

- A card that needs an expansion ROM is **blocked** without a usable one (see [Expansion ROM files](#expansion-rom-files)).
- At most one `anubus-gfx`.
- The Blue & White G3 and the G4 (PCI Graphics) are blocked without a display card in a slot.
- On the G4 (AGP Graphics), Open Firmware does not look at the PCI slots by itself; Anubus adds a line to its NVRAM script (`nvramrc`) while a card is in, and takes it out when none is. The page says so.

**Built-in display settings on the page:**

- **Beige G3: On-board Graphics > On-board ATI video (the built-in display).** Untick it to leave the on-board ATI out: the display card in the lowest slot is then the only screen, in the main window, and games ask no "select a display" question. Open Firmware shows nothing without the on-board video. Profile: `[slots] onboard_video = false`.
- **G4 (AGP Graphics): AGP Graphics > AGP display card (the built-in display).** Untick it to leave the AGP card out, with the same effect. Profile: `[slots] agp_video = false`. While ticked, **Card** chooses **ATI Rage 128 (as Apple shipped it)** or **ATI Radeon 7500** (`[slots] gpu = "radeon7500"`), and **3D drawing** chooses what draws the ATI card's 3D (see [Display and Video](Display-and-Video)).

## Expansion ROM files

Real PCI cards carry a ROM with their Open Firmware and Mac OS drivers. Anubus does not include those ROMs (they are copyrighted by the cards' makers); you provide them as files dumped from real cards.

- Put them in **`roms/PowerPC/expansion/`**. A card that needs a ROM and has none chosen takes the first file there that is an Open Firmware ROM for one of the card's PCI IDs.
- Or choose one per slot: **Choose ROM...** on the slot. **Automatic** goes back to the folder search. Profile: `[slots.pci_rom]`, slot name = file.

Each slot with such a card shows its ROM: the file, its PCI IDs, size and kinds; in amber, problems such as a partial dump ("what the ROM holds past the end of the file is missing"); in red, **Cannot start:** and why (no ROM found, not an option ROM, a ROM for other PCI IDs).

| Card | ROM needed |
|---|---|
| `usb` | None |
| `scsi-53c875` | The card's Mac expansion ROM (ATTO ExpressPCI has been used) |
| `rage128-pci` | The Rage 128 PCI card's Mac ROM |
| `voodoo2` | None (the Voodoo2 never had a ROM) |
| `voodoo4`, `voodoo5` | The card's Mac ROM. The two cards have the same PCI IDs, so the automatic search prefers a file whose name contains the card's name; a warning says if a `voodoo5` file seems chosen for a `voodoo4` or the reverse. |
| `anubus-gfx` | None: built in ("ROM and Mac OS driver: built in") |

## usb: USB card

**USB card (OHCI, two ports; OPTi 82C861)**: a PCI USB card like most Mac USB cards of 1999. Mac OS 8.6 and later drive it with Apple's own USB support; Open Firmware builds its node from its class.

- **G4:** works in Mac OS 9.2.2.
- **Beige G3:** Open Firmware finds it, but Mac OS 9.2.2 from its CD has no USB family for this machine, so nothing may drive the card (a warning says so).
- Nothing can be plugged into the card's ports from Anubus yet: the keyboard and mouse stay where they are (USB on the G4's built-in ports, ADB on the Beige G3).

## scsi-53c875: SCSI card

**SCSI card (Symbios 53C875, needs the card's Mac expansion ROM)**: a PCI SCSI card with up to seven disks. Used with ATTO's ExpressPCI ROM.

**The disks.** The slot shows a **Disks on the Card** box with SCSI IDs 0 to 6:

| Control | What it does |
|---|---|
| **New disk size:** | The size for **Create...**, in MB: 20 MB to 128 GB (default 2,048). |
| **Choose...** | Put an existing image at this ID. It must be a **sparse** image (Anubus's format; use the Disk Manager's **Convert to Sparse...** for a flat one). |
| **Create...** | Make a new blank sparse disk of the size above (default name `disks/SCSI_Card_<size>_ID<n>.hda`) at this ID. |
| **Remove** | Take the disk off this ID. |
| **Start from it** (G4 (AGP Graphics), Beige G3) | Make this disk the start-up disk (shown as "start-up disk" once chosen). |

The disks are used in place, not read into memory. Profile: `[slots.pci_scsi."<slot>"]`, ID = file.

**Preparing a disk:** a disk on this card mounts only with a **SCSI Manager 4.3 driver** on it, which Drive Setup writes. So:

1. Create a blank disk on the card.
2. Start the Mac from a Mac OS 8 or 9 CD.
3. Open **Utilities > Drive Setup**, select the new disk and **Initialize** it.

Disks made with Apple HD SC Setup, with Anubus's **Pack Folder**, or with the Disk Manager's **New Image** carry the older Apple SCSI driver: they load on this card but mount nothing. The card's disks answer as `QUANTUM FIREBALL1080S`, a drive Drive Setup agrees to initialise.

**Starting from it:** on the G4, **Start from it** (or the Drives page's **Start-up disk** list) writes the disk's Open Firmware path into the NVRAM. On the Beige G3 it is put into the PRAM at each power-on, as the Startup Disk control panel in the Mac would write it. The Blue & White G3 and the G4 (PCI Graphics) cannot be told to start from a card's disk here.

**Tested:** Mac OS 9.2.2 on the G4 and the Beige G3: Drive Setup initialises a disk, which then mounts at start-up; Mac OS 9.2.2 installs onto it and starts from it.

## rage128-pci: ATI Rage 128 PCI

**ATI Rage 128 PCI, Mac edition (a second monitor, needs the card's Mac expansion ROM).**

- The card's ROM runs in Open Firmware, which then puts its console on this card's screen.
- The Mac OS uses it as a **second monitor**, shown in a second window. The Mac OS moves the pointer onto it past the main screen's right edge (in Monitors' default arrangement); the keyboard and mouse stay with the main window.
- On the Blue & White G3 and the G4 (PCI Graphics), the card in `J12` is the machine's own screen, in the main window.
- **3D:** the card's 3D engine draws QuickDraw 3D (RAVE). Under the first Rage 128 card on the page, a **3D** box chooses the host GPU or the CPU (the same setting as the G4's AGP card: see [Display and Video](Display-and-Video)).

**Tested:** Mac OS 9.2.2 on the Beige G3 drives it as a second screen, and Monitors switches its modes (it offers the monitor's modes up to 1600x1200); on the G4, Mac OS 9.2.2 extends its desktop onto it; on the Blue & White G3, its 3D engine draws a QuickDraw 3D model under Mac OS 9.2.2, on the CPU or the host GPU. Not yet tested: textured 3D, OpenGL and games on its 3D engine.

## voodoo2: 3dfx Voodoo2

**3dfx Voodoo2 (3D only, on the monitor's pass-through; no ROM).**

A Voodoo2 is not a display card: a real one sits between the graphics card and the monitor and takes the monitor over while a 3D game runs. In Anubus, the Voodoo2's picture **takes the main window** while its video output is on, and the normal screen comes back when it goes off. Screenshots and video recording show what the window shows.

**What the Mac needs:** 3dfx's Voodoo2 extensions in the System Folder's Extensions folder: `3dfx GlideLib2.x`, `3Dfx GlideLib3.x`, `3dfx OpenGL Renderer`, `3dfx Rave`. You must provide them. Without them the Mac OS ignores the card.

**Settings:** a **Voodoo2 Rasteriser** box: see [The 3D rasteriser](#the-3d-rasteriser-cpu-or-gpu).

**Tested:** Quake II on the G4 under Mac OS 9.2.2, through the 3dfx OpenGL renderer: textured and lightmapped at 640x480 in the app's window. The renderer as 3dfx shipped it reads its textures where an older Apple OpenGL kept them, and finds none under Mac OS 9.2.2's OpenGL 1.2.4: **with the renderer as shipped, Quake II draws untextured** (white walls). The textured runs used a renderer patched for this; the patch is part of Anubus's test tooling, not something the app applies to your disk. Other games: not yet tested.

## voodoo4 and voodoo5: 3dfx Voodoo4 4500 and Voodoo5 5500

**3dfx Voodoo4 4500 (VSA-100, 32 MB; a second monitor, needs its Mac ROM)** and **3dfx Voodoo5 5500 (two VSA-100, 64 MB; a second monitor, needs its Mac ROM).**

- Each needs its card's Mac ROM file.
- The Mac OS drives them with **MacVoodoo**'s extensions (third-party drivers, which you provide). With them, the Mac OS uses the card as a second monitor, shown in a second window, and draws its desktop through the card's 2D engine.
- A game drawing full-screen 3D on the card takes the main window while it does.
- With the G4's AGP card or the Beige G3's on-board video left out, the card is the only screen, in the main window, and games ask no "select a display" question.
- **Settings:** a **3D Rasteriser** box: see [The 3D rasteriser](#the-3d-rasteriser-cpu-or-gpu).

**Tested** on the G4 under Mac OS 9.2.2 with MacVoodoo: the desktop on the card; Quake II textured through MacVoodoo's renderer (patched as for the Voodoo2, above), on the CPU or the GPU. With the G4's AGP Rage 128 present, Quake II's DrawSprocket asks which display to use: pick the Voodoo. The Voodoo5's second chip is set up by MacVoodoo's driver, but Quake II's renderer does not use it. With an `anubus-gfx` card as well, Quake II plays on a Voodoo5 only when the Voodoo5 is in a lower slot than the Anubus card.

## anubus-gfx: the Anubus Virtual Display (PCI)

**Anubus Virtual Display (a monitor up to 5120x1440 for Mac OS 9, with a Voodoo2's 3D engine; its ROM and driver are built in).**

A display card that exists only in Anubus (like UAE's `uaegfx` on the Amiga): a large frame buffer, a Mac OS 9 video driver built into its ROM, and, optionally, a Voodoo2's 3D engine, so a guest can have 3D with no 3dfx card. Nothing to install: no ROM file and no driver.

**Where it shows:**

- Beside the machine's own video, it is a **second monitor**, in a second window.
- On the G4 with **AGP display card** unticked, or the Beige G3 with **On-board ATI video** unticked, it is the **only screen**, in the main window. Open Firmware shows nothing on it: the screen stays black until the Mac OS opens the driver.

**Settings** (in the slot's box):

| Setting | Profile key (`[slots]`) | What it does |
|---|---|---|
| **Start-up Size: Size:** one of 640x480 (default), 800x600, 1024x768, 1280x720, 1280x1024, 1600x1200, 1920x1080, 2560x1440, 3440x1440, 5120x1440, **or:** a size typed as `WIDTHxHEIGHT` | `anubus_size` | The size the display has when the Mac OS first sees it. A size of your own (an even width from 320 to 5120, a height from 200 to 2880) is added to the list Monitors shows. After you change the size in Monitors, the Mac OS keeps its own setting. Text that is not a valid size is shown in red and the card starts at 640x480. |
| **3D: Built-in 3D (a Voodoo2's engine on this card)** | `anubus_3d` (on by default) | The card is also a Voodoo2 to the Mac (its second PCI function). Left out while a real 3dfx card is in a slot. |
| **Texture memory (each of the two texture units)**: 4, 8, 16 or 32 MB | `anubus_3d_texture_mb` (16 by default) | A Voodoo2 card has 4 MB, and 3dfx's own drivers use no more whatever is fitted; software written for this card can use the rest. |
| **A pair of boards (scan-line interleave), for 1024x768** | `anubus_3d_pair` (off) | 3dfx's drivers offer 1024x768 only when they find two Voodoo2 boards joined as a pair. On: the card shows them a second board. |
| **3D Rasteriser** (shown while built-in 3D is on) | `voodoo2_raster` | See [below](#the-3d-rasteriser-cpu-or-gpu). |

Changes take effect when the Mac is next started.

**What the Mac needs:** for the display, nothing. For the built-in 3D, the same 3dfx Voodoo2 extensions as a `voodoo2` card (Glide, the 3dfx OpenGL renderer, 3dfx Rave); games then draw through it full screen, shown in the main window at the window's scale, with no display to choose. 3dfx's drivers go up to 800x600 (1024x768 with the pair), 16 bits.

**Tested** with Mac OS 9.2.2: on the Beige G3 and the G4 (AGP Graphics), as a second monitor and as the only screen (the Finder at 1920x1080 in millions on the G4, at 1024x768 on the G3); Monitors lists its sizes and depths and switches between them; Quake II through the built-in 3D on a G4 whose only card is this one (untextured with the renderer as shipped), and at 1024x768 with the pair. On the Blue & White G3 and the G4 (PCI Graphics) Open Firmware gives the card its place in every slot, and the Blue & White shows Mac OS 9.0.4's Finder on it; nothing else has been tried on it there.

**Not done:** Mac OS X (its driver is a Mac OS 9 driver), the hardware cursor through the Mac OS, gamma correction, 2D acceleration through the Mac OS driver, a picture in Open Firmware. Of Mac OS 8.5 to 9.1 only 9.0.4 has been tried. The Monitors control panel calls it "VGA Display".

## The 3D rasteriser: CPU or GPU

Every 3dfx engine in the machine (a Voodoo2, a Voodoo4 or 5, the Anubus Virtual Display's built-in 3D) is drawn by one of three rasterisers, chosen in the card's **Rasteriser** row on the Expansion Slots page. One setting covers all of them.

| Choice | Profile (`[slots] voodoo2_raster`) | What it is |
|---|---|---|
| **CPU (reference)** | `cpu` (or empty; the default) | Exact, and the only one that keeps the card's pixel counters. Slowest. |
| **GPU compute** | `compute` | The card's own arithmetic in a compute shader on your graphics card: many times faster, with a few pixels a frame a little off. |
| **GPU render** | `render` | Your graphics card's own rasteriser and blender: as fast, with blended surfaces a few levels off (no dither). |

- Changed while the Mac runs, the card switches at once.
- Under the choice, **Drawing now:** says what draws the running card. In amber: "The GPU rasteriser could not be used: ..." when the card fell back to the CPU (for example no usable graphics adapter), "Apply to switch." while your choice differs from what runs, and "The card is not running" when it is only in the settings.
- The environment variable `VOODOO2_RASTER` (`cpu`, `compute` or `render`), if set when Anubus starts, wins over this setting, and the page says so.
- The GPU paths use your graphics card through Vulkan (Metal on macOS). On Linux with an NVIDIA RTX 3060, Quake II on a Voodoo2 with **GPU render** ran at about 96 to 98% of full speed in the app. Without a usable adapter the card draws on the CPU.

The ATI cards (the G4's Rage 128 or Radeon 7500, and `rage128-pci`) have their own **3D drawing** choice (Host GPU or CPU; profile `radeon_3d`); see [Display and Video](Display-and-Video).

## Built-in cards that are not in a slot

Some of the machines' own devices are PCI functions, but are part of the board, not choices on the page:

- The **Blue & White G3** and **G4 (PCI Graphics)** have a CMD646 Ultra ATA controller on the board, where their hard disks are.
- The **G4 (AGP Graphics)** has its AGP card (Rage 128 or Radeon 7500), chosen in the AGP Graphics box, and its built-in Ethernet and FireWire controller (nothing can be plugged into FireWire).

## Second screens

A display card beside the machine's own video (a `rage128-pci`, a Voodoo4 or 5, or an Anubus Virtual Display; on the 68k Macs, the NuBus card with on-board video ticked) opens a **second window**, titled "... - second screen", showing that card's picture. The keyboard and mouse stay with the main window: the Mac OS moves the pointer onto the second screen itself. Clicking the second window gives the focus back to the main window. Closing it keeps it closed until the card goes away and comes back. Only one second window is shown: with several display cards, only the first in slot order has a window, and the others are still monitors to the Mac OS (the Status box says so). More on windows and scaling: [Display and Video](Display-and-Video).

## See also

- [Display and Video](Display-and-Video): the main window, scaling, the G4's AGP card and its 3D.
- [Disk Images and Drives](Disk-Images-and-Drives): the start-up disk, and disks on the internal buses.
- [ROMs](ROMs): the machines' own ROMs.
- [Configuration Profiles](Configuration-Profiles): the `[slots]` keys.
