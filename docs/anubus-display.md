# The Anubus Virtual Display (`anubus-gfx`)

**Status (2026-12-13).** A display card that exists only in this emulator, in the manner of UAE's `uaegfx`: a linear frame buffer up to 5120x1440, a small register block, a vertical-blank interrupt, and a Mac OS driver that is built into the card's ROM. It goes in a PCI slot of the Beige G3, the Blue and White G3, the Power Mac G4 (PCI Graphics) or the Sawtooth G4; the 68k machines have a NuBus card of the same name with a 68k driver ([nubus-video.md](nubus-video.md)).

- **Works, tested by booting Mac OS 9.2.2:** Open Firmware (the G3's 2.4 and the G4's 3.x) runs the card's FCode; the Mac OS loads the driver from the node, opens it and draws its desktop on the card as a second monitor; on a G4 without the AGP Rage 128 the card is the only screen (the Finder at 1920x1080 in millions of colours, the pointer moving); the Monitors control panel lists the card's sizes and depths and switches between them.
- **Built-in 3D (2026-12-09):** the card can carry a Voodoo2's 3D engine as its second PCI function, on by default in the application. A guest with 3dfx's Voodoo2 extensions draws through it with no 3dfx card in the machine and no display to choose: Quake II runs on a G4 whose only card is this one, with the 3dfx OpenGL renderer. See "Built-in 3D" below.
- **On the 68k Macs (2026-12-09):** `anubus-gfx` in a NuBus slot of the IIci or the Quadra 700 is the card that used to be called `color-video`, with a Declaration ROM that names it and a 68k driver that answers the Display Manager: System 7.5.3's Monitors changes colours and screen size at once, and Mac OS 8.0 (started from its CD on the Quadra 700, later the same day) switches it to 1024x768, 1920x1080 and 2560x1440 through its Display Manager, keeps each size across a restart, and has it as a second screen beside the on-board video. Under System 7.5.3 every size from 640x480 to 2560x1440 in 256 colours, thousands and millions is switched to, saved, and back after a warm restart and after the machine is switched off and on (2026-12-10); the IIci has it as a second screen beside its built-in video under System 7.0.1. It has no 3D. See "The NuBus card" below and [nubus-video.md](nubus-video.md).
- **The engine beyond a card (2026-12-09):** 16 MB of texture memory a TMU (4 to 32 by setting) and pictures up to 1024x768 with depth and triple buffering, alike on the CPU and both GPU rasterisers. 3dfx's own drivers use 4 MB and stop at 800x600 as on a Voodoo2 card: the rest is for software that knows this card. See "The engine beyond a Voodoo2 card" below.
- **The engine as a pair (2026-12-09, later):** with `[slots] anubus_3d_pair = true` the card shows 3dfx's drivers a scan-line interleaved pair of Voodoo2s (a second board as its third function), and they then offer 1024x768: Quake II with `gl_mode 6` draws its demo at that size through the engine. See "The engine as a pair of boards" below.
- **On the G4 since 2026-12-10:** the desktop's machine has its FireWire controller and a UniNorth of revision 7 (state format 3, below). The card's boot tests (`crates/ppc-g4/tests/anubus.rs`) now build the machine that way, with the GMAC too, and run as before. Nothing of the card was tried under Mac OS X: its driver is a Mac OS 9 `ndrv`, and Mac OS X would need one of its own.
- **A command ring (2026-12-13, card version 2):** a driver in the guest writes commands (fills, patterns, copies, blits from RAM, mono templates, the cursor, a YUV overlay, and texture conversions for OpenGL) into a ring in its own RAM and rings one doorbell register; the card carries them all out on the host at once. Driven from bare-metal PowerPC code at Open Firmware's prompt on the Sawtooth, the Blue and White G3 and the Power Mac G4 (PCI Graphics), and measured against the Radeon 7500's registers. No Mac OS driver uses it yet; `tools/anubus-gl-shim/` (Mac OS X 10.2 sources, unbuilt) would use its texture commands. See "The command ring" below.
- **Not done:** the hardware cursor through the Mac OS (the model has one, the driver does not offer it); gamma correction; 2D acceleration through the Mac OS driver (the ring has the commands, the `ndrv` does not issue them); 3D drivers of the card's own (the built-in 3D is driven by 3dfx's); a picture in Open Firmware.
- **With a Voodoo4 or Voodoo5 (2026-12-09):** the card's picture is converted and sent to the host GPU only where the guest wrote, and not at all while a 3dfx card shows full-screen 3D; that card's picture then has the main window, placed by its scale. Quake II plays on the Voodoo5 only when the Voodoo5 is in a lower slot than this card. See "With a Voodoo4 or Voodoo5" below.
- **The G3's only screen (2026-12-09):** with the on-board ATI left out (`[slots] onboard_video = false`, "On-board ATI video" on the Expansion Slots page) the card is the Beige G3's only screen, in the main window, as on a G4 without its AGP Rage 128. Mac OS 9.2.2 starts that way. See "The Beige G3 with the card as its only screen" below.
- **Not verified:** any Mac OS other than 9.2.2; the card in the application's window by eye (every check here is a headless boot or a rendered page).

Code: `crates/mac-devices/src/anubus_gfx.rs` (the card), `anubus_rom.rs` (the ROM and the guest's side of the driver), `anubus_ndrv.rs` (the driver's logic). Tests: the unit tests in those files, `crates/ppc-g4/tests/anubus.rs`, `mac_os_9_2_2_opens_the_anubus_display` in `crates/ppc-g3/tests/mac_os_hd.rs`.

## The card

PCI `414E:4758` ("AN", "GX"; not a registered vendor), class `038000` (display, other), interrupt pin A.

| BAR | Size | |
|---|---|---|
| 0 | 32 MB, prefetchable | the frame buffer, bytes in the guest's order (a pixel is stored big-endian) |
| 1 | 4 KB | the registers, 32-bit, little-endian as PCI registers are |

Pixel formats (`PIXEL_FORMAT`): 0 `CLUT8` (one byte, an index into the 256-entry palette), 1 `RGB555` (two bytes, `0RRRRRGG GGGBBBBB`), 2 `XRGB8888` (four bytes, `XX RR GG BB`). Row `y` starts at `y * STRIDE`; `STRIDE` is the width times the pixel's bytes, rounded up to 4.

### Registers (BAR 1)

| Offset | Name | |
|---|---|---|
| `00` | `ID` | reads `414E4758` |
| `04` | `VERSION` | reads 2 (1 before the command ring, 2026-12-13); the PCI revision stays 1 |
| `08` | `CAPS` | bit 0 hardware cursor, bit 1 vertical-blank interrupt, bit 2 the command ring |
| `0C` | `VRAM_SIZE` | bytes of frame buffer memory |
| `10` | `WIDTH` | the mode asked for, in pixels |
| `14` | `HEIGHT` | |
| `18` | `STRIDE` | read only: bytes a row of the mode asked for (0 when it is not possible) |
| `1C` | `PIXEL_FORMAT` | 0, 1 or 2 |
| `20` | `MODE_COUNT` | read only: entries in the mode list |
| `24` | `MODE_INDEX` | which entry `MODE_INFO` shows |
| `28` | `MODE_INFO_WIDTH` | read only |
| `2C` | `MODE_INFO_HEIGHT` | read only |
| `30` | `MODE_INFO_FORMATS` | read only: bit n set when format n fits the memory at this size |
| `34` | `MODE_SET` | write an index: `WIDTH` and `HEIGHT` take that entry's |
| `38` | `CONTROL` | bit 0 display on; write bit 1 to take the mode asked for (reads 0); bit 2 reads 1 when the last such write was refused |
| `3C` | `VBLANK_IRQ` | bit 0 pending (write 1 to clear), bit 1 enable |
| `40` | `VBLANK_COUNT` | read only: vertical blanks since reset |
| `44` | `PALETTE_INDEX` | 0-255 |
| `48` | `PALETTE_DATA` | `00RRGGBB` of the entry; the index then moves on |
| `50` | `CURSOR_CONTROL` | bit 0 cursor shown |
| `54`, `58` | `CURSOR_X`, `CURSOR_Y` | signed: where the hot spot is |
| `5C` | `CURSOR_HOT` | the hot spot in the image: x in bits 0-7, y in bits 8-15 |
| `60` | `CURSOR_OFFSET` | where in the frame buffer memory the image is: 32x32 pixels of `AA RR GG BB` |
| `68`-`74` | `CUR_WIDTH`, `CUR_HEIGHT`, `CUR_STRIDE`, `CUR_FORMAT` | read only: the mode shown |
| `80`-`94` | `RING_BASE`, `RING_SIZE`, `RING_HEAD`, `RING_TAIL`, `RING_STATUS`, `RING_DONE` | the command ring: see "The command ring" below |

