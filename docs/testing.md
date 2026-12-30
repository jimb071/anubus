# Tests and their fixtures

What `cargo test` checks on a fresh clone, what needs Apple's ROMs and
system software, and how those tests find their files and are run.

## Status

- A fresh clone has no ROMs, disks or CD images (the repository cannot
  ship Apple's files; `.gitignore` keeps `roms/`, `disks/` and the image
  extensions out). On it, `cargo test --workspace` passes in a debug build
  (1,875 tests on 2026-12-27, 0 failures) and with `--release` / `--profile fast`. Every
  test that needs a missing file passes without checking anything and prints
  one `skipped: missing <file>` line on standard error.
- With the files present, `sh scripts/fixture-tests.sh` runs the whole
  workspace in a release build with every file required: a missing one
  fails its test instead of skipping. It first checks the disk images the
  app also boots against `scripts/fixture-hashes.sha256` and stops, before
  building, when one has changed ([Golden copies](#golden-copies-of-the-images-the-app-boots)).

## How a test finds and gates its files

Everything goes through `mac_core::fixtures` (`crates/mac-core/src/fixtures.rs`):

| Call | Use |
|---|---|
| `read(path)`, `read_any(&[paths])`, `exists(path)` | Read or check a file a test needs; a missing one is reported with `missing`. |
| `locate(path)` | Where the file is: for a path under `disks/`, its golden copy when there is one (the rest of the path under `disks/golden/`, then under `$ANUBUS_FIXTURES_DIR/golden/`); else `path` itself, else (with `ANUBUS_FIXTURES_DIR` set) the part after its last `roms/` or `disks/` folder under that directory. |
| `copy(from, to)` | `std::fs::copy` of the file `locate` finds, leaving the copy writable: a golden copy is read-only, and `std::fs::copy` keeps that. |
| `missing(path)`, `skip(reason)` | Report a skip, once per test program per reason. A reason that starts with `missing ` is a missing file. |
| `required()` | `ANUBUS_REQUIRE_FIXTURES` is set (not `0`): missing files fail. |
| `ScratchDir::new(tag)` | A temporary folder removed when dropped, also when the test fails. |
| `ANUBUS_FIXTURES_LOG` | Names a file; every `roms/` or `disks/` path a test asks for is appended to it, with `found` or `missing` (`scripts/fixture-list.sh`). |

Rules for a test that needs a ROM or an image:

- Name the file as `roms/...` or `disks/...` under the repository and get it
  through `read`, `exists` or `locate`. Use the path `locate` returns for
  every later open, copy or boot, not the original path: a test that checks
  with `exists` and then copies `disks/x.hda` fails when the file is only in
  `ANUBUS_FIXTURES_DIR`.
- Report a missing file with `missing`, or with `skip` and a reason starting
  `missing `, so that strict mode catches it. Other reasons (`debug build
  (run with --release)`, `no GPU adapter`, a file that is not the expected
  version) do not start with `missing` and still skip in strict mode.
- Never write to a shared image. Boot a copy in a `ScratchDir` (made with
  `fixtures::copy`), or load the bytes into memory. A sparse image (`MCSPARSE`) is copied too, because the
  machine writes into the file.
- Boots of a real ROM skip in debug builds (`cfg!(debug_assertions)`): they
  take minutes there.

In mac-desktop, a profile's paths (`config::resolve`, the ROM a profile names
or the model's canonical one, the SCSI driver, the PCI expansion-ROM folder)
go through `fixtures::locate` under `cfg(test)`, so a test that checks a
profile's ROM or disk boots the same file. The app itself looks only in the
repository. `validate::config_blockers` (tests only) gives what blocks a
profile apart from a PCI card's expansion ROM that is missing from the
checkout. The stock Blue and White G3 and Power Mac G4 (PCI Graphics)
profiles hold a Rage 128 card that needs one, and they are valid profiles
without it.

## Running

```
cargo test --workspace                                # no files needed; fixture tests skip
sh scripts/fixture-tests.sh                           # release build, every file required
sh scripts/fixture-tests.sh -p mac-classic --test boot_quadra800
PROFILE=fast sh scripts/fixture-tests.sh -p ppc-g4    # without link-time optimisation
ANUBUS_REQUIRE_FIXTURES=0 sh scripts/fixture-tests.sh # missing files skip
sh scripts/fixture-tests.sh --check                   # only check the disk images' hashes
```

The script also turns off the Vulkan loader's implicit layers
(`VK_LOADER_LAYERS_DISABLE=~implicit~`, unless set): see "Found by the Linux
run".

Set `ANUBUS_FIXTURES_DIR` to a collection kept outside the repository; it is
searched by the path under `roms/` or `disks/` for what the checkout's
folders do not hold. The Tom Harte 68000 vectors (`test_data/m68000/v1`,
`scripts/fetch_harte_tests.sh`) are a required file in strict mode. The
68020 vectors (`test_data/m68020`) are optional and skip with `no ...`.

## Golden copies of the images the app boots

Seven images the tests read are also disks that the app's profiles boot in
place in `disks/` (or that are inserted by hand), so every session changes
them:

| Image | Used in place by |
|---|---|
| `disks/System_6.0.3.dsk` | `se-6.0.3`, `matrix-01-se-6.0.3` (floppy) |
| `disks/System_6.0.8.dsk` | `classic-6.0.8`, `matrix-02-classic-6.0.8`, `matrix-26-sefdhd-6.0.8` and the SE FDHD's default (floppy) |
| `disks/System_7.0.1.hda` | `classic-7.0.1`, `matrix-03-classic-7.0.1-hd`, and the defaults (`defaults.rs`) of the Plus, SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, Quadra 700, Quadra 900 and Quadra 950 |
| `disks/20MB_Test.hda` | `classic-7.0.1`, `matrix-03-classic-7.0.1-hd` (the second SCSI disk) |
| `disks/Quadra_2047MB_ID1.hda` | `lciii`, `lc580`, `quadra700`, `quadra-700-25`, `mac-iici-25`, the LC III, Quadra 650, Quadra 800 and LC 580 defaults, `matrix-05-quadra700-7.5.3` (System 7.5.3, sparse) |
| `disks/games-standin.dsk` | `quadra700` (floppy) |
| `disks/System_7.0.1.dsk` | no stock profile: a floppy inserted by hand (one machine's local `classic-7.0.1` had it as `floppy1`) |

On 2026-12-15 the copies on the Windows machine and on a Linux (CachyOS)
machine had all seven drifted apart. The Linux run of the full suite failed
9 tests (the LC III's floppy, monitors and shut-down tests, the Quadra 900's
7.5.3 boot, the mac-desktop profile boots of the LC III, Quadra 700, Quadra
900 and LC 580, and the refused-floppy test), and all 9 passed once the
seven images were the Windows machine's. Nothing in the emulator differed.

So the tests read a **golden copy** first: the same name under
`$ANUBUS_FIXTURES_DIR/golden/` (or `disks/golden/`), read-only
(`chmod 0444`; `attrib +R` on Windows), which the app never opens. The
working copies in `disks/` stay the app's. `scripts/fixture-hashes.sha256`
holds the SHA-256 of each golden copy, and `scripts/fixture-tests.sh`
hashes the copy the tests would read (in the same order as `locate`, with
`sha256sum` or `shasum -a 256`) before it builds. A mismatch or (in strict
mode) a missing image names the image, the expected and found hashes and
how to restore it, and exits 1 without running a test. The check takes
under a second. `ANUBUS_SKIP_FIXTURE_HASHES=1` skips it, for a collection
whose images are not these.

The golden copies are the images the full suite passed with on both
machines. Each volume's "unmounted cleanly" flag (bit 8 of the HFS `drAtrb`)
was checked and is set in all seven. To change one on purpose (a new
installation on `Quadra_2047MB_ID1.hda`, say), shut the Mac down cleanly,
replace the golden copy, make it read-only again and put its new hash in
the list.

Not established: why the drifted images failed those tests. Sessions
change the System file, the desktop database and PRAM-dependent settings,
and the tests read the Finder's state, but which change broke which test
was not traced.

## The files the full suite reads

What a complete run asks for, recorded with `sh scripts/fixture-list.sh`
(it runs the workspace in release with `ANUBUS_FIXTURES_LOG` set and prints
each file as `found` or `missing`). Each file is looked for under the
checkout's `roms/` or `disks/` by the path below, then under
`$ANUBUS_FIXTURES_DIR` by the part after `roms/` or `disks/`. A path ending
in `/` is a folder the tests search (expansion ROMs by content, the 3dfx
drivers, the ROM collection, the Quake II disc). About 15 GB in all. The
68000 Harte vectors (`test_data/m68000/v1`, `scripts/fetch_harte_tests.sh`)
are needed too; the 68020 vectors (`test_data/m68020`) are optional. So
is `sounds/quadra_chime.wav` (0.2 MB, the Quadra's chime; the log lists
only `roms/` and `disks/`), in the checkout itself.

The run also asks for paths that are not requirements, and they are
reported `missing`:
- negative tests (`roms/absent.rom`, `roms/gone.rom`, `roms/no-such.rom`,
  `disks/x.dsk`);
- a disk one test creates (`disks/SCSI_Card_2GB_ID0.hda`);
- first-choice places tests fall back from (`roms/MacIIci_368CADFE.rom`
  before `roms/68020-68030/MacIIci_368CADFE.rom`, `disks/Mac_OS_8.5.iso`
  before the Installation CD folder, `disks/macos-922-uni.iso`);
- ROMs of models that are listed but not emulated (none since 2026-12-17; the Power Mac 7100's until then).

| File | MB |
|---|---|
| `disks/20MB_Test.hda` | 20.0 |
| `disks/Apple Mac OS X 10.2.0 (Build 6C115)/disk1.iso` | 625.0 |
| `disks/G3_9.2.2_Sparse_2047MB_ID0.hda` | 1414.0 |
| `disks/G4_9.2.2_Sparse_2047MB_ID0.hda` | 1521.0 |
| `disks/G4_OSX_10.2_Setup.hda` | 2058.0 |
| `disks/G4_OSX_8GB_ID0.hda` | 3900.0 |
| `disks/Macintosh/Drivers/3dfx/` | 8.8 |
| `disks/Macintosh/Games/PowerPC/AlphaCentauri.toast` | 572.5 |
| `disks/Macintosh/Games/Quake2-Mac-1999/` | 1097.4 |
| `disks/Macintosh/Games/Quake2-Mac-1999/Quake-2-Mac-1999.cue` | 0.0 |
| `disks/Macintosh/Games/Quake2-Mac-1999/Quake2.iso` | 374.1 |
| `disks/Macintosh/Mac-On-Stick/Main.hfv` | 24.0 |
| `disks/Macintosh/Mac-On-Stick/StuffIt.hfv` | 2.8 |
| `disks/Macintosh/ROM/PowerPC/G4-FW-Update-4-2-8.smi.sit` | 1.0 |
| `disks/Macintosh/System Software (extracted)/Installed Base Images/System 7.5.3 - IIci 80MB.hda` | 80.0 |
| `disks/Macintosh/System Software (extracted)/Installed Base Images/System 7.5.5 - IIci 80MB.hda` | 80.0 |
| `disks/Macintosh/System Software (extracted)/Older Systems/Dist/System 3.1 _ Finder 5.2.dsk`, `System 4.0 _ Finder 5.4.dsk` | 0.8 |
| `disks/Macintosh/System Software (extracted)/Performa 580CD/Performa CD.toast` | 300.6 |
| `disks/Macintosh/System Software (extracted)/System 8.6 Update/Mac OS 8.6 Update.hfv` | 70.0 |
| `disks/Macintosh/System Software/Apple Mac OS 7.1 (3.5-1.44mb)/Disk Tools.img` | 1.4 |
| `disks/Macintosh/System Software/Apple Mac OS 7.5 (3.5-1.44mb)/SSW750_DiskTools.img` | 1.4 |
| `disks/Macintosh/System Software/Apple Mac OS 7.5.3/System753.iso` | 255.0 |
| `disks/Macintosh/System Software/Boot Disks/System 7.6.dsk` | 1.4 |
| `disks/Macintosh/System Software/Disk Copy/Disk_Copy_6.3.3.smi.bin` | 0.7 |
| `disks/Macintosh/System Software/Disk First Aid/Disk_First_Aid_8.2.smi.bin` | 0.3 |
| `disks/Macintosh/System Software/Disk First Aid/Disk_First_Aid_8.6.1.smi.bin` | 0.7 |
| `disks/Macintosh/System Software/Installation CD/Mac_OS_8.0.iso` | 330.6 |
| `disks/Macintosh/System Software/Installation CD/Mac_OS_8.5.iso` | 551.4 |
| `disks/Macintosh/System Software/Startup Disk 9.2.1/Startup_Disk_9.2.1.smi.bin` | 0.3 |
| `disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv` | 10.0 |
| `disks/Macintosh/System Software/Startup Volumes/Startup 7.6.hfv` | 10.0 |
| `disks/Macintosh/System Software/Startup Volumes/Startup 8.0.hfv` | 16.0 |
| `disks/Macintosh/System Software/macos-922-uni/macos-922-uni.iso` | 578.9 |
| `disks/Macintosh/Volumes/Mac OS 8.1.hfv` | 80.0 |
| `disks/Macintosh/Volumes/Mac OS 9.0.4.hfv` | 240.0 |
| `disks/Macintosh/Volumes/System Installers.hfv` | 700.0 |
| `disks/NetworkAccess_7.5.dsk` | 1.4 |
| `disks/New folder/Backup Disk.image.bin` | 0.4 |
| `disks/New folder/Macintosh Guided Tour.image.bin` | 0.4 |
| `disks/New folder/Paint.image.bin` | 0.4 |
| `disks/New folder/System Disk.image.bin` | 0.4 |
| `disks/New folder/Write.image.bin` | 0.4 |
| `disks/PowerPC_ID1.hda` | 514.6 |
| `disks/Quadra_2047MB_ID1.hda` | 58.0 |
| `disks/SCSI_TEST_8GB.hda` | 1494.0 |
| `disks/Startup_7.0.1.hfv` | 2.0 |
| `disks/System_6.0.3.dsk` | 0.8 |
| `disks/System_6.0.8.dsk` | 1.4 |
| `disks/System_7.0.1.dsk` | 1.4 |
| `disks/System_7.0.1.hda` | 2.0 |
| `disks/System_7.0.1_Disk_Tools.img` | 1.4 |
| `disks/System_7.0.1_dc42.img` | 1.4 |
| `disks/apple_scsi_driver.bin` | 0.0 |
| `disks/games-standin.dsk` | 1.4 |
| `disks/games/CannonFodder.dsk` | 0.8 |
| `disks/games/CapnMagneto2168k-expanded.dsk` | 1.4 |
| `disks/games/CapnMagneto2168k.dsk` | 0.8 |
| `disks/games/Continuum.dsk` | 0.8 |
| `disks/games/ImageWriter.dsk` | 0.8 |
| `disks/games/SSW-7.1-Printing-disk-sit.dsk` | 0.8 |
| `roms/68000/Mac128-512_28BA4E50.rom` | 0.1 |
| `roms/68000/Mac128-512_28BA61CE.rom` | 0.1 |
| `roms/68000/MacPlus_v3_4D1F8172.rom` | 0.1 |
| `roms/68000/MacSEFDHD_B306E171.rom` | 0.2 |
| `roms/68020-68030/MacClassicII_3193670E.rom` | 0.5 |
| `roms/68020-68030/MacIIci_368CADFE.rom` | 0.5 |
| `roms/68020-68030/MacIIcx_97221136.rom` | 0.2 |
| `roms/68020-68030/MacIIsi_36B7FB6C.rom` | 0.5 |
| `roms/68020-68030/MacLCII_35C28F5F.rom` | 0.5 |
| `roms/68020-68030/MacLCIII_ECBBC41C.rom` | 1.0 |
| `roms/68040/MacLC630-Quadra630-Performa630_06684214.rom` | 1.0 |
| `roms/68040/MacQuadra800-Centris610-650_F1A6F343.rom` | 1.0 |
| `roms/68040/MacQuadra650_F1ACAD13.rom` | 1.0 |
| `roms/68040/MacQuadra950_3DC27823.rom` | 1.0 |
| `roms/68040/Quadra700-900_420DBFF3.rom` | 1.0 |
| `roms/MacClassic_A49F9914.rom` | 0.2 |
| `roms/MacSE_B2E362A8.rom` | 0.2 |
| `roms/Macintosh/ROM/` | 202.2 |
| `roms/PowerPC/NewWorld_ROM_1.6_2F6572B4.rom` | 1.9 |
| `roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom` | 4.0 |
| `roms/PowerPC/PowerMac7300-7500-8500-9500_96CD923D.rom` | 4.0 |
| `roms/PowerPC/PowerMacG3_78F57389.rom` | 4.0 |
| `roms/PowerPC/PowerMacG3_79D68D63.rom` | 4.0 |
| `roms/PowerPC/PowerMacG3_BlueWhite_1.1f4.rom` | 1.0 |
| `roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom` | 1.0 |
| `roms/PowerPC/expansion/` | 2.3 |


## What needs which files: the inventory

At the last count of this inventory there were 1,604 tests (1,782 on
2026-12-23; the inventory below was not recounted). 351 of them can touch a file from
outside the repository. None in mac-devices, ppc-core, mac-ui or mac-web do.

**Format and file-system tests (bucket 1).** These were moved to images
and archives that the tests make themselves, or they already have such a
counterpart. The real-file versions stay as checks against data the Mac
wrote, and they skip without it.

| Real-file test | Runs without files |
|---|---|
| `mac-files` `real_images`: floppy, Disk Copy 4.2 and partitioned disk rewrite unchanged | `a_generated_floppy_with_boot_blocks_rewrites_unchanged`, `a_generated_disk_copy_image_rewrites_unchanged`, `a_generated_partitioned_hard_disk_rewrites_unchanged`: made with `blank::create`, filled from an `hfs_tree` volume with both forks, Finder flags, dates, accented names and nested folders |
| `mac-files` `real_ndif_and_cd_images_list` | `more_formats.rs`: NDIF in MacBinary, BinHex and AppleDouble; ISO 9660 and hybrids |
| `mac-files` `real_resources_decode`, `a_real_application_s_resources_parse` | `resource::a_built_fork_parses_back` and the `picture` tests |
| `mac-disk-manager` `an_archive_expands_into_a_new_image_in_the_other_pane` | converted: the archive is written with `sit_write` (LZW) |
| `mac-core` `stuffit::real_archives_expand` | `stuffit_5_archives_made_here_expand`: a test-only StuffIt 5 writer (stored and LZW forks, nested folders, a damaged checksum), with Arsenic and method 13 forks from the test-only encoders in `stuffit::test_encoders`. |
| `mac-core` `archive::the_games_floppies_expand_to_floppy_images` | `archive::wrapped_archives_read_back` |
| `mac-core` `hfs_build::real_catalogs_are_in_this_order` | `the_order_puts_accents_beside_their_letters_and_ignores_case` |
| `mac-core` `rom_db` real ROMs | `a_synthetic_rom_is_classified_by_its_header_size_and_sum`, `synthetic_68k_old_world_and_new_world_images_are_identified` (forged headers and sums) |
| `mac-core` `fw_update` with Apple's updaters | `a_script_builds_its_rom_and_checks_each_section`, `a_binary_firmware_file_builds_the_rom_of_the_model_chosen`, `the_firmware_file_is_found_in_an_updater_volume_ndif_image_or_archive` (a synthetic updater) |
| `cdda`, `partition`, `ndif`, `iso9660`, `binhex`, `sit_write`, `blank` | already generated, no real-file versions |

**Board and device tests (bucket 2).** These run a small piece of code of
our own instead of Apple's ROM. They already covered the compact Macs
(`mac-classic` `lib.rs`), the Mac II family (`mac2.rs`), the Quadra 700/900
(`quadra700/tests.rs`), the Wombat board (`wombat.rs`), the Beige G3
(`ppc-g3` `tests.rs`, `tests_macos.rs`) and the G4 (`ppc-g4` `tests.rs`).
The LC 580 board had none and now has four (`q630.rs`): the ROM overlay
and its mirror, the machine ID of the LC 580 and of the Quadra 630, video
memory, and the processor starting at the reset vector of a generated ROM.
The remaining tests that load a ROM for something small check our hardware
against what Apple's code expects, so they stay in bucket 3:
`scsi_probe`, the SE's memory test and chime, the Quadra 900's IOP
firmware, and the Wombat board ID (the Quadra 650 and 800, the Centris 650 and 610,
the Quadra 610; one ROM, no new fixture).

**Real-ROM and full-OS tests (bucket 3).** They stay gated: release only,
and skipped without their files (strict mode fails instead):

- the `mac-classic` `boot_*`, `screen_buffer` and `scsi_probe` suites (149 since 2026-12-20, with `boot_lc580`'s `system_7_5_3_starts_the_lc_580_again_with_the_pram_it_left`: two start-ups each from the IIci's System 7.5.3 image and the System 7.5.3 CD with the PRAM the first left);
- `ppc-g3` `blue_white`, `mac_os`, `mac_os_hd`, `open_firmware` (45 since 2026-12-18) and `install_yosemite` (2 since 2026-12-23: Mac OS 9.2.2 installed from its CD on the Blue and White G3 and on the Power Mac G4 (PCI Graphics), then two starts from the new disk; about five minutes for the pair);
- `ppc-g3` `install_8_5` (2, 2026-12-26): `mac_os_8_5_installs_starts_and_takes_the_8_6_update` and `..._on_a_scsi_disk`: Mac OS 8.5 installed from its CD on the Beige G3 onto a blank ATA or SCSI disk, a start from it, the Mac OS 8.6 Update and a start of 8.6; about five minutes for the pair. The ATA disk's driver comes from `disks/G3_9.2.2_Sparse_2047MB_ID0.hda`, the SCSI disk's is `disks/apple_scsi_driver.bin`;
- `ppc-g3` `mac_os_x` (2, 2026-12-26): `mac_os_x_10_2s_installer_writes_to_the_disk_on_the_blue_and_white_g3` and `mac_os_x_10_2s_installer_writes_to_the_disk_on_the_power_mac_g4_pci`: Mac OS X 10.2's Installer from disc 1 (`disks/Apple Mac OS X 10.2.0 (Build 6C115)/disk1.iso`) to its first 20,000 blocks on a scratch copy of `disks/G4_OSX_10.2_Setup.hda`, a state restored on the way; also the Blue and White's boot ROM and the Rage 128 PCI card's ROM. About two minutes for the pair;
- `ppc-g4` `anubus`, `big_disk`, `mac_os`, `mac_os_hd`, `mac_os_x`,
  `open_firmware`, `two_gigabytes`, `voodoo` (42);
- `ppc-tnt` `rom_start` (5 since 2026-12-19, with `system_7_5_3_starts_again_with_the_nvram_it_left`, two start-ups with the NVRAM the first left, kept in a file; the Power Macintosh 8500's ROM `96CD923D`, or
  `9630C68B`, in `roms/PowerPC/`: the start-up chime through AWACS, the
  grey desktop on Control and the "?" disk with both SCSI buses empty, the
  display driver with 4 MB of VRAM, a 17" display and none, Open
  Firmware's prompt, and System 7.5.3 from either SCSI bus to the Finder
  and its alert sound, which also needs `disks/apple_scsi_driver.bin` and
  `Startup 7.5.3.hfv` from the collection's `Macintosh/System
  Software/Startup Volumes/`; the board's other 34 tests, Control's, the
  RaDACal's, the two SCSI buses' and AWACS's among them, and since
  2026-12-19 `an_i2c_request_to_an_absent_device_gets_cudas_error_packet`,
  need no file);
- `ppc-tnt` `install` (1, 2026-12-23): `system_7_5_3_installs_from_its_cd_and_the_disk_starts_the_8500` takes the 8500's ROM, `disks/apple_scsi_driver.bin` and the System 7.5.3 CD (`disks/Macintosh/System Software/Apple Mac OS 7.5.3/System753.iso`), all read into memory; the blank disk is made in the test. About two and a half minutes in release (docs/power-mac-8500.md);
- `mac-desktop` `g3_tests::the_g3_profile_starts_mac_os_9_2_2_from_a_scsi_disk` (2026-12-23): the Beige G3 ROM and a scratch copy of `disks/SCSI_TEST_8GB.hda` at SCSI ID 2 of the default profile, through the app's builder to the Finder. Its companions need no file: `g3_tests::the_beige_g3_puts_scsi_ids_2_to_6_on_mesh`, `ppc-g3` `tests_scsi` (2 tests) and `mac-devices` `mesh::tests::the_dbdma_channel_writes_a_disk_and_sees_a_phase_end_early`;
- `ppc-g3` `mac_os`'s two MESH tests (2026-12-18): `the_rom_reads_a_scsi_disk_on_mesh_past_its_first_command` reads `disks/20MB_Test.hda` (its golden copy, into memory) and `mac_os_9_2_2_starts_from_a_scsi_disk_on_mesh` boots a scratch copy of `disks/SCSI_TEST_8GB.hda` (a sparse image, 1.5 GB on the host: Mac OS 9.2.2 installed, Apple's SCSI driver), both with the Beige G3 ROM;
- `ppc-pdm` `rom_start` (7 since 2026-12-23, with `the_6100_starts_twice_in_its_8_mb` and `the_6100_finds_its_simms` on the same ROM, driver and volume; 5 since 2026-12-20: `the_8100_starts_from_its_internal_bus` and `system_7_5_3_starts_with_32_mb`, which take the same ROM, driver and volume, and `system_7_5_3_starts_again_with_the_pram_it_left`, which also needs the System 7.5.3 CD, `disks/Macintosh/System Software/Apple Mac OS 7.5.3/System753.iso`; the NuBus Power Macintoshes' ROM `9FEB69B3`
  in `roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom`, copied from the
  collection's `Macintosh/ROM/`: the chime through AMIC and the AWACS, the
  grey desktop and the "?" disk with RAM sizing and no stray accesses,
  and System 7.5.3 to the Finder on the 7100, through a saved state, and
  the 8100, which also needs `disks/apple_scsi_driver.bin` and `Startup
  7.5.3.hfv` (or its copy `disks/Startup_7.5.3.hfv`); on each the
  Finder's alert sound, whole and unclipped (all three since 2026-12-26); the board's 18 other tests
  and the 601's 12 in `ppc-core` need no file);
- `ppc-pdm` `gestalt` (1, 2026-12-26): `a_program_asks_gestalt_which_machine_it_is_on` takes the same ROM, driver and volume as `rom_start`; the disk with the application is made in the test;
- `mac-desktop` `mark_driver_tests` (2, 2026-12-26): a scratch copy of `disks/20MB_Test.hda`, unmarked and then repaired, beside `Startup 7.5.3.hfv` on the 8500 (its ROM, `disks/apple_scsi_driver.bin`) and beside a scratch copy of `disks/G3_9.2.2_Sparse_2047MB_ID0.hda` on the Beige G3;
- the machine tests in mac-desktop's `tests.rs`, which build and boot
  profiles (the 8500's,
  `the_8500_default_profile_boots_7_5_3_to_the_finder_and_quick_saves`,
  takes the same ROM, driver and `Startup 7.5.3.hfv` as `rom_start`, and so
  does `the_8500_starts_again_with_the_nvram_its_last_session_kept`
  (2026-12-19: two sessions, the NVRAM file `flush_media` writes read back
  by the builder); its
  `the_8500_builds_with_disks_on_both_buses` needs no file; the 7100's
  and 8100's,
  `the_7100_and_8100_default_profiles_boot_7_5_3_to_the_finder_and_quick_save`,
  takes the PDM ROM `9FEB69B3`, the driver and the same volume; their
  `the_7100_and_8100_build_with_their_disks_on_their_buses` and
  `pdm::tests` need no file);
- the Harte suites in `mac-cpu-68k` (downloaded vectors).

The mac-desktop `config`, `validate`, `ui` and `defaults` tests in the
inventory write `roms/...` and `disks/...` strings into profiles without
opening them. The exceptions read the ROMs that are present and skip
without them.

## Found by the clean-clone run

- Five mac-desktop tests failed on a fresh clone. They asserted that the
  stock Blue and White G3 and G4 (PCI Graphics) profiles had no blocking
  issue, but those profiles hold a Rage 128 PCI card whose expansion ROM is
  not in the checkout. They now use `validate::config_blockers`.
- mac-desktop tests checked a disk with `fixtures::exists`, which also finds
  it in `ANUBUS_FIXTURES_DIR`, but then copied or booted `disks/...` from the
  repository, which failed when the file was only in the collection
  (`disks/Quadra_2047MB_ID1.hda`, for one). Profile paths now resolve
  through `locate` in tests.
- Temporary copies made with `std::env::temp_dir()` were left behind when a
  test failed. The test copies now go into `ScratchDir`s.

## Found by the Linux run (CachyOS, Rust 1.96)

- The release build and the full strict suite run on Linux. Apart from the
  drifted images above, everything passed; the 1024x768 and Voodoo boots
  take far longer on a loaded machine (the `voodoo` program took 58 minutes
  beside an encoder using eight cores).
- Clippy 1.96 rejected `op == 0x00FF || (!v2 && op == 0xFF)` in
  `mac-files/src/picture.rs` (`overly_complex_bool_expr`: the two values are
  equal), which clippy 1.99 on Windows let through. It is now `op == 0x00FF`,
  the same test.
- `ppc-g3` and `ppc-g4` both have an example named `jitcheck`, written to
  the same `examples/jitcheck` file. Cargo warns about it; on Windows two
  linkers writing it at once failed a strict run with `LNK1104: cannot open
  file ...\examples\jitcheck.exe`. Fixed: they are now `g3_jitcheck` and
  `g4_jitcheck` (the older notes in ppc-core.md, ppc-g3.md and ppc-g4.md
  name the program `jitcheck`).
- mac-desktop `serial_link::tests::a_port_in_sdlc_mode_is_left_to_localtalk`
  connected once, straight after `HostPort::start`, whose thread binds the
  port. At a load average of 25 the port was not bound yet and the
  connection was refused, every time. It now retries for 5 s, as its
  neighbour `a_listening_port_trades_bytes_with_a_tcp_client_and_shows_carrier`
  already did.
- mac-desktop `m05_quadra_700_system_7_5_3_32_bit_monitors_scsi_restart_and_shut_down`
  needs `sounds/quadra_chime.wav`, the recording the app plays as the
  Quadra's start-up chime (not shipped; `builder.rs`). Without it the machine
  starts silently and the test failed with `no start-up chime: peak 0`
  instead of reporting a missing file. It now asks for the file through
  `fixtures::exists` (`skipped: missing sounds/quadra_chime.wav`, a failure
  in strict mode). The file is looked for in the checkout only:
  `ANUBUS_FIXTURES_DIR` stands in for `roms/` and `disks/`, not `sounds/`.
- Test programs died with SIGSEGV on that machine, twice in two runs:
  mac-desktop's once, then mac-devices' (in a VSA-100 test). Both times the
  crash was a call through a null pointer inside the Vulkan loader
  (`vkEnumerateInstanceExtensionProperties`), while `wgpu` made an instance
  for a Voodoo2's GPU rasteriser (`Voodoo2::choose_raster`). That machine
  loads implicit Vulkan layers into every Vulkan program (Steam's overlay
  and Fossilize, MangoHud, gamescope's WSI, NVIDIA's). The loader loads them
  into each new instance and unloads them when one is destroyed. Each
  rasteriser made its own instance and dropped it with its device, so tests
  on parallel threads created and destroyed instances at the same time, and
  the program died where one thread called into a layer that another was
  unloading. The race is read from the backtraces; a run on that machine
  with the changes below has not been made yet. Two changes:
  - `mac_devices::gpu_host`: one `wgpu::Instance` for the process, made on
    first use and kept, so no instance is destroyed while tests run, and a
    lock held while an instance is made, an adapter chosen and a device
    opened (`with_instance`, `serialized`). The Voodoo2, VSA-100 and Radeon
    rasterisers and mac-desktop's test renderer use the shared instance. The
    app's window renderer makes its own (it picks its backends and needs a
    surface) under the same lock. Drawing never takes the lock, and the app
    sets up once, so the lock costs it one uncontended acquisition.
  - `scripts/fixture-tests.sh` sets `VK_LOADER_LAYERS_DISABLE=~implicit~`
    unless it is already set, so the suites run without the implicit
    layers. Set it yourself to test with them: an empty value keeps every
    layer, a list names the ones to turn off. The Vulkan loader on Windows
    reads it too.
- Two checkouts must not share a `CARGO_TARGET_DIR`. Cargo gave a worktree's
  build and the main checkout's the same file names, and the main
  checkout's tests ran with the worktree's `CARGO_MANIFEST_DIR` (so
  `config::repo_root()` named the worktree).

## Slow and flaky tests of the G3 and G4 (2026-12-27)

- **A false "missing" disk.** `anubus`, `voodoo` and `two_gigabytes` opened the shared Mac OS disk for writing, though they only read it. While another test program copies that file Windows refuses the open, and the test skipped with "missing an installed Mac OS 9.2.2 disk" (a failure in strict mode). They, `hda::ata_driver_head_of_file` and `sparse::same_as_raw` use `SparseImage::open_read_only` now. A new test that reads a shared image must too.
- **`voodoo`:** the Quake II tests on a Voodoo2 and on the Anubus display's engine stop after four pictures of the demo, not twelve (only the last one is checked; `G4_SHOTS` still saves twelve), and two tests run at a time, not one. A picture counts only when it is lit: at 1024x768 the game swaps while it still loads. The program took 330 seconds alone after this, and 811 before beside three other suites.
- **`boot_floppy`'s UDP bridge test** took its ports from the process number, up to 55322, and skipped when they fell in a block that Windows reserves (49152 and up). It stays below that and tries ten ranges.
- **Left as they are:** the installs (`install_8_5`, `install_yosemite`, `ppc-g4` `mac_os_starts_from_a_disk_on_a_pci_scsi_card`) and Mac OS X from the Setup Assistant to the Finder. Their time is the guest's own work, not waiting.
- To time each test of a program: `RUSTC_BOOTSTRAP=1 PROGRAM -Z unstable-options --report-time`.
