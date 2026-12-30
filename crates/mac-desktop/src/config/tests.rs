#[test]
fn a_state_is_named_after_its_profile_and_the_time() {
    let at = chrono::NaiveDate::from_ymd_opt(2026, 12, 12)
        .unwrap()
        .and_hms_opt(18, 5, 32)
        .unwrap();
    assert_eq!(
        state_file_name("G4_OSX_8GB", at),
        "G4_OSX_8GB 2026-12-12 18.05.32.state"
    );
}

#[test]
fn a_state_s_name_leaves_out_what_windows_refuses() {
    let at = chrono::NaiveDate::from_ymd_opt(2026, 12, 19)
        .unwrap()
        .and_hms_opt(9, 48, 53)
        .unwrap();
    let name = "Power Macintosh 8500/120 (120 MHz, 64 MB, 13-inch display)";
    assert_eq!(
        state_file_name(name, at),
        "Power Macintosh 8500-120 (120 MHz, 64 MB, 13-inch display) 2026-12-19 09.48.53.state"
    );
    assert_eq!(file_safe(r#"a<b>c:d"e\f|g?h*i. "#), "a-b-c-d-e-f-g-h-i");
    assert_eq!(file_safe("..."), "state");
    let quick = quick_state_path(name);
    assert_eq!(quick.parent(), Some(states_dir().as_path()));
    assert_eq!(
        quick.file_name().unwrap(),
        "quick-Power Macintosh 8500-120 (120 MHz, 64 MB, 13-inch display).state"
    );
}

/// The Beige G3's choices become its ROM's start-up record, only for a
/// drive that has something in it, and on no other model.
#[test]
fn the_beige_g3s_start_up_disk_goes_into_its_pram_record() {
    let mut p = model_profile(model_info("g3beige").unwrap());
    let record = |p: &mut Profile, choice: &str| {
        p.boot_device = choice.into();
        startup_record(p)
    };
    for choice in ["", "hd", "cd", "scsi:2", "scsi:5"] {
        assert_eq!(record(&mut p, choice), None, "{choice:?} with no drives");
    }
    p.scsi_hd = Some("ata.hda".into());
    p.set_scsi_cd(3, Some("disc.iso".into()));
    p.set_scsi_disk(5, Some("scsi.hda".into()));
    assert_eq!(record(&mut p, "hd"), Some([0, 0, 0x20, 0]));
    assert_eq!(record(&mut p, "cd"), Some([1, 0, 0x20, 0]));
    assert_eq!(record(&mut p, "scsi:5"), Some([0x28, 1, 0, 0]));
    // A disk on a SCSI card, by the slot's PCI device number.
    p.slots.pci.insert("B1".into(), "scsi-53c875".into());
    assert_eq!(record(&mut p, "pci-scsi:B1:3"), None, "no disk there");
    let disks = [("3".to_string(), "card.hda".to_string())].into();
    p.slots.pci_scsi.insert("B1".into(), disks);
    assert_eq!(record(&mut p, "pci-scsi:B1:3"), Some([0x18, 1, 14, 0]));
    assert_eq!(record(&mut p, "pci-scsi:C1:3"), None, "no card there");
    assert_eq!(boot_device_path(&p), None, "Open Firmware's stays");
    for choice in [
        "",
        "scsi:2",
        "scsi:0",
        "scsi:7",
        "pci-scsi:A1:5",
        "/AAPL,ROM",
    ] {
        assert_eq!(record(&mut p, choice), None, "{choice:?}");
    }
    p.model = "g3bw".into();
    assert_eq!(record(&mut p, "hd"), None);
}

#[test]
fn the_start_up_disk_choice_reads_back_and_resolves_per_model() {
    for text in [
        "",
        "hd",
        "cd",
        "pci-scsi:3:2",
        "scsi:5",
        r"/pci@f2000000/@13/@0:,\\:tbxi",
    ] {
        assert_eq!(BootChoice::parse(text).setting(), text);
    }
    assert_eq!(
        BootChoice::parse("pci-scsi:4:6"),
        BootChoice::PciScsi {
            slot: "4".into(),
            id: 6
        }
    );
    let mut g4 = model_profile(model_info("g4sawtooth").unwrap());
    assert_eq!(boot_device_path(&g4), None);
    g4.boot_device = "pci-scsi:2:1".into();
    assert_eq!(
        boot_device_path(&g4).as_deref(),
        Some(r"/pci@f2000000/@12/@1:,\\:tbxi")
    );
    g4.boot_device = "hd".into();
    assert_eq!(boot_device_path(&g4).as_deref(), Some(r"hd:,\\:tbxi"));
    g4.boot_device = "pci-scsi:9:0".into();
    assert_eq!(boot_device_path(&g4), None, "no such slot");
    // `boot-device` on the Beige G3 takes only an Open Firmware path; the
    // SE has none.
    let mut g3 = model_profile(model_info("g3beige").unwrap());
    g3.boot_device = "pci-scsi:A1:0".into();
    assert_eq!(boot_device_path(&g3), None);
    g3.boot_device = "/AAPL,ROM".into();
    assert_eq!(boot_device_path(&g3).as_deref(), Some("/AAPL,ROM"));
    let se = Profile {
        boot_device: "hd".into(),
        ..Default::default()
    };
    assert_eq!(boot_device_path(&se), None);
    // Kept in the profile's file only when set.
    g4.boot_device = "hd".into();
    let text = toml::to_string(&g4).unwrap();
    assert!(text.contains("boot_device = \"hd\""), "{text}");
    let back: Profile = toml::from_str(&text).unwrap();
    assert_eq!(back.boot_device, "hd");
    assert!(!toml::to_string(&Profile::default())
        .unwrap()
        .contains("boot_device"));
}

#[test]
fn the_g4s_agp_rage_128_is_on_unless_the_profile_says_otherwise() {
    // On by default, in a new profile and in one written before the
    // setting (none in the file), and not written while on.
    assert!(Profile::default().slots.agp_video);
    let old: Profile = toml::from_str(
        "model = \"g4sawtooth\"
[slots.pci]
4 = \"voodoo4\"
",
    )
    .unwrap();
    assert!(old.slots.agp_video);
    assert!(old.g4_config().agp_video);
    assert!(!toml::to_string_pretty(&old).unwrap().contains("agp_video"));
    // Off: written, read back, and given to the G4's wiring.
    let mut p = old;
    p.slots.agp_video = false;
    let text = toml::to_string_pretty(&p).unwrap();
    assert!(text.contains("agp_video = false"), "{text}");
    let back: Profile = toml::from_str(&text).unwrap();
    assert_eq!(back, p);
    assert!(!back.g4_config().agp_video);
    // The AGP card: the Rage 128 unless the profile names the Radeon
    // 7500; written only when named; an unknown name is an error (the
    // profile check refuses it) and the Rage 128 meanwhile.
    assert_eq!(p.clone().g4_config().agp_device, 0x524C);
    assert!(!toml::to_string_pretty(&p).unwrap().contains("gpu ="));
    let radeon: Profile = toml::from_str(
        "model = \"g4sawtooth\"
[slots]
gpu = \"radeon7500\"
",
    )
    .unwrap();
    assert_eq!(g4_agp_device(&radeon), Ok(0x5157));
    assert_eq!(radeon.g4_config().agp_device, 0x5157);
    assert!(radeon.g4_config().agp_video);
    let text = toml::to_string_pretty(&radeon).unwrap();
    assert!(text.contains("gpu = \"radeon7500\""), "{text}");
    assert_eq!(toml::from_str::<Profile>(&text).unwrap(), radeon);
    let mut bad = radeon.clone();
    bad.slots.gpu = "geforce2".into();
    assert!(g4_agp_device(&bad)
        .unwrap_err()
        .contains("rage128, radeon7500"));
    assert_eq!(bad.g4_config().agp_device, 0x524C);
    // The G3's on-board video: there unless the profile says false,
    // and written only when it says something.
    let mut g3 = Profile {
        model: "g3beige".into(),
        ..Profile::default()
    };
    assert!(g3_onboard_video(&g3) && own_video(&g3));
    assert!(!toml::to_string_pretty(&g3)
        .unwrap()
        .contains("onboard_video"));
    g3.slots.onboard_video = Some(false);
    let text = toml::to_string_pretty(&g3).unwrap();
    assert!(text.contains("onboard_video = false"), "{text}");
    let g3_back: Profile = toml::from_str(&text).unwrap();
    assert!(!g3_onboard_video(&g3_back) && !own_video(&g3_back));
    // Each machine's own key: the G4 does not read the G3's.
    let g4 = Profile {
        model: "g4sawtooth".into(),
        slots: g3_back.slots.clone(),
        ..Profile::default()
    };
    assert!(own_video(&g4));
    assert_eq!(back.slots.pci.get("4").map(String::as_str), Some("voodoo4"));
}

use super::*;

/// A Power Mac has one CD-ROM drive: a disc mounted at another ID
/// replaces the one there (it was ignored behind the lower ID), and
/// the hard disks stay. A 68k Mac keeps a CD-ROM at each ID.
#[test]
fn a_power_mac_has_one_cd_drive() {
    let mut p = model_profile(model_info("g4sawtooth").unwrap());
    p.scsi_hd = Some("disks/a.hda".into());
    p.set_scsi_cd(2, Some("first.toast".into()));
    p.set_scsi_cd(3, Some("second.iso".into()));
    assert_eq!(p.scsi_cds(), [(3, "second.iso".to_string())]);
    assert_eq!(p.g3_cd().as_deref(), Some("second.iso"));
    assert_eq!(p.power_mac_cd_id(), 3);
    assert_eq!(p.scsi_hd.as_deref(), Some("disks/a.hda"));
    p.set_scsi_cd(3, None);
    assert_eq!(p.g3_cd(), None);
    assert_eq!(p.power_mac_cd_id(), POWER_MAC_CD_ID);
    let mut q = model_profile(model_info("quadra700").unwrap());
    q.set_scsi_cd(2, Some("a.iso".into()));
    q.set_scsi_cd(3, Some("b.iso".into()));
    assert_eq!(q.scsi_cds().len(), 2);
}

/// Each model keeps its own PRAM file, and an image written by a build
/// that stored the traditional bytes at `$00` is read in the new order
/// with its Memory control panel flag intact.
#[test]
fn pram_files_are_per_model_and_old_images_are_migrated() {
    assert_ne!(pram_path("quadra700"), pram_path("classic"));
    assert!(pram_path("quadra700").ends_with("pram-quadra700.bin"));
    assert!(pram_path("../x").ends_with("pram-x.bin"));
    assert_ne!(pram_path("se"), legacy_pram_path());

    let mut old = vec![0u8; 256];
    old[0] = 0xA8; // SPValid where the old builds kept it
    old[9] = 0x77;
    old[0x13] = 0x4C;
    old[0x8A] = 0x45;
    let p = pram_from_bytes(old).expect("an old image is accepted");
    assert_eq!(
        (p[0x10], p[0x19], p[0x0B], p[0x8A]),
        (0xA8, 0x77, 0x4C, 0x45)
    );
    assert_eq!(&p[..8], &[0; 8]);
    assert_eq!(&p[0x0C..0x10], &[0; 4], "no made-up signature");
    // An image in the new order is taken as it is.
    assert_eq!(pram_from_bytes(p.to_vec()), Some(p));
    // Incomplete or blank files are not PRAM.
    assert_eq!(pram_from_bytes(vec![0xA8; 20]), None);
    assert_eq!(pram_from_bytes(vec![0; 256]), None);
}

#[test]
fn old_profiles_load_unchanged_and_new_tables_stay_out_of_the_file() {
    // A profile as written before the video/slots/network/audio tables.
    let old = "name = \"Macintosh Classic\"
model = \"classic\"
ram_kb = 4096
scsi_hd = \"disks/a.hda\"
speed = 2
";
    let p: Profile = toml::from_str(old).unwrap();
    assert_eq!((p.video.clone(), p.fpu), (VideoCfg::default(), false));
    assert!(p.audio.enabled && p.slots.nubus.is_empty() && !p.network.ethernet);
    let text = toml::to_string_pretty(&p).unwrap();
    for t in ["[video]", "[slots]", "[network]", "[audio]", "fpu"] {
        assert!(!text.contains(t), "{t} written for a default: {text}");
    }
}

#[test]
fn a_crt_size_is_read_written_and_left_out_when_unset() {
    let mut p = Profile::default();
    assert_eq!(p.crt_size(), None);
    assert!(!toml::to_string_pretty(&p).unwrap().contains("crt"));
    p.crt = "1280x1024".into();
    let back: Profile = toml::from_str(&toml::to_string_pretty(&p).unwrap()).unwrap();
    assert_eq!(back.crt_size(), Some((1280, 1024)));
    for bad in ["", "1280", "axb", "10x10", "99999x600"] {
        p.crt = bad.into();
        assert_eq!(p.crt_size(), None, "{bad:?}");
    }
    p.crt = " 800 X 600 ".trim().into();
    assert_eq!(p.crt_size(), Some((800, 600)));
}

#[test]
fn pci_cards_round_trip_and_stay_out_of_profiles_without_them() {
    let text = "model = \"g3beige\"
[slots.pci]
A1 = \"usb\"
B1 = \"scsi-53c875\"
[slots.pci_rom]
B1 = \"roms/PowerPC/expansion/scsi.rom\"
[slots.pci_scsi.B1]
0 = \"disks/pci.hda\"
";
    let p: Profile = toml::from_str(text).unwrap();
    assert_eq!(p.slots.pci.get("A1").map(String::as_str), Some("usb"));
    assert_eq!(
        p.slots
            .pci_scsi
            .get("B1")
            .and_then(|d| d.get("0"))
            .map(String::as_str),
        Some("disks/pci.hda")
    );
    assert!(p.slots.pci_rom.contains_key("B1"));
    assert!(p.slots.nubus.is_empty());
    let out = toml::to_string_pretty(&p).unwrap();
    assert!(out.contains("[slots.pci]"), "{out}");
    let back: Profile = toml::from_str(&out).unwrap();
    assert_eq!(back.slots, p.slots);
    let plain = toml::to_string_pretty(&Profile::default()).unwrap();
    assert!(!plain.contains("pci"), "{plain}");
}

/// `sharp`: left out of a profile while off, read back when on.
#[test]
fn sharp_scaling_round_trips_and_is_off_by_default() {
    let mut p = Profile::default();
    assert!(!p.sharp);
    assert!(!toml::to_string_pretty(&p).unwrap().contains("sharp"));
    p.sharp = true;
    let out = toml::to_string_pretty(&p).unwrap();
    assert!(out.contains("sharp = true"), "{out}");
    let back: Profile = toml::from_str(&out).unwrap();
    assert!(back.sharp);
}

/// The scale is Fit unless a profile says otherwise; the two new
/// switches are left out of a profile while off and read back when on;
/// every scale's name survives a profile.
#[test]
fn the_scale_defaults_to_fit_and_the_view_switches_round_trip() {
    let p = Profile::default();
    assert_eq!(p.scale, "fit");
    let out = toml::to_string_pretty(&p).unwrap();
    assert!(!out.contains("nearest") && !out.contains("pointer_follows_scale"));
    // A profile from before, with its scale written, keeps it.
    let old: Profile = toml::from_str("model = \"se\"\nscale = \"2x\"\n").unwrap();
    assert_eq!(old.scale, "2x");
    assert!(!old.nearest && !old.pointer_follows_scale);
    for name in ["fit", "integer", "stretch", "1x", "2x", "desktop"] {
        let mut q = Profile {
            scale: name.into(),
            nearest: true,
            pointer_follows_scale: true,
            ..Profile::default()
        };
        let text = toml::to_string_pretty(&q).unwrap();
        assert!(text.contains("nearest = true"), "{text}");
        assert!(text.contains("pointer_follows_scale = true"), "{text}");
        q = toml::from_str(&text).unwrap();
        assert_eq!(q.scale, name);
        assert_eq!(crate::menu::Scale::from_name(&q.scale).name(), name);
        assert!(q.nearest && q.pointer_follows_scale);
    }
}

/// `[slots] anubus_3d`: on by default and written only when off; a
/// 3dfx card in a slot leaves the engine out.
#[test]
fn the_anubus_displays_3d_engine_is_on_unless_turned_off_or_a_3dfx_card_is_there() {
    let mut p = Profile::default();
    assert!(p.slots.anubus_3d && anubus_3d(&p));
    assert!(!toml::to_string_pretty(&p).unwrap().contains("anubus_3d"));
    let old: Profile =
        toml::from_str("model = \"g4sawtooth\"\n[slots.pci]\n2 = \"anubus-gfx\"\n").unwrap();
    assert!(anubus_3d(&old), "a profile from before the setting");
    for card in ["voodoo2", "voodoo4", "voodoo5"] {
        p.slots.pci.insert("4".into(), card.into());
        assert!(!anubus_3d(&p), "{card}");
    }
    p.slots.pci.insert("4".into(), "usb".into());
    assert!(anubus_3d(&p));
    p.slots.anubus_3d = false;
    let text = toml::to_string_pretty(&p).unwrap();
    assert!(text.contains("anubus_3d = false"), "{text}");
    let back: Profile = toml::from_str(&text).unwrap();
    assert!(!anubus_3d(&back));
}

/// `[slots] anubus_3d_pair`: off by default and written only when
/// on; nothing without the engine.
#[test]
fn the_anubus_3d_engine_is_a_pair_only_when_the_profile_says() {
    let mut p = Profile::default();
    assert!(!anubus_3d_pair(&p));
    assert!(!toml::to_string_pretty(&p)
        .unwrap()
        .contains("anubus_3d_pair"));
    p.slots.anubus_3d_pair = true;
    assert!(anubus_3d_pair(&p));
    let text = toml::to_string_pretty(&p).unwrap();
    assert!(text.contains("anubus_3d_pair = true"), "{text}");
    let back: Profile = toml::from_str(&text).unwrap();
    assert!(anubus_3d_pair(&back));
    p.slots.anubus_3d = false;
    assert!(!anubus_3d_pair(&p), "no engine, no pair");
    p.slots.anubus_3d = true;
    p.slots.pci.insert("3".into(), "voodoo2".into());
    assert!(!anubus_3d_pair(&p), "a 3dfx card does the 3D");
}

/// `[slots] anubus_3d_texture_mb`: 16 MB a TMU unless the profile
/// says, written only then, and one of the sizes there are.
#[test]
fn the_anubus_3d_engines_texture_memory_is_16_mb_unless_the_profile_says() {
    let mut p = Profile::default();
    assert_eq!(anubus_3d_texture_mb(&p), 16);
    assert!(!toml::to_string_pretty(&p).unwrap().contains("texture_mb"));
    for (asked, mb) in [
        (4, 4),
        (8, 8),
        (16, 16),
        (32, 32),
        (3, 4),
        (20, 32),
        (999, 32),
    ] {
        p.slots.anubus_3d_texture_mb = asked;
        let text = toml::to_string_pretty(&p).unwrap();
        assert!(
            text.contains(&format!("anubus_3d_texture_mb = {asked}")),
            "{text}"
        );
        let back: Profile = toml::from_str(&text).unwrap();
        assert_eq!(anubus_3d_texture_mb(&back), mb, "{asked}");
    }
}

/// `[slots] anubus_size`: written only when set, read back as a size
/// the card takes, and an error for anything else.
#[test]
fn the_anubus_displays_start_up_size_round_trips() {
    let mut p = Profile::default();
    assert_eq!(anubus_size(&p), None);
    assert!(!toml::to_string_pretty(&p).unwrap().contains("anubus_size"));
    p.slots.anubus_size = "2560x1080".into();
    let text = toml::to_string_pretty(&p).unwrap();
    assert!(text.contains("anubus_size = \"2560x1080\""), "{text}");
    let back: Profile = toml::from_str(&text).unwrap();
    assert_eq!(anubus_size(&back), Some(Ok((2560, 1080))));
    for (text, size) in [
        (" 1920 X 1080 ", Some((1920, 1080))),
        ("5120x1440", Some((5120, 1440))),
        ("641x480", None),
        ("6000x1000", None),
        ("1920", None),
        ("big", None),
    ] {
        p.slots.anubus_size = text.into();
        assert_eq!(anubus_size(&p).unwrap().ok(), size, "{text}");
    }
}

/// `[slots] voodoo2_raster`: written only when not the CPU, read back,
/// and the CPU for a name it does not know.
#[test]
fn the_voodoo2_rasteriser_round_trips_and_defaults_to_the_cpu() {
    let mut p: Profile = toml::from_str(
        "model = \"g4sawtooth\"
[slots]
voodoo2_raster = \"compute\"
[slots.pci]
2 = \"voodoo2\"
",
    )
    .unwrap();
    assert_eq!(voodoo2_raster(&p), RasterBackend::GpuCompute);
    let out = toml::to_string_pretty(&p).unwrap();
    let back: Profile = toml::from_str(&out).unwrap();
    assert_eq!(back.slots, p.slots, "{out}");
    for b in RasterBackend::ALL {
        p.slots.voodoo2_raster = voodoo2_raster_setting(b);
        assert_eq!(voodoo2_raster(&p), b);
    }
    p.slots.voodoo2_raster = voodoo2_raster_setting(RasterBackend::Cpu);
    assert!(!toml::to_string_pretty(&p)
        .unwrap()
        .contains("voodoo2_raster"));
    p.slots.voodoo2_raster = "fast".into();
    assert_eq!(voodoo2_raster(&p), RasterBackend::Cpu);
}

/// `[slots] radeon_3d`: the host GPU unless the profile says `"cpu"`
/// (written only then), read back, and the GPU for a name it does not
/// know.
#[test]
fn the_radeon_3d_backend_round_trips_and_defaults_to_the_gpu() {
    let mut p: Profile = toml::from_str(
        "model = \"g4sawtooth\"
[slots]
gpu = \"radeon7500\"
radeon_3d = \"cpu\"
",
    )
    .unwrap();
    assert_eq!(radeon_3d(&p), Radeon3dBackend::Cpu);
    let out = toml::to_string_pretty(&p).unwrap();
    let back: Profile = toml::from_str(&out).unwrap();
    assert_eq!(back.slots, p.slots, "{out}");
    for b in Radeon3dBackend::ALL {
        p.slots.radeon_3d = radeon_3d_setting(b);
        assert_eq!(radeon_3d(&p), b);
    }
    p.slots.radeon_3d = radeon_3d_setting(Radeon3dBackend::Gpu);
    assert!(!toml::to_string_pretty(&p).unwrap().contains("radeon_3d"));
    p.slots.radeon_3d = "fast".into();
    assert_eq!(radeon_3d(&p), Radeon3dBackend::Gpu);
}

#[test]
fn the_new_tables_parse_with_partial_contents() {
    let text = "model = \"quadra800\"
fpu = true
[video]
width = 1024
height = 768
depth = 16
[slots.nubus]
9 = \"color-video\"
A = \"ethernet\"
[network]
ethernet = true
ethernet_bridge = \"\"
serial_ip = \"\"
[audio]
sample_rate = 44100
";
    let p: Profile = toml::from_str(text).unwrap();
    assert_eq!(
        (p.video.width, p.video.depth, p.video.vram_kb),
        (1024, 16, 0)
    );
    assert_eq!(p.slots.nubus.get("A").map(String::as_str), Some("ethernet"));
    assert!(p.fpu && p.network.ethernet && p.audio.enabled);
    // Keys that were never used (an older profile's) are ignored when
    // read and gone when it is written again.
    let written = toml::to_string_pretty(&p).unwrap();
    for gone in ["sample_rate", "ethernet_bridge", "serial_ip"] {
        assert!(!written.contains(gone), "{gone} in {written}");
    }
    let back: Profile = toml::from_str(&written).unwrap();
    assert_eq!(back, p);
}

/// Quickstart's CPU families: every model in exactly one, in the
/// catalog's order, and each family's default model.
#[test]
fn every_model_is_in_one_cpu_group() {
    let want: [(&str, &[&str]); 4] = [
        (
            "68000",
            &["mac128k", "mac512k", "macplus", "se", "sefdhd", "classic"],
        ),
        (
            "68030",
            &[
                "se30",
                "iix",
                "iicx",
                "iici",
                "iisi",
                "classicii",
                "lcii",
                "lciii",
            ],
        ),
        (
            "68040",
            &[
                "quadra700",
                "quadra900",
                "quadra950",
                "quadra650",
                "quadra800",
                "centris610",
                "quadra610",
                "centris650",
                "lc580",
            ],
        ),
        (
            "PowerPC",
            &[
                "pm6100",
                "pm7100",
                "pm8100",
                "pm8500",
                "g3beige",
                "g3bw",
                "g4yikes",
                "g4sawtooth",
            ],
        ),
    ];
    assert_eq!(want.map(|(g, _)| g), CPU_GROUPS);
    for (group, ids) in want {
        let got: Vec<&str> = MODELS
            .iter()
            .filter(|m| cpu_group(m.cpu) == group)
            .map(|m| m.id)
            .collect();
        assert_eq!(got, ids, "{group}");
    }
    // Each family's default is an emulated model of that family.
    for g in CPU_GROUPS {
        let id = cpu_group_default(g);
        assert!(model_info(id).is_some_and(|m| m.available), "{g}: {id}");
        assert_eq!(model_cpu_group(id), g);
    }
    let total: usize = want.iter().map(|(_, ids)| ids.len()).sum();
    assert_eq!(total, MODELS.len(), "a model in no group");
    assert_eq!(cpu_group("68020"), "68030");
    assert_eq!(cpu_group("604e"), "PowerPC");
}

#[test]
fn the_model_table_names_canonical_roms_and_seeds_only_runnable_models() {
    let hdr = |id: &str| mac_core::rom_db::primary_for(id).map(|e| e.header);
    assert_eq!(hdr("iici"), Some(0x368C_ADFE));
    assert_eq!(hdr("quadra700"), Some(0x420D_BFF3));
    assert_eq!(hdr("quadra800"), Some(0xF1AC_AD13));
    assert_eq!(hdr("quadra650"), Some(0xF1AC_AD13));
    for m in MODELS {
        // Models whose ROM has a registry entry name the file by its
        // checksum (the New World boot ROMs, the G4's and the Blue and
        // White G3's, have no Apple checksum header: they are known by
        // their CRC32 and keep the updater's version name).
        if let Some(e) = mac_core::rom_db::primary_for(m.id).filter(|e| e.word_sum) {
            assert!(
                m.rom_file
                    .to_uppercase()
                    .contains(&format!("{:08X}", e.header)),
                "{} names its ROM by the checksum",
                m.id
            );
        }
    }
    // The Quadra 800: the Wombat ROM it shares with the 650, 16 MB, its
    // built-in Ethernet.
    let q = model_profile(model_info("quadra800").unwrap());
    assert_eq!((q.ram_kb, q.video.depth, q.fpu), (16384, 8, true));
    assert_eq!(
        q.rom.as_deref(),
        Some("roms/68040/MacQuadra650_F1ACAD13.rom")
    );
    assert!(q.network.ethernet && q.wombat().is_some() && q.is_quadra());
    // The Centris 610: the same ROM, a 68LC040 (no FPU), 8 MB
    // (the board's 4 and one SIMM).
    let c = model_profile(model_info("centris610").unwrap());
    assert_eq!((c.ram_kb, c.fpu), (8192, false));
    assert_eq!(c.rom, q.rom);
    assert!(c.is_quadra() && c.network.ethernet);
    for id in ["quadra610", "centris650"] {
        let p = model_profile(model_info(id).unwrap());
        assert!(p.fpu && p.wombat().is_some() && p.rom == q.rom, "{id}");
    }
    // The three base profiles (SE, Classic), the 128K, 512K, Plus,
    // SE FDHD, SE/30, IIx, IIcx, IIci, IIsi, Classic II, LC II, LC III, Quadra 700,
    // 900, 950, 650 and 800, Centris 610, Quadra 610, Centris 650, LC 580,
    // Power Macintosh 6100, 7100, 8100 and 8500, Beige G3 and G4
    // (the Blue and White G3 and the G4 on its board among them), plus
    // the runnable era presets (`presets`), the 6100's, 7100's, 8100's
    // and 8500's among them.
    assert_eq!(default_profiles().len(), 58);
    // The 6100, 7100 and 8100: the PDM ROM, 40 MB, 640x480, no
    // Ethernet, their own PRAM files.
    for id in ["pm6100", "pm7100", "pm8100"] {
        let (_, p) = default_profiles()
            .into_iter()
            .find(|(f, _)| *f == format!("{id}.toml"))
            .expect("seeded");
        assert!(p.is_pdm() && !p.is_pm8500(), "{id}");
        assert_eq!(
            p.rom.as_deref(),
            Some("roms/PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom")
        );
        assert_eq!((p.ram_kb, p.video.width, p.video.height), (40960, 640, 480));
        assert!(!p.network.ethernet);
    }
    let (_, fdhd) = default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "sefdhd.toml")
        .expect("an SE FDHD profile is seeded");
    assert_eq!(fdhd.model(), Model::SeFdhd);
    // The Quadra 900: the 700's ROM, 16 MB, its DAFB at 640x480x8,
    // its own PRAM file.
    let (_, q900) = default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "quadra900.toml")
        .expect("a Quadra 900 profile is seeded");
    assert!(q900.is_quadra() && q900.is_quadra900());
    assert_eq!(
        (q900.ram_kb, q900.video.width, q900.video.depth, q900.fpu),
        (16384, 640, 8, true)
    );
    assert_eq!(
        q900.rom.as_deref(),
        Some("roms/68040/Quadra700-900_420DBFF3.rom")
    );
    assert!(!q900.network.ethernet && q900.slots.nubus.is_empty());
    assert!(pram_path("quadra900").ends_with("pram-quadra900.bin"));
    let g3 = model_profile(model_info("g3beige").unwrap());
    assert_eq!((g3.ram_kb, g3.scsi_hd.is_some()), (65536, false));
    assert_eq!(
        g3.rom.as_deref(),
        Some("roms/PowerPC/PowerMacG3_79D68D63.rom")
    );
    let (file, q700) = default_profiles()
        .into_iter()
        .find(|(f, _)| *f == "quadra700.toml")
        .expect("a Quadra 700 preset is seeded");
    assert_eq!(file, "quadra700.toml");
    assert_eq!((q700.model.as_str(), q700.ram_kb), ("quadra700", 8192));
    assert!(q700.is_quadra() && !q700.is_quadra900() && !q700.is_iici());
    assert_eq!(
        q700.rom.as_deref(),
        Some("roms/68040/Quadra700-900_420DBFF3.rom")
    );
    assert!(!q700.network.ethernet, "no Ethernet yet");
}

