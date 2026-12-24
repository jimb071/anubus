# Display and Video

How the Mac's screen is drawn on yours: the resolution and colour depth the Mac sees, the monitor it thinks is attached, how the picture is scaled into the window, fullscreen, a second screen for display cards, and saving screenshots and videos. Everything here is on **F12 > Display** unless noted.

## Two kinds of setting

The Display page mixes settings for the *Mac's* video hardware with settings for *your* window:

| Kind | Examples | When it applies |
|---|---|---|
| The Mac's video | Resolution, colour depth, monitor, video RAM | At the next cold reboot |
| The host window | Window mode, scale, Sharp, Nearest, status bar | At once |

## The Mac's resolution and monitor

What you can choose depends on the model. The page starts with a short description of the model's video.

| Models | Built-in video and what the page offers |
|---|---|
| 128K, 512K, Plus, SE, SE FDHD, Classic, Classic II, SE/30 | A fixed 512 x 342 black-and-white screen. |
| IIx, IIcx | No built-in video: the screen is the Anubus Virtual Display card in a NuBus slot. |
| IIci, IIsi | 640 x 480 on-board video; the depth is set in the Mac's Monitors control panel. |
| Quadra 700, 900, 950 | 640 x 480 on-board DAFB video, 1 to 24-bit colour. |
| Quadra 610, 650, 800, Centris 610, 650 | 640 x 480 on-board DAFB II video with 1 MB, 1 to 16-bit colour. |
| LC II | **Monitor**: the 12-inch RGB (512 x 384) or the 13-inch RGB (640 x 480). |
| LC III | **Monitor**: the 12-inch RGB (512 x 384), the 13-inch RGB (640 x 480), the 15-inch Portrait (640 x 870, black and white) or the 16-inch RGB (832 x 624). |
| LC 580 | The built-in 14-inch display, 640 x 480, up to thousands of colours. No video card slot. |
| Power Mac 6100, 7100, 8100 | On-board video on a 13-inch display, 640 x 480. Video cards are not emulated. |
| Power Mac 8500 | **Monitor**: 12-inch (512 x 384), 13-inch (640 x 480) or 17-inch (832 x 624); **Video RAM**: 2 or 4 MB. |
| Power Mac G3 (Beige) | A DDC monitor that reports modes up to 1600 x 1200; **Resolution**; **Colour depth** 8, 16 or 24 bits; **Video RAM** 2, 4 or 6 MB. |
| G3 (Blue & White), G4 (PCI Graphics) | No video on the board: the display card in a PCI slot (a Rage 128 as shipped). The Mac's Monitors control panel offers the monitor's modes. |
| G4 (AGP Graphics) | The Rage 128 starts at 800 x 600; the Monitors control panel offers 640 x 480 to 1280 x 1024. |

The LC II and LC III recognise the chosen monitor by its sense lines at the next start, as the real machines did.

On every model except the G3s, G4s, LC II, LC III, LC 580 and 8500, the page also has **Resolution (colour models)** and **Colour depth**. These set the monitor attached to a colour video card in a NuBus slot (see [Expansion Cards](Expansion-Cards)), and apply at the next start. The sizes are 512 x 342, 512 x 384, 640 x 480, 800 x 600, 832 x 624, 1024 x 768, 1152 x 870, 1280 x 720, 1280 x 1024, 1600 x 1200, 1920 x 1080, 1920 x 1200, 2560 x 1080, 2560 x 1440, 3440 x 1440, 3840 x 1080, 3840 x 1440, 3840 x 1600 and 5120 x 1440; depths 1, 2, 4, 8, 16 and 24 bits. The Mac picks the depth it uses in its Monitors control panel: millions of colours up to 3440 pixels wide, thousands up to 4096, 256 colours beyond (System 7 does not start in direct colour on wider screens).

The checkbox **2D acceleration on the video card** lets the card draw QuickDraw rectangle fills itself; off, the Mac's own QuickDraw does all the drawing. It is shown only on the Quadras (the 700, 900 and 950, and the Centris 610 and 650 and Quadra 610, 650 and 800) and applies only with a video card in a NuBus slot.

In the Mac, choose the mode as on a real Mac, in the Monitors control panel.

## The window

### Window mode

Three buttons, which act at once:

| Mode | What it is |
|---|---|
| **Windowed** | An ordinary window you can move and resize. |
| **Borderless Fullscreen** | A window covering the whole monitor, at the monitor's own resolution. |
| **Exclusive Fullscreen** | Takes over the monitor in its native mode. |

`F11` switches between windowed and fullscreen. From windowed it goes to the last fullscreen mode used (Borderless the first time).

### Scale

How the Mac's picture is fitted into the window.

| Scale | What it does |
|---|---|
| **Fit (Keep Aspect Ratio)** | The default. The window keeps its size; the picture is enlarged or shrunk to fit it, with black bars to keep its shape. |
| **Integer Scale** | The largest whole-number multiple (1x, 2x, 3x...) that fits the window, centred. Every Mac pixel is the same size. |
| **Stretch to Fill** | Fills the whole window, ignoring the shape. |
| **1:1 Native (Resize Window)** | One Mac pixel per screen pixel. The window is resized to the Mac's screen, and again whenever the Mac changes mode. |
| **2x (Resize Window)** | As 1:1, but each Mac pixel is 2 x 2. |
| **Desktop (CRT)** | Behaves like a monitor of fixed size: the window is sized for one resolution, and every mode the Mac uses is stretched into it. |

