# Speed and Performance

How fast the emulated Mac runs, and how to make it run well: the speed setting, how each family of machines is paced, the PowerPC JIT and its cache, the options that shorten start-up, the build you run, the renderer and the 3D rasterisers, and what changes above real time (sound, the keyboard, the clock). The page ends with a checklist for a slow emulator. Details that have their own page are linked, not repeated.

## Reading the speed

The status bar under the Mac's picture shows how the emulation is doing (see [Hardware Properties Window](Hardware-Properties-Window#the-status-bar)):

| Segment | Meaning |
|---|---|
| `60fps 100%` | Mac frames per second, and the speed against a real Mac. At 1x, 60 frames and 100% mean the host keeps up. |
| `CPU 45%` | How busy the host thread running the Mac is. Near 100% there is no time to spare. On the G3s and G4s the instruction rate the emulated processor is paced at follows it, in millions of instructions a second (`CPU 51% 250 MIPS`). |

For a record over time, turn on [the timing log](#the-timing-log).

## The speed setting

**F12 > CPU, ROM & RAM > Emulation Speed > Speed** offers five choices:

| Choice | What it does |
|---|---|
| **1x Real-Time (60.15 Hz)** | The Mac runs at its own speed: one Mac frame (a 60.15th of a second of the Mac's time) every 60.15th of a second on the host. Sound plays only at this setting. |
| **2x**, **4x**, **8x** | Two, four or eight Mac frames in the time of one. |
| **Unthrottled** | As fast as the host allows. The Mac runs in short bursts with the window redrawn between them, so the app stays responsive. |

- The change is taken at once, without restarting the Mac.
- It is saved in the configuration as `speed`: `1`, `2`, `4`, `8`, or `0` for unthrottled (see [Configuration Profiles](Configuration-Profiles)).
- On the command line, `--speed N` takes the same numbers for that run (see [Command Line](Command-Line)).
- There is no key for changing the speed.

A speed above 1x is a request, not a promise: if the host cannot run eight frames in the time of one, the Mac simply runs as fast as it can. The status bar shows what you get.

After a stall (the host was busy, a dialog was open), Anubus does not try to make up more than a few frames: the Mac carries on from where it is.

## How the machines are paced

A Mac frame is the same amount of the Mac's time on every machine and at every speed. What differs is how much work the emulated processor does in it.

### The 68k Macs

The 68k Macs run at their real processor's rate. Anubus does not raise or lower it with the host: a host that is fast enough shows `60fps 100%` with time to spare, and a host that is too slow shows less.

The Quadra 700 has one extra setting, **Processor clock**, on **F12 > CPU, ROM & RAM**:

| Choice | Profile (`cpu_boost`) |
|---|---|
| **1x (25 MHz, as the real machine)** | `1` |
| **2x (50 MHz)** | `2` |
| **4x (100 MHz)** | `4` |

The page says of it: *A faster clock makes everything the Mac computes and draws faster; timers, the 60 Hz tick, sound and the clock keep real time. It needs a host that can keep up (the status bar shows the speed).* It applies at the next cold reboot. The other models do not offer it.

### The Power Macintosh 6100, 7100, 8100 and 8500

These four are not adjusted to the host either. The 8500 runs at a fixed 120 million instructions a second.

### The G3 and G4: the rate follows the host

On the G3 and G4 at **1x**, Anubus moves the emulated processor's instruction rate with what the host can manage:

- The rate starts at 100 million instructions a second, which is also its lowest value.
- It moves in steps of 50.
- It goes up a step when the last 30 frames show that the next step would still leave the emulation under about 80% of each frame's time.
- It goes down a step when the emulation takes more than about 90% of the frames' time, and more quickly (by at most 100 at a time) after three frames in a row that run over.
- It never goes above the processor's own clock: 250 on the Beige G3; on the G4 (AGP Graphics), the **Processor clock** chosen on the CPU page (450 MHz on the default preset).

A higher rate is a faster processor, not a faster clock: the Mac's timers, its 60 Hz frame and its clock are unaffected. The status bar shows the current rate.

The rate moves only at 1x. At 2x to 8x, Unthrottled and during a fast start-up it stays where it is.

The environment variable `MAC_MIPS=n` holds the rate at `n` (rounded down to a multiple of 50), which makes timing logs from different runs comparable. See [Debug Drawer](Debug-Drawer#pacing-the-power-macs) and [Command Line](Command-Line#environment-variables).

## The PowerPC JIT

The JIT (just-in-time compiler) translates the Mac's PowerPC code into the host processor's own code as it runs, and keeps the translations for reuse. The alternative, the interpreter, works through the PowerPC code one instruction at a time and is slower.

| | |
|---|---|
| Hosts that have it | x86-64 only. On other hosts (Apple Silicon, for example) the Power Macs always run on the interpreter. |
| Machines that use it | All the Power Macs: the 6100, 7100, 8100 and 8500, the G3s and the G4s. |
| Turning it off | Set the environment variable `PPC_NOJIT` (any value) before starting Anubus. There is no switch for it in the F12 window. |
| What it changes | Speed only. The JIT is checked against the interpreter instruction for instruction, so a Mac should behave the same with either. |

Turn it off only to find out whether a fault belongs to the JIT: if something goes wrong at the same place every time on a Power Mac, try once with `PPC_NOJIT` set (see [Troubleshooting and FAQ](Troubleshooting-and-FAQ)).

### The instruction cache

**F12 > CPU, ROM & RAM > JIT Instruction Cache (guest code pages)**, shown for the G3 and G4 models, sets how much of the Mac's code the translator may keep compiled:

| Choice | Pages | Mac code covered | Suited to a host with |
|---|---|---|---|
| **Low** | 1,024 | 4 MB | 4 to 8 GB of RAM |
| **Balanced** | 4,096 | 16 MB | 16 GB |
| **High (default)** | 8,192 | 32 MB | 32 GB or more |
| **Custom:** | 512 to 16,384 | | |

- Each page is 4 KB of the Mac's code and costs about 13 KB of host memory for its tables. The page shows both totals for your choice.
- The cache never holds more pages than the Mac's RAM and ROM have; the page says so when your choice is larger.
- In the page's words: *A larger cache keeps more compiled code (no evictions, fewer recompiles); a smaller one uses less host memory.* A cache that is too small makes the JIT compile the same code again and again, which shows as slow, uneven frames.
- The setting takes effect when the Mac next starts: **Apply** asks to restart it.
- It is saved as `jit_cache_pages` under `[advanced]`. The environment variable `PPC_JIT_PAGES=n` wins over it, and the page says so when it is set.

To see whether the cache is too small, read the `jit:` line of the timing log: many evictions every second mean it is (see [Debug Drawer](Debug-Drawer#the-timing-log)).

## The timing log

Once a second Anubus can write a line saying how many Mac frames ran, how long emulating and drawing took, and the longest wait between two passes of the app's loop; on the G3 and G4, the instruction rate and the JIT's counters follow. It is the best evidence for a report about slowness.

Turn it on with **F12 > Advanced > Write the per-second timing log (MAC_TIMING) to a file**, which has a **File:** field and a **Browse...** button (`timing.log` is suggested). The page says: *A relative name is inside Anubus's folder, as the profile's other paths. The file is appended to; each run starts with a "run started" line. Applied at once, without restarting the Mac.*

The environment variables `MAC_TIMING` (to standard error) and `MAC_TIMING_LOG=file` do the same and win over the setting; the page tells you when one is set.

How to read each field is on [Debug Drawer](Debug-Drawer#the-timing-log).

## Start-up time

When a machine starts, Anubus draws about a third of a second of frames before the Mac runs, so the window and the sound device are ready when the start-up chime plays.

Two settings on **F12 > Sound, Network & Input** shorten the start of the compact Macs and the Mac II family (SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III):

| Setting | What it does | Default | Profile | Command line |
|---|---|---|---|---|
| **Fast boot** | After the chime (the first 100 frames), the Mac runs flat out, silent, until it first reads its start-up disk or shows the flashing disk icon, and never for more than 5,400 frames (90 seconds of the Mac's time). This skips the wait of the memory test and of the ROM's search for SCSI disks. | On | `fast_boot` | `--fast-boot`, `--no-fast-boot` |
| **Skip chime** | Starts the fast boot at once, without waiting for the chime. Only with **Fast boot**. | Off | `skip_chime` | `--skip-chime` |

The Quadras, the LC 580 and the Power Macs start at normal speed, and the page does not show the two settings there. More on [Sound](Sound#the-start-up-chime-fast-boot-and-skip-chime).

### The SE FDHD's floppies

The SE FDHD's drives work at the speed of the real ones: a start from a 1.44 MB disk is about a minute of reading. (On the other 68k Macs with a floppy drive, reads take no time.) **Fast floppies** on **F12 > Sound, Network & Input** runs the Mac flat out, silent, while a floppy is read or written, and returns to normal speed half a second of the Mac's time after the last sector. It is on by default and shown on the SE FDHD only; turn it off to have the real drive's pace, or sound that goes on while a disk is read. Profile: `fast_floppy`. It works at the 1x speed setting; the other settings are not changed by it.

A larger memory makes some ROMs' memory test longer: [Supported Machines](Supported-Machines) gives the figures for the Quadra 900 and 950.

A configuration with a shared host folder packs the folder into a disk image before the Mac starts. A large folder takes a while the first time; an unchanged folder is not packed again (see [Moving Files](Moving-Files)).

## The build you run

Always run Anubus from a release build. See [Installation and Building](Installation-and-Building#build-profiles).

| Build | Command | Speed |
|---|---|---|
| Release | `cargo run --release -p mac-desktop` | The fastest emulation. |
| Fast | `cargo run --profile fast -p mac-desktop` | Rebuilds quickly; emulates roughly a quarter slower. |
| Debug | `cargo run -p mac-desktop` | Far too slow for running a Mac. |

## Drawing: the renderer and the 3D rasterisers

### The renderer

Anubus presents the Mac's picture with the GPU when it can, and with a software renderer otherwise. Both give the same picture; the software one uses more of the host processor at large window sizes. Choose with `--renderer auto|gpu|software` or the environment variable `MAC_RENDERER`; Anubus prints which one it uses when it starts. See [Display and Video](Display-and-Video#the-renderer).

### 3dfx cards

Every 3dfx engine in the machine (a Voodoo2, a Voodoo4 or 5, the Anubus Virtual Display's built-in 3D) is drawn by one rasteriser, chosen on **F12 > Expansion Slots**:

| Choice | Speed |
|---|---|
| **CPU (reference)** | The default. Exact, and the slowest. |
| **GPU compute** | The card's own arithmetic on the host's graphics card: many times faster. |
| **GPU render** | The host graphics card's own rasteriser: as fast as GPU compute. |

The choice switches at once while the Mac runs, and a line **Drawing now:** says what draws the running card (without a usable graphics adapter, the card falls back to the CPU and says why). The environment variable `VOODOO2_RASTER` wins over the setting. The small differences in the picture between the three, and what has been measured, are on [Expansion Cards](Expansion-Cards#the-3d-rasteriser-cpu-or-gpu).

### ATI cards

The Rage 128 and the Radeon 7500 have their own **3D drawing** choice on the same page: **Host GPU** or **CPU (reference)**. With the host GPU, in the page's words, *the processor is left for the Mac*; the CPU choice is exact and slower. The environment variable `RADEON_3D` (`cpu` or `gpu`) wins over the setting. See [Expansion Cards](Expansion-Cards).

When the host's GPU draws the 3D, a game's cost on the host grows more slowly than the G3's or G4's instruction rate, so the rate can climb further than it would with the CPU rasteriser.

## Above real time

Running faster than 1x (2x to 8x, Unthrottled, or the fast part of a start-up) changes a few things.

### Sound

Sound plays only at 1x. At any other speed, and during a fast boot, the Mac is silent; sound comes back a few frames after 1x returns. At 1x, when the host cannot keep a steady pace, the sound queue runs dry and you hear crackles or gaps: Anubus then keeps more sound in reserve, up to 125 ms. See [Sound](Sound#how-playback-stays-smooth).

### The keyboard

The Mac repeats a held key after a delay timed in its own time, and at 4x a short press lasts four times as long for the Mac. So that letters are not typed twice, above 1x every ordinary key is released for the Mac after three Mac frames, even if you still hold it. The consequences:

- A held key does not repeat above 1x.
- Modifier keys (Shift, Command, Option, Control, Caps Lock) stay down as long as you hold them, so shortcuts and capitals work.
- At 1x nothing changes.

See [Keyboard and Mouse](Keyboard-and-Mouse#fast-speeds).

### The Mac's clock

Anubus sets the Mac's clock from the host's local time and time zone, and compares the two about once a second, at any speed. So the clock does not run ahead at 2x, and it catches up after a pause. A time you set yourself in the Mac is kept as an offset from the host's.

Mac OS X is the exception: it reads the clock only at start-up and then keeps its own time, so above 1x it drifts. Turn on "Set date & time automatically" in its Date & Time preferences (the built-in NAT passes network time through). Loading a save state also brings the Mac's clock forward to the host's time.

### Video recordings

A recording is timed by the Mac's clock, so one made at 2x plays back at real speed. See [Display and Video](Display-and-Video#recording-video).

## If it is slow

1. **Run a release build.** A debug build is far too slow.
2. **Read the status bar.** Below `60fps 100%` at 1x, with `CPU` near 100%, the host is not keeping up. At 100% with sound that crackles, look at the sound queue's reports in the debug drawer (`F8`, **Video/Audio**).
3. **Check the speed setting** is the one you want (**F12 > CPU, ROM & RAM > Emulation Speed**).
4. **On a G3 or G4, check the host.** The JIT needs an x86-64 host. Make sure `PPC_NOJIT` is not set.
5. **On a G3 or G4, check the instruction cache.** Use **High** if the host has the memory. Many evictions a second in the timing log mean the cache is too small.
6. **With a 3D card, choose a GPU rasteriser** (**GPU render** or **GPU compute** for 3dfx cards, **Host GPU** for ATI cards), and check **Drawing now:** to see that it is in use.
7. **Try the other renderer.** If Anubus started with `renderer: software`, the picture is drawn by the host processor; a working Vulkan (or Metal) driver lets the GPU do it.
8. **On a Quadra 700, put Processor clock back to 1x** if the host cannot keep up with 2x or 4x.
9. **Close other programs** that compete for the host's processor.
10. **Make sure `ANUBUS_VERIFY_WRITES` is not set.** It reads back every disk write on the G4 and is slow.
11. **Turn on the timing log** and read a few seconds of it, or attach them to a report (see [Reporting Problems](Reporting-Problems)).

A slow start-up alone is usually not the emulator: the Mac's own memory test and its wait for disks take time, and **Fast boot** skips them only on the compact Macs and the Mac II family.

## See also

- [Hardware Properties Window](Hardware-Properties-Window): the CPU, ROM & RAM page, the Advanced page and the status bar.
- [Debug Drawer](Debug-Drawer): the timing log, field by field, and the console's sound reports.
- [Command Line](Command-Line): `--speed`, `--fast-boot`, `--skip-chime`, `--renderer` and the environment variables.
- [Configuration Profiles](Configuration-Profiles): `speed`, `fast_boot`, `skip_chime`, `cpu_boost` and `[advanced]`.
- [Sound](Sound): when sound plays, and how playback stays smooth.
- [Keyboard and Mouse](Keyboard-and-Mouse): keys at fast speeds.
- [Expansion Cards](Expansion-Cards): the 3D rasterisers.
- [Display and Video](Display-and-Video): the renderer.
- [Installation and Building](Installation-and-Building): build profiles and optional features.
- [Supported Machines](Supported-Machines): each model's processor.
- [Troubleshooting and FAQ](Troubleshooting-and-FAQ): the Speed section.
- [Glossary](Glossary): JIT, interpreter, MIPS, host and guest.