#[test]
fn profiles_round_trip_through_toml() {
    for (_, p) in default_profiles() {
        let text = toml::to_string_pretty(&p).unwrap();
        let back: Profile = toml::from_str(&text).unwrap();
        assert_eq!(back, p);
    }
}

#[test]
fn the_shared_folder_takes_the_second_slot_on_a_power_mac_and_a_free_id_elsewhere() {
    let mut p = Profile::default();
    p.set_scsi_disk(0, Some("boot.hda".into()));
    p.scsi_cd.insert("1".into(), "cd.iso".into());
    assert_eq!(p.shared_folder_slot(), Some(2));
    assert_eq!(p.shared_folder(), None);
    p.set_scsi_disk(2, Some("share.hda".into()));
    p.host_folders.insert("2".into(), "C:/share".into());
    assert_eq!(
        p.shared_folder().map(|(i, f)| (i, f.as_str())),
        Some((2, "C:/share"))
    );
    // Another image at the ID ends the link.
    p.set_scsi_disk(2, Some("other.hda".into()));
    assert_eq!(p.shared_folder(), None);
    for id in 0..7 {
        p.set_scsi_disk(id, Some("x.hda".into()));
    }
    assert_eq!(p.shared_folder_slot(), None);
    p.model = "g3beige".into();
    assert_eq!(p.shared_folder_slot(), Some(1));
    p.model = "g4sawtooth".into();
    assert_eq!(p.shared_folder_slot(), Some(1));
}

