# Reporting Problems

How to report something that goes wrong in Anubus or ask for something new, what to put in a report so that it can be acted on, what must never be attached, and where to start if you want to help with the code or with these pages.

## Before you report

1. **Look at [Troubleshooting and FAQ](Troubleshooting-and-FAQ).** It covers the problems people meet most often: ROMs that are not found, the flashing "?" disk, a black window, no sound, slowness, states that will not load.
2. **Use a release build.** A debug build is far too slow to run a Mac, and reports about speed from one say nothing. Start Anubus with `cargo run --release -p mac-desktop`.
3. **Be up to date.** Run `git pull`, build again, and see whether the problem is still there (see [Installation and Building](Installation-and-Building#updating)).
4. **Check what the page for the feature says.** Where this wiki says something is "not yet tested", a report of what happens is welcome, whether it worked or not.

Two quick trials often narrow a problem down, and their results are worth putting in the report:

- On a Power Mac, start with the environment variable `PPC_NOJIT` set, to see whether the problem is still there without the JIT.
- For a problem with the picture, start with `--renderer software`, to rule out the GPU path.

Both are described on [Command Line](Command-Line).

## What to include

| What | Where to find it |
|---|---|
| The model and its configuration | The configuration's `.toml` file from `configs/` (see [Files and Folders](Files-and-Folders)), with private paths removed. |
| The host | The operating system and its version, the processor, and the GPU. Anubus prints the renderer and the adapter it uses when it starts (`renderer: GPU, ...` or `renderer: software ...`). |
| The system software | The System or Mac OS version the Mac was running, and the program involved with its version. |
| What you did and what happened | The steps, in order, from the start of the Mac; what you expected; what you saw instead. Say whether it happens every time. |
| A screenshot | **F12 > Capture & States > Save Screenshot to File...** saves the Mac's screen as a PNG in `captures/` (see [Display and Video](Display-and-Video#screenshots)). |
| The Console & Errors text | Press `F8` and copy down the lines around the time of the problem; **Warnings/Errors** shortens the list (see [Debug Drawer](Debug-Drawer#console--errors)). |
| The timing log, when speed is the subject | A few seconds of it from while the problem shows (see [Debug Drawer](Debug-Drawer#the-timing-log)). |

Notes:

- The app's screenshot holds only the Mac's screen, without the settings window or the debug drawer. To show those, take a picture of the whole window with your system's own screenshot tool.
- Any message Anubus itself showed (a dialog, the line at the top of the window, text in the terminal it was started from) helps: copy its words exactly.
- For the timing log, turn it on with **F12 > Advanced > Write the per-second timing log (MAC_TIMING) to a file**, or start Anubus with `MAC_TIMING_LOG=file`. On a G3 or G4, `MAC_MIPS=n` holds the emulated processor's rate steady, which makes logs from two runs comparable.
- If the emulation stopped (*Emulation stopped: ...*), include the whole message and what the debug drawer shows.
- A configuration file is plain text. Before posting it, look for paths that hold your user name or the names of private folders (disk images, ROMs, shared host folders) and shorten them.

## What never to attach

**Do not attach or link to Apple's ROMs, system software or disk images.** The project contains none of them and cannot accept them, in a report or anywhere else. That includes:

- ROM files, expansion ROM files and boot ROMs built from firmware updaters;
- disk and CD images with system software or commercial programs on them;
- save states (`.state` files): a state holds the Mac's memory and the contents of its flat hard disks, so it carries the same software.

Describe them instead: a ROM by the checksum **F12 > CPU, ROM & RAM** shows for it, a disk by what is installed on it and how it was made.

## Where to report

Open an issue in the project's issue tracker: <https://github.com/jimb071/anubus/issues>

Search the open issues first; if yours is there, add what you saw to it. One problem per issue is easiest to follow. Requests for a feature, a machine or a card go in the same place: say what you want to run and what is missing for it.

## Helping out

- **Code.** The repository's [CONTRIBUTING.md](https://github.com/jimb071/anubus/blob/main/CONTRIBUTING.md) is the map: what each crate does, how to build and test, and the rules every change follows (formatting, no compiler or Clippy warnings, the tests that must keep passing, and never committing ROMs, system software or disk images).
- **These pages.** The wiki's source is the `wiki/` folder of the repository, one Markdown file per page. The wiki you are reading is a published copy of it and is never edited directly: make corrections in `wiki/`, as a change to the repository, not in the GitHub wiki editor. A change to the app that alters what a user sees updates the matching page with it.
- **Developer notes.** The hardware findings behind each machine (memory maps, register behaviour, what each bring-up problem turned out to be, and what was not verified) are in the repository's [`docs/`](https://github.com/jimb071/anubus/tree/main/docs) folder, one file per machine or subsystem.
- **Testing.** Trying software on a machine and reporting what happens is a real help, above all where a page says "not yet tested".
