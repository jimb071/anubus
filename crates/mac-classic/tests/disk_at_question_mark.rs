//! A Mac started with every drive empty shows the flashing "?" disk and
//! goes on looking for a start-up disk: a floppy put in then starts it.

use mac_classic::mac2::{Board, MacIIci};
use mac_classic::quadra700::Quadra700;
use mac_classic::{Mac68k, Model};
use mac_core::Machine;
use std::path::PathBuf;

fn repo(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

/// Inserts `disk` after `wait` frames with empty drives and runs until the
/// ROM has begun to load the system from it.
macro_rules! starts_from {
    ($m:expr, $what:expr, $disk:expr, $wait:expr) => {{
        let mut m = $m;
        for _ in 0..$wait {
            m.step_frame();
        }
        assert!(m.insert_floppy_now(1, $disk.clone()), "{}", $what);
        let mut read = 0;
        for f in 0..3000 {
            m.step_frame();
            if m.take_ejected(1).is_some() {
                return Err(format!(
                    "{}, disk in at {}: ejected after {f} frames, {read} sectors read",
                    $what, $wait
                ));
            }
            read = m.fd_io[0][0];
            if read > ENOUGH {
                break;
            }
        }
        if read <= ENOUGH {
            return Err(format!(
                "{}, disk in at {}: only {read} sectors read",
                $what, $wait
            ));
        }
        Ok(())
    }};
}

/// When in the ROM's search the disk goes in matters (the Classic's ROM was
/// in the middle of a read most of the time), so several moments are tried.
fn check(
    what: &str,
    disk: &str,
    waits: [u32; 3],
    start: impl Fn(&[u8], u32) -> Result<(), String> + Sync,
) {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let Ok(disk) = mac_core::fixtures::read(repo(disk)) else {
        return;
    };
    let failed: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = waits
            .iter()
            .map(|&w| {
                s.spawn({
                    let (start, disk) = (&start, &disk);
                    move || start(disk, w)
                })
            })
            .collect();
        runs.into_iter()
            .filter_map(|r| r.join().expect("a run").err())
            .collect()
    });
    assert!(failed.is_empty(), "{what}: {failed:#?}");
}

/// Sectors that are more than the boot blocks and the volume's tables. (Some of
/// these Macs are newer than System 6.0.8, which stops there after 40.)
const ENOUGH: u64 = 30;

const HD: &str = "disks/System_6.0.8.dsk";
const DD: &str = "disks/System_6.0.3.dsk";

fn compact(model: Model, rom: &str, disk: &str) {
    let Ok(rom) = mac_core::fixtures::read(repo(rom)) else {
        return;
    };
    check(
        &format!("{model:?}"),
        disk,
        [3600, 3777, 4111],
        |disk, wait| {
            starts_from!(
                Mac68k::new(model, rom.clone(), 0x40_0000),
                format!("{model:?}"),
                disk.to_vec(),
                wait
            )
        },
    );
}

fn mac2(board: Board, rom: &str) {
    let Ok(rom) = mac_core::fixtures::read(repo(rom)) else {
        return;
    };
    check(
        &format!("{board:?}"),
        HD,
        [3600, 3777, 4111],
        |disk, wait| {
            starts_from!(
                MacIIci::new_board(board, rom.clone(), 4 << 20),
                format!("{board:?}"),
                disk.to_vec(),
                wait
            )
        },
    );
}

#[test]
fn the_plus() {
    compact(Model::MacPlus, "roms/68000/MacPlus_v3_4D1F8172.rom", DD);
}

#[test]
fn the_se() {
    compact(Model::Se, "roms/MacSE_B2E362A8.rom", DD);
}

#[test]
fn the_se_fdhd() {
    compact(Model::SeFdhd, "roms/68000/MacSEFDHD_B306E171.rom", HD);
}

#[test]
fn the_classic() {
    compact(Model::Classic, "roms/MacClassic_A49F9914.rom", HD);
}

#[test]
fn the_se30() {
    mac2(Board::Se30, "roms/68020-68030/MacIIcx_97221136.rom");
}

#[test]
fn the_iix() {
    mac2(Board::Iix, "roms/68020-68030/MacIIcx_97221136.rom");
}

#[test]
fn the_iicx() {
    mac2(Board::Iicx, "roms/68020-68030/MacIIcx_97221136.rom");
}

#[test]
fn the_iici() {
    mac2(Board::Iici, "roms/68020-68030/MacIIci_368CADFE.rom");
}

#[test]
fn the_iisi() {
    mac2(Board::Iisi, "roms/68020-68030/MacIIsi_36B7FB6C.rom");
}

#[test]
fn the_classic_ii() {
    mac2(
        Board::ClassicII,
        "roms/68020-68030/MacClassicII_3193670E.rom",
    );
}

#[test]
fn the_lc_ii() {
    mac2(Board::LcII, "roms/68020-68030/MacLCII_35C28F5F.rom");
}

#[test]
fn the_lc_iii() {
    mac2(Board::LcIII, "roms/68020-68030/MacLCIII_ECBBC41C.rom");
}

#[test]
fn the_quadra_700() {
    let Ok(rom) = mac_core::fixtures::read(repo("roms/68040/Quadra700-900_420DBFF3.rom")) else {
        return;
    };
    check("Quadra 700", HD, [3600, 3777, 4111], |disk, wait| {
        starts_from!(
            Quadra700::new(rom.clone(), 8 << 20),
            "Quadra 700",
            disk.to_vec(),
            wait
        )
    });
}