#[test]
fn scsi_disks_cover_ids_zero_to_six() {
    let mut p = Profile::default();
    p.set_scsi_disk(0, Some("a.hda".into()));
    p.set_scsi_disk(1, Some("b.hfv".into()));
    p.set_scsi_disk(3, Some("c.hda".into()));
    p.set_scsi_disk(9, Some("x".into())); // no such ID: kept but ignored
    let ids: Vec<u8> = p.scsi_disks().iter().map(|d| d.0).collect();
    assert_eq!(ids, [0, 1, 3]);
    p.set_scsi_disk(1, None);
    assert_eq!(p.scsi_disk(1), None);
    assert_eq!(p.scsi_disk(3).map(String::as_str), Some("c.hda"));
    let text = toml::to_string_pretty(&p).unwrap();
    assert_eq!(toml::from_str::<Profile>(&text).unwrap(), p);
}

#[test]
fn missing_fields_take_defaults() {
    let p: Profile = toml::from_str("model = \"classic\"\nram_kb = 2048\n").unwrap();
    assert_eq!(p.model(), Model::Classic);
    assert_eq!(p.ram_kb, 2048);
    assert!(p.fast_boot);
    assert_eq!(p.speed, 1);
}

#[test]
fn paths_are_stored_relative_to_the_repo() {
    let abs = repo_root().join("disks").join("x.dsk");
    assert_eq!(store_path(&abs), "disks/x.dsk");
    assert_eq!(resolve("disks/x.dsk"), abs);
    let outside = if cfg!(windows) {
        "C:/elsewhere/y.dsk"
    } else {
        "/elsewhere/y.dsk"
    };
    assert_eq!(store_path(Path::new(outside)), outside);
}