A mode is asked for in `WIDTH`, `HEIGHT` and `PIXEL_FORMAT` (or `MODE_SET`) and taken all at once by writing bit 1 of `CONTROL`, so a half-set mode is never shown. Any even width from 320 to 5120 and any height from 200 to 2880 whose frame fits the memory is a mode; the mode list is what a driver offers, not a limit.

The mode list: 640x480, 800x600, 1024x768, 1280x720, 1280x1024, 1600x1200, 1920x1080, 2560x1440, 3440x1440, 5120x1440, and one custom size when the profile names it (`AnubusGfx::add_mode`, `start_at`).

The vertical blank comes 60 times a second of emulated time (`FRAME_CYCLES`), is counted in `VBLANK_COUNT`, and raises the slot's interrupt while enabled and pending.

The Mac OS driver below does not go through BAR 1: it runs in the emulator and works on the model directly. The registers are there for a driver written in the guest (another system, a test), and the unit tests in `anubus_gfx.rs` drive the card through them.

## The ROM

The card makes its own expansion ROM (`anubus_rom::rom`, 4 KB; `Card::built_in_rom`, which `PciSlots::insert_with_rom` prefers to a file): one Open Firmware image whose FCode

- names the node `ANBS,AnubusGfx` and gives it `device_type` `display`,
- writes its `reg` property (the configuration space and the two windows),
- stores the Mac OS driver in `driver,AAPL,MacOS,PowerPC`, in strings of 252 bytes joined with `encode+` (as the Rage 128's and the Voodoo4's ROMs do).

It defines no display methods (`open`, `draw-character` and so on), so Open Firmware shows nothing on the card. The token numbers and the PEF layout were checked against the drivers in a real Rage 128 PCI ROM and a Voodoo4 ROM.

## The driver

### In the guest: one loop

The driver is a native driver (`ndrv`, a PEF container) of 28 PowerPC instructions. `DoDriverIO` and the interrupt handler are the same loop:

1. Save the arguments `r3`-`r7` in the stack frame, with a step counter (zero) and which of the two routines this is.
2. Execute `0x18414E58` (`anubus_rom::CALL`): primary opcode 6, which the 750 and the 7400 do not have.
3. If `r12` is zero, return `r3`. Otherwise call the routine whose transition vector `r12` points at, with the arguments already in `r3` up, and go back to 2.

