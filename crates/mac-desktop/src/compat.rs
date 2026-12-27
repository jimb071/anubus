//! Which Mac OS each model can start, and the check made before a machine
//! is built: the system on the volume that would boot is read from its
//! image (`mac_core::sysver`) and an incompatible one is refused with the
//! hardware reason, instead of a machine that hangs or shows a sad Mac.
//!
//! Only what can be read is judged: a volume whose System file cannot be
//! found (a data disk, an image the reader cannot follow) passes. An HFS
//! Plus volume holds Mac OS 8.1 or later and is refused on the models that
//! stop before 8.1.

use crate::config::{model_info, Profile};
use mac_core::sysver::{BootSystem, Version};

/// The systems a model starts, oldest and newest (Apple's support range).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OsRange {
    pub min: Version,
    pub max: Version,
}

const fn v(major: u8, minor: u8, bug: u8) -> Version {
    Version::new(major, minor, bug)
}

pub fn os_range(model: &str) -> Option<OsRange> {
    let (min, max) = match model {
        // 24-bit 68000 compact Macs: System 7.5.5 is the last that runs on
        // a 68000 (7.6 needs a 68030).
        "se" | "sefdhd" => (v(6, 0, 3), v(7, 5, 5)),
        // The Plus shipped with System 3.0 (Finder 5.1).
        "macplus" => (v(3, 0, 0), v(7, 5, 5)),
        // Apple lists 6.0.7 for the Classic, but its ROM starts older
        // systems like the SE's: System 6.0.3 boots to the Finder
        // (mac-classic `boot_floppy`), so it is not refused.
        "classic" => (v(6, 0, 3), v(7, 5, 5)),
        // The IIx-family ROM is not 32-bit clean: Mac OS 7.6 refuses it.
        "se30" | "iicx" => (v(6, 0, 3), v(7, 5, 5)),
        "iix" => (v(6, 0, 2), v(7, 5, 5)),
        // 68030: 7.6.1 is Apple's last for the IIci.
        "iici" => (v(6, 0, 4), v(7, 6, 1)),
        // The LC III needs System 7.1 (with its enabler); 7.0.1 says it
        // does not work on this model.
        "lciii" => (v(7, 1, 0), v(7, 6, 1)),
        // The IIsi came with System 6.0.7.
        "iisi" => (v(6, 0, 7), v(7, 6, 1)),
        // The Classic II (and the LC II) came with System 7.0.1.
        "lcii" | "classicii" => (v(7, 0, 1), v(7, 6, 1)),
        // 68040 Quadras: up to Mac OS 8.1.
        "quadra700" | "quadra900" | "quadra950" => (v(7, 0, 1), v(8, 1, 0)),
        // The Wombat board's Macs need System 7.1 with System Enabler 040.
        "quadra650" | "quadra800" | "centris650" | "centris610" | "quadra610" => {
            (v(7, 1, 0), v(8, 1, 0))
        }
        // The LC 580 shipped with System 7.5.1; Mac OS 8.1 is its last.
        "lc580" => (v(7, 5, 1), v(8, 1, 0)),
        // NuBus PowerPC: System 7.1.2 to Mac OS 9.1.
        "pm6100" | "pm7100" | "pm8100" => (v(7, 1, 2), v(9, 1, 0)),
        "pm8500" => (v(7, 5, 2), v(9, 1, 0)),
        // The Beige G3 shipped with Mac OS 8.0; 9.2.2 is the last.
        "g3beige" => (v(8, 0, 0), v(9, 2, 2)),
        // The Blue and White G3 shipped with Mac OS 8.5.1.
        "g3bw" => (v(8, 5, 1), v(9, 2, 2)),
        // The Power Mac G4 (PCI Graphics) shipped with Mac OS 8.6.
        "g4yikes" => (v(8, 6, 0), v(9, 2, 2)),
        // The Sawtooth G4 needs Mac OS 8.6.
        "g4sawtooth" => (v(8, 6, 0), v(9, 2, 2)),
        _ => return None,
    };
    Some(OsRange { min, max })
}

/// "System 6.0.3 to System 7.5.5": the systems a model starts.
pub fn range_text(r: &OsRange) -> String {
    let name = |x: &Version| {
        if x.major >= 8 {
            format!("Mac OS {x}")
        } else {
            format!("System {x}")
        }
    };
    format!("{} to {}", name(&r.min), name(&r.max))
}

/// Whether Mac OS X 10.2 has been installed on and started from by `model`
/// here (docs/ppc-g3.md, docs/ppc-g4.md). Its disks are HFS Plus, which
/// [`check`] takes on these models without looking for a version.
fn runs_mac_os_x(model: &str) -> bool {
    matches!(model, "g3bw" | "g4yikes" | "g4sawtooth")
}