#[test]
fn extensions_are_appended_only_when_missing() {
    let add = |p: &str, e: &str| with_default_extension(PathBuf::from(p), e);
    assert_eq!(
        add("disks/Floppy", "dsk"),
        PathBuf::from("disks/Floppy.dsk")
    );
    assert_eq!(add("disks/Disk", "hda"), PathBuf::from("disks/Disk.hda"));
    assert_eq!(
        add("disks/Floppy.img", "dsk"),
        PathBuf::from("disks/Floppy.img")
    );
    assert_eq!(add("disks/x.hfv", "hda"), PathBuf::from("disks/x.hfv"));
}

#[test]
fn sensitivity_defaults_and_round_trips() {
    let p = Profile::default();
    assert_eq!(p.mouse_sensitivity, 0.5);
    assert!(p.status_bar && p.printer && !p.localtalk);
    assert_eq!(p.localtalk_port, 9500);
    let q: Profile = toml::from_str(
        "mouse_sensitivity = 0.25
status_bar = false
",
    )
    .unwrap();
    assert_eq!((q.mouse_sensitivity, q.status_bar), (0.25, false));
    assert!(SENSITIVITIES.contains(&DEFAULT_SENSITIVITY));
}

#[test]
fn fnv_detects_changes() {
    assert_ne!(fnv(b"abc"), fnv(b"abd"));
    assert_eq!(fnv(b""), 0xcbf2_9ce4_8422_2325);
}

