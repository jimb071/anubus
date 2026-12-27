use crate::*;

pub(super) fn g3_profile() -> Profile {
    config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "g3beige.toml")
        .expect("a Power Macintosh G3 preset")
        .1
}

/// The seeded preset: 64 MB, no disks (the user mounts a CD image), and
/// limits the validator accepts.
#[test]
fn the_g3_preset_is_seeded_and_valid() {
    let p = g3_profile();
    assert!(p.is_g3() && !p.is_quadra() && !p.is_iici());
    assert_eq!(p.ram_kb, 65536);
    assert_eq!((p.scsi_hd.as_deref(), p.g3_cd()), (None, None));
    assert!(p.network.ethernet, "built-in Ethernet with the NAT");
    assert!(validate::check(&p)
        .iter()
        .all(|i| i.severity != validate::Severity::Block));
    let l = validate::limits("g3beige");
    assert!(l.pci && l.nubus.is_empty());
    assert_eq!(l.max_ram_kb, 262144);
    // The lowest-numbered CD image is the ATAPI drive's disc.
    let mut q = p.clone();
    q.set_scsi_cd(4, Some("b.iso".into()));
    q.set_scsi_cd(2, Some("a.iso".into()));
    assert_eq!(q.g3_cd().as_deref(), Some("a.iso"));
    assert_eq!(menu::parse("cfg.model.g3beige"), Some(menu::Action::SetG3));
}