/// The Quickstart's line about the systems `model` starts.
pub fn starts_text(model: &str) -> Option<String> {
    let range = range_text(&os_range(model)?);
    Some(if runs_mac_os_x(model) {
        format!("Starts {range}, and Mac OS X 10.2 (a boot disk with an older Mac OS is refused).")
    } else {
        format!("Starts {range} (a boot disk with another system is refused).")
    })
}

/// What a newer system needs that older Macs lack.
fn requirement(sys: Version) -> Option<&'static str> {
    if sys >= v(8, 5, 0) {
        Some("a PowerPC processor")
    } else if sys >= v(8, 0, 0) {
        Some("a 68040 or PowerPC processor")
    } else if sys >= v(7, 6, 0) {
        Some("a 68030 or later")
    } else {
        None
    }
}

/// Whether `model` can start `sys`; the error says why not.
pub fn check(model: &str, sys: BootSystem) -> Result<(), String> {
    let Some(r) = os_range(model) else {
        return Ok(());
    };
    let name = model_info(model).map_or(model, |m| m.name);
    let at_least = sys.at_least();
    if at_least > r.max {
        // A 68k Mac lacks the processor the newer system needs; a Power
        // Mac is simply past Apple's support for it.
        let why = match requirement(at_least) {
            Some(req) if !model_is_powerpc(model) => format!("{sys} requires {req}"),
            _ => format!("{sys} is newer than this model supports"),
        };
        return Err(format!(
            "{why}: unsupported on the {name} ({}).",
            range_text(&r)
        ));
    }
    if let BootSystem::Hfs(found) = sys {
        if found < r.min {
            return Err(format!(
                "{sys} is too old for the {name}, which needs {} or later ({}).",
                if r.min.major >= 8 {
                    format!("Mac OS {}", r.min)
                } else {
                    format!("System {}", r.min)
                },
                range_text(&r)
            ));
        }
    }
    Ok(())
}

fn model_is_powerpc(model: &str) -> bool {
    model_info(model).is_some_and(|m| matches!(m.cpu, "601" | "603" | "604" | "750" | "7400"))
}

/// The image that would start the machine, in the order the ROM looks:
/// the floppy, then the first hard disk on the 68k Macs; the hard disk,
/// then the CD on the Power Macs (Open Firmware's `boot-device` is the
/// hard disk). Only an image that holds a system counts.
fn boot_candidate(p: &Profile) -> Option<(String, BootSystem)> {
    let ppc = p.is_g3() || p.is_g4() || model_is_powerpc(&p.model);
    let mut order: Vec<String> = Vec::new();
    if ppc {
        order.extend(p.scsi_hd.clone());
        order.extend(p.g3_cd());
    } else {
        order.extend(p.floppy1.clone());
        order.extend(p.scsi_hd.clone());
    }
    order.into_iter().find_map(|f| {
        let path = crate::config::resolve(&f);
        mac_core::sysver::boot_system_file(&path).map(|s| (f, s))
    })
}

