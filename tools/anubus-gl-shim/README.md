# anubus-gl-shim

Mac OS X 10.2 (Jaguar) software for a guest that has the Anubus Virtual Display (`anubus-gfx`, card version 2 or later) in a PCI slot. It moves a game's texture conversions out of the emulated PowerPC and onto the host.

**Status: unbuilt and unverified.** These sources were written in the emulator's repository on a host without Apple's tools. They have not been compiled with Jaguar's gcc 3.1, loaded, or run under a game.

What is verified is the host side:
- the card's ring;
- its `TEX_IMAGE_2D` and `TEX_SUB_IMAGE_2D` commands, which read big-endian guest pixels by OpenGL's unpack rules;
- the layouts the commands write.

The host side is covered by the `mac-devices` tests in `crates/mac-devices/src/anubus_gfx/ring/tests.rs`. A bare-metal PowerPC guest has also driven the ring on the Sawtooth G4, the Blue and White G3 and the Power Mac G4 (PCI Graphics) (`crates/ppc-g4/tests/anubus.rs`, `crates/ppc-g3/tests/blue_white.rs`). This directory is outside the Cargo workspace.

## What is here

| File | |
|---|---|
| `AnubusGfx.kext/AnubusGfxShared.h` | What the kext and the dylib agree on: the card's IDs and registers, the ring's commands and formats, the shared buffer's layout, the user client's methods. |
| `AnubusGfx.kext/AnubusGfxService.{h,cpp}` | The kext's service. See [The kext](#the-kext). |
| `AnubusGfx.kext/AnubusGfxUserClient.{h,cpp}` | The kext's user client. See [The kext](#the-kext). |
| `AnubusGfx.kext/kmod_info.c` | The kext's `kmod_info`, as Project Builder's template makes it. |
| `AnubusGfx.kext/Contents/Info.plist` | The personality: `IOPCIMatch` `0x4758414e`, the match category `AnubusGfxRing`, the user client class. |
| `shim.c` | `libanubus_gl.dylib`. See [The dylib](#the-dylib). |
| `Makefile` | Builds both. `sudo make install-kext` installs the kext and loads it. |

### The kext

`AnubusGfxService` matches the card's `IOPCIDevice` in a match category of its own. The display driver (`IONDRVFramebuffer`, running the card's NDRV) therefore keeps the screen.

When it starts, the service:
1. maps BAR 1;
2. checks `ID`, `VERSION` and the `CAPS` ring bit;
3. allocates a 4 MB physically contiguous buffer;
4. points `RING_BASE` and `RING_SIZE` at its first 64 KB.

`AnubusGfxUserClient` lets one task at a time own the ring. `IOConnectMapMemory` type 0 maps the registers (uncached) and type 1 maps the shared buffer. It has two methods:
- `GetInfo` gives the buffer's physical address, its size and the card's version.
- `ResetRing` sets up and empties the ring again.

### The dylib

`shim.c` is a `DYLD_INSERT_LIBRARIES` interposer. It defines these functions, and the game's calls bind to them through the flat namespace:
- `glTexImage2D`, `glTexSubImage2D`, `glCompressedTexImage2DARB`;
- `glBindTexture`, `glDeleteTextures`, `glActiveTexture[ARB]`;
- `glPixelStore[if]`, `glPush/PopClientAttrib`.

It tracks the bound texture, each texture's internal format and the unpack state. It finds the real functions in `libGL.dylib` with `NSAddImage` and `NSLookupSymbolInImage`, because 10.2 has no `dlsym`.

## How an upload goes

For a 2D or rectangle texture whose pixels are one of the formats below, the shim:
1. copies the rows the call reads, as they lie in the game's memory, into the shared buffer;
2. writes one texture command into the ring;
3. writes `RING_HEAD` (0) and then `RING_TAIL` (the doorbell);
4. checks `RING_STATUS`.

The card converts the rows on the host, by OpenGL's unpack rules (row length, alignment, skip pixels), into another part of the shared buffer. The shim then calls the real function with those rows and tight unpack state, in the packed format of the texture's layout. Apple's libGLImage then has a copy to do instead of a conversion.

| The game's pixels | Card source |
|---|---|
| `GL_RGBA`, `GL_UNSIGNED_BYTE` (or `GL_UNSIGNED_INT_8_8_8_8`) | RGBA8 |
| `GL_BGRA`, `GL_UNSIGNED_BYTE` | BGRA8 |
| `GL_BGRA`, `GL_UNSIGNED_INT_8_8_8_8_REV` | ARGB8 |
| `GL_RGB`, `GL_UNSIGNED_BYTE` | RGB8 |
| `GL_LUMINANCE` / `GL_LUMINANCE_ALPHA`, `GL_UNSIGNED_BYTE` | L8 / LA8 |