The emulator takes the instruction (`ppc_core::Bus::emulator_call`, new: an instruction with primary opcode 6 is offered to the machine's bus before it is an illegal instruction; the default refuses). The G3's and the G4's buses pass the registers and the caller's memory (through the processor's translation, `Cpu::ram_index`, `anubus_ndrv::TranslatedRam`) to `AnubusGfx::guest_call`. So everything the driver decides is Rust in `anubus_ndrv.rs`, and the guest's code never needs to change.

What the model asks the loop to call, through the import pointers in the driver's data section (`anubus_rom::IMPORTS`: three libraries, six routines):

| When | Routine |
|---|---|
| After a command that is not immediate | `IOCommandIsComplete(ioCommandID, result)` |
| `kInitializeCommand`, in this order | `VSLNewInterruptService(entry, 'vbl ', &id)`; `RegistryPropertyGet(entry, "driver-ist", ...)`; `GetInterruptFunctions(set, member, ...)`; `InstallInterruptFunctions(set, member, refCon, handler, nil, nil)`; the enabler `GetInterruptFunctions` returned |
| The interrupt handler, when a blank is pending | `VSLDoInterruptService(id)` |

If a step of the set-up fails, the rest is skipped and the driver works without a blanking service (`DriverState::setup` records where it stopped). The card's interrupt is enabled while the driver is open, the handler is installed and `cscSetInterrupt` has not turned it off.

**`ioCommandKind` is a set of small values, not a top bit:** 1 synchronous, 2 asynchronous, 4 immediate. The first version of the loop tested bit 31, so it called `IOCommandIsComplete` for the immediate `kInitializeCommand`; the Mac OS then finalized the driver at once and never opened it (two calls in the whole boot: 7, then 8).

**Why the blanking service is needed.** Without it the card worked as a second monitor, but as the only screen the pointer never moved: the Mac OS moves and draws the pointer in the main screen's vertical-blank tasks, which run from `VSLDoInterruptService`.

`DriverDescription`: signature `mtej`, name `ANBS,AnubusGfx` (matched against the node's name), runtime flags 6 (opened upon load, under expert control, as the Voodoo4's), driver name `.Display_Video_Anubus`, one service: category `ndrv`, type `vido`.

### In the emulator: the video driver's calls

`AnubusGfx::driver_io` answers the Device Manager's commands. Display mode IDs are the mode list's indices from 1; depth modes are 128 (8-bit), 129 (16-bit) and 130 (32-bit). A size is offered at the depths whose frame fits the memory and whose row is under `0x4000` bytes (QuickDraw keeps the top two bits of `rowBytes`), so 5120 pixels stop at thousands of colours.

- Control: `cscSetMode`, `cscSetEntries`, `cscSetGamma` (accepted, not applied), `cscGrayPage`, `cscSetGray`, `cscSetInterrupt`, `cscDirectSetEntries`, `cscSetDefaultMode`, `cscSwitchMode`, `cscSetSync`, `cscSavePreferredConfiguration`, `cscSetPowerState`. `cscSetHardwareCursor` (22) is refused, so the Mac OS draws its own pointer; it asks again about every blank.
- Status: `cscGetMode`, `cscGetEntries`, `cscGetPages`, `cscGetBaseAddr`, `cscGetGray`, `cscGetInterrupt`, `cscGetGamma` (a linear table in the driver's data), `cscGetCurMode`, `cscGetSync`, `cscGetConnection` (a VGA display, all modes valid and safe), `cscGetModeTiming`, `cscGetModeBaseAddress`, `cscGetPreferredConfiguration`, `cscGetNextResolution`, `cscGetVideoParameters`, `cscSupportsHardwareCursor` (no). Anything else is `statusErr` or `controlErr`.
- The frame buffer's address handed to QuickDraw is BAR 0's as the firmware assigned it: PCI memory is mapped one to one in the Mac OS on both machines.

**The default mode decides the size.** `cscGetModeTiming` flags one mode `kModeDefault`. A Mac OS with no settings of its own for this display switches to that mode after opening the driver, whatever mode the driver opened in. The flag follows the saved configuration (`DriverState::preferred`: `cscSavePreferredConfiguration`, or the profile's start-up size), else it is 640x480. Once the size is changed in Monitors the Mac OS keeps the choice in its own preferences and switches to it at each start.

`DriverState::trace` keeps the first 4,096 calls as (command, csCode, result), `calls` and `blanks` count; the boot tests print a summary.

## What the boots showed (Mac OS 9.2.2)

- **G4, beside the AGP Rage 128** (`mac_os_opens_the_anubus_display`): the driver is opened, the handler installed; the Mac OS enumerates the ten sizes (`cscGetNextResolution` eleven times), switches to 640x480 in millions and draws the desktop pattern on the card. About 440 driver calls in the first 12,000 M instructions.
- **G4, the only screen** (`mac_os_starts_on_the_anubus_display_alone`): with the start-up size 1920x1080 the Finder's menu bar is on the card at that size in millions; the pointer follows the USB mouse and is drawn.
- **Monitors** (`monitors_switches_the_size_and_the_depth`): Apple menu, Control Panels, Monitors, on the card at 1024x768. The panel ("VGA Display") lists 256, Thousands and Millions and the sizes at 60 Hz; a click on 1600x1200 switches the card and the desktop to it, a click on 256 switches to 8-bit with the colour table loaded.
- **G3, beside the on-board ATI** (`mac_os_9_2_2_opens_the_anubus_display`): the same driver under Open Firmware 2.4; the desktop on the card in thousands of colours, the handler installed.
- **JIT and interpreter:** the Monitors test run with the JIT off gives the same record as with it on (971 driver calls of the same kinds, 8,400 blanks).

## In the application

Expansion Slots (F12): the card is `anubus-gfx` in the slot's list. It needs no ROM file, so the slot shows "ROM and Mac OS driver: built in" in place of the ROM chooser, and a **Start-up Size** box: one of the card's sizes or any other typed as `WIDTHxHEIGHT` (`[slots] anubus_size` in the profile; empty is 640x480; a custom size is added to the list Monitors shows). Text that is not a size the card takes is said in red there, as a warning in Status, and the card then starts at 640x480.

- With the machine's own video the card is the second monitor, in the second window (`Card::second_screen`), like the Rage 128 PCI card and the Voodoo4/5.
- On the G4 with "AGP display card (the built-in display)" unticked (`[slots] agp_video = false`), or the G3 with "On-board ATI video" unticked (`[slots] onboard_video = false`), the card is the only screen, in the main window; `validate::is_display_card` counts it as a display card.
- With another display card (a Voodoo4 or 5, a Rage 128 PCI): the app has the main window and one more. Beside the machine's own video only the first display card in slot order is shown; on a G4 without the AGP Rage 128 the first is the main window's and the next the second window's (`PciSlots::nth_screen`). A display card with no window is still a monitor to the Mac OS, and the profile's Status says so. The Anubus card together with a Voodoo5 was booted on 2026-12-09: see "With a Voodoo4 or Voodoo5" below.
- One card at most: `PciSlots::anubus` finds the first, and the driver's calls carry no slot. A second one in a profile blocks the start.
- Viewport scaling (Fit, Integer Scale, Stretch to Fill) applies to the card's picture as to any other; nothing in it is specific to the card.

Save states: the card, its memory and the driver's state are in the G3's and G4's states with the other slot cards. A machine reset keeps the saved configuration and clears the rest.

## With a Voodoo4 or Voodoo5: what Quake II does, and what the app spends on the card (2026-12-09)

**The report.** On a G4 with "AGP Rage 128" unticked, `anubus-gfx` at 5120x1440 in slot 2 and a `voodoo5` in slot 4: Quake II shows 640x480 in the top left corner of the 5120x1440 window and plays slower than it did; DrawSprocket's display question "shows an empty box".

**What happens, seen headless** (`quake2_on_a_voodoo5_beside_the_anubus_display` in `crates/ppc-g4/tests/voodoo.rs`, with `Q2_ANUBUS_FIRST` for the reported arrangement):

- **The Mac OS's main screen is the display card in the lowest slot.** With the Anubus card in slot 2 the menu bar is on it; with the Voodoo5 in slot 2 and the Anubus card in slot 4 it is on the Voodoo5's 640x480 screen. The order the cards were put into the machine does not matter.
- **The box is not empty.** "Please select a display:" draws the screens to scale: a wide grey rectangle (the 5120x1440 screen, framed: selected) and, at its right edge, a small square eight times narrower (the Voodoo5's 640x480). A click on the square selects it. The pointer is hidden in this dialog (the game's doing; [ppc-g4.md](ppc-g4.md), 2026-12-07 night) but works.
- **Quake II draws on the main screen whatever is chosen.**
  - OK with the Anubus display selected: DrawSprocket switches it to 640x480 and the game runs there with Apple's software renderer (`GL_RENDERER: Generic`). The app fits that picture to the window.
  - The square, then OK: DrawSprocket takes the Voodoo5 and blanks the screens, but the game's OpenGL window is at the top left of the main screen, the Anubus display, which stays at 5120x1440: 640x480 in the corner of a black screen, again `Generic`. No triangle reaches the Voodoo5. **This is the report**, and it is the slow part: the software renderer, not the presentation.
- **With the Voodoo5 in slot 2 and the Anubus card in slot 4** the question comes up on the Voodoo5's screen with its square selected; Return, and AGL picks MacVoodoo's renderer (`GL_RENDERER: 3dfx Voodoo 3`). 1,186,220 triangles and 475 swaps in 12 rounds of 500 M instructions, the Anubus display unchanged throughout.

**So, to play Quake II on the Voodoo5 with this card present: put the Voodoo5 in a lower slot than the Anubus card** (or leave this card out of that profile). The Voodoo5's screen is then the Mac OS's main screen (the menu bar is on it) and the Anubus display the second.

**What the app spent on an idle 5120x1440 screen, and no longer does.** Measured in a release build on the development host:

| Each frame | Before | Now |
|---|---|---|
| The card's picture converted to `00RRGGBB` (`AnubusGfx::frame`, 7.4 M pixels at 32 bits) | 1.6 ms | nothing when nothing was written; about 1 microsecond for one changed row |
| The converted picture compared with the copy the GPU holds (29.5 MB) | 1.1 ms | not compared when nothing changed; only the 64 KB chunks under the changed rows otherwise |
| As a second screen: asking whether there is a card for the second window | a whole conversion on every pass of the event loop | a count of the cards |
| As a second screen: the window drawn with softbuffer | every frame | only when the picture changed |

About 2.7 ms of each 16.7 ms frame on the reported machine. It is real, but it is not why the game was slow (the software renderer is).

- **How the card knows.** `ChangeLog` (`mac_devices::pci`): the card notes each store through its frame buffer window that changes a word (its byte range), and "everything" for a mode, palette, cursor or on/off change. A reader that keeps its copy between frames holds a token; `AnubusGfx::frame_update` (through `PciSlots::nth_screen_update`) converts only the rows written since that token and says which (`PictureChange::Same`, `Rows`, `All`). A reader whose token is not the last one given out (a second reader, a state just loaded, a reset) is told everything changed, so a mistake converts too much, never too little.
- **With the hardware cursor on** any change converts the whole picture (the cursor is blended into the copy). The Mac OS draws its own pointer, so this is not met in practice.
- **To the GPU.** The G4 keeps the same kind of log for its picture (`G4Machine::picture_change`, in rows, gathered over every machine frame since the presenter last drew), and `gpu::Renderer::upload` compares only what it names (`Source::change`). A frame the presenter could not draw (the surface lost) makes the next one compare everything.
- The other cards (Rage 128, VSA-100) and the other machines convert and compare everything, as before.

**A Voodoo4 or Voodoo5 showing full-screen 3D has the main window.** `PciSlots::passthrough` now answers for a VSA-100 whose video shows the overlay alone (`Vsa100::shows_3d`: `vidProcCfg` bit 8 without bit 7, as Glide shows its frames), as it does for a Voodoo2 through the pass-through cable. The G3 and the G4 show that picture in the main window while it lasts, whichever of the Mac OS's screens the card is, and the picture it replaces is not converted meanwhile. It goes through the window's scale like any other (`viewport::picture`): 640x480 in a 5120x1440 window is 1920x1440 centred with Fit, Integer Scale and Desktop, and the whole window with Stretch. When the game leaves, the desktop is back.

**The second window is placed by the scale too** (`second.rs`: `viewport::picture`, then `scale_into` the rectangle; nearest pixel, no smoothing). It was always fitted and centred; Integer Scale and Stretch now apply to it.

**The Voodoo4/5's swap with a GPU rasteriser, inspected and left as it is.** Each swap reads back the buffer it shows (`Vsa100::pull_shown`: only the pages the GPU drew, one blocking `map_async` and `poll`), and each video frame does the same, which reads nothing when nothing was drawn since. The app shows the card's picture from the card's own memory, so one read-back a shown frame is needed; it would be redundant only above 60 swaps a second, and the game makes fewer.

**Tests:** `pci::tests::a_change_log_tells_its_reader_what_changed`, `pci::tests::an_unchanged_screen_is_not_converted_and_a_voodoo_in_3d_has_the_monitor`, `anubus_gfx::tests::only_what_changed_is_converted_for_a_reader_that_keeps_the_picture` (`mac-devices`); `g4::tests::an_idle_anubus_screen_costs_nothing_and_a_voodoo_in_3d_takes_the_window`, `gpu::tests::rows_the_machine_says_are_unchanged_are_not_compared_or_sent`, `second::tests::a_voodoo_picture_is_placed_by_the_scale_in_an_ultrawide_window`, `second::tests::an_unchanged_picture_is_not_drawn_again` (`mac-desktop`); the boot above.

**Not verified:**
- Any of this in a live window: the frame rate seen in the window, the game's picture taking the main window and giving it back, the second window with Integer Scale and Stretch.
- Whether moving the menu bar to the Voodoo5's screen in the Monitors control panel does what the slot order does (it should: it changes the main screen). Not tried.
- Why Quake II ignores DrawSprocket's choice for its OpenGL window (guest code; a real G4 with these two cards would presumably do the same).
- A Voodoo4 in place of the Voodoo5, and the G3, in this arrangement (the code path is the same).
- What a Voodoo4/5's own picture costs each frame (`Vsa100::frame`, converted whole every frame it is shown): not measured, not changed.

## Built-in 3D: a Voodoo2's engine as the card's second function (2026-12-09)

**The aim.** 3D in the guest without a second card: with only this card, a game's OpenGL fell to Apple's software renderer, and with a Voodoo4 or 5 beside it DrawSprocket asks which display to use and the game draws on the main one anyway (the section above).

**The design, and why it is not a driver of our own.** A Mac OS game reaches 3D hardware through Glide, through an OpenGL renderer plug-in, or through a RAVE engine: PowerPC code the card's maker wrote, which looks for the maker's PCI device. Writing those three for a card of our own is a far larger job than the display driver was. The emulator already has a 3D engine those drivers exist for, the Voodoo2's (`mac_devices::voodoo2`, with the CPU, GPU compute and GPU render rasterisers), and a Voodoo2 is not a display: it draws full screen and its picture replaces the monitor's. So the card carries that engine whole:

- `AnubusGfx::set_3d(true)` gives the card an `engine: Option<Box<Voodoo2>>` and sets the header type's multi-function bit (`0E` = `80`). Function 0 is the display as before (`414E:4758`); **function 1 is `121A:0002`**, the Voodoo2's own configuration space with its 16 MB window, `initEnable` and `siProcess`.
- The bus's windows 8 and up are function 1's (`PciCard::functions`, `function`, as for the Voodoo5's second chip): the engine's registers, command FIFO, linear frame buffer and texture download. Nothing of the Voodoo2 is copied; `anubus_gfx.rs` forwards.
- No ROM and no new guest code: the card's FCode names function 0, and Open Firmware makes function 1's node itself (`pci121a,2`), as it does for a Voodoo2 card with no ROM.
- `PciSlots::voodoo2s`, `rasterised`, `choose_raster`, `sync_rasterisers`, `adopt_rasterisers` and `passthrough` count the engine with the 3dfx cards, so the rasteriser setting, the status on the slots page, save states and the main window's picture need nothing of their own.
- A reset keeps the engine on the card (reset, on the same rasteriser). The engine, its buffers and its texture memory are in the G3's and G4's states with the card.

**What a guest needs.** 3dfx's Voodoo2 extensions, exactly as for a `voodoo2` card: `3dfx GlideLib2.x`, `3Dfx GlideLib3.x`, `3dfx OpenGL Renderer`, `3dfx Rave`. Without them the Mac OS ignores function 1. What those drivers do and do not manage is the Voodoo2's story ([ppc-g4.md](ppc-g4.md)): full screen only, up to 800x600, 16 bits; and the OpenGL renderer as shipped finds none of its textures under Mac OS 9.2.2's OpenGL 1.2.4, so Quake II is drawn untextured unless the renderer is the patched one (`Q2_PATCH_RENDERER`; the "textured" Voodoo2 test disk has it).

**Seen in boots** (Mac OS 9.2.2):

- `quake2_draws_through_the_anubus_displays_3d_engine` (`crates/ppc-g4/tests/voodoo.rs`): a G4 with no AGP Rage 128 and this card alone in slot 4, the Voodoo2 test's disk. Open Firmware 3 probes both functions, the desktop comes up on the card at 1024x768, Quake II starts, DrawSprocket has one display and asks nothing (it switches the display to 640x480), AGL picks 3dfx's renderer (`GL_VENDOR: 3dfx Interactive`, `GL_RENDERER: 3dfx Voodoo 3`, `GL_VERSION: 1.1_3dfx_1.0b11`), Glide sets the engine up and the demo draws: 2,566,248 triangles and 1,162 swaps by round 40, the picture 640x480 from the engine. Untextured, as on a Voodoo2 card with the unpatched renderer.
- The three boots of `crates/ppc-g4/tests/anubus.rs` and the G3's `mac_os_9_2_2_opens_the_anubus_display` now run with the engine on and pass unchanged: without the extensions the second function is left alone. The G3's Open Firmware 2.4 gives function 1 its 16 MB window (checked).

**In the application.**

- `[slots] anubus_3d` (on unless `false`; written only when off). `config::anubus_3d`: the engine is left out, whatever the setting, while a `voodoo2`, `voodoo4` or `voodoo5` is in a slot: that card does the 3D (two Voodoo2s would be taken for a scan-line interleaved pair, and the VSA-100's drivers are others). `builder.rs` calls `set_3d` and gives the engine the profile's rasteriser (`[slots] voodoo2_raster`).
- Expansion Slots, the card's slot: a **3D** group with "Built-in 3D (a Voodoo2's engine on this card)" and what it means in the state it is in (on; left out beside a 3dfx card; off), and, while the engine is there, the **3D Rasteriser** choice the 3dfx cards have, with the running engine's status. Status has a note for each case (`validate.rs`); the card's old note no longer says it has no 3D.
- **The picture.** While the engine's video is on, `PciSlots::passthrough` gives its picture, and the G3 and G4 show it in the main window, placed by the scale (640x480 in a 5120x1440 window: 1920x1440 centred with Fit, Integer Scale and Desktop, the whole window with Stretch, 640x480 with 1x). The display's own picture is not converted meanwhile and comes back, sent whole once, when the video goes off. An idle desktop is still not converted or sent again (the section above).
- The engine's picture is converted every frame it is shown (640x480, as a Voodoo2 card's is), and the presenter sends the GPU only the 64 KB chunks that differ from the frame before, so a game's still screen sends nothing.

**Save states made before this.** The card's state gained a field (the engine, present or not), and the state format has no field names, so a state saved with the card by the build before read wrongly from the card on. The format number was not raised with that change; it is now ("Save-state formats" below), and every older G3 or G4 state is refused by its header.

**Tests:** `pci::tests::the_anubus_displays_3d_engine_is_a_voodoo2_as_its_second_function` (the functions, the window, registers, a fill and a swap, the picture, the rasteriser, a state round trip, a reset, the engine taken away); `ppc-g4`'s `a_state_brings_back_the_anubus_displays_3d_engine`; `mac-desktop`'s `an_anubus_displays_3d_engine_is_built_and_has_the_main_window`, `config::tests::the_anubus_displays_3d_engine_is_on_unless_turned_off_or_a_3dfx_card_is_there`, and the 3D cases in `validate::tests::the_anubus_display_is_one_card_with_a_size_it_takes` and `ui::tests::the_anubus_display_has_a_start_up_size_and_no_rom_to_choose`; the boots above.

**Not verified:**
- Anything in a live window: the game's picture in the main window and its frame rate, the slots page by hand, the rasteriser switched while a game runs.
- Quake II textured through this card (the patched renderer was not run here; it is the same engine and the same driver as the Voodoo2 card's, where it is textured).
- Glide and RAVE programs other than Quake II's OpenGL; the GPU rasterisers under this card in a boot (the unit test chooses one; the boot ran on the CPU).
- Quake II on the G3 through this card, and with the G4's AGP Rage 128 in (the display question would then name the Rage 128 and this card; the engine is neither).
- Mac OS versions other than 9.2.2.

## The engine beyond a Voodoo2 card: texture memory and 1024x768 (2026-12-09)

The engine is still a Voodoo2 to the guest (`121A:0002`, the second function; nothing about the pass-through changed). Two things are larger than on a card, and both leave software written for a Voodoo2 as it was.

**Texture memory: 16 MB a TMU, 4 to 32 by setting.**

- `Voodoo2::set_texture_memory(mb)`: 4 (a card's), 8, 16 or 32 MB for each of the two TMUs; another figure is the next size up. `AnubusGfx::set_3d` gives the engine 16 (`anubus_gfx::ENGINE_TEX_MB`), `set_3d_texture_memory` changes it. A `voodoo2` card keeps 4.
- `texBaseAddr` is in units of 8 bytes: its documented 19 bits reach 4 MB. The model decodes 22 (32 MB) and wraps the address at the memory's size, so with 4 MB it is the 19 bits it always was, and with more, bits 19 to 21 select the rest. The texture download window is unchanged (a write goes where `texBaseAddr` and the level say).
- **3dfx's drivers find 4 MB and use 4 MB, whatever is fitted.** Glide sizes a TMU by writing a texture at 2, 1 and 0 MB and drawing from each (`sense` in its `info.c`): it never asks about more than 4. That probe gives the same answer at every size (tested), and Quake II through 3dfx's OpenGL renderer runs as before with 16 MB (the boot below). The memory above 4 MB is for software that knows this card; no such guest software exists yet.
- All three rasterisers take the size: the CPU's from the TMU's memory, the GPU ones as the size of their texture buffer (both TMUs in one, 64 MB at 32 MB a TMU) and a constant in the shaders (`TEX_WORDS`, rewritten when the rasteriser is made, `gpu::sized`). Changing the size on a GPU rasteriser brings the memory back and starts the rasteriser again.
- The memory fitted outlives a reset (its contents do not) and is in save states with the engine: a G3 or G4 state with the card is 24 MB larger at 16 MB a TMU than it was at 4. A state made before this loads with the 4 MB it holds; the format numbers did not change (the memory is stored with its length).
- In the application: `[slots] anubus_3d_texture_mb` (4, 8, 16 or 32; not written at 16), "Texture memory (each of the two texture units)" in the card's 3D group (`config::anubus_3d_texture_mb`, `ANUBUS_3D_TEXTURE_MB`). At the next start.

**1024x768.**

- The model's buffers are 1024x1024 pixels each (three colour buffers and the depth buffer, separate arrays, not a card's 4 MB shared out), so the engine draws and shows any `videoDimensions` up to 1024x1024 with triple buffering and depth: 1024x768 fits, **1280x1024 does not** (a row is 1024 pixels in the buffers, the linear frame buffer's addressing and all three rasterisers).
- One thing was in the way: `clipLeftRight` and `clipLowYHighY` were decoded as 10-bit fields, so a right edge of 1024 read as 0 and a full-width clear or clipped triangle drew nothing. They are 11 bits now (a VSA-100's are 12). 3dfx's Glide masks them with `0xFFF` itself and writes 1024 for a scan-line interleaved pair.
- `voodoo2::tests::the_rasterisers_draw_1024x768_alike`: a clear, a shaded triangle over the whole picture, a depth-tested one in the last corner and one behind the cleared depth, on the CPU, GPU compute and GPU render rasterisers; the last pixel (1023, 767) and its depth, the frame shown after a swap (1024x768), and the GPU pictures against the CPU's.
- **3dfx's drivers stop at 800x600 on a single engine.** Glide allows a resolution by the frame-buffer memory it measured (at most 4 MB, which is two colour buffers and no depth buffer at 1024x768) unless it found a scan-line interleaved pair: `fbiInit5` bit 14 on the master and a second `121A:0002` board, which it then initialises fully (DAC, memory sizing, TMUs) and sets to snoop the master's window. A single engine does not claim a pair, and a game asking 3dfx's Glide for 1024x768 with a depth buffer is refused as on a single card. The second board is there when the profile asks for it: the next section.
- Quake II asked for 1024x768 (`set gl_mode "6"` added to its `config.cfg`) starts in mode 3, 640x480, on a single engine: Glide refuses the mode and the renderer falls back (`ref_gl::R_SetMode() - invalid mode` in its log; the next section).

**Seen in a boot:** `quake2_draws_through_the_anubus_displays_3d_engine` with 16 MB a TMU, unchanged in what it draws.

**Tests:** `voodoo2::tests::texture_memory_beyond_4_mb_is_reached_and_glide_still_finds_4` (Glide's sizing at 16 MB, textures at 12 MB and at the last words drawn from on each rasteriser, the wrap, a reset, the sizes, and 4 MB aliasing as before), `the_rasterisers_draw_1024x768_alike`, the engine's memory in `pci::tests::the_anubus_displays_3d_engine_is_a_voodoo2_as_its_second_function`, `config::tests::the_anubus_3d_engines_texture_memory_is_16_mb_unless_the_profile_says`, the settings page's combo in `ui::tests`. The GPU rasterisers need a GPU: without one those cases are skipped, saying so (they ran here on a Radeon through Vulkan).

**Not verified:** any guest software using more than 4 MB of texture memory (there is none); 1024x768 in the application's window.

## The engine as a pair of boards: 1024x768 for 3dfx's drivers (2026-12-09, later)

**Status: with `[slots] anubus_3d_pair = true` 3dfx's Glide finds a scan-line interleaved pair, and Quake II with `set gl_mode "6"` draws its demo at 1024x768 through the engine (the picture checked: the whole frame drawn, depth right). Off by default.**

**What Glide wants of a pair** (its `sst1init` sources: `sli.c`, `info.c`, `video.c`, `gglide.c`):

- A pair is two `121A:0002` boards with `fbiInit5` bit 14 (`SST_SLI_DETECT`) set on both. Glide then initialises the second board as fully as the first (DAC, frame-memory sizing, TMUs), sets the second's `initEnable` bits 10, 11 and 23 (it owns no PCI window of its own for commands and snoops the first board's, whose address is in bits 31 to 24), and from then on writes commands to the first board only and waits on **both** boards' status and command-FIFO pointers.
- Both boards get `fbiInit1` bit 23 (scan-line interleave), `videoDimensions` with the height **two more** than the picture (770 for 768), and the Y origin in `fbiInit3` set to the **height** (768), where a single board gets the height less one. The hardware adds two lines that are never shown so that a line keeps its parity when the origin is at the bottom: the picture is then lines 1 to 768 of the frame, with the origin at the top lines 0 to 767 (the comment in `gglide.c`'s `grBufferClear`).
- A memory page of one board is 32 of its own lines, so 64 lines of the pair's picture: Glide's page fills (`grBufferClear`) count rows of pages 64 lines high (`yTileShift` 6), and `fbiInit2`'s pages a buffer is for half the lines (208 at 1024x768, 16 pages a row).

**What the card does.**

- `AnubusGfx::set_3d_pair(true)`: the card has a **third PCI function**, a second `Voodoo2` (`AnubusGfx::second`, windows 16 and up of the card), and both boards report the pair (`Voodoo2::set_paired`, the strap is the read-only configuration register `voodoo2::PAIR_STRAP` at `$60`, bit 0, so it is in save states with the engine and outlives a reset). No PCI slot and no GDevice more: the Mac OS sees one more function with no driver.
- The second board takes everything Glide does to set it up and **draws nothing**: the engine draws every line of the picture itself. While the second board snoops (`initEnable` bit 23), reads of its register window are answered with the first board's registers (`AnubusGfx::second_follows`), but for the init and video registers `$200` to `$24C`, which stay its own: Glide's waits on the second board's status, swap count and FIFO pointers then end when the first board has run the commands. Without that the boot polls the second board for ever (seen: about 10 M reads a round and no picture).
- The second board is not in save states (`#[serde(skip)]`, made when first asked for): a loaded state gets one as after a reset. A game already running does not look at its init registers again; a game started after the load initialises it. **Not verified** by loading a state in the middle of a game.
- The engine with `fbiInit1` bit 23 set (`Voodoo2::interleaved`): a page fill covers 64 lines a row of pages on all three rasterisers, `size()` is `videoDimensions` less the two hidden lines, and `frame()` starts at line 1 when `fbzMode` has the Y origin at the bottom (bit 17), at line 0 otherwise (`first_line`). That last is a reading of Glide's comment, decided by the mode of the moment and not by anything the hardware is known to latch: a guest mixing both origins in one frame would be shown shifted by a line.

**Quake II and `gl_mode`.** The earlier note that Quake II "did not take" `gl_mode 6` was wrong about the cause: the mode is read from `config.cfg` (the file as installed has no `gl_mode` and the renderer takes 3). On a single engine its log says `...setting mode 6: 1024 768`, then `ref_gl::R_SetMode() - invalid mode`, and it falls back to mode 3: 3dfx's Glide **refused** the resolution, as on one Voodoo2 card. With the pair the log has no `invalid mode`, the engine's registers are `videoDimensions $030203FF`, `fbiInit1 $71B1E00A`, `fbiInit3 $C010A021`, `clipLeftRight $400`, `clipLowYHighY $300`, and the demo runs (1.4 M triangles and 600 swaps in 36 rounds of 500 M instructions).

- First pictures had the upper half drawn and the lower half solid red: the depth clear (`fill pages 416+192`) covered 384 lines while a page was taken for 32 picture lines. Fixed as above.
- The pair at the default mode (640x480) draws as the single engine does.

**Texture memory.** Nothing a pair changes: Glide's `sense` probe asks about 4 MB at most on each TMU, pair or not, so 3dfx's drivers still use 4 MB a TMU of whatever is fitted. There is no register or strap by which a Voodoo2 could tell them of more (short of patching the driver, or its `SSTV2_TMU_MEMSIZE` variable, which was not tried on the Mac build).

**In the application.** `[slots] anubus_3d_pair` (`true` to have the pair; not written when off; nothing without the engine: `config::anubus_3d_pair`), the tick box "A pair of boards (scan-line interleave), for 1024x768" in the card's 3D group. At the next start. Off by default because a pair is one more thing for a guest's drivers to find; nothing was seen to go wrong with it on.

**Tests:** `ppc-g4 --test voodoo quake2_draws_at_1024x768_through_the_anubus_displays_paired_3d_engine` (the boot: no `invalid mode`, the engine's picture 1024x768, the 3D view lit; `Q2_PAIR=1` gives the older engine test the pair at 640x480); `voodoo2::tests::a_board_of_a_pair_reports_the_pair`, `an_interleaved_pairs_picture_is_768_lines_and_a_page_64_of_them` (each rasteriser), `an_interleaved_pair_drawing_from_the_bottom_shows_lines_1_to_768`; `anubus_gfx::tests::the_3d_engine_as_a_pair_is_a_third_function_that_follows_the_first`; `config::tests::the_anubus_3d_engine_is_a_pair_only_when_the_profile_says`, and the built machine in `mac-desktop`'s `tests.rs`.

**Not verified:** the pair in the application's window with a game played by hand; 800x600 on the pair; Glide 3 or RAVE titles on the pair; triple buffering on the pair (Glide numbers the back buffer differently then: `backBuf = grColBuf - 1`); a textured 1024x768 run (`Q2_PATCH_RENDERER`, the renderer's Mac OS 9.2.2 texture fault being as before); a state loaded in the middle of a game; a `voodoo2` card in a slot as one of a pair (two cards are still not a pair).

## The Beige G3 with the card as its only screen (2026-12-09)

`G3Bus::ati` was already an `Option` (a machine with no display, for Open Firmware on the serial console). Nothing in the model had to change for the Mac OS to start that way; the work was in the application.

**Seen in boots** (Mac OS 9.2.2, the G3's ROM `79D68D63`):

- `mac_os_9_2_2_starts_on_the_anubus_display_alone` (`crates/ppc-g3/tests/mac_os_hd.rs`): no on-board ATI, the card in slot B1 with its 3D engine, start-up size 1024x768. Open Firmware 2.4 has no display and starts the Mac OS all the same; the driver is opened with its handler installed (set-up (4, 0), as beside the ATI); the menu bar is on the card at 1024x768 in thousands of colours after about 2,400 frames (336 driver calls, 2,154 blanks by then); the pointer follows the ADB mouse. Then the engine is driven through the machine's bus at the address Open Firmware gave function 1's window (video on at 640x480, a fill, a swap): its picture takes the monitor, and the desktop is back when its video goes off.
- `a_g3_without_onboard_video_starts_on_the_anubus_display` (`mac-desktop`): the same machine built from a profile, to the Finder in the main window with no second window.

**In the application.**

- `[slots] onboard_video = false` (not written unless set; `config::g3_onboard_video`, `own_video`). `build_g3` then leaves the ATI out. The G4 keeps its own key, `agp_video`; neither machine reads the other's.
- `G3Machine::refresh` shows, in this order: a 3D engine that has the monitor (`PciSlots::passthrough`); the on-board ATI; without it the first PCI display card, converted only where the guest wrote (`nth_screen_update`, as on the G4). `G3Machine::picture_change` tells the presenter which rows changed, so an idle desktop is neither converted nor sent. `card_is_main_screen` takes the card out of the second window's count (`Mac::has_second_screen`, `second_screen_update`): one card, one window; a second display card has the second window.
- The picture is placed by the window's scale like any other (Fit, Integer Scale, Stretch to Fill, 1x); nothing here is specific to the card.
- `finder_running` without the ATI looks for the menu bar in the picture (the Mac OS draws its own pointer on this card, so the ATI's hardware-cursor test does not apply).
- Expansion Slots on a G3 profile: an **On-board Graphics** group with "On-board ATI video (the built-in display)", and under it what follows from it being off (the card in the lowest slot is the only screen; or, in red, that no display card is in a slot). The G4's page keeps "AGP Graphics". Status: a block when the G3 has no screen at all, a note when a card is its only one (Open Firmware shows nothing; black until the Mac OS opens the driver).

**Tests:** the two boots; `g3::tests::without_the_onboard_ati_the_anubus_display_is_the_picture`, `validate::tests::a_g3_without_its_onboard_video_needs_a_pci_display_card`, `ui::tests::each_power_mac_has_its_own_built_in_display_setting`, the profile round trip in `config::tests` (`mac-desktop`).

**Not verified:**
- A live window.
- A game through the engine on the G3 (the Quake II test disks are the G4's installation; the engine was driven by the test, not by 3dfx's drivers, on this machine).
- A Rage 128 PCI card or a Voodoo4/5 as the G3's only screen (the code path is the same; the Rage 128's ROM would give Open Firmware a console).
- Starting from a CD with no on-board video.

## The NuBus card for the 68k Macs (2026-12-09)

The same name, another card: `mac_devices::nubus::VideoCard`, a NuBus card with a Declaration ROM (board sResource "Anubus Virtual Display", one video sResource per screen size, the 68k driver `.Display_Video_Anubus_GFX` in the ROM) for the IIci and the Quadra 700. What it shares with the PCI card is the idea and the list of sizes (`colorfb::SCREEN_SIZES`, 512x384 to 5120x1440, at 1, 2, 4, 8, 16 and 32 bits as far as the width and the video RAM allow: QuickDraw's rows end at 4,095 pixels in thousands of colours and the card stops 5120x1440 at 256); it has its own registers, no 3D and no shared code with `anubus_gfx.rs`. All of it is in [nubus-video.md](nubus-video.md): the calls, what System 7.5.3's Display Manager does with them, and why a setting's spID is fixed.

In the application a NuBus slot takes `anubus-gfx` (or the older `color-video`); the card is then the Mac's only screen, in the main window with the window's scaling modes, at the size `[video] width`/`height` gives it until Monitors chooses another. `[slots] onboard_video = true` keeps the on-board video as well.

## A 3D and compositing backend, `anubus_gfx::raster3d` (2026-12-11)

`mac_devices::anubus_gfx::raster3d` is a rasteriser that knows no chip: a card turns its own registers and packets into a `State` and `Vertex`es, and the backend draws into a surface in that card's memory. Its first user is the ATI Radeon 7500 in the G4's AGP slot (`mac_devices::radeon_3d`; [ppc-g4.md](ppc-g4.md), "the Radeon's command processor, 2D and 3D engines, and AGP"), on which Mac OS X 10.2's Quartz Extreme composites its desktop, and on which Mac OS 9.2.2's QuickDraw 3D draws through ATI's RAVE engine with the depth test (2026-12-12; the Radeon's depth clear and colour order are in `radeon_3d`, not here). The Anubus card's own 3D function is still the Voodoo2 engine above; the backend is kept apart from it so a future function of the card can use it.

What it does:
- triangles and quads, sampled at pixel centres with the top-left rule, so two triangles sharing an edge draw each pixel of it once; colours, texture coordinates and depth interpolated perspective-correctly when w is not 1;
- a viewport transform and a scissor;
- up to two textures: ARGB8888, RGB565, ARGB1555 and A8, of any size (not only powers of two), nearest or bilinear, clamped, repeated or mirrored;
- a combiner per texture stage, an alpha test, blending (premultiplied alpha included) and an optional depth buffer, cleared by rectangle;
- `composite`, a scaled copy of one surface onto another, for presentation.

Memory is the card's own and its pixels are little-endian, as the chips read them. The backend runs on the processor only; it has no wgpu path like the Voodoo2's.

**Tests:** `raster3d::tests::a_quad_covers_its_pixels_once`, `scissor_culling_and_the_viewport`, `textures_in_every_format_and_filter`, `blending_combiners_and_the_alpha_test`, `the_depth_buffer_keeps_the_nearest`, `interpolation_is_perspective_correct`, `composite_scales_a_surface`; through the Radeon, `radeon_3d::tests` and the Mac OS X boot test.

**Not verified:** any user other than the Radeon; speed (Quartz Extreme's desktop is a few thousand triangles a second, not a game's load).

## The command ring (2026-12-13)

Card version 2 adds a command ring (`CAPS` bit 2). A driver keeps the ring in its own RAM and tells the card where it is. It writes commands there, then writes the doorbell once, and the card carries out every command up to the tail during that write. It reads what the commands name (pixels, glyphs, a texture) from guest RAM directly. A guest thus pays for its drawing in stores to RAM and one device access, and the pixel work is the host's. The protocol is in the module doc of `crates/mac-devices/src/anubus_gfx/ring.rs`.

**Registers.**

| Offset | Name | |
|---|---|---|
| `80` | `RING_BASE` | the ring's physical address (a multiple of 4) |
| `84` | `RING_SIZE` | a power of two from 64 bytes to 1 MB; any other size turns the ring off |
| `88` | `RING_HEAD` | where the card reads next; a write sets the head and the tail to it (empties the ring) and clears an error |
| `8C` | `RING_TAIL` | the doorbell |
| `90` | `RING_STATUS` | bit 0 stopped on an error, bits 15-8 the opcode, bits 23-16 the fault: 1 no ring, 2 unknown opcode, 3 bad length, 4 out of range, 5 bad argument |
| `94` | `RING_DONE` | commands carried out since reset |

On an error the head stays on the failing command.

**Commands.** A command is a header, `opcode << 24 | words` (the count includes the header), followed by its arguments, in big-endian words.

| Op | Name | What it does |
|---|---|---|
| `00` | `NOP` | nothing |
| `01` | `SURFACE` | sets the surface (offset, stride, format, size) the 2D commands draw on; all zeros returns to the shown frame |
| `02` | `FILL` | fills a rectangle |
| `03` | `PATTERN` | an 8x8 mono pattern, transparent or opaque |
| `04` | `COPY` | a screen-to-screen copy; overlap is allowed |
| `05` | `HOST_BLIT` | copies pixels from guest RAM |
| `06` | `TEMPLATE` | a mono bitmap from guest RAM, e.g. text |
| `07` | `CURSOR` | shown or hidden, where it is, its hot spot, and optionally a 32x32 ARGB image from RAM |
| `08` | `OVERLAY` | YUY2, UYVY or YV12 video in the card's memory, scaled into a window of the picture, optionally only where the picture is the key colour (BT.601) |
| `10`, `11` | `TEX_IMAGE_2D`, `TEX_SUB_IMAGE_2D` | see below |

Rectangles are cut to the surface. The overlay and the cursor are drawn over the picture when it is made, and the frame buffer is left alone. `CURSOR` sets the same cursor as the registers at `50`-`60`. Its image is copied into the card's memory, at `CURSOR_OFFSET`, or at the end of the memory when that is unset.

`TEX_IMAGE_2D` and `TEX_SUB_IMAGE_2D` convert a picture in guest RAM, laid out by OpenGL's unpack rules, into the layout a graphics chip keeps it in, at another guest address. The unpack rules are row length, alignment (1, 2, 4 or 8), skip pixels and skip rows. The sources are RGBA8, BGRA8, ARGB8 (`GL_BGRA`/`GL_UNSIGNED_INT_8_8_8_8_REV` on a big-endian guest), RGB8, L8 and LA8. The targets are ARGB4444, ARGB1555, RGB565 and ARGB8888, written big-endian, with each component rounded to the nearest of its own bits. They are what a Mac OS X OpenGL takes as `GL_BGRA` with the packed `_REV` types. The written span goes into the card's write list, as a guest's own stores would.

These commands do the work that libGLImage does in the guest for Warcraft III: about 38% of its instructions at play, about 228 instructions a texel ([ppc-g4.md](ppc-g4.md), "Texture conversion in Warcraft III"). `tools/anubus-gl-shim/` contains Mac OS X 10.2 sources for a kext and a `DYLD_INSERT_LIBRARIES` library that would send a game's `glTexImage2D`/`glTexSubImage2D` through the ring and hand OpenGL the converted texels to copy. Those sources have not been built (see their README).

**Not saved.** The ring's registers and counters are not in a saved state (`#[serde(skip)]`), so no machine's state format changed. After a state is loaded, a driver must set the ring up again: the base reads 0 and the size reads 0, so the ring is off. The surface and the overlay are not saved either. The cursor that `CURSOR` sets is the card's own (the cursor registers' fields, with its image in the card's memory), and that is saved with the card.

**From a guest.** These tests reach Open Firmware's prompt with the console on the serial port, put PowerPC code in RAM and run it in real mode:
- `crates/ppc-g4/tests/anubus.rs`, `a_guest_draws_through_the_command_ring_and_through_the_radeon`;
- `crates/ppc-g3/tests/blue_white.rs`, `the_anubus_card_takes_ring_commands_on_the_blue_and_white` (slot J12, the node `/ANBS,AnubusGfx@10` on bus 0);
- the same file's `..._on_the_power_mac_g4_pci` (slot J11, behind the 21154 at `/pci/@d`, node `@2`).

The code fills rectangles through the ring, in batches of `FILL` commands with one doorbell a batch (`mac_devices::anubus_gfx::payload::ring_fills`). On the Sawtooth it then does the same fills through the Radeon 7500's registers (`payload::radeon_fills`: colour, `DST_Y_X`, `DST_HEIGHT_WIDTH` a fill). Each run checks that every command ran and the last fill's pixel.

The firmware gave the card these windows:

| Machine | Frame buffer | Registers |
|---|---|---|
| Sawtooth | `82000000` | `80080000` |
| Blue and White G3 | `82000000` | `80900000` |
| Power Mac G4 (PCI Graphics) | `82000000` | `80881000` |

Measured at 100 MIPS on the Sawtooth, in host time and guest instructions per fill (release build, 2026-12-13):

| | Ring | Radeon registers |
|---|---|---|
| 4,000 fills of 64x64 | 10.0-10.7 us, 11.2 instructions | 18.5 us, 8.1 instructions |
| 4,000 fills of 8x8 | 0.2-0.3 us | 0.6 us |

On both G3 boards, 1,000 fills of 64x64 took 8.8-9.2 us and 11.3 instructions each. The ring costs the guest a few more instructions a fill, because it stores six words to RAM where the Radeon takes three register writes. It costs the host about half as much: the Radeon's register path goes through its engine model one packet at a time.

**Tests:** `anubus_gfx::ring::tests`, which cover:
- the capability;
- 2D commands through a doorbell, on the frame;
- an unknown opcode stopping the ring where it is;
- texture uploads by the unpack rules (RGB8 with row length 5, alignment 8 and skip 1/1; one texel of each layout);
- `a_sub_image_doorbell_reads_big_endian_words_by_the_unpack_rules`: ARGB8 words, row length 7, alignment 8, skip pixels 2, as the shim sends them;
- the overlay and cursor over the picture.

**Not verified:**
- any driver for a system using the ring;
- the shim's sources;
- the overlay in the application by eye (the unit test checks pixels);
- a ring that wraps under a real driver's load (the unit tests wrap it).

## Save-state formats (2026-12-09)

- **Since 2026-12-13** the G3's states are format 11 (`G3BEIGEB`) and the G4's format 5 (`G4SAWTH5`): the Blue and White G3 added fields to the sound cell, Cuda and the G3's bus ([ppc-g3.md](ppc-g3.md), the last section). Before that: the G3's states are format 10 (`G3BEIGEA`: after `9` the version byte is a letter, and `mac_core::state` reads `A` as 10), the G4's format 4 (`G4SAWTH4`, since 2026-12-10: the OpenPIC's edge latches; 3 earlier that day, the FireWire controller, [ppc-g4.md](ppc-g4.md); 2 from 2026-12-09).
- `load_state` on both machines accepts its own format only. Any other is refused by `mac_core::state::strip_magic` on the first eight bytes, before anything else is read (since 2026-12-27 also for the names of six letters, `PDM601` and `PM8500`, which it had not recognised): "this state was saved by another version of the emulator (state format 9, this version reads format 10): the layout of saved states changed, so it cannot be loaded. Start the Mac from its disks instead." The machine is left as it was.
- The G3 used to load a format 8 state when no card whose layout had changed was in a slot (it parsed the state and then looked). That is gone: deciding after parsing is what let a format the parser happened to accept through.
- The same `Result` is what the application shows ("Cannot load the state: ...", a notice in the window and in Console & Errors) and what a headless caller gets; there is no second path.
- The 68k machines with the NuBus card: the Quadra 700's format was raised to 3 (`QD700SV3`) and the IIci's to 3 (`IICISAV` + 3) when the card's monitor settings got fixed spIDs ([nubus-video.md](nubus-video.md)); older ones are refused by their header. The Quadra format is now 4 (`QD700SV4`, the Quadra 900's IOPs, Egret and second SCSI chip, [quadra-900.md](quadra-900.md)).
- The 3D engine's texture memory did not raise a format: it is stored with its length, and a state made at 4 MB a TMU loads with 4 MB.
- **Rule:** a field added to anything in a machine's state raises that machine's format in the same change.
- Tests: `mac_core::state::tests::a_refused_state_says_why`; `ppc-g3` `tests::a_state_of_an_older_format_is_refused_by_its_header`, `tests::a_state_brings_back_the_anubus_display_and_its_3d_engine`; `ppc-g4` `tests::a_state_of_another_machine_or_rom_or_a_damaged_one_is_refused`, `a_state_brings_back_the_anubus_display`, `a_state_brings_back_the_anubus_displays_3d_engine`; `mac-desktop` `g3::tests::a_state_of_an_older_format_is_refused_with_the_reason` and the G4 wrapper's.
- Not verified: a real state file written by an older build (the tests change the version byte of a current one).

## Speed

Apart from the command ring (above, with its measurements), which no Mac OS driver uses yet, the card has no acceleration; what the guest's processor costs is the PowerPC core's story. The measurements of 2026-12-09 (a G4's start-up to the Finder 52.4 to 50.3 s, 16 rounds of Quake II's demo 118.1 to 114.7 s, after the JIT stopped reloading a register it had just stored) are in [ppc-core.md](ppc-core.md), "A stored register carried to the next instruction"; what the application spends on the card's picture is in "With a Voodoo4 or Voodoo5" above.

## Open

- The handler is not taken out at `kFinalizeCommand`; the card's interrupt is turned off instead (the driver closed). A Mac OS that unloads the driver's code and later takes an interrupt on that line from something else would call freed memory. Not seen; the line is the slot's own.
- `cscSetGamma` is accepted and ignored: colours are not gamma-corrected.
- The Monitors panel names the display "VGA Display" (the connection type the driver reports).
- Mac OS 8.5 to 9.1, and Mac OS X, have not been tried.