/// The pre-flight check before a machine is built: the boot volume's
/// system against the model.
pub fn preflight(p: &Profile) -> Result<(), String> {
    match boot_candidate(p) {
        Some((file, sys)) => check(&p.model, sys).map_err(|e| format!("{file}: {e}")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sys(major: u8, minor: u8, bug: u8) -> BootSystem {
        BootSystem::Hfs(v(major, minor, bug))
    }

    #[test]
    fn the_se_starts_system_6_0_3_to_7_5_5_only() {
        for ok in [sys(6, 0, 8), sys(7, 1, 0), sys(7, 5, 5), sys(6, 0, 3)] {
            assert_eq!(check("sefdhd", ok), Ok(()), "{ok}");
            assert_eq!(check("se", ok), Ok(()), "{ok}");
        }
        let e = check("sefdhd", sys(7, 6, 0)).unwrap_err();
        assert!(e.contains("requires a 68030 or later"), "{e}");
        assert!(e.contains("unsupported on the Macintosh SE FDHD"), "{e}");
        assert!(e.contains("System 6.0.3 to System 7.5.5"), "{e}");
        let e = check("sefdhd", sys(8, 1, 0)).unwrap_err();
        assert!(e.contains("requires a 68040 or PowerPC processor"), "{e}");
        let e = check("se", sys(9, 2, 2)).unwrap_err();
        assert!(
            e.contains("Mac OS 9.2.2 requires a PowerPC processor"),
            "{e}"
        );
        assert!(e.contains("unsupported on the Macintosh SE"), "{e}");
        // HFS Plus: 8.1 or later.
        assert!(check("se", BootSystem::HfsPlus).is_err());
        // Too old.
        let e = check("se", sys(6, 0, 2)).unwrap_err();
        assert!(e.contains("too old"), "{e}");
    }

    #[test]
    fn the_quickstart_names_mac_os_x_where_it_runs() {
        let g4 = starts_text("g4sawtooth").unwrap();
        assert!(
            g4.contains("Mac OS 8.6 to Mac OS 9.2.2, and Mac OS X 10.2"),
            "{g4}"
        );
        // What the line promises is what the check does.
        assert_eq!(check("g4sawtooth", BootSystem::HfsPlus), Ok(()));
        assert!(check("g4sawtooth", sys(8, 5, 0)).is_err());
        for m in crate::config::MODELS {
            let says = starts_text(m.id).is_some_and(|t| t.contains("Mac OS X"));
            assert_eq!(says, runs_mac_os_x(m.id), "{}", m.id);
        }
        assert!(!runs_mac_os_x("g3beige"), "not tried there");
    }

    #[test]
    fn each_model_takes_its_own_range() {
        assert!(check("classic", sys(6, 0, 8)).is_ok());
        assert!(
            check("classic", sys(6, 0, 3)).is_ok(),
            "the Classic boots 6.0.3 (boot_floppy)"
        );
        assert!(check("classic", sys(6, 0, 2)).is_err());
        // The Plus: from its first System (3.0) to the last for a 68000.
        assert!(check("macplus", sys(3, 0, 0)).is_ok());
        assert!(check("macplus", sys(6, 0, 3)).is_ok());
        assert!(check("macplus", sys(7, 0, 1)).is_ok());
        assert!(check("macplus", sys(7, 5, 5)).is_ok());
        assert!(check("macplus", sys(7, 6, 0)).is_err());
        assert!(check("iici", sys(7, 0, 1)).is_ok());
        assert!(check("iici", sys(7, 6, 1)).is_ok());
        assert!(check("iici", sys(8, 0, 0)).is_err());
        assert!(check("quadra700", sys(7, 5, 3)).is_ok());
        assert!(check("quadra700", sys(8, 1, 0)).is_ok());
        assert!(
            check("quadra700", BootSystem::HfsPlus).is_ok(),
            "8.1 on HFS Plus"
        );
        assert!(check("quadra700", sys(8, 5, 0))
            .unwrap_err()
            .contains("PowerPC"));
        assert!(check("g3beige", sys(8, 5, 0)).is_ok());
        assert!(check("g3beige", sys(9, 2, 2)).is_ok());
        assert!(check("g3beige", BootSystem::HfsPlus).is_ok());
        assert!(check("g3beige", sys(7, 5, 5))
            .unwrap_err()
            .contains("too old"));
        assert!(check("g4sawtooth", sys(9, 2, 2)).is_ok());
        assert!(check("g4sawtooth", sys(8, 5, 0))
            .unwrap_err()
            .contains("Mac OS 8.6"));
        assert!(check("pm7100", sys(9, 1, 0)).is_ok());
        assert!(check("pm6100", sys(7, 1, 2)).is_ok());
        assert!(check("pm6100", sys(9, 2, 2)).is_err());
        assert!(check("pm7100", sys(9, 2, 2)).is_err());
        assert!(
            check("unknown", sys(1, 0, 0)).is_ok(),
            "no range: nothing judged"
        );
    }

    #[test]
    fn the_preflight_reads_the_boot_volume_that_would_start() {
        let dir = std::env::temp_dir().join(format!("compat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let volume = |name: &str, ver: Version| {
            let system = mac_core::hfs_tree::TreeFile {
                name: "System".into(),
                file_type: *b"zsys",
                creator: *b"MACS",
                rsrc: mac_core::sysver::vers_fork(ver),
                ..Default::default()
            };
            let root = mac_core::hfs_tree::TreeDir {
                name: String::new(),
                files: Vec::new(),
                dirs: vec![mac_core::hfs_tree::TreeDir {
                    name: "System Folder".into(),
                    files: vec![system],
                    dirs: Vec::new(),
                }],
            };
            let img = mac_core::hfs_tree::build_tree("Boot", &root, 800 * 1024, 0).unwrap();
            let path = dir.join(name);
            std::fs::write(&path, img).unwrap();
            path.to_string_lossy().into_owned()
        };
        let s755 = volume("s755.dsk", v(7, 5, 5));
        let s76 = volume("s76.dsk", v(7, 6, 0));
        let p = Profile {
            model: "se".into(),
            floppy1: Some(s755.clone()),
            ..Profile::default()
        };
        assert_eq!(preflight(&p), Ok(()));
        let p = Profile {
            floppy1: Some(s76.clone()),
            ..p
        };
        let e = preflight(&p).unwrap_err();
        assert!(e.contains("System 7.6 requires a 68030 or later"), "{e}");
        // The floppy boots first: a newer system on the hard disk behind
        // it does not matter.
        let p = Profile {
            floppy1: Some(s755),
            scsi_hd: Some(s76),
            ..p
        };
        assert_eq!(preflight(&p), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
