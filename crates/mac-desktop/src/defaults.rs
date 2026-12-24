//! Each machine's default configuration, and the ROMs a scan of the ROM
//! folders matched to them.
//!
//! A default configuration is `config::model_profile` of the model table's
//! entry: RAM, screen, drives, ROM and disk paths relative to the
//! repository. [`machine_defaults`] describes it with the storage the
//! machine has and the file its PRAM (or NVRAM) is kept in.
//!
//! The ROM scan (`mac_core::rom_db::scan_tree`) identifies every image by its
//! header checksum and CRC32, whatever the file is called; [`matched_roms`]
//! keeps, for each model, the best usable one. [`fill_rom`] writes a match
//! into a profile by one of two rules ([`RomFill`]): a ROM path that is
//! empty or names no file is always filled; a path to a file that is not a
//! usable ROM of the model is replaced only when asked for (Apply Matched
//! ROMs to Defaults). A path to a usable ROM, which may be a revision chosen
//! on purpose, is never replaced.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mac_core::rom_db::{self, RomReport};

use crate::config::{self, Profile};

/// The best usable ROM found for each model id.
pub type RomMatches = BTreeMap<&'static str, PathBuf>;

/// Which ROM paths [`fill_rom`] may replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RomFill {
    /// Only a path that is empty or names no file.
    EmptyOrMissing,
    /// Also a path to a file that is not a usable ROM of the model (another
    /// machine's ROM, a bad dump, an unknown image).
    Unusable,
}

/// What a model starts with when nothing else is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineDefaults {
    pub model: &'static str,
    pub name: &'static str,
    pub available: bool,
    pub ram_kb: usize,
    /// Width, height, bits per pixel.
    pub screen: (u32, u32, u8),
    /// The drive controllers and what they take.
    pub storage: &'static str,
    /// Where the PRAM (Power Macs: the NVRAM) is kept, relative to the
    /// repository.
    pub pram_file: String,
    /// The canonical ROM file, relative to the repository.
    pub rom: String,
    /// The start-up disk the profile names, if any.
    pub disk: Option<String>,
}

impl MachineDefaults {
    /// One line for the F12 window: `128 KB; 512x342, 1-bit; IWM ...; PRAM in pram/pram-mac128k.bin`.
    pub fn line(&self) -> String {
        let (w, h, depth) = self.screen;
        format!(
            "{}; {w}x{h}, {depth}-bit; {}; {} in {}",
            config::ram_text(self.ram_kb),
            self.storage,
            if matches!(
                self.model,
                "pm8500" | "g3beige" | "g3bw" | "g4yikes" | "g4sawtooth"
            ) {
                "NVRAM"
            } else {
                "PRAM"
            },
            self.pram_file
        )
    }
}

/// The drive controllers of a model as emulated.
pub fn storage(model: &str) -> &'static str {
    match model {
        "mac128k" | "mac512k" => "IWM, two 400K drives; no SCSI",
        "macplus" => "IWM, two 800K drives; SCSI (NCR 5380)",
        "se" => "IWM, two 800K drives; SCSI (NCR 5380), IDs 0-6",
        "sefdhd" => {
            "SWIM, an internal and an external SuperDrive (400K, 800K, 1.44 MB); SCSI (NCR 5380), IDs 0-6"
        }
        "classic" => "SuperDrive (800K, 1.44 MB) and a second drive; SCSI (NCR 5380), IDs 0-6",
        "iici" | "iisi" | "se30" | "iix" | "iicx" => {
            "two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 5380), IDs 0-6"
        }
        "classicii" | "lcii" => {
            "SuperDrive (400K, 800K, 1.44 MB) and an external drive; SCSI (NCR 5380), IDs 0-6"
        }
        "lciii" => "SuperDrive (400K, 800K, 1.44 MB, SWIM); SCSI (NCR 5380), IDs 0-6",
        "quadra650" | "quadra800" | "centris650" | "centris610" | "quadra610" => {
            "SuperDrive (400K, 800K, 1.44 MB); SCSI (NCR 53C96), IDs 0-6"
        }
        "quadra700" => {
            "two floppy drives (400K, 800K, 1.44 MB); SCSI (NCR 53C96), IDs 0-6"
        }
        "quadra900" | "quadra950" => {
            "two floppy drives on the SWIM IOP (400K, 800K, 1.44 MB); SCSI (two NCR 53C96), IDs 0-6"
        }
        "lc580" => "SCSI (NCR 53C96), IDs 0-6, a CD-ROM drive at ID 3; no floppy (its SWIM2 is not emulated)",
        "pm8500" => {
            "SCSI on two buses: internal (MESH) and external (53C94), IDs 0-6, a CD-ROM drive at ID 3; no floppy (its SWIM3 is not emulated)"
        }
        "pm6100" | "pm7100" => "SCSI (Curio's 53C94), IDs 0-6, a CD-ROM drive at ID 3; no floppy (its SWIM3 is not emulated)",
        "pm8100" => {
            "SCSI on two buses: internal (the second 53C94) and external (Curio's 53C94, IDs ticked External), IDs 0-6, a CD-ROM drive at ID 3; no floppy (its SWIM3 is not emulated)"
        }
        "g3beige" => "ATA (two disks), ATAPI CD-ROM; floppy (MFM, 1.44 MB)",
        "g3bw" | "g4yikes" => {
            "Ultra ATA hard disks (master and slave), ATAPI CD-ROM on the built-in ATA bus; no floppy"
        }
        "g4sawtooth" => "ATA (master and slave), ATAPI CD-ROM; no floppy",
        _ => "SCSI",
    }
}

/// The file a model's PRAM or NVRAM is kept in (in `config::pram_dir`).
pub fn pram_file_name(model: &str) -> String {
    match model {
        "g3beige" => "nvram-g3beige.bin".into(),
        "g3bw" => "nvram-g3bw.bin".into(),
        "g4yikes" => "nvram-g4yikes.bin".into(),
        "g4sawtooth" => "nvram-g4sawtooth.bin".into(),
        "pm8500" => "nvram-pm8500.bin".into(),
        _ => format!("pram-{model}.bin"),
    }
}