| Texture's internal format | Layout written | Given to OpenGL as |
|---|---|---|
| `GL_RGBA4`; unsized `GL_RGBA`/4 | ARGB4444 | `GL_BGRA`, `GL_UNSIGNED_SHORT_4_4_4_4_REV` |
| `GL_RGB5_A1` | ARGB1555 | `GL_BGRA`, `GL_UNSIGNED_SHORT_1_5_5_5_REV` |
| `GL_RGB5`; unsized `GL_RGB`/3 | RGB565 | `GL_RGB`, `GL_UNSIGNED_SHORT_5_6_5` |
| `GL_RGBA8`, `GL_RGB8`; unsized with `ANUBUS_GL_DEPTH=32` | ARGB8888 | `GL_BGRA`, `GL_UNSIGNED_INT_8_8_8_8_REV` |

Unsized formats get the 16-bit layouts because the Radeon 7500's driver keeps 32-bit textures as ARGB4444 at its default texture depth (docs/ppc-g4.md). Set `ANUBUS_GL_DEPTH=32` when a game asks for full-depth textures.

A texture too big for the buffer's 2 MB of source and 1.9 MB of target space is made empty and filled in steps of rows.

These go to OpenGL unchanged:
- uploads under `ANUBUS_GL_MIN` texels (default 256);
- `GL_UNPACK_SWAP_BYTES`;
- Apple's client storage;
- borders;
- other formats and types;
- sub-images of a texture whose internal format the shim did not see;
- compressed textures (forwarded as they are).

If the card ever reports an error, the shim says so on standard error and passes every later call through.

The ring's command layout is in `crates/mac-devices/src/anubus_gfx/ring.rs` and docs/anubus-display.md.

## Building on Jaguar

You need Mac OS X 10.2 with the December 2002 Developer Tools (gcc 3.1), in the guest or on a real PowerPC Mac:

```sh
make               # libanubus_gl.dylib and build/AnubusGfx.kext
sudo make install-kext
```

`install-kext` does the following:
1. copies `build/AnubusGfx.kext` (only `Info.plist` and the binary) to `/System/Library/Extensions`;
2. runs `chown -R root:wheel` and `chmod -R go-w` on it;
3. updates the cache with `kextcache -e`;
4. loads it with `kextload -v`.

`IOLog` writes the card's version and the ring's address to `/var/log/system.log`.

The dylib's install name is `@executable_path/libanubus_gl.dylib`. Copy it next to the game's executable, inside its bundle's `Contents/MacOS/`, or give a full path below.

## Running a game with it

```sh
cd "/Applications/Warcraft III/Warcraft III.app/Contents/MacOS"
DYLD_INSERT_LIBRARIES=./libanubus_gl.dylib DYLD_FORCE_FLAT_NAMESPACE=1 \
    ANUBUS_GL_LOG=1 "./Warcraft III"
```

The settings, as environment variables:
- `ANUBUS_GL_LOG=1` prints, at exit, how many uploads the card converted and how many went to OpenGL.
- `ANUBUS_GL_OFF=1` turns the shim off without taking it out.
- `ANUBUS_GL_DEPTH=32` keeps unsized textures as ARGB8888.
- `ANUBUS_GL_MIN=n` sets the smallest upload the card takes.

`DYLD_FORCE_FLAT_NAMESPACE` is needed on 10.2: without it, the game's two-level namespace binds its OpenGL calls straight to `OpenGL.framework`. It can upset applications that define symbols of their own with the same names as a library's; if a game fails to start with it, that is the likely cause.

Only one task can own the ring. A second game started with the shim prints "the card's ring is in use" and leaves its textures to OpenGL.

## Unloading

```sh
sudo kextunload -b org.anubus.AnubusGfx     # or: sudo make unload-kext
sudo rm -rf /System/Library/Extensions/AnubusGfx.kext && sudo kextcache -e
```

Quit any game using the shim first: the user client holds the service, and `kextunload` fails while it is open.

## Not verified

None of the following has been tried:
- that gcc 3.1 compiles these sources, and that the `KMOD_EXPLICIT_DECL` and `-lkmodc++` link gives a loadable kext;
- that `IOMatchCategory` keeps `IONDRVFramebuffer` on the card;
- that `IOConnectMapMemory` gives the registers uncached;
- that Apple's OpenGL copies rather than converts when it is handed the texture's own packed layout;
- that flat-namespace interposition catches a given game's calls.