/// A wrong ROM size or RAM size is refused with a message.
#[test]
fn the_g3_builder_refuses_what_the_machine_cannot_be() {
    let dir_scratch = mac_core::fixtures::ScratchDir::new("g3rom");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("small.rom");
    std::fs::write(&small, vec![0u8; 0x10_0000]).unwrap();
    let mut p = g3_profile();
    p.rom = Some(small.to_string_lossy().into_owned());
    let Err(e) = build_machine(&p) else {
        panic!("a 1 MB ROM was accepted");
    };
    assert!(e.contains("4 MB"), "{e}");
    let full = dir.join("full.rom");
    std::fs::write(&full, vec![0u8; 0x40_0000]).unwrap();
    p.rom = Some(full.to_string_lossy().into_owned());
    p.ram_kb = 48 * 1024;
    let Err(e) = build_machine(&p) else {
        panic!("48 MB was accepted");
    };
    assert!(e.contains("32, 64, 128 or 256"), "{e}");
    // A 4 MB image and a DIMM size build a machine with a black screen.
    p.ram_kb = 32768;
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(matches!(mac, Mac::G3(_)), "{warn:?}");
    if let Mac::G3(g) = &mac {
        assert!(
            g.g3.nat.is_some(),
            "Ethernet with the NAT, as the preset says"
        );
    }
    mac.step_frame();
    let fb = mac.framebuffer();
    assert_eq!((fb.width, fb.height), (640, 480));
    assert_eq!(fb.format, PixelFormat::Xrgb8888);
    assert!(mac.color_frame().is_none());
    assert_eq!(mac.screen_size(), (640, 480));
    assert!(!mac.mount_floppy(vec![0; 819_200], false), "800K GCR");
    // A 1.44 MB disk goes in, comes out (its last contents for the
    // write-back), and a swap waits before the new disk goes in.
    let hd: Vec<u8> = (0..1_474_560u32).map(|i| i as u8).collect();
    assert!(mac.mount_floppy(hd.clone(), false));
    assert_eq!(mac.floppy_data(1), Some(&hd[..]));
    assert!(mac.floppy_data(2).is_none());
    assert_eq!(mac.eject_floppy(1), 1);
    assert!(mac.floppy_data(1).is_none());
    assert_eq!(mac.take_ejected(1), Some(hd.clone()));
    assert!(mac.mount_floppy(hd.clone(), false));
    assert!(mac.swap_floppy(1, vec![0; 737_280]), "a 720K disk");
    assert!(
        mac.floppy_data(1).is_none(),
        "the drive is empty for a moment"
    );
    for _ in 0..100 {
        mac.step_frame();
    }
    assert_eq!(mac.floppy_data(1).map(<[u8]>::len), Some(737_280));
    mac.eject_floppy(1);
    assert!(mac.load_state(&[]).is_err());
    let state = mac.save_state();
    mac.step_frame();
    mac.load_state(&state).expect("its own state loads");
    assert_eq!(mac.save_state(), state);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The profile's hard disk is the ATA disk of the first cell; it is
/// tracked like a SCSI disk, so what the guest writes goes back to the
/// file.
#[test]
fn the_g3_hard_disk_is_tracked_for_write_back() {
    let dir_scratch = mac_core::fixtures::ScratchDir::new("g3hd");
    let dir = dir_scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("full.rom");
    std::fs::write(&rom, vec![0u8; 0x40_0000]).unwrap();
    let hd = dir.join("disk.hda");
    std::fs::write(&hd, vec![0x11u8; 64 * 512]).unwrap();
    let mut p = g3_profile();
    p.rom = Some(rom.to_string_lossy().into_owned());
    p.scsi_hd = Some(hd.to_string_lossy().into_owned());
    let (mut mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert_eq!(media.hd.len(), 1);
    let (id, t) = &media.hd[0];
    assert_eq!((*id, t.raw, t.offset, t.len), (0, true, 0, 64 * 512));
    assert_eq!(mac.hd_data(0).map(<[u8]>::len), Some(64 * 512));
    assert_eq!(config::fnv(mac.hd_data(0).unwrap()), t.hash);
    assert!(mac.hd_data(1).is_none());
    // A sector written by the guest shows in the data that is flushed.
    let Mac::G3(g) = &mut mac else {
        panic!("not the G3");
    };
    g.g3.bus.ata[0].drives[0]
        .as_mut()
        .unwrap()
        .image
        .as_mut()
        .unwrap()[512] = 0x22;
    assert_ne!(config::fnv(mac.hd_data(0).unwrap()), t.hash);
    // A sparse image is the disk in place: its real size, no bytes
    // in memory and nothing tracked for writing back.
    let sparse = dir.join("sparse.hda");
    const SIZE: u64 = 2047 << 20;
    drop(mac_core::sparse::SparseImage::create(&sparse, SIZE).unwrap());
    p.scsi_hd = Some(sparse.to_string_lossy().into_owned());
    let (big, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert!(media.hd.is_empty());
    assert!(big.hd_data(0).is_none());
    let Mac::G3(b) = &big else {
        panic!("not the G3");
    };
    let d = b.g3.bus.ata[0].drives[0].as_ref().unwrap();
    assert_eq!(d.blocks(), SIZE / 512);
    assert!(d.image.is_none() && d.sparse.0.is_some());
    drop(big);
    // ID 1 is the slave on the same ATA cell, tracked the same way.
    p.scsi_hd2 = Some(hd.to_string_lossy().into_owned());
    let (two, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert_eq!(media.hd.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [1]);
    assert_eq!(two.hd_data(1).map(<[u8]>::len), Some(64 * 512));
    let Mac::G3(t) = &two else {
        panic!("not the G3");
    };
    assert!(t.g3.bus.ata[0].drives[1].is_some(), "the slave");
    drop(two);
    p.scsi_hd2 = None;
    // The NVRAM image round-trips through the machine.
    let Mac::G3(g) = &mut mac else {
        panic!("not the G3");
    };
    let mut image = g.nvram_image();
    assert_eq!(image.len(), 8192 + 256);
    image[8192 + 9] = 0x77;
    assert!(g.load_nvram_image(&image));
    assert_eq!(g.pram()[9], 0x77);
    assert!(!g.load_nvram_image(&image[1..]));
    let _ = std::fs::remove_dir_all(&dir);
}

/// With the real ROM and a Mac OS 8.5 CD image as the profile's CD the
/// desktop's machine starts the Mac OS: the frame the window presents
/// shows the start-up screen in colour (skipped without the files).
#[test]
fn the_g3_profile_starts_mac_os_from_a_cd_image() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = g3_profile();
    let cd = [
        "disks/Mac_OS_8.5.iso",
        "disks/Macintosh/System Software/Installation CD/Mac_OS_8.5.iso",
    ]
    .into_iter()
    .map(|c| mac_core::fixtures::locate(config::resolve(c)))
    .find(|c| c.is_file());
    let (true, Some(cd)) = (p.rom_path().is_file(), cd) else {
        mac_core::fixtures::skip("missing Power Macintosh G3 ROM or Mac OS 8.5 CD image");
        return;
    };
    p.set_scsi_cd(3, Some(cd.to_string_lossy().into_owned()));
    let (mut mac, _media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    for _ in 0..700 {
        mac.step_frame();
    }
    assert_eq!(mac.frames(), 700);
    assert_eq!(mac.screen_size(), (640, 480));
    let fb = mac.framebuffer();
    let src = gpu::Source::xrgb(&fb);
    assert_eq!((src.width, src.height), (640, 480));
    let mut colours: Vec<[u8; 4]> = fb.data.as_chunks::<4>().0.to_vec();
    colours.sort_unstable();
    colours.dedup();
    assert!(colours.len() > 16, "a colour picture: {}", colours.len());
    let Mac::G3(g3) = &mac else {
        panic!("not the G3");
    };
    assert!(g3.g3.bus.ata[1].packets.len() > 100, "the CD is being read");
    assert!(mac.fault().is_none());
}

/// MESH's registers on the Beige G3 (Heathrow's cell at `+0x10000`).
fn mesh_w(bus: &mut ppc_g3::G3Bus, reg: u32, v: u8) {
    use ppc_core::Bus;
    bus.write8(ppc_g3::HEATHROW_BASE + 0x1_0000 + 16 * reg, v);
}

fn mesh_r(bus: &mut ppc_g3::G3Bus, reg: u32) -> u8 {
    use ppc_core::Bus;
    bus.read8(ppc_g3::HEATHROW_BASE + 0x1_0000 + 16 * reg)
}

/// Wait for MESH's interrupt register and acknowledge it.
fn mesh_wait(bus: &mut ppc_g3::G3Bus) -> u8 {
    for _ in 0..2000 {
        if mesh_r(bus, 10) != 0 {
            break;
        }
        bus.advance(1000);
    }
    let int = mesh_r(bus, 10);
    mesh_w(bus, 10, 0xFF);
    int
}

/// WRITE (6) of one block of `fill` to `block` of the disk at `id`, as a
/// driver does it through MESH's FIFO; the status byte.
fn mesh_write_block(bus: &mut ppc_g3::G3Bus, id: u8, block: u8, fill: u8) -> u8 {
    use ppc_g3::mesh::seq;
    mesh_w(bus, 12, id);
    mesh_w(bus, 3, seq::ARBITRATE);
    mesh_wait(bus);
    mesh_w(bus, 3, seq::SELECT);
    assert_eq!(
        mesh_wait(bus),
        ppc_g3::mesh::INT_CMD_DONE,
        "ID {id} answers"
    );
    for b in [0x0A, 0, 0, block, 1, 0] {
        mesh_w(bus, 2, b);
    }
    mesh_w(bus, 0, 6);
    mesh_w(bus, 1, 0);
    mesh_w(bus, 3, seq::COMMAND);
    mesh_wait(bus);
    mesh_w(bus, 0, 0);
    mesh_w(bus, 1, 2);
    mesh_w(bus, 3, seq::DATA_OUT);
    for _ in 0..512 {
        mesh_w(bus, 2, fill);
    }
    mesh_wait(bus);
    mesh_w(bus, 0, 1);
    mesh_w(bus, 1, 0);
    mesh_w(bus, 3, seq::STATUS);
    mesh_wait(bus);
    let status = mesh_r(bus, 2);
    mesh_w(bus, 0, 1);
    mesh_w(bus, 3, seq::MSG_IN);
    mesh_wait(bus);
    mesh_r(bus, 2);
    mesh_w(bus, 3, seq::BUS_FREE);
    mesh_wait(bus);
    status
}

/// The Beige G3's SCSI bus: the profile's hard disks at IDs 2 to 6 go on
/// MESH (0 and 1 stay the ATA disks), a flat image tracked for write-back
/// and a sparse one used in place; what a driver writes through MESH shows
/// in the data that is flushed, in the disk activity and in a saved state.
#[test]
fn the_beige_g3_puts_scsi_ids_2_to_6_on_mesh() {
    let scratch = mac_core::fixtures::ScratchDir::new("g3scsi");
    let dir = scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str| dir.join(name).to_string_lossy().into_owned();
    std::fs::write(file("full.rom"), vec![0u8; 0x40_0000]).unwrap();
    std::fs::write(file("ata.hda"), vec![0x11u8; 64 * 512]).unwrap();
    // A partitioned disk: attached as it is, no Apple driver file needed.
    let image = mac_core::hda::blank_hda(&[0u8; 512], 1);
    assert!(mac_core::hda::is_partitioned(&image));
    std::fs::write(file("scsi.hda"), &image).unwrap();
    const SIZE: u64 = 64 << 20;
    drop(mac_core::sparse::SparseImage::create(&dir.join("sparse.hda"), SIZE).unwrap());
    let mut p = g3_profile();
    assert!(p.is_g3_beige());
    p.rom = Some(file("full.rom"));
    p.scsi_hd = Some(file("ata.hda"));
    p.set_scsi_disk(2, Some(file("scsi.hda")));
    p.set_scsi_disk(5, Some(file("sparse.hda")));
    assert!(
        validate::check(&p).iter().all(|i| !i.text.contains("SCSI")),
        "{:?}",
        validate::check(&p)
            .iter()
            .map(|i| &i.text)
            .collect::<Vec<_>>()
    );
    let (mut mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    // The ATA disk and the flat SCSI disk are tracked; the sparse one is
    // the disk itself.
    assert_eq!(
        media.hd.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [0, 2]
    );
    let t = &media.hd[1].1;
    assert_eq!((t.offset, t.len), (0, image.len()));
    assert_eq!(mac.hd_data(0).map(<[u8]>::len), Some(64 * 512));
    assert_eq!(mac.hd_data(2), Some(&image[..]));
    assert_eq!(config::fnv(mac.hd_data(2).unwrap()), t.hash);
    assert!(mac.hd_data(3).is_none() && mac.hd_data(5).is_none());
    assert_eq!(mac.disk_io().0, (0, 0));
    let Mac::G3(g) = &mut mac else {
        panic!("not the G3");
    };
    assert!(g.has_scsi());
    let scsi = &g.g3.bus.scsi;
    assert!(scsi.has_target(2) && scsi.has_target(5));
    assert!(!scsi.has_target(0) && !scsi.has_target(1) && !scsi.has_target(3));
    assert!(g.g3.bus.ata[0].drives[0].is_some() && g.g3.bus.ata[0].drives[1].is_none());
    // A driver's write through MESH reaches both kinds of disk.
    let state = g.save_state();
    assert_eq!(mesh_write_block(&mut g.g3.bus, 2, 40, 0x5A), 0);
    assert_eq!(mesh_write_block(&mut g.g3.bus, 5, 3, 0xA5), 0);
    assert_eq!(g.g3.bus.mesh.scsi_commands[2], 1);
    assert_eq!(g.g3.bus.mesh.scsi_commands[5], 1);
    // Nobody at ID 3: the selection times out.
    mesh_w(&mut g.g3.bus, 12, 3);
    mesh_w(&mut g.g3.bus, 3, ppc_g3::mesh::seq::ARBITRATE);
    mesh_wait(&mut g.g3.bus);
    mesh_w(&mut g.g3.bus, 3, ppc_g3::mesh::seq::SELECT);
    assert_eq!(mesh_wait(&mut g.g3.bus), ppc_g3::mesh::INT_EXCEPTION);
    assert_eq!(mac.hd_data(2).unwrap()[40 * 512..41 * 512], [0x5A; 512]);
    assert_ne!(
        config::fnv(mac.hd_data(2).unwrap()),
        t.hash,
        "to be flushed"
    );
    assert_eq!(mac.disk_io().0, (0, 2), "MESH counts with the disks");
    // The sparse disk took its block in the file.
    drop(mac.save_state());
    let Mac::G3(g) = &mut mac else {
        panic!("not the G3");
    };
    // The state from before the writes brings the flat disk back.
    g.load_state(&state).expect("its own state");
    assert_eq!(mac.hd_data(2), Some(&image[..]));
    drop(mac);
    let sparse = mac_core::sparse::SparseImage::open(&dir.join("sparse.hda")).unwrap();
    let mut block = [0u8; 512];
    sparse.read_at(3 * 512, &mut block).unwrap();
    assert_eq!(block, [0xA5; 512]);

    // The Blue and White G3 has no SCSI chip: the validator says the disks
    // are left out, and its machine takes none.
    let mut bw = config::default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "g3bw.toml")
        .expect("a Blue and White G3 preset")
        .1;
    assert!(!bw.is_g3_beige());
    assert!(validate::check(&bw)
        .iter()
        .all(|i| !i.text.contains("SCSI bus")));
    bw.set_scsi_disk(2, Some(file("scsi.hda")));
    assert!(
        validate::check(&bw)
            .iter()
            .any(|i| i.severity == validate::Severity::Warn
                && i.text.contains("no built-in SCSI bus"))
    );
}

/// With the real ROM and the "SCSI Test" disk (Mac OS 9.2.2 on a disk Drive
/// Setup initialized with Apple's SCSI driver) at SCSI ID 2 of the profile,
/// no ATA disk and no CD, the desktop's machine starts the Mac OS from MESH
/// to the Finder (a scratch copy of the sparse image; skipped without the
/// files).
#[test]
fn the_g3_profile_starts_mac_os_9_2_2_from_a_scsi_disk() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = g3_profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing Power Macintosh G3 ROM");
        return;
    }
    let src = config::resolve("disks/SCSI_TEST_8GB.hda");
    if !mac_core::fixtures::exists(&src) {
        return;
    }
    let scratch = mac_core::fixtures::ScratchDir::new("g3-app-mesh");
    let image = scratch.join("scsi.hda");
    mac_core::fixtures::copy(mac_core::fixtures::locate(&src), &image).expect("copy the disk");
    p.set_scsi_disk(2, Some(image.to_string_lossy().into_owned()));
    let (mut mac, media, warn) = build_machine(&p).expect("builds");
    assert!(warn.is_empty(), "{warn:?}");
    assert!(media.hd.is_empty(), "a sparse image is used in place");
    let mut frames = 0;
    while !mac.finder_running() {
        for _ in 0..120 {
            mac.step_frame();
        }
        frames += 120;
        assert!(frames < 12_000, "no Finder after {frames} frames");
    }
    let Mac::G3(g) = &mac else {
        panic!("not the G3");
    };
    let mesh = &g.g3.bus.mesh;
    assert!(mesh.scsi_commands[2] > 1000, "{}", mesh.scsi_commands[2]);
    assert_eq!(mesh.timeouts[2], 0, "ID 2 always answered");
    assert!(mac.disk_io().0 .0 > 1000, "the disk activity counts MESH");
    assert!(mac.fault().is_none());
}

/// The volumes the File Manager has mounted, by name: the VCB queue at
/// `$356`, read through `byte` (a byte of the Mac's logical memory).
pub(super) fn volume_queue(byte: impl Fn(u32) -> u8) -> Vec<String> {
    let long = |ea: u32| (0..4).fold(0u32, |v, k| v << 8 | u32::from(byte(ea + k)));
    let mut out = Vec::new();
    let mut vcb = long(0x358);
    while vcb != 0 && out.len() < 16 {
        let len = byte(vcb + 44).min(27);
        let name: Vec<u8> = (0..u32::from(len)).map(|k| byte(vcb + 45 + k)).collect();
        out.push(mac_core::hfs_read::mac_roman(&name));
        vcb = long(vcb);
    }
    out
}

/// The G3's mounted volumes ([`volume_queue`]), read through the
/// processor's translation once data translation is on, as `ppc-g3`'s own
/// tests read it.
pub(super) fn g3_volumes(mac: &mut Mac) -> Vec<String> {
    let Mac::G3(g) = mac else {
        panic!("not the G3");
    };
    let m = &mut g.g3;
    for _ in 0..1_000_000 {
        if m.cpu.msr & 0x10 != 0 {
            break;
        }
        m.run(100);
    }
    let m = &*m;
    let byte = |ea: u32| -> u8 {
        m.cpu
            .translate_peek(ea, ppc_core::Access::Read, |pa| {
                (0..4).fold(0, |v, k| {
                    v << 8 | u32::from(m.bus.peek8(pa + k).unwrap_or(0))
                })
            })
            .and_then(|pa| m.bus.peek8(pa))
            .unwrap_or(0)
    };
    volume_queue(byte)
}

/// The Drives page's rows as a person fills them on a Beige G3: the Mac OS
/// 9.2.2 disk as **Hard disk** (ATA), the "SCSI Test" disk at SCSI 2 and a
/// new formatted 20 MB disk at SCSI 5, the profile saved and loaded again.
/// All three volumes mount, and the flat SCSI disk is tracked for writing
/// back. With a System on both, a G3 with fresh
/// parameter RAM and the Start-up disk on Automatic starts from the SCSI
/// disk: the ROM tries SCSI before ATA (the setting itself is in
/// `the_beige_g3_starts_from_the_disk_the_profile_names`). Ejecting
/// SCSI 2 leaves the ATA rows as they were, and the G3 then starts from
/// its ATA disk with the new volume beside it (scratch copies; skipped
/// without the files).
#[test]
fn the_beige_g3_mounts_scsi_disks_beside_its_ata_start_up_disk() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = g3_profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing Power Macintosh G3 ROM");
        return;
    }
    let ata_src = config::resolve("disks/G3_9.2.2_Sparse_2047MB_ID0.hda");
    let scsi_src = config::resolve("disks/SCSI_TEST_8GB.hda");
    let driver_src = config::resolve("disks/apple_scsi_driver.bin");
    if !mac_core::fixtures::exists(&ata_src) || !mac_core::fixtures::exists(&scsi_src) {
        return;
    }
    let Ok(driver) = mac_core::fixtures::read(&driver_src) else {
        return;
    };
    let scratch = mac_core::fixtures::ScratchDir::new("g3-app-ata-scsi");
    let file = |name: &str| scratch.join(name).to_string_lossy().into_owned();
    mac_core::fixtures::copy(
        mac_core::fixtures::locate(&ata_src),
        scratch.join("ata.hda"),
    )
    .expect("copy the ATA disk");
    mac_core::fixtures::copy(
        mac_core::fixtures::locate(&scsi_src),
        scratch.join("scsi2.hda"),
    )
    .expect("copy the SCSI disk");
    let blank = mac_core::hda::blank_hda(&driver, 20);
    std::fs::write(scratch.join("scsi5.hda"), &blank).unwrap();
    p.scsi_hd = Some(file("ata.hda"));
    p.set_scsi_disk(2, Some(file("scsi2.hda")));
    p.set_scsi_disk(5, Some(file("scsi5.hda")));
    // Saved and loaded again, the rows are the same.
    let saved = scratch.join("g3.toml");
    config::save(&saved, &p).expect("the profile saves");
    let p = config::load(&saved).expect("and loads");
    assert_eq!(p.scsi_hd.as_deref(), Some(file("ata.hda").as_str()));
    assert_eq!(
        p.scsi_disks().into_iter().map(|d| d.0).collect::<Vec<_>>(),
        [0, 2, 5]
    );
    assert!(validate::check(&p)
        .iter()
        .all(|i| i.severity != validate::Severity::Block));
    // To the Finder: the volumes in the File Manager's order (the start-up
    // volume first) and the blocks read from the ATA disk.
    let start = |p: &Profile| {
        let (mut mac, media, warn) = build_machine(p).expect("builds");
        assert!(warn.is_empty(), "{warn:?}");
        // Only the flat disk is tracked; the sparse ones are used in place.
        assert_eq!(media.hd.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [5]);
        let mut frames = 0;
        while !mac.finder_running() {
            for _ in 0..120 {
                mac.step_frame();
            }
            frames += 120;
            assert!(frames < 12_000, "no Finder after {frames} frames");
        }
        for _ in 0..600 {
            mac.step_frame();
        }
        assert!(mac.fault().is_none());
        let volumes = g3_volumes(&mut mac);
        // The flat disk is the one the app would write back (a write to
        // it through MESH is checked in the test above).
        assert_eq!(mac.hd_data(5).map(<[u8]>::len), Some(media.hd[0].1.len));
        let Mac::G3(g) = &mac else {
            panic!("not the G3");
        };
        let mesh = &g.g3.bus.mesh;
        assert!(mesh.scsi_commands[5] > 0);
        assert_eq!(mesh.timeouts[5], 0, "ID 5 always answered");
        assert!(g.g3.bus.ata[0].drives[1].is_none());
        let ata = g.g3.bus.ata[0].drives[0].as_ref().expect("the ATA disk");
        (volumes, ata.blocks_read, mesh.scsi_commands[2])
    };
    let (volumes, ata_reads, id2) = start(&p);
    assert_eq!(volumes, ["SCSI Test", "Untitled", "untitled"]);
    assert!(id2 > 1000, "started from SCSI 2: {id2} commands");
    assert!(ata_reads > 100, "the ATA volume was mounted: {ata_reads}");

    // Eject on SCSI 2 (what `hd.2.eject` does to the profile): the ATA rows
    // are as they were, and the G3 starts from its ATA disk.
    let mut q = p.clone();
    q.set_scsi_disk(2, None);
    assert_eq!((&q.scsi_hd, &q.scsi_hd2), (&p.scsi_hd, &p.scsi_hd2));
    assert_eq!(
        q.scsi_disks().into_iter().map(|d| d.0).collect::<Vec<_>>(),
        [0, 5]
    );
    // Started from ATA, the new volume at SCSI 5 mounts beside it: the
    // driver posts its disk-inserted event for a disk that is not the
    // start-up disk only with its mark in the partition map
    // (`hda::DRIVER_MARK`), which `blank_hda` once left out.
    let (volumes, ata_reads, id2) = start(&q);
    assert_eq!(volumes, ["untitled", "Untitled"]);
    assert!(ata_reads > 1000, "started from ATA: {ata_reads}");
    assert_eq!(id2, 0);
}