/// The default configuration of a model in the table (`config::MODELS`).
pub fn machine_defaults(model: &str) -> Option<MachineDefaults> {
    let info = config::model_info(model)?;
    let p = config::model_profile(info);
    let screen = if p.video.width == 0 {
        // The compact Macs' built-in screen.
        (512, 342, 1)
    } else {
        (p.video.width, p.video.height, p.video.depth)
    };
    Some(MachineDefaults {
        model: info.id,
        name: info.name,
        available: info.available,
        ram_kb: p.ram_kb,
        screen,
        storage: storage(info.id),
        pram_file: format!("pram/{}", pram_file_name(info.id)),
        rom: format!("roms/{}", info.rom_file),
        disk: p.scsi_hd.clone(),
    })
}

/// For each model, the best usable ROM among the scanned ones: a verified
/// one, else a known alternate revision.
pub fn matched_roms(reports: &[RomReport]) -> RomMatches {
    config::MODELS
        .iter()
        .filter_map(|m| {
            let best = rom_db::pick_best(reports.to_vec(), m.id);
            best.status
                .usable()
                .then_some(best.path)
                .flatten()
                .map(|p| (m.id, p))
        })
        .collect()
}

/// Write the ROM matched to the profile's model into it, by the `mode`
/// rule. The new path (relative to the repository when inside it) when
/// the profile changed.
pub fn fill_rom(p: &mut Profile, matches: &RomMatches, mode: RomFill) -> Option<String> {
    let found = matches.get(p.model.as_str())?;
    let replace = match p.rom.as_deref().map(str::trim) {
        None | Some("") => true,
        Some(rom) => {
            let path = config::resolve(rom);
            !path.is_file()
                || (mode == RomFill::Unusable
                    && !rom_db::check_file(Some(&p.model), &path).status.usable())
        }
    };
    let new = config::store_path(found);
    if !replace || p.rom.as_deref() == Some(new.as_str()) {
        return None;
    }
    p.rom = Some(new.clone());
    Some(new)
}

/// A model's default profile with a ROM that is there: its canonical file,
/// else the one the scan matched to it, else none (the best ROM found when
/// it starts).
pub fn default_profile(model: &str, matches: &RomMatches) -> Option<Profile> {
    let mut p = config::model_profile(config::model_info(model)?);
    fill_rom(&mut p, matches, RomFill::EmptyOrMissing);
    if p.rom
        .as_deref()
        .is_some_and(|r| !config::resolve(r).is_file())
    {
        p.rom = None;
    }
    Some(p)
}

/// Switch the profile to another model: its hardware (RAM, ROM, screen,
/// FPU, network, the G4's processor card) becomes the model's default; the
/// name and the drives are kept.
pub fn switch_model(d: &mut Profile, model: &str, matches: &RomMatches) {
    let Some(def) = default_profile(model, matches) else {
        return;
    };
    d.model = def.model;
    d.ram_kb = def.ram_kb;
    d.rom = def.rom;
    d.fpu = def.fpu;
    d.video = def.video;
    d.network = def.network;
    d.g4_preset = def.g4_preset;
    d.cpu_mhz = def.cpu_mhz;
    d.cpu_card = def.cpu_card;
}

/// Reset the profile to `model`'s default configuration, keeping its name,
/// description and drives (floppies, SCSI and ATA disks, CDs, host folders,
/// the start-up disk choice). The model's default disk is taken only when
/// the profile has no drive at all.
pub fn reset_to_defaults(d: &mut Profile, model: &str, matches: &RomMatches) {
    let Some(mut p) = default_profile(model, matches) else {
        return;
    };
    let has_drives = d.floppy1.is_some()
        || d.floppy2.is_some()
        || !d.scsi_disks().is_empty()
        || d.ata_hd.is_some()
        || !d.scsi_cds().is_empty()
        || !d.host_folders.is_empty();
    p.name = std::mem::take(&mut d.name);
    p.description = std::mem::take(&mut d.description);
    if has_drives {
        p.floppy1 = d.floppy1.take();
        p.floppy2 = d.floppy2.take();
        p.scsi_hd = d.scsi_hd.take();
        p.scsi_hd2 = d.scsi_hd2.take();
        p.ata_hd = d.ata_hd.take();
        p.scsi_extra = std::mem::take(&mut d.scsi_extra);
        p.scsi_cd = std::mem::take(&mut d.scsi_cd);
        p.host_folders = std::mem::take(&mut d.host_folders);
        p.boot_device = std::mem::take(&mut d.boot_device);
        p.startup_scsi_id = d.startup_scsi_id;
    }
    *d = p;
}

/// The dialog a fill gives, if any: none when no default profile changed
/// (the ROM table's Rescan says nothing then).
pub fn fill_notice(filled: &[(String, String)]) -> Option<String> {
    (!filled.is_empty()).then(|| fill_report(filled))
}

/// Fill the ROM of every default profile (the files `config::default_profiles`
/// writes) in `dir` by the `mode` rule, saving each one that changed.
/// `(file, new ROM path)` for each.
pub fn apply_to_default_profiles(
    dir: &Path,
    matches: &RomMatches,
    mode: RomFill,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (file, _) in config::default_profiles() {
        let path = dir.join(file);
        let Ok(mut p) = config::load(&path) else {
            continue;
        };
        if let Some(rom) = fill_rom(&mut p, matches, mode) {
            if config::save(&path, &p).is_ok() {
                out.push((file.to_string(), rom));
            }
        }
    }
    out
}

/// The machines a scanned ROM runs, for the scan's list: its family and
/// the models of the table it belongs to (`None` for an unknown image).
pub fn rom_machines(r: &RomReport) -> Option<String> {
    let entry = r.entry?;
    let names: Vec<String> = entry
        .models
        .iter()
        .filter_map(|id| config::model_info(id))
        .map(|m| {
            if m.available {
                m.name.to_string()
            } else {
                format!("{}, not emulated yet", m.name)
            }
        })
        .collect();
    let family = entry.family().label();
    Some(if names.is_empty() {
        family.to_string()
    } else {
        format!("{family} for the {}", names.join("; "))
    })
}