/// PRAM and NVRAM files of older builds move from `configs/` to
/// `pram/`; a file already there is kept, and profiles stay.
#[test]
fn pram_files_move_out_of_configs() {
    let base = std::env::temp_dir().join(format!("anubus-pram-move-{}", std::process::id()));
    let (from, to) = (base.join("configs"), base.join("pram"));
    std::fs::create_dir_all(&from).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    for name in [
        "pram-se.bin",
        "pram.bin",
        "nvram-g4sawtooth.bin",
        "se.toml",
        "pram-iici.bin",
    ] {
        std::fs::write(from.join(name), b"old").unwrap();
    }
    std::fs::write(to.join("pram-iici.bin"), b"new").unwrap();
    move_pram_files(&from, &to);
    for name in ["pram-se.bin", "pram.bin", "nvram-g4sawtooth.bin"] {
        assert!(
            to.join(name).exists() && !from.join(name).exists(),
            "{name}"
        );
    }
    assert!(from.join("se.toml").exists());
    assert_eq!(std::fs::read(to.join("pram-iici.bin")).unwrap(), b"new");
    assert!(from.join("pram-iici.bin").exists(), "not overwritten");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn rom_search_paths_are_added_to_roms() {
    let p = Profile {
        rom_search: vec![
            "fixtures".into(),
            std::env::temp_dir().to_string_lossy().into_owned(),
        ],
        ..Profile::default()
    };
    let roots = rom_roots(&p);
    assert_eq!(roots.len(), 3);
    assert!(roots[0].ends_with("roms"));
    assert!(roots[1].ends_with("fixtures"));
    assert_eq!(roots[2], std::env::temp_dir());
}

/// The models without a floppy drive the emulator drives: the F12 pages
/// leave out their floppy rows (the Blue and White G3, the G4 (PCI
/// Graphics) and the LC 580 used to show them).
#[test]
fn only_models_with_a_floppy_drive_show_one() {
    let without = [
        "g4sawtooth",
        "g3bw",
        "g4yikes",
        "lc580",
        "pm8500",
        "pm6100",
        "pm7100",
        "pm8100",
    ];
    for m in MODELS {
        let p = model_profile(m);
        assert_eq!(p.has_floppy(), !without.contains(&m.id), "{}", m.id);
    }
}

/// Fast boot (and Skip chime) is offered only where it does something:
/// the compact Macs and the Mac II family, whose start-up reports when it
/// first reads its disk.
#[test]
fn fast_boot_is_offered_where_the_start_up_reports_its_disk() {
    let with = [
        "mac128k",
        "mac512k",
        "macplus",
        "se",
        "sefdhd",
        "classic",
        "se30",
        "iix",
        "iicx",
        "iici",
        "iisi",
        "classicii",
        "lcii",
        "lciii",
    ];
    for m in MODELS {
        let p = model_profile(m);
        assert_eq!(p.has_fast_boot(), with.contains(&m.id), "{}", m.id);
        assert!(p.fast_floppy, "on by default");
        assert_eq!(p.has_fast_floppy(), m.id == "sefdhd", "{}", m.id);
    }
}

/// Where the app keeps its files: `ANUBUS_HOME`, else the nearest folder
/// at or above the executable with `configs/` or `roms/` (a copied app
/// with its folders, or a build in the checkout's `target/`), else the
/// checkout it was built from, else the executable's folder.
#[test]
fn the_data_folder_follows_the_executable_before_the_checkout() {
    let tmp = mac_core::fixtures::ScratchDir::new("data-root");
    let t = tmp.path();
    let checkout = t.join("checkout");
    std::fs::create_dir_all(checkout.join("configs")).unwrap();
    // A copy with its folders beside it.
    let portable = t.join("Anubus");
    std::fs::create_dir_all(portable.join("roms")).unwrap();
    let exe = portable.join("mac-desktop.exe");
    assert_eq!(data_root(None, Some(&exe), &checkout), portable);
    // A build in the checkout's target/: the checkout, found upwards.
    let built = checkout.join("target").join("release").join("mac-desktop");
    assert_eq!(data_root(None, Some(&built), &checkout), checkout);
    // Built elsewhere, nothing beside it: the checkout.
    let elsewhere = t.join("out").join("release").join("mac-desktop");
    assert_eq!(data_root(None, Some(&elsewhere), &checkout), checkout);
    // And with the checkout gone: the executable's folder.
    let gone = t.join("no-such-checkout");
    assert_eq!(
        data_root(None, Some(&elsewhere), &gone),
        t.join("out").join("release")
    );
    // ANUBUS_HOME first; empty means unset.
    let home = t.join("home");
    assert_eq!(data_root(Some(home.clone()), Some(&exe), &checkout), home);
    assert_eq!(
        data_root(Some(PathBuf::new()), Some(&exe), &checkout),
        portable
    );
}

/// The test matrix's profiles are in a folder of their own: the app's list
/// of configurations leaves them out, and `--profile` still finds them.
#[test]
fn the_test_matrix_profiles_are_found_by_name_but_not_listed() {
    let dir = configs_dir().join("matrix");
    let matrix = dir.join("matrix-05-quadra700-7.5.3.toml");
    for name in [
        "matrix-05-quadra700-7.5.3",
        "matrix-05-quadra700-7.5.3.toml",
    ] {
        assert_eq!(find_profile(name), Some(matrix.clone()), "{name}");
    }
    assert_eq!(
        find_profile("classic-7.0.1"),
        Some(configs_dir().join("classic-7.0.1.toml"))
    );
    assert_eq!(find_profile("no-such-profile"), None);
    let listed = list_profiles();
    assert!(listed
        .iter()
        .any(|(p, _)| p.ends_with("classic-7.0.1.toml")));
    for (path, p) in listed {
        assert!(!path.starts_with(&dir), "{path:?}");
        assert!(!p.name.starts_with("Matrix "), "{path:?}: {}", p.name);
    }
}

/// A built-in configuration is the one that ships, whatever the file of its
/// name in `configs/` holds, survives as the last one used, and is not a
/// file Save would write to.
#[test]
fn a_built_in_configuration_does_not_come_from_its_file() {
    for (file, shipped) in builtin_profiles() {
        let path = builtin_path(file);
        let mut p = load(&path).unwrap_or_else(|e| panic!("{file}: {e}"));
        // (A ROM that is not there is left to the scan.)
        p.rom.clone_from(&shipped.rom);
        assert_eq!(p, *shipped, "{file}");
        assert!(is_builtin(&path) && !path.starts_with(configs_dir()));
        assert_eq!(resolve(&store_path(&path)), path, "{file}: as `.last`");
    }
    // The names the SE's and Classic's entries had still load, as `.last`.
    for (old, model) in [("se-6.0.3", "se"), ("classic-7.0.1", "classic")] {
        let p = load(&builtin_path(&format!("{old}.toml"))).expect(old);
        assert!(p.model == model && p.scsi_hd.is_none() && p.floppy1.is_none());
    }
    assert!(!is_builtin(&configs_dir().join("quadra700.toml")));
    assert!(load(&builtin_path("G4_OSX_8GB.toml")).is_err());
}

/// Every configuration the Quickstart offers starts with empty drives, and
/// there is one for each model that runs. Resetting to the model's defaults
/// adds no disk, and keeps one the user mounted.
#[test]
fn the_quickstart_s_configurations_name_no_disk() {
    fn empty(p: &Profile) -> bool {
        p.floppy1.is_none()
            && p.floppy2.is_none()
            && p.scsi_disks().is_empty()
            && p.ata_hd.is_none()
            && p.scsi_extra.is_empty()
            && p.scsi_cd.is_empty()
            && p.host_folders.is_empty()
            && p.slots.pci_scsi.is_empty()
    }
    for (file, p) in builtin_profiles() {
        assert!(empty(p), "{file} names a disk");
    }
    for m in MODELS.iter().filter(|m| m.available) {
        let mine = |(_, p): &&(&str, Profile)| p.model == m.id;
        let (file, p) = builtin_profiles().iter().find(mine).expect(m.id);
        assert_eq!(*p, model_profile(m), "{file} is not the {}'s default", m.id);
        let mut d = p.clone();
        crate::defaults::reset_to_defaults(&mut d, m.id, &Default::default());
        assert!(empty(&d), "{}: reset added a disk", m.id);
        d.scsi_hd = Some("disks/mine.hda".into());
        crate::defaults::reset_to_defaults(&mut d, m.id, &Default::default());
        assert_eq!(d.scsi_hd.as_deref(), Some("disks/mine.hda"), "{}", m.id);
    }
}

/// Each kind of media dialog opens where a file was last chosen for it, in
/// the next session too, until that folder is gone.
#[test]
fn media_dialogs_remember_their_folder() {
    let dir = mac_core::fixtures::ScratchDir::new("dialog-dirs");
    let file = dir.join(".folders");
    let (floppies, cds) = (dir.join("Applications"), dir.join("CD images"));
    std::fs::create_dir_all(&floppies).unwrap();
    std::fs::create_dir_all(&cds).unwrap();
    assert_eq!(dialog_dir_in(&file, "floppy"), None);
    remember_dialog_dir_in(&file, "floppy", &floppies.join("a.dsk"));
    remember_dialog_dir_in(&file, "cd", &cds.join("b.iso"));
    assert_eq!(dialog_dir_in(&file, "floppy"), Some(floppies.clone()));
    assert_eq!(dialog_dir_in(&file, "cd"), Some(cds.clone()));
    assert_eq!(dialog_dir_in(&file, "hard-disk"), None);
    remember_dialog_dir_in(&file, "floppy", &cds.join("c.dsk"));
    assert_eq!(dialog_dir_in(&file, "floppy"), Some(cds.clone()));
    std::fs::remove_dir_all(&cds).unwrap();
    assert_eq!(dialog_dir_in(&file, "cd"), None, "the folder is gone");
    std::fs::write(&file, "not a table").unwrap();
    assert_eq!(dialog_dir_in(&file, "floppy"), None);
}
