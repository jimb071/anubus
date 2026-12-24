# Sound

Anubus plays the Mac's sound through your computer's default audio output: the start-up chime, alert sounds, games and audio CD tracks. This page covers what each machine's sound hardware is, when sound plays, the start-up options that affect the chime, CD audio, and what to do when sound crackles or is missing.

## Quick facts

- Sound goes to the host's **default output device**. If there is none, Anubus runs silently.
- Sound plays **only at 1x speed** (**F12 > CPU, ROM & RAM > Emulation Speed > 1x Real-Time**). At 2x, 4x, 8x or Unthrottled, and during a fast-boot start, the Mac is silent.
- There is no volume or mute control in Anubus. Set the volume inside the Mac (the Sound control panel) or on the host.
- Sound input (a microphone) is not provided: the Mac hears silence.

## Sound by machine

| Machines | Sound hardware emulated | Output |
|---|---|---|
| 128K, 512K, Plus, SE, SE FDHD, Classic | The compact Macs' sound buffer (PWM) | 22,254 Hz mono |
| SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III | Apple Sound Chip (ASC) | 22,254 Hz mono |
| Quadra 700, 900, 950, 610, 650, 800, Centris 610, 650, LC 580 | The enhanced ASC (EASC) | 22,254 Hz mono |
| Power Mac 6100, 7100, 8100 | AWACS codec behind AMIC | 44,100 Hz stereo |
| Power Mac 8500 | AWACS codec | 44,100 Hz stereo |
| G3 (Beige) | Screamer | 44,100 Hz stereo |
| G3 (Blue & White), G4 (PCI Graphics) | Burgundy | 44,100 Hz stereo |
| G4 (AGP Graphics) | Screamer | 44,100 Hz stereo |

The output is resampled to your device's rate.

On the 6100, 7100, 8100 and 8500 the start-up chime and the Finder's alert sounds play. How much of the Mac OS's sound has been tried varies by machine; the machine pages under [Supported Machines](Supported-Machines) say what has been heard.

## The start-up chime, Fast boot and Skip chime

Two settings on **F12 > Sound, Network & Input** speed up the start of the compact Macs and the Mac II family (SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III):

| Setting | What it does | Default |
|---|---|---|
| **Fast boot** | The chime plays at normal speed (the first 100 frames), then the Mac runs flat out, silent, until it first reads its start-up disk or shows the flashing disk icon, then drops back to normal speed. It never runs flat out for more than 5,400 frames (90 seconds of Mac time). | On |
| **Skip chime** | Runs flat out from the very first frame, so the chime is skipped (not heard) as well. | Off |

On the Quadras, the LC 580 and every Power Mac they would have no effect, so the page does not show them there: those Macs start at normal speed. **Skip chime** can be ticked only while **Fast boot** is on. Both take effect at the next start.

### The Quadra and LC 580 chime

The Quadras' ROM plays its start-up chime in a compressed format built into the sound chip, which has not been worked out. So the chime is silent on these machines, unless you supply a recording: put a 16-bit PCM `.wav` file of a Quadra's chime at `sounds/quadra_chime.wav` in the Anubus folder, and the Quadra models play it in place of the ROM's chime. None is included. The LC 580's chime is silent, and does not use that file.

## Audio CDs

A CD image with audio tracks, described by a `.cue` sheet, plays its audio tracks through the Mac's sound on every machine, mixed with the Mac's own sound. The volume follows the Mac's CD volume setting. Mount the `.cue` file as the CD. See [CD-ROMs and Floppies](CD-ROMs-and-Floppies).

## Sound in video recordings

A video recorded with ffmpeg available includes the Mac's sound; with the built-in encoder it has none. See [Display and Video](Display-and-Video#recording-video).

## How playback stays smooth

The Mac makes sound one video frame at a time, but the sound card takes it at its own clock. Anubus keeps a small queue between the two:

- Playback starts once 50 ms of sound is queued.
- The playback rate is nudged by at most 0.3 % (about a twentieth of a semitone) to keep the queue near that level, so the two clocks drifting apart never empties or overflows it.
- If the emulator runs ahead, the extra is read up to 1.5 % faster; anything beyond that is skipped in one piece and blended over a few milliseconds, so there is no click.
- If the queue runs dry soon after playback starts (for example when a game is short of host processor time), 25 ms more is kept in reserve each time, up to 125 ms. After 30 seconds without running dry, a step is given back.
- At most about 150 ms is queued, so latency never builds up.

When the queue runs dry, the [Debug Drawer](Debug-Drawer) logs it (at most once a second) under *Video/Audio*.

## Troubleshooting

| Problem | Try |
|---|---|
| No sound at all | Check **Emulation Speed** is **1x Real-Time**. Check the host has a default output device and it is not muted. Check the volume in the Mac's Sound control panel. |
| No chime on a compact Mac or Mac II | **Skip chime** is on. Turn it off. |
| Crackles or gaps | The host cannot keep up at real time. Close other programs; on the Power Macs, see the JIT cache setting on **F12 > CPU, ROM & RAM**. Open the Debug Drawer to see whether underruns are reported. |
| Sound in the Mac but not in a recording | ffmpeg was not found; install it or set `MAC_FFMPEG` to its path. |

## The "Sound output" checkbox

**F12 > Sound, Network & Input** has a checkbox **Sound output**, saved as `enabled` under `[audio]` in the configuration. Turn it off to hear nothing from this Mac: the change is taken at once, without a restart. The Mac itself goes on playing (its own volume and alert sounds are unchanged), and a video recording still has its sound.