/// What a scan found and what it filled in, for the Scan ROMs notice.
pub fn fill_report(filled: &[(String, String)]) -> String {
    if filled.is_empty() {
        return "No default configuration needed a ROM.".into();
    }
    filled
        .iter()
        .map(|(file, rom)| format!("configs/{file}: ROM set to {rom}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use mac_core::fixtures::ScratchDir;
    use mac_core::rom_db::RomFamily;

    /// A 68k ROM image whose header is its word sum (`rom_db::check` takes
    /// it as that ROM when the registry has no CRC32 for it).
    fn forged_68k(size: usize, header: u32) -> Vec<u8> {
        let mut v = vec![0u8; size];
        let mut rest = header;
        let mut i = 4;
        while rest > 0 {
            let w = rest.min(0xFFFF);
            v[i..i + 2].copy_from_slice(&(w as u16).to_be_bytes());
            rest -= w;
            i += 2;
        }
        v[..4].copy_from_slice(&header.to_be_bytes());
        v
    }

    #[test]
    fn every_runnable_machine_has_a_complete_default_configuration() {
        type Row = (
            &'static str,
            usize,
            (u32, u32, u8),
            &'static str,
            Option<&'static str>,
        );
        let rows: [Row; 31] = [
            ("mac128k", 128, (512, 342, 1), "pram-mac128k.bin", None),
            ("mac512k", 512, (512, 342, 1), "pram-mac512k.bin", None),
            (
                "macplus",
                4096,
                (512, 342, 1),
                "pram-macplus.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            ("se", 4096, (512, 342, 1), "pram-se.bin", None),
            ("sefdhd", 4096, (512, 342, 1), "pram-sefdhd.bin", None),
            ("classic", 4096, (512, 342, 1), "pram-classic.bin", None),
            (
                "se30",
                8192,
                (512, 342, 1),
                "pram-se30.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "iix",
                8192,
                (640, 480, 8),
                "pram-iix.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "iicx",
                8192,
                (640, 480, 8),
                "pram-iicx.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "iici",
                8192,
                (640, 480, 8),
                "pram-iici.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "iisi",
                8192,
                (640, 480, 8),
                "pram-iisi.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "classicii",
                4096,
                (512, 342, 1),
                "pram-classicii.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "lcii",
                4096,
                (640, 480, 8),
                "pram-lcii.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "lciii",
                4096,
                (640, 480, 8),
                "pram-lciii.bin",
                Some("disks/Quadra_2047MB_ID1.hda"),
            ),
            (
                "quadra700",
                8192,
                (640, 480, 8),
                "pram-quadra700.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "quadra900",
                16384,
                (640, 480, 8),
                "pram-quadra900.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "quadra950",
                16384,
                (640, 480, 8),
                "pram-quadra950.bin",
                Some("disks/System_7.0.1.hda"),
            ),
            (
                "quadra650",
                16384,
                (640, 480, 8),
                "pram-quadra650.bin",
                Some("disks/Quadra_2047MB_ID1.hda"),
            ),
            (
                "quadra800",
                16384,
                (640, 480, 8),
                "pram-quadra800.bin",
                Some("disks/Quadra_2047MB_ID1.hda"),
            ),
            (
                "centris610",
                8192,
                (640, 480, 8),
                "pram-centris610.bin",
                Some("disks/Quadra_2047MB_ID1.hda"),
            ),
            (
                "quadra610",
                8192,
                (640, 480, 8),
                "pram-quadra610.bin",
                Some("disks/Quadra_2047MB_ID1.hda"),
            ),
            (
                "centris650",
                16384,
                (640, 480, 8),
                "pram-centris650.bin",
                Some("disks/Quadra_2047MB_ID1.hda"),
            ),
            (
                "lc580",
                8192,
                (640, 480, 8),
                "pram-lc580.bin",
                Some("disks/Quadra_2047MB_ID1.hda"),
            ),
            (
                "pm6100",
                40960,
                (640, 480, 8),
                "pram-pm6100.bin",
                Some("disks/Startup_7.5.3.hfv"),
            ),
            (
                "pm7100",
                40960,
                (640, 480, 8),
                "pram-pm7100.bin",
                Some("disks/Startup_7.5.3.hfv"),
            ),
            (
                "pm8100",
                40960,
                (640, 480, 8),
                "pram-pm8100.bin",
                Some("disks/Startup_7.5.3.hfv"),
            ),
            (
                "pm8500",
                65536,
                (640, 480, 8),
                "nvram-pm8500.bin",
                Some("disks/Startup_7.5.3.hfv"),
            ),
            ("g3beige", 65536, (640, 480, 8), "nvram-g3beige.bin", None),
            ("g3bw", 131_072, (640, 480, 8), "nvram-g3bw.bin", None),
            ("g4yikes", 131_072, (640, 480, 8), "nvram-g4yikes.bin", None),
            (
                "g4sawtooth",
                131_072,
                (800, 600, 8),
                "nvram-g4sawtooth.bin",
                None,
            ),
        ];
        let runnable: Vec<&str> = config::MODELS
            .iter()
            .filter(|m| m.available)
            .map(|m| m.id)
            .collect();
        assert_eq!(runnable, rows.map(|r| r.0), "one row per runnable model");
        for (id, ram, screen, pram, disk) in rows {
            let d = machine_defaults(id).expect(id);
            assert!(d.available, "{id}");
            assert_eq!(
                (d.ram_kb, d.screen, d.disk.as_deref()),
                (ram, screen, disk),
                "{id}"
            );
            assert_eq!(d.pram_file, format!("pram/{pram}"), "{id}");
            // The file the app really keeps it in.
            let real = match id {
                "g3beige" | "g3bw" | "g4yikes" => config::g3_nvram_path_for(id),
                "g4sawtooth" => config::g4_nvram_path(),
                "pm8500" => config::pm8500_nvram_path(),
                _ => config::pram_path(id),
            };
            assert_eq!(real, config::pram_dir().join(pram), "{id}");
            // Relative paths, a ROM in the registry for the model, storage named.
            assert!(
                d.rom.starts_with("roms/") && !Path::new(&d.rom).is_absolute(),
                "{id}"
            );
            let e = rom_db::primary_for(id).expect("a ROM in the registry");
            assert!(e.models.contains(&id), "{id}");
            assert!(
                !d.storage.is_empty() && d.storage != "SCSI",
                "{id}: {}",
                d.storage
            );
            assert!(d.line().contains(&config::ram_text(ram)), "{}", d.line());
            // The default profile is valid as it stands.
            let p = default_profile(id, &RomMatches::new()).unwrap();
            assert_eq!((p.model.as_str(), p.ram_kb), (id, ram));
            let issues = crate::validate::config_blockers(&p);
            assert!(issues.is_empty(), "{id}: {issues:?}");
            // Every runnable model has a seeded configuration.
            assert!(
                config::default_profiles()
                    .iter()
                    .any(|(_, p)| p.model == id),
                "{id} seeded"
            );
        }
        // The 128K has no SCSI; the Power Macs keep NVRAM, not PRAM.
        assert!(machine_defaults("mac128k")
            .unwrap()
            .storage
            .contains("no SCSI"));
        assert!(machine_defaults("g4sawtooth")
            .unwrap()
            .line()
            .contains("NVRAM in pram/nvram-g4sawtooth.bin"));
    }

    /// A model that does not run yet is described, not seeded, and refused
    /// with its reason; none is at present (the 7100 and 8100 were the
    /// last), so every model is seeded and has no reason.
    #[test]
    fn models_that_do_not_run_are_described_but_refused() {
        for m in config::MODELS {
            let d = machine_defaults(m.id).expect(m.id);
            let seeded = config::default_profiles()
                .iter()
                .any(|(_, p)| p.model == m.id);
            if m.available {
                assert!(d.available && seeded, "{}", m.id);
                assert!(config::not_emulated_why(m.id).is_none(), "{}", m.id);
                continue;
            }
            assert!(!d.available && !seeded, "{}", m.id);
            assert!(
                config::not_emulated_why(m.id).is_some(),
                "{}: a reason",
                m.id
            );
            let err = crate::build_machine(&default_profile(m.id, &RomMatches::new()).unwrap())
                .err()
                .expect("refused");
            assert!(err.contains("is not emulated yet"), "{}: {err}", m.id);
        }
        // Every model the table lists has a ROM the scanner knows.
        for m in config::MODELS {
            assert!(rom_db::primary_for(m.id).is_some(), "{}", m.id);
        }
    }

    #[test]
    fn a_scan_matches_each_rom_to_the_machines_it_runs_whatever_its_name() {
        let dir = ScratchDir::new("rom-match");
        // The first Quadra 800 ROM (known by header only) under a name that
        // says nothing, and a header-only Beige G3 revision.
        let q800 = forged_68k(0x10_0000, 0xF1A6_F343);
        std::fs::write(dir.join("unnamed.bin"), &q800).unwrap();
        let mut g3 = vec![0u8; 0x40_0000];
        g3[..4].copy_from_slice(&0x78FD_B784u32.to_be_bytes());
        std::fs::create_dir_all(dir.join("deep/er")).unwrap();
        std::fs::write(dir.join("deep/er/rom.rom"), &g3).unwrap();
        let scan = rom_db::scan_tree(&[dir.path().to_path_buf()]);
        assert_eq!(scan.len(), 2, "{scan:?}");
        let m = matched_roms(&scan);
        // The first Wombat ROM also ran the Centris 610 and 650.
        for id in ["quadra800", "centris610", "centris650"] {
            assert_eq!(m.get(id), Some(&dir.join("unnamed.bin")), "{id}");
        }
        assert_eq!(m.get("g3beige"), Some(&dir.join("deep/er/rom.rom")));
        assert_eq!(m.len(), 4, "{m:?}");
        let g3_row = scan.iter().find(|r| r.header == Some(0x78FD_B784)).unwrap();
        assert_eq!(g3_row.entry.map(|e| e.family()), Some(RomFamily::OldWorld));
        let text = rom_machines(g3_row).unwrap();
        assert!(
            text.contains("Old World") && text.contains("Power Macintosh G3 (Beige)"),
            "{text}"
        );
        let q_row = scan.iter().find(|r| r.header == Some(0xF1A6_F343)).unwrap();
        let text = rom_machines(q_row).unwrap();
        assert!(
            text.contains("Quadra 800") && !text.contains("not emulated"),
            "{text}"
        );
    }

    #[test]
    fn real_roms_fill_every_runnable_machine_when_present() {
        let roms = config::repo_root().join("roms");
        if !mac_core::fixtures::exists(roms.join("MacSE_B2E362A8.rom")) {
            return;
        }
        let m = matched_roms(&rom_db::scan_tree(&[roms]));
        // The 128K and 512K share one ROM, the Quadras another.
        for (model, header) in [
            ("mac128k", 0x28BA_61CE),
            ("mac512k", 0x28BA_61CE),
            ("macplus", 0x4D1F_8172),
            ("se", 0xB2E3_62A8),
            ("sefdhd", 0xB306_E171),
            ("classic", 0xA49F_9914),
            ("se30", 0x9722_1136),
            ("iix", 0x9722_1136),
            ("iicx", 0x9722_1136),
            ("iici", 0x368C_ADFE),
            ("iisi", 0x36B7_FB6C),
            ("classicii", 0x3193_670E),
            ("lcii", 0x35C2_8F5F),
            ("lciii", 0xECBB_C41C),
            ("quadra700", 0x420D_BFF3),
            ("quadra900", 0x420D_BFF3),
            ("quadra950", 0x3DC2_7823),
            ("quadra650", 0xF1AC_AD13),
            ("quadra800", 0xF1AC_AD13),
            ("centris610", 0xF1AC_AD13),
            ("quadra610", 0xF1AC_AD13),
            ("centris650", 0xF1AC_AD13),
            ("lc580", 0x0668_4214),
            ("pm6100", 0x9FEB_69B3),
            ("pm7100", 0x9FEB_69B3),
            ("pm8100", 0x9FEB_69B3),
            ("pm8500", 0x96CD_923D),
            ("g3beige", 0x79D6_8D63),
        ] {
            let Some(path) = m.get(model) else {
                mac_core::fixtures::skip(&format!("missing the {model} ROM in roms/"));
                continue;
            };
            let r = rom_db::check_file(Some(model), path);
            assert_eq!(
                (r.header, r.status),
                (Some(header), rom_db::RomStatus::Verified),
                "{model}"
            );
            let p = default_profile(model, &m).unwrap();
            assert!(
                p.rom.is_some_and(|r| config::resolve(&r).is_file()),
                "{model}"
            );
        }
        if let Some(path) = m.get("g4sawtooth") {
            assert_eq!(
                rom_db::check_file(Some("g4sawtooth"), path).crc32,
                Some(0xEF98_482C)
            );
        }
    }

    /// The Plus: Reset to Model Defaults gives 4 MB, the 512x342 1-bit
    /// screen and no FPU, keeping the drives (or taking the System 7.0.1
    /// disk when there are none); the matched ROM fills an empty ROM path;
    /// its RAM sizes include 2.5 MB; and a v1 ROM alone in a folder,
    /// whatever its name, is matched to it.
    #[test]
    fn the_plus_resets_to_its_defaults_and_takes_a_matched_rom() {
        let dir = ScratchDir::new("plus-rom");
        let found = dir.join("anything.bin");
        std::fs::write(&found, vec![0u8; 0x2_0000]).unwrap();
        let mut m = RomMatches::new();
        m.insert("macplus", found.clone());
        let mut d = Profile {
            name: "Plus bench".into(),
            model: "iici".into(),
            ram_kb: 8192,
            fpu: true,
            floppy1: Some("disks/Mine.dsk".into()),
            scsi_hd: Some("disks/Mine.hda".into()),
            ..Profile::default()
        };
        reset_to_defaults(&mut d, "macplus", &m);
        assert_eq!(
            (d.model.as_str(), d.ram_kb, d.fpu),
            ("macplus", 4096, false)
        );
        // Its own screen: the video section left at its default.
        assert_eq!(d.video, config::VideoCfg::default());
        assert_eq!(machine_defaults("macplus").unwrap().screen, (512, 342, 1));
        assert_eq!(d.name, "Plus bench");
        assert_eq!(d.floppy1.as_deref(), Some("disks/Mine.dsk"));
        assert_eq!(d.scsi_hd.as_deref(), Some("disks/Mine.hda"));
        assert!(d
            .rom
            .as_deref()
            .is_some_and(|r| config::resolve(r).is_file()));
        let mut bare = Profile::default();
        reset_to_defaults(&mut bare, "macplus", &m);
        assert_eq!(bare.scsi_hd.as_deref(), Some("disks/System_7.0.1.hda"));
        // An empty ROM path takes the matched ROM.
        let mut p = Profile {
            rom: None,
            ..bare.clone()
        };
        assert_eq!(
            fill_rom(&mut p, &m, RomFill::EmptyOrMissing),
            Some(config::store_path(&found))
        );
        // 2.5 MB runs; 8 MB, colour and an FPU do not.
        for (edit, ok) in [
            (
                Profile {
                    ram_kb: 2560,
                    ..p.clone()
                },
                true,
            ),
            (
                Profile {
                    ram_kb: 1024,
                    ..p.clone()
                },
                true,
            ),
            (
                Profile {
                    ram_kb: 8192,
                    ..p.clone()
                },
                false,
            ),
            (
                Profile {
                    fpu: true,
                    ..p.clone()
                },
                false,
            ),
        ] {
            assert_eq!(
                crate::validate::blocked(&edit),
                !ok,
                "{} KB, FPU {}: {:?}",
                edit.ram_kb,
                edit.fpu,
                crate::validate::check(&edit)
            );
        }
        let mut colour = p.clone();
        colour.video.depth = 8;
        assert!(crate::validate::blocked(&colour), "1-bit only");
        assert_eq!(
            [512, 2560, 4096].map(config::ram_text),
            ["512 KB", "2.5 MB", "4 MB"]
        );
        // A real v1 ROM under a name that says nothing.
        let v1 = rom_db::scan_dir(&mac_core::fixtures::locate(
            config::repo_root().join("roms/Macintosh/ROM"),
        ))
        .into_iter()
        .find(|r| r.header == Some(0x4D1E_EEE1))
        .and_then(|r| r.path);
        let Some(v1) = v1 else {
            mac_core::fixtures::skip("missing the Plus v1 ROM in the ROM collection");
            return;
        };
        let only = ScratchDir::new("plus-v1");
        std::fs::copy(&v1, only.join("unnamed.bin")).unwrap();
        let m = matched_roms(&rom_db::scan_tree(&[only.path().to_path_buf()]));
        assert_eq!(m.get("macplus"), Some(&only.join("unnamed.bin")));
        assert!(!m.contains_key("se"), "the Plus's ROM runs only the Plus");
    }

    /// The SE/30, IIx and IIcx: one ROM, whatever its name, is matched to all
    /// three; Reset to Model Defaults gives 8 MB, the FPU and the SE/30's own
    /// 1-bit screen (the IIx and IIcx a display card in slot $9), keeping the
    /// drives; and the RAM sizes and slots each board has are the ones that
    /// validate.
    #[test]
    fn the_quadra_900_resets_to_its_defaults_and_shares_the_700_s_rom() {
        let dir = ScratchDir::new("q900-rom");
        std::fs::write(dir.join("x.bin"), vec![0u8; 0x10_0000]).unwrap();
        let mut m = RomMatches::new();
        m.insert("quadra900", dir.join("x.bin"));
        let mut d = Profile {
            name: "Quadra bench".into(),
            model: "iici".into(),
            ram_kb: 8192,
            scsi_hd: Some("disks/Mine.hda".into()),
            ..Profile::default()
        };
        reset_to_defaults(&mut d, "quadra900", &m);
        assert_eq!(
            (d.model.as_str(), d.ram_kb, d.fpu),
            ("quadra900", 16384, true)
        );
        assert_eq!(
            (d.video.width, d.video.height, d.video.depth),
            (640, 480, 8)
        );
        assert!(d.slots.nubus.is_empty() && !d.network.ethernet);
        assert_eq!(d.name, "Quadra bench");
        assert_eq!(d.scsi_hd.as_deref(), Some("disks/Mine.hda"));
        assert!(d
            .rom
            .as_deref()
            .is_some_and(|r| config::resolve(r).is_file()));
        assert!(
            !crate::validate::blocked(&d),
            "{:?}",
            crate::validate::check(&d)
        );
        let mut bare = Profile::default();
        reset_to_defaults(&mut bare, "quadra900", &m);
        assert_eq!(bare.scsi_hd.as_deref(), Some("disks/System_7.0.1.hda"));
        let defaults = machine_defaults("quadra900").unwrap();
        assert!(defaults.available);
        assert_eq!(defaults.pram_file, "pram/pram-quadra900.bin");
        assert!(defaults.storage.contains("53C96"));
        // RAM: powers of two from 4 to 256 MB; not the 700's 68 MB.
        for (kb, ok) in [
            (4096, true),
            (32768, true),
            (262_144, true),
            (69632, false),
            (20480, false),
        ] {
            let p = Profile {
                ram_kb: kb,
                ..d.clone()
            };
            assert_eq!(crate::validate::blocked(&p), !ok, "{kb} KB");
        }
        // Five NuBus slots, $A to $E.
        let mut card = d.clone();
        card.slots.nubus.insert("A".into(), "anubus-gfx".into());
        assert!(
            !crate::validate::blocked(&card),
            "{:?}",
            crate::validate::check(&card)
        );
        card.slots.nubus.insert("9".into(), "anubus-gfx".into());
        assert!(crate::validate::blocked(&card), "$9 is the on-board video");
        // A real 420DBFF3 under a name that says nothing runs the 700 and 900.
        let real = mac_core::fixtures::locate(
            config::repo_root().join("roms/68040/Quadra700-900_420DBFF3.rom"),
        );
        if !real.is_file() {
            mac_core::fixtures::skip("missing roms/68040/Quadra700-900_420DBFF3.rom");
            return;
        }
        let only = ScratchDir::new("q900-real");
        std::fs::copy(&real, only.join("unnamed.bin")).unwrap();
        let m = matched_roms(&rom_db::scan_tree(&[only.path().to_path_buf()]));
        for id in ["quadra700", "quadra900"] {
            assert_eq!(m.get(id), Some(&only.join("unnamed.bin")), "{id}");
        }
        assert_eq!(m.len(), 2, "{m:?}");
    }

    #[test]
    fn the_se30_family_resets_to_its_defaults_and_shares_one_rom() {
        let dir = ScratchDir::new("se30-rom");
        std::fs::write(dir.join("x.bin"), vec![0u8; 0x4_0000]).unwrap();
        let mut m = RomMatches::new();
        for id in ["se30", "iix", "iicx"] {
            m.insert(id, dir.join("x.bin"));
        }
        let mut d = Profile {
            name: "SE/30 bench".into(),
            model: "macplus".into(),
            ram_kb: 4096,
            scsi_hd: Some("disks/Mine.hda".into()),
            ..Profile::default()
        };
        reset_to_defaults(&mut d, "se30", &m);
        assert_eq!((d.model.as_str(), d.ram_kb, d.fpu), ("se30", 8192, true));
        assert_eq!(d.video, config::VideoCfg::default(), "its own screen");
        assert!(d.slots.nubus.is_empty());
        assert_eq!(d.name, "SE/30 bench");
        assert_eq!(d.scsi_hd.as_deref(), Some("disks/Mine.hda"));
        // Its canonical file when present, else the matched one.
        assert!(d
            .rom
            .as_deref()
            .is_some_and(|r| config::resolve(r).is_file()));
        assert!(
            !crate::validate::blocked(&d),
            "{:?}",
            crate::validate::check(&d)
        );
        let mut bare = Profile::default();
        reset_to_defaults(&mut bare, "iix", &m);
        assert_eq!(bare.scsi_hd.as_deref(), Some("disks/System_7.0.1.hda"));
        assert_eq!(
            bare.slots.nubus.get("9").map(String::as_str),
            Some("anubus-gfx")
        );
        // RAM: 1 to 128 MB on the GLUE's sizes; not 3 MB, not 256 MB.
        for (kb, ok) in [
            (1024, true),
            (5120, true),
            (131_072, true),
            (3072, false),
            (262_144, false),
        ] {
            let p = Profile {
                ram_kb: kb,
                ..d.clone()
            };
            assert_eq!(crate::validate::blocked(&p), !ok, "{kb} KB");
        }
        let mut colour = d.clone();
        colour.video.depth = 8;
        assert!(
            crate::validate::blocked(&colour),
            "the SE/30's screen is 1-bit"
        );
        let mut card = d.clone();
        card.slots.nubus.insert("9".into(), "anubus-gfx".into());
        assert!(
            crate::validate::blocked(&card),
            "no NuBus slots on the SE/30"
        );
        let mut cx = Profile::default();
        reset_to_defaults(&mut cx, "iicx", &m);
        cx.slots.nubus.insert("C".into(), "anubus-gfx".into());
        assert!(crate::validate::blocked(&cx), "the IIcx has $9-$B");
        let mut x = bare.clone();
        x.slots.nubus.insert("C".into(), "anubus-gfx".into());
        assert!(
            !crate::validate::blocked(&x),
            "{:?}",
            crate::validate::check(&x)
        );
        // A real 97221136 under a name that says nothing runs all three.
        let real = mac_core::fixtures::locate(
            config::repo_root().join("roms/68020-68030/MacIIcx_97221136.rom"),
        );
        if !real.is_file() {
            mac_core::fixtures::skip("missing roms/68020-68030/MacIIcx_97221136.rom");
            return;
        }
        let only = ScratchDir::new("se30-real");
        std::fs::copy(&real, only.join("unnamed.bin")).unwrap();
        let m = matched_roms(&rom_db::scan_tree(&[only.path().to_path_buf()]));
        for id in ["se30", "iix", "iicx"] {
            assert_eq!(m.get(id), Some(&only.join("unnamed.bin")), "{id}");
        }
        assert_eq!(m.len(), 3, "{m:?}");
    }

    #[test]
    fn filling_keeps_a_chosen_rom_and_replaces_only_what_the_rule_allows() {
        let dir = ScratchDir::new("rom-fill");
        let quadra = forged_68k(0x10_0000, 0xF1A6_F343);
        let found = dir.join("found.rom");
        std::fs::write(&found, &quadra).unwrap();
        let other = dir.join("other.rom");
        std::fs::write(&other, forged_68k(0x10_0000, 0xF1A6_F343)).unwrap();
        let wrong = dir.join("wrong.rom");
        std::fs::write(&wrong, forged_68k(0x4_0000, 0x1234_5678)).unwrap();
        let mut m = RomMatches::new();
        m.insert("quadra800", found.clone());
        let found_s = config::store_path(&found);
        let with = |rom: Option<&Path>| Profile {
            model: "quadra800".into(),
            rom: rom.map(config::store_path),
            ..Profile::default()
        };
        // Empty and missing paths are filled by both rules.
        for mode in [RomFill::EmptyOrMissing, RomFill::Unusable] {
            let mut p = with(None);
            assert_eq!(fill_rom(&mut p, &m, mode), Some(found_s.clone()));
            let mut p = with(Some(&dir.join("gone.rom")));
            assert_eq!(fill_rom(&mut p, &m, mode), Some(found_s.clone()));
            let mut p = Profile {
                rom: Some("  ".into()),
                ..with(None)
            };
            assert_eq!(fill_rom(&mut p, &m, mode), Some(found_s.clone()));
        }
        // A usable ROM chosen on purpose is never replaced.
        for mode in [RomFill::EmptyOrMissing, RomFill::Unusable] {
            let mut p = with(Some(&other));
            assert_eq!(fill_rom(&mut p, &m, mode), None);
            assert_eq!(p.rom, Some(config::store_path(&other)));
        }
        // A file that is no ROM of the model: kept, unless asked.
        let mut p = with(Some(&wrong));
        assert_eq!(fill_rom(&mut p, &m, RomFill::EmptyOrMissing), None);
        assert_eq!(
            fill_rom(&mut p, &m, RomFill::Unusable),
            Some(found_s.clone())
        );
        // No match for the model: nothing changes.
        let mut p = Profile {
            model: "iici".into(),
            ..with(None)
        };
        assert_eq!(fill_rom(&mut p, &m, RomFill::Unusable), None);
        assert_eq!(p.rom, None);
    }

    #[test]
    fn applying_matched_roms_rewrites_only_default_profiles_that_need_it() {
        let dir = ScratchDir::new("rom-apply");
        let rom = dir.join("rom.bin");
        std::fs::write(&rom, forged_68k(0x10_0000, 0xF1A6_F343)).unwrap();
        // Treat the forged Quadra 800 image as the IIci's and the Quadra
        // 700's match: the rule is about paths, not about what is in them.
        let mut m = RomMatches::new();
        m.insert("iici", rom.clone());
        m.insert("quadra700", rom.clone());
        let rom_s = config::store_path(&rom);
        let wrong = dir.join("wrong.rom");
        std::fs::write(&wrong, forged_68k(0x4_0000, 0x1234_5678)).unwrap();
        // iici.toml: missing ROM; quadra700.toml: another file that is no
        // Quadra ROM; a profile that is no default; no file for the G3.
        let save = |file: &str, model: &str, rom: Option<String>| {
            let p = Profile {
                model: model.into(),
                rom,
                ..Profile::default()
            };
            config::save(&dir.join(file), &p).unwrap();
        };
        save("iici.toml", "iici", Some("roms/no-such.rom".into()));
        save(
            "quadra700.toml",
            "quadra700",
            Some(config::store_path(&wrong)),
        );
        save("my-own.toml", "iici", None);
        let filled = apply_to_default_profiles(dir.path(), &m, RomFill::EmptyOrMissing);
        assert_eq!(filled, vec![("iici.toml".to_string(), rom_s.clone())]);
        let load = |f: &str| config::load(&dir.join(f)).unwrap().rom;
        assert_eq!(load("iici.toml"), Some(rom_s.clone()));
        assert_eq!(load("quadra700.toml"), Some(config::store_path(&wrong)));
        assert_eq!(load("my-own.toml"), None, "not a default profile");
        assert!(!dir.join("g3beige.toml").exists(), "no file is created");
        // Asked for: the Quadra's unusable ROM is replaced too.
        let filled = apply_to_default_profiles(dir.path(), &m, RomFill::Unusable);
        assert_eq!(filled, vec![("quadra700.toml".to_string(), rom_s.clone())]);
        assert_eq!(load("quadra700.toml"), Some(rom_s));
        assert!(fill_report(&filled).contains("configs/quadra700.toml: ROM set to"));
        assert_eq!(
            apply_to_default_profiles(dir.path(), &m, RomFill::Unusable),
            vec![]
        );
    }

    /// Rescan (`machine.fillroms`) and Apply Matched ROMs to Defaults
    /// (`machine.applyroms`) on a `configs/` of default profiles in every
    /// state, and profiles of the user's own holding the same files.
    #[test]
    fn rescan_and_apply_change_only_the_default_profiles_the_rules_allow() {
        let dir = ScratchDir::new("rom-dialogs");
        let write = |name: &str, bytes: &[u8]| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            config::store_path(&p)
        };
        // The scan's match for each model (a header-only Quadra 800 image
        // stands in: the rules are about the files profiles name).
        let good = write("match.rom", &forged_68k(0x10_0000, 0xF1A6_F343));
        let mut m = RomMatches::new();
        for model in [
            "mac128k",
            "mac512k",
            "iici",
            "quadra700",
            "g3beige",
            "g4sawtooth",
        ] {
            m.insert(model, config::resolve(&good));
        }
        // A usable ROM of the model, chosen on purpose: the IIci's needs a
        // real IIci ROM, so the Quadra 800 image is that model's own here.
        let chosen = write("chosen.rom", &forged_68k(0x10_0000, 0xF1A6_F343));
        m.insert("quadra800", config::resolve(&good));
        // Another machine's good ROM, a bad dump of a known ROM (its sum
        // broken), and an image no list knows.
        let other_machine = write("other.rom", &forged_68k(0x10_0000, 0xF1A6_F343));
        let mut bad = forged_68k(0x10_0000, 0xF1A6_F343);
        bad[4000] ^= 0x10;
        let bad_dump = write("bad.rom", &bad);
        let unknown = write("unknown.rom", &forged_68k(0x4_0000, 0x1234_5678));
        let save = |file: &str, model: &str, rom: Option<&str>| {
            let p = Profile {
                model: model.into(),
                rom: rom.map(str::to_string),
                ..Profile::default()
            };
            config::save(&dir.join(file), &p).unwrap();
        };
        // Default profiles (their names are the seeded ones).
        save("mac128k.toml", "mac128k", None); // empty: filled by both
        save("mac512k.toml", "mac512k", Some("roms/gone.rom")); // missing: filled by both
        save("iici.toml", "iici", Some(&other_machine)); // another machine's: Apply only
        save("quadra700.toml", "quadra700", Some(&bad_dump)); // bad dump: Apply only
        save("g3beige.toml", "g3beige", Some(&unknown)); // unknown: Apply only
        save("mac-iici-25.toml", "quadra800", Some(&chosen)); // usable: never
                                                              // Profiles of the user's own with the same files: never touched.
        for (file, rom) in [
            ("mine-a.toml", None),
            ("mine-b.toml", Some(other_machine.as_str())),
            ("mine-c.toml", Some(bad_dump.as_str())),
        ] {
            save(file, "iici", rom);
        }
        let read = |f: &str| config::load(&dir.join(f)).unwrap().rom;
        let snapshot = |files: &[&str]| {
            files
                .iter()
                .map(|f| std::fs::read(dir.join(f)).unwrap())
                .collect::<Vec<_>>()
        };
        let mine = ["mine-a.toml", "mine-b.toml", "mine-c.toml"];
        let mine_before = snapshot(&mine);

        // Rescan: the empty and the missing ROM are filled, and the dialog says so.
        let filled = apply_to_default_profiles(dir.path(), &m, RomFill::EmptyOrMissing);
        let files: Vec<&str> = filled.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(files, ["mac128k.toml", "mac512k.toml"]);
        let text = fill_notice(&filled).expect("a dialog");
        assert!(
            text.contains("configs/mac128k.toml: ROM set to") && text.contains("mac512k"),
            "{text}"
        );
        assert_eq!(read("mac128k.toml").as_deref(), Some(good.as_str()));
        // ...and nothing else moved.
        assert_eq!(read("iici.toml").as_deref(), Some(other_machine.as_str()));
        assert_eq!(read("quadra700.toml").as_deref(), Some(bad_dump.as_str()));
        assert_eq!(read("g3beige.toml").as_deref(), Some(unknown.as_str()));
        assert_eq!(read("mac-iici-25.toml").as_deref(), Some(chosen.as_str()));
        // A second Rescan changes nothing: no dialog.
        let again = apply_to_default_profiles(dir.path(), &m, RomFill::EmptyOrMissing);
        assert!(
            again.is_empty() && fill_notice(&again).is_none(),
            "{again:?}"
        );

        // Apply: the other machine's ROM, the bad dump and the unknown image go.
        let filled = apply_to_default_profiles(dir.path(), &m, RomFill::Unusable);
        let files: Vec<&str> = filled.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(files, ["iici.toml", "quadra700.toml", "g3beige.toml"]);
        for f in files {
            assert_eq!(read(f).as_deref(), Some(good.as_str()), "{f}");
        }
        // The ROM chosen on purpose stays, and Apply again changes nothing.
        assert_eq!(read("mac-iici-25.toml").as_deref(), Some(chosen.as_str()));
        assert!(apply_to_default_profiles(dir.path(), &m, RomFill::Unusable).is_empty());
        // The user's own profiles are byte for byte as they were.
        assert_eq!(snapshot(&mine), mine_before);
    }

    #[test]
    fn switching_model_takes_its_defaults_and_keeps_name_and_drives() {
        let mut d = Profile {
            name: "Mine".into(),
            scsi_hd: Some("disks/x.hda".into()),
            floppy1: Some("disks/y.dsk".into()),
            ..Profile::default()
        };
        let mut m = RomMatches::new();
        m.insert("g4sawtooth", PathBuf::from("Z:/nowhere/g4.rom"));
        switch_model(&mut d, "g4sawtooth", &m);
        assert_eq!((d.model.as_str(), d.ram_kb), ("g4sawtooth", 131_072));
        assert_eq!((d.video.width, d.video.height), (800, 600));
        assert_eq!(d.name, "Mine");
        assert_eq!(d.scsi_hd.as_deref(), Some("disks/x.hda"));
        assert_eq!(d.floppy1.as_deref(), Some("disks/y.dsk"));
        // The match was not a file, so the ROM is the canonical one if it is
        // there, else none (the best found when it starts).
        assert!(
            d.rom
                .as_deref()
                .is_none_or(|r| config::resolve(r).is_file()),
            "{:?}",
            d.rom
        );
        switch_model(&mut d, "mac128k", &RomMatches::new());
        assert_eq!(
            (d.model.as_str(), d.ram_kb, d.video.width),
            ("mac128k", 128, 0)
        );
        assert!(!d.fpu);
    }
}
