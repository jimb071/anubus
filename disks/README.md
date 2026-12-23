# Disk images (`disks/`)

Put your floppy, hard disk and CD images here: `.dsk`, `.img`, `.hda`, `.hfv`, `.iso`, `.toast` and the other formats the app reads. None is included, and git ignores everything in this folder except this file.

Profiles name their disks by paths relative to the repository root, such as `disks/System_7.0.1.hda`. A boot writes to its hard disk image, so keep a copy of any image you care about.

## Disks the tests use

The tests that boot real system software look for their images here, under the paths they name (`disks/System_6.0.8.dsk`, `disks/System_7.0.1.hda`, `disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso`, ...). A test whose files are missing prints `skipped: missing <file>` and passes without checking anything. They run in release builds only: `cargo test --release`.

A collection kept elsewhere can stand in for `roms/` and `disks/`: set `ANUBUS_FIXTURES_DIR` to its folder. A test file at `disks/<rest>` or `roms/<rest>` that is not in the repository is then read from `$ANUBUS_FIXTURES_DIR/<rest>`. For example, with

```
ANUBUS_FIXTURES_DIR=/path/to/collection cargo test --release -p ppc-g4 --test mac_os
```

`disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso` is read from `/path/to/collection/Macintosh/System Software/macos-922-uni/macos-922-uni.iso`.