The two **Resize Window** scales never resize a maximized window.

**Desktop (CRT)** adds a **CRT size** list:

- **The Mac OS desktop (detected)**: the size the Finder's desktop uses. Anubus waits until the Finder's menu bar has been on the screen for three seconds, then takes the screen's size, and remembers it for the model so the next start opens at that size straight away.
- A fixed size: 640 x 480, 800 x 600, 832 x 624, 1024 x 768, 1152 x 870 or 1280 x 1024.

On the G3 and G4, a fixed CRT size is also the monitor the Mac's video card reads (its EDID), so the Mac offers that monitor's modes. That part is seen after the next restart of the Mac.

### Smoothing

When the picture is enlarged by a fraction (Fit, Stretch or Desktop in a window of any size), it has to be filtered. Two checkboxes choose how:

| Setting | Result |
|---|---|
| Neither (default) | Smooth (bilinear) scaling. Soft, a little blurry at small enlargements. |
| **Sharp: crisp pixels at any size** | Each Mac pixel is drawn as a flat block; only the screen pixels on the edge between two Mac pixels are blended. Text stays crisp and strokes stay even. |
| **Nearest: no smoothing at any size** | No blending at all. Every edge is hard, but some Mac pixels come out one screen pixel wider than others. Nearest wins over Sharp if both are on. |

Integer, 1:1 and 2x scaling need no filtering and look the same with any of these.

Under the scale settings a line describes what you see now, for example: *The Mac's 640x480 is drawn ... of the ... window; pointer over Mac pixel (x, y).*

### Status bar

**Show status bar** turns the strip under the picture on or off. Its segments are explained on [Hardware Properties Window](Hardware-Properties-Window#the-status-bar). In fullscreen it is hidden while the mouse is captured.

## The renderer

Anubus draws with the GPU when it can (through Vulkan or Metal), and falls back to a software renderer otherwise. Both give the same picture; the software one uses more of the host processor at large sizes.

You can choose with the command-line option `--renderer auto|gpu|software`, or the environment variable `MAC_RENDERER` with the same values. Anything other than `software` tries the GPU first. Anubus prints which one it uses when it starts, for example:

```
renderer: GPU, <your graphics adapter>
renderer: software (GPU unavailable: ...)
```

See [Command Line](Command-Line).

When a machine starts, Anubus draws about a third of a second of frames before the Mac starts running, so the window is ready when the start-up chime plays.

## A second screen

On a Power Mac that has its own screen, a display card in a PCI slot (a PCI Rage 128, a Voodoo4 or Voodoo5, or the Anubus Virtual Display) opens a second window, titled with the main title followed by ` - second screen`. The Mac OS treats it as a second monitor, placed beside the main one; arrange them in its Monitors control panel.

- The second window takes no input. Keyboard and mouse stay with the main window; move the Mac's pointer past the edge of the main screen to reach the second one, as on a real Mac.
- Clicking the second window gives the focus back to the main window, and so releases a captured mouse.
- The picture is placed in the window as the main window's scale places its own (Fit, Integer Scale, Stretch), without smoothing.
- The window is black while the card has no mode set.

To use a card as the *only* screen instead, turn off the on-board video on **F12 > Expansion Slots**. See [Expansion Cards](Expansion-Cards).

## Screenshots

1. Open **F12 > Capture & States**.
2. Press **Save Screenshot to File...**.
3. Choose a name. The dialog starts in the `captures/` folder with a name like `<model>-YYYYMMDD-HHMMSS.png`.

The PNG is the Mac's screen at its own size (a 640 x 480 Mac gives a 640 x 480 picture), without the status bar or the settings window, whatever the scale of the window.

## Recording video

1. Open **F12 > Capture & States**.
2. Press **Record Video to File...** and choose a name (an `.mp4`, in `captures/` by default).
3. Use the Mac. The window title shows `[REC]` and the page shows the time recorded.
4. Press **Stop Recording**. Quitting Anubus also finishes the file.

**Open Captures Folder** opens `captures/` on the host.

Details:

- The video is H.264 in an MP4, 30 frames per second, timed by the Mac's clock, so a recording made at 2x speed plays back at real speed.
- **With ffmpeg** on the host's `PATH` (or named by the environment variable `MAC_FFMPEG`), the video is encoded by ffmpeg and the Mac's sound is added. **Without ffmpeg**, the encoder built into Anubus is used, and the video has no sound. The page tells you which: *ffmpeg found: H.264 video with the Mac's sound* or *ffmpeg not found: built-in H.264 encoder, no sound*. The ffmpeg path has not yet been tested.
- The size is fixed when recording starts. If the Mac changes its resolution while recording, later frames are scaled to fit, on black.
- Encoding runs on its own thread. If it falls behind, a frame is left out and the one before it shown longer, so the length stays right; **Stop Recording** reports how many were left out.

### Capturing without the window

For scripts, two environment variables capture without dialogs: `MAC_RECORD=file.mp4` records from the first frame, and `MAC_SCREENSHOT=file.png` saves the picture. Both stop after `MAC_CAPTURE_FRAMES` Mac frames have run (600 by default, ten seconds).
