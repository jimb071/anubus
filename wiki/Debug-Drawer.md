# Debug Drawer

The debug drawer is a panel that slides up from the bottom of the Mac's window. It lists what the emulated hardware reports going wrong (disk errors, bus errors, sound underruns) and lets you look at the Mac's memory. This page also covers the timing log, a once-a-second record of how fast the emulation is running, useful when reporting a problem.

## Opening and closing it

- Press `F8`, from the Mac's window or the settings window. If the mouse was captured, it is released.
- Or press **Debug Console & Memory (F8)** on **F12 > Advanced**.
- Close it with `F8` again or its **Close (F8)** button.

The drawer is 220 points high when it opens. Drag its top edge to resize it (120 points at least). The Mac keeps running while it is open.

While you type into one of the drawer's text boxes (the search box, the address box), keys go to that box, not to the Mac; `F8` still closes the drawer.

The drawer has two tabs: **Console & Errors** and **Memory**.

## Console & Errors

A list of reports from the emulated hardware, newest at the bottom. Each line reads:

```
frame LEVEL tag text (xN)
```

| Part | Meaning |
|---|---|
| `frame` | The Mac frame (sixtieths of a second since the machine started) when it happened. |
| `LEVEL` | Blank for information, `WARN` for a warning, `ERR` for an error. Warnings and errors are coloured. |
| `tag` | Where it came from: `disk`, `video`, `audio`, `bus`, `rom` or `mac`. |
| `(xN)` | The same report came N times in a row; the line shows the latest frame. |

The list keeps the newest 2,000 entries; the header counts them and says how many older ones were dropped. It stays scrolled to the bottom as new entries come in. Before anything is reported it says *Nothing reported yet.*

### Filtering

| Control | What it does |
|---|---|
| **All** | Every entry. |
| **Warnings/Errors** | Only warnings and errors. |
| **SCSI/ATA** | Disk and CD reports. |
| **Video/Audio** | Video card and sound reports. |
| **Search (-word hides)** | Shows only lines containing every word you type (case is ignored). A word starting with `-` hides lines containing it: `-underruns` hides the sound reports. |
| **Clear** | Empties the list. |

### What gets reported

| Source | Example | Level |
|---|---|---|
| A SCSI device refused a command | `SCSI ID 3: command 28 CHECK CONDITION, not ready (key 2, ASC 3A)` | Warning; a "unit attention" (a disc was changed, a bus was reset) is information |
| An ATA command was aborted | `ATA channel 0 drive 0: command EC aborted` | Warning |
| An ATAPI (CD) command failed | `ATAPI channel 1 drive 0: packet 43 failed, ...` | Warning |
| The Mac read or wrote an address where nothing is | A 68k bus error with its address and the program counter; on the Power Macs, an unmapped read or write | Warning |
| The video card was given drawing work Anubus does not do | `Rage 128: packet .. not drawn: ...` | Warning |
| Floppy handling at start | Whether the ROM's floppy driver is handled by Anubus (HLE) on this machine | Information |
| The emulated processor stopped on a fault | The fault and where | Error |
| Sound ran dry | A count of underruns, at most once a second | Warning |

Unmapped accesses are recorded only up to a limit per machine; the console then says *(the machine keeps only the first N such accesses)*.

Some reports are normal. A CD drive with no disc answers "not ready" when the Mac polls it; a ROM probing for hardware may touch empty addresses at start-up. Look for reports that line up in time with the problem you see.

For a deeper check of disk writes on the G4 (AGP Graphics), set the environment variable `ANUBUS_VERIFY_WRITES` before starting Anubus: each write to an ATA disk is read back from the image, and a difference is reported as *a write ... read back different from the disk image*.

## Memory

A hex and text view of the Mac's memory, 16 bytes a row, one megabyte at a time.

1. Type an address in **Address** (hexadecimal; a leading `$`, `#` or `0x` is fine) and press `Enter`.
2. Or press one of the quick jumps:

