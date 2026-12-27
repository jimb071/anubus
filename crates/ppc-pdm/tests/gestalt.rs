//! What System 7.5.3 answers a program that calls `_Gestalt` on each PDM
//! board: the machine (`'mach'`), its clocks, the processor and the system.
//! A small 68k application, made here, is on a second disk; it is opened
//! from the Finder with the keyboard, and the answers are read out of its
//! memory. Needs `roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom`,
//! `disks/apple_scsi_driver.bin` and the System 7.5.3 start-up volume;
//! release only.

use mac_core::fixtures;
use mac_core::hfs_build::{build_in_memory, FileSpec, VolumeSpec};
use mac_files::resource::{self, Resource};
use ppc_pdm::{Model, Pdm};

/// What the application asks for, in order.
const ASKED: [&[u8; 4]; 5] = [b"mach", b"sysv", b"cput", b"pclk", b"bclk"];
/// Before the application's table of answers.
const MARK: &[u8; 16] = b"Anubus asks 0001";

/// `CODE` 1: each selector of the table to `_Gestalt`, the error and the
/// response after it, `DONE` at the end; then it waits for ever, so its
/// memory stays as it is.
fn code() -> Vec<u8> {
    let words: [u16; 13] = [
        0x45FA,
        0x0028,                            // lea table(pc),a2
        0x7600 | (ASKED.len() as u16 - 1), // moveq #n-1,d3
        0x201A,                            // next: move.l (a2)+,d0
        0xA1AD,                            // _Gestalt
        0x24C0,                            // move.l d0,(a2)+
        0x24C8,                            // move.l a0,(a2)+
        0x51CB,
        0xFFF6, // dbra d3,next
        0x24FC,
        0x444F,
        0x4E45, // move.l #'DONE',(a2)+
        0x60FE, // bra *
    ];
    // The segment's header: its first jump table entry, how many.
    let mut c = vec![0, 0, 0, 1];
    c.extend(words.iter().flat_map(|w| w.to_be_bytes()));
    c.extend_from_slice(MARK);
    for selector in ASKED {
        c.extend_from_slice(selector);
        c.extend_from_slice(&[0; 8]);
    }
    c.extend_from_slice(&[0; 4]);
    c
}

/// An HFS disk named "Questions" with the application "Ask" on it.
fn asking_disk(driver: &[u8]) -> Vec<u8> {
    let res = |id, data| Resource {
        kind: *b"CODE",
        id,
        name: None,
        attrs: 0,
        data,
    };
    // `CODE` 0: 40 bytes above A5, none below, one jump table entry at 32.
    let jump: [u16; 12] = [
        0, 40, 0, 0, 0, 8, 0, 32, // sizes and place
        0, 0x3F3C, 1, 0xA9F0, // offset 0; move.w #1,-(sp); _LoadSeg
    ];
    let jump = jump.iter().flat_map(|w| w.to_be_bytes()).collect();
    let fork = resource::build(&[res(0, jump), res(1, code())]);
    let mut finder_info = [0u8; 16];
    finder_info[..8].copy_from_slice(b"APPLAnub");
    finder_info[10..14].copy_from_slice(&[0, 40, 0, 40]);
    let spec = VolumeSpec {
        name: b"Questions".to_vec(),
        files: vec![FileSpec {
            cnid: 16,
            parent: 2,
            name: b"Ask".to_vec(),
            finder_info,
            rsrc_len: fork.len() as u64,
            ..Default::default()
        }],
        ..Default::default()
    };
    let hfs = build_in_memory(&spec, 2 << 20, 0, &[(&[], &fork)]).expect("the volume");
    mac_core::hda::build_hda(driver, &hfs)
}

fn frames(m: &mut Pdm, n: u32) {
    for _ in 0..n {
        m.step_frame();
    }
}

/// Type `keys` (ADB key codes), with Command held or not.
fn keys(m: &mut Pdm, command: bool, keys: &[u8]) {
    const COMMAND: u8 = 0x37;
    if command {
        m.key_event(COMMAND, true);
        frames(m, 4);
    }
    for &k in keys {
        m.key_event(k, true);
        frames(m, 4);
        m.key_event(k, false);
        frames(m, 4);
    }
    if command {
        m.key_event(COMMAND, false);
        frames(m, 4);
    }
}

/// The error and response for each selector, once the application is done.
fn answers(m: &Pdm) -> Option<Vec<(i32, u32)>> {
    let ram = &m.bus.ram;
    let len = 12 * ASKED.len();
    (0..ram.len() - MARK.len() - len - 4)
        .step_by(2)
        .filter(|&at| ram[at..].starts_with(MARK))
        .map(|at| &ram[at + MARK.len()..][..len + 4])
        // (The disk cache holds the file as it was, without `DONE`.)
        .find(|t| t.ends_with(b"DONE"))
        .map(|t| {
            let long = |b: &[u8]| u32::from_be_bytes(b.try_into().unwrap());
            t[..len]
                .chunks(12)
                .zip(ASKED)
                .map(|(e, selector)| {
                    assert_eq!(&e[..4], selector);
                    (long(&e[4..8]) as i32, long(&e[8..]))
                })
                .collect()
        })
}

#[test]
fn a_program_asks_gestalt_which_machine_it_is_on() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (Ok(rom), Ok(driver), Some(volume)) = (
        fixtures::read(root.join("roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom")),
        fixtures::read(root.join("disks/apple_scsi_driver.bin")),
        fixtures::read_any(&[
            root.join("disks/Macintosh/System Software/Startup Volumes/Startup 7.5.3.hfv"),
            root.join("disks/Startup_7.5.3.hfv"),
        ]),
    ) else {
        return;
    };
    if cfg!(debug_assertions) {
        fixtures::skip("debug build (run with --release)");
        return;
    }
    let system = mac_core::hda::ensure_partitioned(&volume, Some(&driver)).expect("wrapped");
    for (model, mach, mhz) in [
        (Model::Pm6100, 75, 60),
        (Model::Pm7100, 112, 66),
        (Model::Pm8100, 65, 80),
    ] {
        let mut m = Pdm::new(model, 8);
        assert!(m.load_rom(&rom));
        m.attach_disk(0, system.clone());
        m.attach_disk(1, asking_disk(&driver));
        let mut ran = 0;
        while !m.finder_running() && ran < 6000 {
            frames(&mut m, 60);
            ran += 60;
        }
        assert!(m.finder_running(), "{model:?}: no Finder");
        frames(&mut m, 600);
        // On the desktop, "Q" selects the disk and Command-O opens it; in
        // its window "A" selects the application, and Command-O runs it.
        let [q, a, o] = [0x0C, 0x00, 0x1F];
        assert!(m.click_at(300, 300), "the desktop");
        frames(&mut m, 60);
        for name in [q, a] {
            keys(&mut m, false, &[name]);
            frames(&mut m, 60);
            keys(&mut m, true, &[o]);
            frames(&mut m, 240);
        }
        let mut waited = 0;
        let mut told = answers(&m);
        while told.is_none() && waited < 1200 {
            frames(&mut m, 60);
            waited += 60;
            told = answers(&m);
        }
        let told = told.unwrap_or_else(|| panic!("{model:?}: the application did not run"));
        // No error, and: the machine, System 7.5.3, a 601, its clock and the
        // bus's.
        let want = [mach, 0x0753, 0x0101, mhz * 1_000_000, mhz * 500_000];
        assert_eq!(told, want.map(|v| (0, v)), "{model:?}: {ASKED:?}");
    }
}