/// With a System on an ATA disk, on a SCSI disk and on a disk on a PCI SCSI
/// card (at the same ID), and blank parameter RAM, the Beige G3 starts from
/// the one the profile's Start-up disk names; the ROM alone takes the SCSI
/// one (the test above). The same for a SCSI disk at the last ID and, when
/// its image is there, the CD (Mac OS 9.0.4's). Told by which disk the
/// system is read from (scratch copies; skipped without the files, and the
/// card left out without its ROM).
#[test]
fn the_beige_g3_starts_from_the_disk_the_profile_names() {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let mut p = g3_profile();
    if !p.rom_path().is_file() {
        mac_core::fixtures::skip("missing Power Macintosh G3 ROM");
        return;
    }
    let ata = config::resolve("disks/G3_9.2.2_Sparse_2047MB_ID0.hda");
    let scsi = config::resolve("disks/SCSI_TEST_8GB.hda");
    if !mac_core::fixtures::exists(&ata) || !mac_core::fixtures::exists(&scsi) {
        return;
    }
    let scratch = mac_core::fixtures::ScratchDir::new("g3-app-startup");
    let copy = |src: &std::path::Path, name: &str| {
        let to = scratch.join(name);
        mac_core::fixtures::copy(mac_core::fixtures::locate(src), &to).expect("copy a disk");
        to.to_string_lossy().into_owned()
    };
    p.scsi_hd = Some(copy(&ata, "ata.hda"));
    p.set_scsi_disk(2, Some(copy(&scsi, "scsi2.hda")));
    p.set_scsi_disk(6, Some(copy(&scsi, "scsi6.hda")));
    let mut choices = vec![("hd", 0), ("scsi:2", 1), ("scsi:6", 3)];
    let cd = config::resolve(
        "disks/Macintosh/System Software/Installation CD/Mac_OS_9.0.4_English-International.iso",
    );
    if mac_core::fixtures::exists(&cd) {
        let cd = mac_core::fixtures::locate(&cd);
        p.scsi_cd
            .insert("3".into(), cd.to_string_lossy().into_owned());
        choices.push(("cd", 4));
    }
    p.slots.pci.insert("B1".into(), "scsi-53c875".into());
    if config::pci_card_rom(&p, "B1").is_ok() {
        let disks = [("2".to_string(), copy(&scsi, "card2.hda"))].into();
        p.slots.pci_scsi.insert("B1".into(), disks);
        choices.push(("pci-scsi:B1:2", 2));
    } else {
        mac_core::fixtures::skip("missing the scsi-53c875 card's expansion ROM");
        p.slots.pci.remove("B1");
    }
    for (choice, disk) in choices {
        // New copies each time: a volume the last start left mounted would
        // be checked, which reads as much as starting from it.
        copy(&ata, "ata.hda");
        copy(&scsi, "scsi2.hda");
        copy(&scsi, "scsi6.hda");
        if p.slots.pci.contains_key("B1") {
            copy(&scsi, "card2.hda");
        }
        p.boot_device = choice.into();
        let (mut mac, _, warn) = build_machine(&p).expect("builds");
        assert!(warn.is_empty(), "{warn:?}");
        // Blocks read from ATA, commands to SCSI 2, blocks read on the
        // card, commands to SCSI 6 and blocks read from the CD, until one
        // of them is far past what looking at the disk takes.
        let counts = |mac: &mut Mac| {
            let Mac::G3(g) = mac else {
                panic!("not the G3");
            };
            let ata = g.g3.bus.ata[0].drives[0].as_ref().expect("the ATA disk");
            let (ata, mesh) = (ata.blocks_read, g.g3.bus.mesh.scsi_commands);
            let cd = g.g3.bus.ata[1].drives[0].as_ref();
            let cd = cd.map_or(0, |d| d.blocks_read);
            let card = g.g3.pci_card("B1").and_then(|c| c.scsi());
            let card = card.map_or(0, |s| s.targets.blocks_read);
            [
                ata >= 20_000,
                mesh[2] >= 1_000,
                card >= 20_000,
                mesh[6] >= 1_000,
                cd >= 5_000,
            ]
        };
        let mut frames = 0;
        while counts(&mut mac) == [false; 5] {
            mac.step_frame();
            frames += 1;
            assert!(frames < 6_000, "{choice}: no start-up disk was read");
        }
        assert_eq!(
            counts(&mut mac),
            [0, 1, 2, 3, 4].map(|k| k == disk),
            "{choice}"
        );
    }
}