| Button | Goes to |
|---|---|
| **Low memory $0** | The bottom of memory: the exception vectors and the start of the Mac OS's globals. |
| **Globals $800** | The Mac OS's low-memory globals. |
| **Screen (ScrnBase)** | The screen's memory, read from the Mac OS's `ScrnBase` global. |
| **ROM** | The start of the ROM. |
| **Rage 128 frame buffer** | G4 (AGP Graphics) only, once its card is set up: the video card's memory. |

3. **▲ 1 MB** and **▼ 1 MB** move to the previous or next megabyte.

On the Power Macs (6100, 7100, 8100, 8500, the G3s and G4s) **Physical** and **Virtual** choose how the address is read: as a physical address, or as the running program sees it through the memory manager. The quick jumps to the Mac OS's globals and the screen use virtual addresses there, since that is how the Mac OS addresses them.

`--` in the view means there is no memory at that address, or a device whose registers are not read here. Reading is free of side effects: looking at memory never changes the Mac's state, and device registers are not touched.

The view only reads. There is no memory editing, processor register view or breakpoint in the drawer.

## The timing log

Once a second Anubus can write a line describing how the emulation kept up. It is meant for reporting performance problems.

### Turning it on

Any of these, the first one found wins:

1. The environment variable `MAC_TIMING_LOG=file`: lines are appended to that file.
2. The environment variable `MAC_TIMING` (any value): lines go to standard error (the terminal Anubus was started from).
3. **F12 > Advanced > Write the per-second timing log (MAC_TIMING) to a file**, with the file name in the field beside it (**Browse...** picks one; `timing.log` is suggested). A relative name is relative to the Anubus folder (a name given in `MAC_TIMING_LOG` instead is relative to the folder Anubus was started from). This setting takes effect at once and is saved in the configuration (`timing_log` and `timing_log_path` under `[advanced]`).

A log file is appended to, never replaced. Each run starts with a line `timing: run started, unix time N`. Anubus prints `timing: logging to <file>` when it opens one, and falls back to standard error if it cannot write it.

### Reading a line

```
timing: 1.0s frames 60 emu 412ms (max 9.8) draws 60 draw 21ms (max 0.6) loops 61 max gap 17.2ms mips 250
```

| Field | Meaning |
|---|---|
| `1.0s` | The length of this sample (about one second). |
| `frames 60` | Mac frames emulated in it. At 1x speed, 60 means the Mac kept real time. |
| `emu 412ms (max 9.8)` | Host time spent emulating, and the longest single frame (ms). |
| `draws 60 draw 21ms (max 0.6)` | Pictures presented, the time spent drawing them, and the longest one. |
| `loops 61` | Passes of the app's main loop. |
| `max gap 17.2ms` | The longest wait between two passes. A large gap means the app was held up (by the host, or a dialog). |
| `mips 250` | On the G3 and G4: the instruction rate the emulated processor was paced at, in millions per second. |

On machines with the PowerPC translator (the G3s and G4s) a second line follows, beginning `  jit:`, with counts for this second: blocks compiled, entered, instructions run in compiled blocks, instructions stepped one at a time, links between blocks, cold blocks, page protections, evictions from the code cache, and stores to code. Many evictions every second suggest the **JIT Instruction Cache** on **F12 > CPU, ROM & RAM** is too small.

Further indented lines show device counters that changed in that second, one line per group.

### Pacing the Power Macs

On the G3 and G4 at 1x speed, Anubus moves the emulated processor's instruction rate with what the host can manage: it starts at 100 million instructions a second, steps up by 50 while frames have room, and steps down when they run over, never above the processor's own clock. The status bar shows the current rate. The environment variable `MAC_MIPS=n` holds it at `n` instead (rounded down to a multiple of 50), which makes timing logs from different runs comparable.

## Reporting a problem

When something goes wrong in the Mac, a useful report includes:

1. The configuration file (from `configs/`), with personal paths removed.
2. The lines in **Console & Errors** around the time of the problem (use **Warnings/Errors** to shorten the list).
3. For slowness, a few seconds of the timing log.
4. A screenshot (**F12 > Capture & States > Save Screenshot to File...**).

See also [Troubleshooting and FAQ](Troubleshooting-and-FAQ).
