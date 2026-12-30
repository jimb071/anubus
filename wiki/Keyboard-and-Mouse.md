# Keyboard and Mouse

The Mac gets your keyboard and mouse only while the pointer is *captured* by its window. This page explains capturing and releasing, how PC keys map to Mac keys, the keys Anubus keeps for itself, mouse speed, and copying text between the host and the Mac.

## Capturing the mouse

1. Make sure the settings window (`F12`) is closed.
2. Click anywhere on the Mac's screen.
3. The host pointer disappears and the Mac's pointer follows your mouse. The window title ends with `[Captured — Middle-Click, Right Ctrl, Ctrl+Alt or Alt-Tab to release]`.

While captured, the host pointer is locked to the window (or, where the host does not allow locking, confined to it).

**Keys reach the Mac only while the mouse is captured.** Typing into an uncaptured window does nothing in the Mac.

## Releasing the mouse

Any of these gives the pointer back to the host:

| Action | Notes |
|---|---|
| Middle-click | Not on the Power Mac G4 (AGP Graphics), where the middle button is a button of the Mac's USB mouse. |
| `Right Ctrl` | |
| `Left Ctrl` + `Alt` | |
| `Alt`+`Tab`, or anything else that takes the focus away | |
| `F12` or `F8` | Release and open the settings window or the debug drawer. |

When the mouse is released, every key and button the Mac thought was held down is let go, so nothing sticks.

## Keys Anubus keeps for itself

These keys never reach the Mac, captured or not.

| Key | Action |
|---|---|
| `F5` | Quick save the machine's state. See [Save States](Save-States). |
| `F6` | Copy the Mac's clipboard text to the host clipboard. |
| `F7` | Type the host clipboard's text into the Mac. Press again to stop. |
| `F8` | Open or close the [Debug Drawer](Debug-Drawer). |
| `F9` | Quick load the last quick save. |
| `F11` | Switch between windowed and fullscreen (the last fullscreen kind used, borderless by default). |
| `F12` | Open the settings window. See [Hardware Properties Window](Hardware-Properties-Window). |

## Key mapping

Anubus maps keys by their position on a US keyboard.

| PC key | Mac key |
|---|---|
| Letters, digits, punctuation, `` ` `` | The same keys |
| `Enter` | Return |
| `Backspace` | Delete |
| `Tab`, `Space`, `Esc`, `Shift`, `Caps Lock` | The same keys |
| `Windows` / `Super` (left or right) | Command (⌘) |
| `Left Alt` | Command, when **Alt = Command** is on (the default); Option when it is off |
| `Right Alt` | Option |
| `Left Ctrl` | Control |
| `Right Ctrl` | Not sent: it releases the mouse |
| Arrow keys | Arrow keys |
| Numeric keypad (`0` to `9`, `.`, `+`, `-`, `*`, `/`, `Enter`) | The Mac's numeric keypad, with Num Lock on or off |
| `Num Lock` | Clear |

**Alt = Command** is on **F12 > Sound, Network & Input**. With it on, `Left Alt` and the `Windows` key are both Command and `Right Alt` is Option, which puts Command where it sits on a Mac keyboard. Turn it off to have `Left Alt` act as Option.

These keys are **not mapped** and do nothing in the Mac: `F1` to `F4`, `F10`, `Home`, `End`, `Page Up`, `Page Down`, `Insert`, the forward `Delete` key, and there are no Help or Power keys.

Key repeat is the Mac's own (set in its Keyboard control panel); the host's auto-repeat is ignored.

### On Windows

While the mouse is captured, Anubus keeps Windows from acting on keys meant for the Mac: `Alt` does not open the window menu, and the `Windows` key does not open the Start menu but is sent to the Mac as Command.

### Keyboards on particular models

| Models | Keyboard and mouse the Mac sees |
|---|---|
| Macintosh 128K, 512K | The original keyboard (no arrow keys, no Control, no keypad) and the original mouse. |
| Macintosh Plus | The Plus keyboard: the arrow keys and the numeric keypad work. As on the real keyboard, the keypad's `+`, `*`, `/` and `=` reach the Mac as Shift with an arrow key, which programs written for the Plus read as those signs. |
| SE, Classic, Mac II family, LC models, Quadras, Power Mac 6100, 7100, 8100, 8500, G3 (Beige) | An ADB keyboard and mouse. |
| G3 (Blue & White), G4 (PCI Graphics) | An ADB keyboard and mouse. |
| G4 (AGP Graphics) | A USB keyboard and a USB mouse with three buttons and a scroll wheel. |

On every model except the G4 (AGP Graphics) the Mac's mouse has one button: the right and middle buttons do nothing (middle-click releases capture). On the G4 (AGP Graphics) the right and middle buttons and the wheel go to the Mac; each wheel click scrolls a fixed step. Whether a given application under Mac OS uses them is up to it.

### Fast speeds

When the emulation runs faster than real time (**2x** or more, or during **Fast boot** and **Fast floppies**), a key you press is released for the Mac after three Mac frames even if you are still holding it, so the Mac does not see a long press and start repeating. Modifier keys (Shift, Command, Option, Control) stay held as long as you hold them.

## Mouse speed

The Mac's pointer moves by the raw movement of your mouse, scaled by two settings on **F12 > Sound, Network & Input**:

| Setting | Choices | Default |
|---|---|---|
| **Mouse sensitivity** | 0.25x, 0.35x, 0.5x, 0.75x, 1.0x | 0.5x |
| **Pointer speed follows the picture's scale** | on / off | off |

With **Pointer speed follows the picture's scale** on, the movement is divided by how much the picture is enlarged, so the Mac pointer keeps pace with your hand whatever the window's size. Both settings take effect at once.

The mouse is always relative: there is no "absolute" pointing mode where the Mac's pointer jumps to the host pointer.

## Copying text between the host and the Mac

**F12 > Capture & States** has the same two commands as the keys:

### From the Mac to the host (`F6`)

1. In the Mac, copy some text (⌘C).
2. Press `F6`. The text on the Mac's clipboard is put on the host's clipboard.

Anubus reads the clipboard straight from the Mac's memory, so no software is needed in the Mac. If it cannot, it says why: *The Mac's clipboard is empty*, *The Mac's clipboard holds no text*, *The Mac keeps its clipboard on disk just now, not in memory* (copy again, or switch back to the program you copied from), or *The Mac's clipboard could not be read*.

### From the host to the Mac (`F7`)

1. Copy text on the host.
2. Click in the Mac where the text should go (a document, a text field).
3. Press `F7`. Anubus types the text into the Mac as keystrokes, about 30 characters a second.
4. Press `F7` again to stop early.

Typing works in any program and any system, since it is plain keystrokes (one key every two Mac frames). It uses the US keyboard layout: characters a US keyboard cannot type without the Option key are replaced by something close or left out. Up to 10,000 characters are typed in one go. Only text is carried, not pictures or styles.
