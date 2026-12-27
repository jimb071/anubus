# Save States

A save state freezes the whole running Mac (processor, memory, every device, and the contents of its ordinary hard disks) in one file, so you can come back to exactly that moment later. Every machine Anubus emulates can save and load states. This page explains quick states, named states, what a state holds and does not hold, and why a state may refuse to load.

## Quick save and quick load

The fastest way: one key to save, one to load.

1. Press `F5`. The state is written to `states/quick-<configuration name>.state` (with any `/`, `:` or other character Windows does not allow replaced by `-`) and a message at the top of the window says *State saved: quick-... (N KB)*.
2. Carry on using the Mac.
3. Press `F9` to go back to the moment of the `F5`.

Each configuration has one quick slot; a new `F5` replaces it. `F9` before any `F5` says *No quick save yet (press F5)*.

`F5` and `F9` work whether the mouse is captured or not, so they work in a game that has the mouse. They never reach the Mac. The same two commands are on **F12 > Capture & States** as **Quick Save (F5)** and **Quick Load (F9)**.

## Named states

To keep several states:

1. Open **F12 > Capture & States**.
2. Press **Save State...**. The dialog opens in the `states/` folder with a name made of the configuration's name and the time, such as `Macintosh IIci 2001-03-24 18.05.32.state`. Characters Windows does not allow in file names (such as the `/` in "8500/120") are replaced with `-`, so the suggested name always saves. Change it if you like and save.
3. Later, press **Load State...** and pick a `.state` file.

States can live anywhere; `states/` (in the Anubus folder) is only the default.

## What happens when a state is loaded

1. Anything the Mac has written so far is saved to the disk image files first.
2. The machine is replaced by the one in the state.
3. The Mac's clock is brought forward to the host's current time.
4. If the mouse was captured, it stays captured; keys held before the load are forgotten.
5. A message says *State loaded (its disks are not written back to the image files)*.

That last point matters: **after loading a state, the Mac's hard disks are the copies inside the state, and they are no longer written back to your disk image files.** Whatever you do in the Mac after a load is lost when you quit, unless you save another state. To work on your real disks again, cold reboot (**F12 > Reboot**). This protects your image files from being overwritten with a disk from another session.

## What a state holds

| Held in the state | Not held in the state |
|---|---|
| The processor, RAM, ROM checksum, every device | The ROM itself (the same ROM must be present) |
| The contents of ordinary (flat) hard disk images | Sparse disk images |
| | CD images (discs stay in their drives) |
| | Host-side settings: window, scale, mouse, printers |

A state of a machine with large disks or a lot of RAM can be big, since it carries them.

Since 2026-12-26 the states of the Power Macintosh 6100, 7100 and 8100 hold their hard disks too; states of these three made before that no longer load: the message says they are from another version, and the running Mac goes on as it was.

### Sparse disks

A sparse disk image (see [Disk Images and Drives](Disk-Images-and-Drives)) is not copied into the state. It stays the running machine's disk, and goes on being written in place after a load. So a state loaded after the Mac has written to a sparse disk runs on the disk *as it is now*, not as it was when the state was saved. On a busy system disk this can confuse the file system. One trial under Mac OS X 10.2 on the G4 left the volume consistent, but that is not a guarantee: for states you rely on, use a flat disk image, or save the state with nothing writing to the disk.

## When a state will not load

Loading fails with a dialog *Cannot load the state: ...*, followed by the reason:

| Reason given | What it means |
|---|---|
| *this state was saved by another version of the emulator (state format X, this version reads format Y)...* | The layout of states changed between versions of Anubus. Old states cannot be converted: start the Mac from its disks instead. |
| *this is a saved state of a ...; the running machine is a ...* | The state is of another model, or of a close relative with the same ROM (a 6100, 7100 and 8100; an SE/30, IIx and IIcx; a Quadra 700 and 900). Start a configuration of the state's model first, then load. |
| *not a save state of this emulator* | The file is not an Anubus state. |
| *the state was saved with a different ROM* | Use the same ROM file the state was saved with. |
| *damaged state: ...* | The file is truncated or corrupted. |

Other messages:

| Message | What it means |
|---|---|
| *The machine has stopped; nothing to save* | Emulation stopped after a fault; there is nothing worth saving. |
| *The host folder is still being packed* | A shared host folder is still being turned into a disk; wait for it to finish. |

**States are tied to a version of Anubus.** Do not use them as backups across upgrades: keep your work on disk images, and use states for short-term "save points".

## Tips

- Load a state into a configuration of the same model, with the same ROM. The rest of the configuration (disk paths, display options) does not need to match, since the state carries its own disks.
- The monitor chosen with the Desktop (CRT) scale on a G3 or G4 is not part of the state; the running machine keeps the one it has.
- The `states/` folder is ignored by git, so states never end up in a commit.
