//! Per-model hardware rules. A profile that asks for something the model
//! cannot have (an FPU in a 68000 Mac, 16-bit colour on the on-board video, a
//! card in a slot that does not exist) is reported here, with the model that
//! would allow it, so the F12 panel can warn or refuse to apply.

use crate::config::{model_info, Profile, MODELS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// Allowed, but probably not what was meant (or not working yet).
    Warn,
    /// Cannot be applied.
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub text: String,
}

/// What a model offers.
pub struct Limits {
    /// Allowed RAM sizes in KB (empty = any whole number of MB up to `max_ram_kb`).
    pub ram_kb: &'static [usize],
    pub max_ram_kb: usize,
    /// An FPU can be fitted.
    pub fpu: bool,
    /// Colour on-board video: the largest depth and resolution.
    pub max_depth: u8,
    pub max_res: (u32, u32),
    /// NuBus slots (names of the slots that exist).
    pub nubus: &'static [&'static str],
    /// A PCI bus (Power Macs).
    pub pci: bool,
    /// PCI slots that take cards (`[slots.pci]`), by name: the G3's
    /// `ppc_g3::PCI_SLOTS`, the G4's `ppc_g4::PCI_SLOTS`.
    pub pci_slots: &'static [&'static str],
}

/// The memory sizes offered for the Quadra 650 and 800 and the Centris 650
/// (KB).
pub const WOMBAT_RAM_KB: [usize; 13] = [
    8192, 12288, 16384, 20480, 24576, 32768, 40960, 49152, 57344, 73728, 90112, 106496, 139264,
];

/// The memory sizes offered for the Centris 610 and Quadra 610 (KB): the
/// board's 4 MB and up to two SIMMs.
pub const WOMBAT_610_RAM_KB: [usize; 9] =
    [4096, 8192, 12288, 16384, 20480, 24576, 36864, 40960, 69632];

/// The memory sizes offered for the Power Macintosh 8500 (KB): see
/// `pm8500::RAM_MB`.
pub const PM8500_RAM_KB: [usize; 7] = [16384, 32768, 65536, 131072, 262144, 524288, 1048576];

/// The memory sizes offered for the Power Macintosh 7100 and 8100 (KB):
/// see `pdm::RAM_MB`.
pub const PDM_RAM_KB: [usize; 6] = [16384, 24576, 32768, 40960, 73728, 131072];
/// The Power Macintosh 6100's (KB): see `pdm::RAM_MB_6100`.
pub const PM6100_RAM_KB: [usize; 5] = [8192, 16384, 24576, 40960, 73728];

pub fn limits(model: &str) -> Limits {
    match model {
        // The 1984 Macintosh: 128 KB, or 512 KB on the 512K's board; no
        // SCSI (`check` refuses hard disks), no ADB.
        "mac128k" | "mac512k" => Limits {
            ram_kb: if model == "mac128k" { &[128] } else { &[512] },
            max_ram_kb: if model == "mac128k" { 128 } else { 512 },
            fpu: false,
            max_depth: 1,
            max_res: (512, 342),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        // The Plus: four SIMM slots (1, 2, 2.5 or 4 MB), the 5380 SCSI
        // chip, no ADB, no FPU.
        "macplus" => Limits {
            ram_kb: &[1024, 2048, 2560, 4096],
            max_ram_kb: 4096,
            fpu: false,
            max_depth: 1,
            max_res: (512, 342),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        "se" | "classic" => Limits {
            ram_kb: &[1024, 2048, 4096],
            max_ram_kb: 4096,
            fpu: false,
            max_depth: 1,
            max_res: (512, 342),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        // The SE FDHD: the 68000's 24-bit bus and four SIMM slots: 1, 2,
        // 2.5 or 4 MB; no FPU, no PMMU, no Color QuickDraw.
        "sefdhd" => Limits {
            ram_kb: &[1024, 2048, 2560, 4096],
            max_ram_kb: 4096,
            fpu: false,
            max_depth: 1,
            max_res: (512, 342),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        "iici" => Limits {
            ram_kb: &[],
            max_ram_kb: 128 * 1024,
            fpu: true,
            max_depth: 8,
            max_res: (640, 480),
            // The on-board RBV video takes the virtual slot $B; the three physical
            // NuBus slots are $C, $D and $E.
            nubus: &["C", "D", "E"],
            pci: false,
            pci_slots: &[],
        },
        // The IIsi: the IIci's video; no FPU on the board (it went on the
        // slot's adapter card), and its one slot takes no card here.
        "iisi" => Limits {
            ram_kb: &[],
            max_ram_kb: 64 * 1024,
            fpu: false,
            max_depth: 8,
            max_res: (640, 480),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        // The Classic II: 2 MB on the board and a card of 2, 4 or 8 MB
        // (`mac_classic::mac2::CLASSIC_II_RAM_MB`); a built-in 512x342
        // 1-bit screen; an empty FPU socket and no slot.
        "classicii" => Limits {
            ram_kb: &[2048, 4096, 6144, 10240],
            max_ram_kb: 10 * 1024,
            fpu: false,
            max_depth: 1,
            max_res: (512, 342),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        // The LC II: 4 MB on the board and a pair of SIMMs
        // (`mac_classic::mac2::LC_II_RAM_MB`; with 12 MB installed the V8
        // shows 10); the V8's video, 512 KB of video RAM: 640x480 at up to
        // 256 colours, 512x384 at up to thousands; an empty FPU socket, and
        // its processor-direct slot takes no card here.
        "lcii" => Limits {
            ram_kb: &[4096, 6144, 8192, 12288],
            max_ram_kb: 12 * 1024,
            fpu: false,
            max_depth: 16,
            max_res: (640, 480),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        // The LC III: 4 MB on the board and one SIMM
        // (`mac_classic::mac2::LC_III_RAM_MB`); the Sonora's video, 1 MB of
        // video RAM, up to 832x624 (and the 640x870 portrait); an empty
        // FPU socket, and its processor-direct slot takes no card here.
        "lciii" => Limits {
            ram_kb: &[4096, 6144, 8192, 12288, 20480, 36864],
            max_ram_kb: 36 * 1024,
            fpu: false,
            max_depth: 16,
            max_res: (832, 870),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        // The SE/30's built-in video is its slot $E: 512x342, 1 bit. Its
        // processor-direct slot takes no card here.
        "se30" => Limits {
            ram_kb: &[1024, 2048, 4096, 5120, 8192, 16384, 32768, 65536, 131072],
            max_ram_kb: 128 * 1024,
            fpu: true,
            max_depth: 1,
            max_res: (512, 342),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        // No built-in video: the screen is a card. Six NuBus slots on the
        // IIx, three on the IIcx.
        "iix" | "iicx" => Limits {
            ram_kb: &[1024, 2048, 4096, 5120, 8192, 16384, 32768, 65536, 131072],
            max_ram_kb: 128 * 1024,
            fpu: true,
            max_depth: 8,
            max_res: (640, 480),
            nubus: if model == "iix" {
                &["9", "A", "B", "C", "D", "E"]
            } else {
                &["9", "A", "B"]
            },
            pci: false,
            pci_slots: &[],
        },
        "quadra700" => Limits {
            // 4 MB soldered plus SIMMs; 4, 8, 16 and 68 MB have booted (20 and 36 MB
            // stall in the ROM's RAM sizing).
            ram_kb: &[4096, 8192, 16384, 69632],
            max_ram_kb: 69632,
            fpu: true,
            // 2 MB of video RAM: 640x480 up to 24-bit colour.
            max_depth: 24,
            max_res: (640, 480),
            // The on-board DAFB is slot $9; the NuBus slots are $D and $E.
            nubus: &["D", "E"],
            pci: false,
            pci_slots: &[],
        },
        // The Wombat board: 8 MB on the board and four SIMM slots of 4, 8,
        // 16 or 32 MB (`mac_classic::quadra700::wombat_banks`; any of those
        // sums starts, these are the ones offered). DAFB II with 1 MB of
        // video RAM on a 640x480 monitor; NuBus slots $C to $E.
        "quadra650" | "quadra800" | "centris650" => Limits {
            ram_kb: &WOMBAT_RAM_KB,
            max_ram_kb: 136 * 1024,
            fpu: true,
            max_depth: 16,
            max_res: (640, 480),
            nubus: &["C", "D", "E"],
            pci: false,
            pci_slots: &[],
        },
        // The small case: 4 MB on the board and two SIMM slots (68 MB at
        // most), one slot for a NuBus adapter card ($E). The Centris 610's
        // 68LC040 has no FPU.
        "centris610" | "quadra610" => Limits {
            ram_kb: &WOMBAT_610_RAM_KB,
            max_ram_kb: 68 * 1024,
            fpu: model == "quadra610",
            max_depth: 16,
            max_res: (640, 480),
            nubus: &["E"],
            pci: false,
            pci_slots: &[],
        },
        "quadra900" | "quadra950" => Limits {
            // One to four banks of 4 MB x 2^n (at most 64 MB each): every power of
            // two up to 256 MB has a bank layout the ROM's sizing loop accepts.
            ram_kb: &[4096, 8192, 16384, 32768, 65536, 131072, 262144],
            max_ram_kb: 262144,
            fpu: true,
            max_depth: 24,
            max_res: (640, 480),
            // Five NuBus slots; the on-board DAFB is slot $9.
            nubus: &["A", "B", "C", "D", "E"],
            pci: false,
            pci_slots: &[],
        },
        // The LC 580: the sizes the ROM's RAM sizing accepts of the one
        // flat block here (docs/quadra-630.md); Valkyrie with 1 MB of video RAM on a
        // 640x480 monitor, up to thousands of colours; no FPU (a 68LC040).
        "lc580" => Limits {
            ram_kb: &[4096, 8192, 16384, 32768],
            max_ram_kb: 32 * 1024,
            fpu: false,
            max_depth: 16,
            max_res: (640, 480),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        // The Power Macintosh 8500: eight DIMM slots to 1 GB (every power
        // of two from 16 MB starts System 7.5.3 here); Control video with 2
        // or 4 MB of VRAM, on the monitors its sense lines report
        // (`check_pm8500_display`). Its three PCI slots take no card here.
        // The NuBus Power Macintoshes: the board's 8 MB and SIMMs in bank A
        // (to 128 MB here); the on-board video on the 13-inch display
        // (`check_pdm_display`). Their NuBus slots take no card here.
        // The 6100: the board's 8 MB and one pair of SIMMs (to 72 MB); the
        // same on-board video; its one PDS slot takes no card here.
        "pm6100" => Limits {
            ram_kb: &PM6100_RAM_KB,
            max_ram_kb: 72 * 1024,
            fpu: true,
            max_depth: 16,
            max_res: (640, 480),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        "pm7100" | "pm8100" => Limits {
            ram_kb: &PDM_RAM_KB,
            max_ram_kb: 128 * 1024,
            fpu: true,
            max_depth: 16,
            max_res: (640, 480),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        "pm8500" => Limits {
            ram_kb: &PM8500_RAM_KB,
            max_ram_kb: 1024 * 1024,
            fpu: true,
            max_depth: 24,
            max_res: (832, 624),
            nubus: &[],
            pci: false,
            pci_slots: &[],
        },
        "g3beige" => Limits {
            // Three DIMM slots of power-of-two sizes; what the SPD model
            // offers and the ROM has been started with.
            ram_kb: &[32768, 65536, 131072, 262144],
            max_ram_kb: 262144,
            fpu: true,
            // The on-board ATI Rage II+ (2, 4 or 6 MB of video RAM); the
            // Mac OS chooses the mode from what the monitor reports: up to
            // 1600x1200 through DDC (EDID), 1024x768 from the sense lines
            // alone (`[video] no_ddc`; `g3_modes`).
            max_depth: 24,
            max_res: (1600, 1200),
            nubus: &[],
            pci: true,
            pci_slots: &["A1", "B1", "C1"],
        },
        "g3bw" | "g4yikes" => Limits {
            // Four DIMM slots; the sizes the SPD model offers and the ROM
            // has been started with.
            ram_kb: &[65536, 131072, 262144],
            max_ram_kb: 262144,
            fpu: true,
            // No video on the board: the Rage 128 card in the 66 MHz slot
            // (`J12`) is the display, and the Mac OS chooses its mode from
            // the monitor's EDID.
            max_depth: 24,
            max_res: (1600, 1200),
            nubus: &[],
            pci: true,
            pci_slots: &["J12", "J11", "J10", "J9"],
        },
        "g4sawtooth" => Limits {
            // PC133 DIMMs in four slots: one of up to 512 MB, then 512 MB
            // DIMMs to the board's 2 GB (`ppc_g4::i2c::dimms`).
            ram_kb: &[
                65536, 131072, 262144, 524288, 786432, 1048576, 1572864, 2097152,
            ],
            max_ram_kb: 2097152,
            fpu: true,
            // The Rage 128 at the mode Open Firmware sets and the Mac OS
            // keeps (other modes are not modelled yet).
            max_depth: 8,
            max_res: (800, 600),
            nubus: &[],
            pci: true,
            pci_slots: &["2", "3", "4"],
        },
        // Models that are not emulated yet: generous limits, so the only
        // complaint is that the model itself is not available.
        _ => Limits {
            ram_kb: &[],
            max_ram_kb: 512 * 1024,
            fpu: true,
            max_depth: 24,
            max_res: (1024, 768),
            nubus: &["9", "A", "B", "C", "D", "E"],
            pci: false,
            pci_slots: &[],
        },
    }
}

fn name(id: &str) -> &'static str {
    model_info(id).map_or("this model", |m| m.name)
}

/// "Requires Macintosh IIx or higher": the first model of the table (in
/// roadmap order) that has the feature.
fn requires(has: impl Fn(&Limits) -> bool) -> String {
    MODELS
        .iter()
        .find(|m| m.available && has(&limits(m.id)))
        .map_or(String::new(), |m| {
            format!(" Requires {} or higher.", m.name)
        })
}

/// What a card in a PCI slot that exists needs: its expansion ROM (a
/// card that needs one is blocked without it, or with a file that is no
/// ROM for it; a partial dump is a warning), and what is known not to work.
fn pci_card_issues(p: &Profile, slot: &str, card: &str, v: &mut Vec<Issue>) {
    let warn = |v: &mut Vec<Issue>, text: String| {
        v.push(Issue {
            severity: Severity::Warn,
            text,
        });
    };
    match crate::config::pci_card_rom(p, slot) {
        Err(e) => push_block(v, format!("PCI slot {slot}: {e}.")),
        Ok(Some((path, bytes))) => {
            let problems = mac_core::pci_rom::OptionRom::parse(&bytes)
                .map(|r| r.problems())
                .unwrap_or_default();
            if !problems.is_empty() {
                warn(
                    v,
                    format!(
                        "PCI slot {slot}: {}: {}; what the ROM holds past the end of the file is missing.",
                        path.display(),
                        problems.join("; ")
                    ),
                );
            }
        }
        Ok(None) => {}
    }
    match card {
        "usb" if p.model == "g3beige" => warn(
            v,
            format!(
                "PCI slot {slot}: Open Firmware finds the USB card, but on the Beige G3 the Mac OS needs a USB family it does not have from the Mac OS 9.2.2 CD (Apple's USB Support extension), so nothing may drive the card; the mouse and keyboard stay on ADB."
            ),
        ),
        "anubus-gfx" => {
            if p.slots.pci.values().filter(|c| *c == "anubus-gfx").count() > 1 {
                push_block(
                    v,
                    format!("PCI slot {slot}: one Anubus Virtual Display at most (its driver serves one card)."),
                );
            }
            if let Some(Err(e)) = crate::config::anubus_size(p) {
                warn(v, format!("PCI slot {slot}: {e}; the card starts at 640x480."));
            }
            warn(
                v,
                format!(
                    "PCI slot {slot}: the Anubus Virtual Display is a card of Anubus' own, with its ROM and Mac OS driver built in: Mac OS 9 (tried with 9.2.2) uses it as a second monitor (shown in a second window) in 256, thousands or millions of colours, and Monitors lists its sizes up to 5120x1440. On the G4 with the AGP Rage 128 left out, or the G3 with its on-board video left out (Expansion Slots), it is the only screen, in the main window. It draws nothing in Open Firmware, and has no 2D acceleration."
                ),
            );
            if crate::config::anubus_3d(p) {
                warn(
                    v,
                    format!(
                        "PCI slot {slot}: the card's built-in 3D is a Voodoo2's engine (its second PCI function): a guest needs 3dfx's Voodoo2 extensions (Glide, the 3dfx OpenGL renderer, 3dfx RAVE) to use it, as for a Voodoo2 card, and games then draw through it full screen with no display to choose. Without those extensions the Mac OS ignores it."
                    ),
                );
            } else if p.slots.anubus_3d {
                warn(
                    v,
                    format!(
                        "PCI slot {slot}: the card's built-in 3D is left out because a 3dfx card (Voodoo2, Voodoo4 or Voodoo5) is in a slot and does the 3D."
                    ),
                );
            }
        }
        "rage128-pci" => warn(
            v,
            format!(
                "PCI slot {slot}: the Rage 128 card's ROM runs in Open Firmware, which then puts its console on that card's screen; the Mac OS uses the card as a second monitor (on the G4 from the 9.2.2 CD), shown in a second window. The mouse and keyboard stay with the main window: the Mac OS moves the pointer onto the second screen past the main screen's right edge."
            ),
        ),
        "voodoo2" => warn(
            v,
            format!(
                "PCI slot {slot}: the Voodoo2 shows only while a 3D program drives it (it then takes the main window over, as its pass-through cable takes the monitor). Its Mac drivers (3dfx's Voodoo2 extensions: Glide, the OpenGL renderer, RAVE) go in the System Folder's Extensions folder. Quake II draws on it through the 3dfx OpenGL renderer, untextured: that renderer misreads Mac OS 9.2.2's OpenGL 1.2.4 and finds none of its textures."
            ),
        ),
        "voodoo4" | "voodoo5" => {
            let other = if card == "voodoo4" { "voodoo5" } else { "voodoo4" };
            if let Ok(Some((path, _))) = crate::config::pci_card_rom(p, slot) {
                let file = path.file_name().map(|n| n.to_string_lossy().to_lowercase());
                if file.is_some_and(|f| f.contains(other)) {
                    warn(
                        v,
                        format!(
                            "PCI slot {slot}: {} looks like the {other}'s ROM, not the {card}'s (both cards have the same PCI IDs).",
                            path.display()
                        ),
                    );
                }
            }
            warn(
                v,
                format!(
                    "PCI slot {slot}: the {card}'s ROM runs in Open Firmware; with MacVoodoo's extensions the Mac OS uses the card as a second monitor (shown in a second window), drawing on it through its 2D engine. On the G4 with the AGP Rage 128 left out (Expansion Slots), the card is the only screen, in the main window, and games ask no \"select a display\" question."
                ),
            );
        }
        "scsi-53c875" => warn(
            v,
            format!(
                "PCI slot {slot}: a disk on the SCSI card mounts only with a SCSI Manager 4.3 driver on it: initialize a blank disk with Drive Setup from the Mac OS 9 CD. Disks made with Apple HD SC Setup or Pack Folder carry an older driver and are not mounted."
            ),
        ),
        _ => {}
    }
}

/// The start-up disk (`Profile::boot_device`): a disk on a PCI SCSI card
/// needs the card in that slot with a usable ROM and an image at that ID;
/// the other choices are checked against what the profile has.
fn boot_device_issues(p: &Profile, v: &mut Vec<Issue>) {
    use crate::config::BootChoice;
    if let Some(id) = p.startup_scsi_id {
        let text = if p.is_g3() || p.is_g4() {
            Some("The start-up SCSI ID is for the 68k Macs; the Power Macs use the start-up disk setting.".to_string())
        } else if p.is_mac128k() {
            Some(
                "The Macintosh 128K and 512K have no SCSI port; they start from a floppy."
                    .to_string(),
            )
        } else if id > 6 {
            Some(format!("Start-up SCSI ID {id}: the IDs are 0 to 6."))
        } else if p.scsi_disk(id).is_none() {
            Some(format!(
                "Start-up SCSI ID {id}: no hard disk is at that ID, so the ROM looks for another."
            ))
        } else {
            None
        };
        if let Some(text) = text {
            v.push(Issue {
                severity: Severity::Warn,
                text,
            });
        }
    }
    let choice = BootChoice::parse(&p.boot_device);
    if choice == BootChoice::Automatic {
        return;
    }
    let warn_text = |v: &mut Vec<Issue>, text: String| {
        v.push(Issue {
            severity: Severity::Warn,
            text,
        })
    };
    if !(p.is_g3() || p.is_g4()) {
        warn_text(
            v,
            "The start-up disk setting is for the Power Macintosh G3 and G4; this model ignores it.".into(),
        );
        return;
    }
    match &choice {
        BootChoice::PciScsi { slot, id } => {
            let start = format!("Start-up disk: PCI slot {slot}, SCSI ID {id}");
            if !limits(&p.model).pci_slots.contains(&slot.as_str()) {
                push_block(v, format!("{start}: there is no such slot here."));
                return;
            }
            if p.slots.pci.get(slot).map(String::as_str) != Some("scsi-53c875") {
                push_block(v, format!("{start}: there is no SCSI card in that slot."));
                return;
            }
            match crate::config::pci_card_rom(p, slot) {
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => {
                    push_block(
                        v,
                        format!("{start}: the card has no usable expansion ROM to start from."),
                    );
                }
            }
            let disk = p
                .slots
                .pci_scsi
                .get(slot)
                .and_then(|m| m.get(&id.to_string()));
            if disk.is_none() {
                push_block(v, format!("{start}: no disk is at that ID."));
            }
            if p.is_g3_beige() {
                warn_text(v, format!("{start}: this choice is not passed to the Beige G3, whose ROM starts from a disk on the card when it is the only one with a system (or choose it with the Startup Disk control panel in the Mac)."));
            }
        }
        BootChoice::HardDisk if p.scsi_hd.is_none() => {
            warn_text(
                v,
                "Start-up disk: the internal hard disk is chosen but the profile has none at ID 0."
                    .into(),
            );
        }
        BootChoice::CdRom if p.scsi_cd.is_empty() => {
            warn_text(
                v,
                "Start-up disk: the CD-ROM drive is chosen but no disc image is in it.".into(),
            );
        }
        BootChoice::Scsi(id) if !p.is_g3_beige() => {
            warn_text(v, format!("Start-up disk: SCSI ID {id} is a disk on the Beige G3's own SCSI bus; this model ignores the choice."));
        }
        BootChoice::Scsi(id) if !(2..=6).contains(id) => {
            warn_text(
                v,
                format!(
                    "Start-up disk: SCSI ID {id}: the Beige G3's SCSI disks are at IDs 2 to 6."
                ),
            );
        }
        BootChoice::Scsi(id) if p.scsi_disk(*id).is_none() => {
            warn_text(
                v,
                format!("Start-up disk: SCSI ID {id} is chosen but no hard disk is at that ID."),
            );
        }
        BootChoice::Path(path) if !path.contains(':') && !path.starts_with('/') => {
            warn_text(v, format!("Start-up disk: {path:?} does not look like an Open Firmware device path (e.g. hd:,\\:tbxi)."));
        }
        _ => {}
    }
}

/// A PCI card with a display of its own (a Voodoo2 only passes the main
/// screen's picture through).
pub fn is_display_card(card: &str) -> bool {
    matches!(card, "anubus-gfx" | "rage128-pci" | "voodoo4" | "voodoo5")
}

/// For tests: what blocks `p` other than a PCI card's expansion ROM that is
/// not in this checkout (the repository ships no ROMs; a stock profile
/// with a Rage 128 card is valid, and blocked only until the ROM is put in
/// `roms/`). That one is reported as a missing file.
#[cfg(test)]
pub fn config_blockers(p: &Profile) -> Vec<Issue> {
    check(p)
        .into_iter()
        .filter(|i| i.severity == Severity::Block)
        .filter(|i| {
            let absent = i.text.contains(crate::config::NO_EXPANSION_ROM);
            if absent {
                mac_core::fixtures::skip(&format!(
                    "missing a PCI card's expansion ROM in roms/{}",
                    mac_core::pci_rom::EXPANSION_DIR
                ));
            }
            !absent
        })
        .collect()
}

fn push_block(v: &mut Vec<Issue>, text: String) {
    v.push(Issue {
        severity: Severity::Block,
        text,
    });
}

/// True when the G3 profile's ROM is the first Beige G3 ROM (header
/// checksum `79D68D63`): its ATA code never selects device 1 on the first
/// channel, so a second hard disk there is ignored (78F57389 finds it).
fn g3_rom_is_rev_a(p: &Profile) -> bool {
    use std::io::Read;
    let mut head = [0u8; 4];
    std::fs::File::open(p.rom_path())
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok_and(|()| u32::from_be_bytes(head) == 0x79D6_8D63)
}

/// The screen sizes the Mac OS's ATI Rage II+ driver offers on the Beige
/// G3: with the emulated DDC monitor (its EDID) up to 1600x1200, with a
/// sense-line-only monitor (`no_ddc`) the multiple-scan list up to
/// 1024x768. 1920x1080 is in the EDID but not in the driver's timing list.
pub fn g3_modes(no_ddc: bool) -> &'static [(u32, u32)] {
    if no_ddc {
        &[(512, 384), (640, 480), (800, 600), (832, 624), (1024, 768)]
    } else {
        &[
            (640, 480),
            (800, 600),
            (832, 624),
            (1024, 768),
            (1152, 870),
            (1280, 1024),
            (1600, 1200),
        ]
    }
}

/// Video RAM of the G3's ATI chip in MB as `build_g3` gives it (2, 4 or 6).
pub fn g3_vram_mb(vram_kb: u32) -> u32 {
    match vram_kb / 1024 {
        0..=2 => 2,
        3..=4 => 4,
        _ => 6,
    }
}

/// The Beige G3's display: the profile's size is the mode the Mac OS is
/// expected to use (it picks it in the Monitors control panel or the
/// Control Strip), so a size the driver does not offer is refused.
fn check_g3_display(p: &Profile, v: &mut Vec<Issue>) {
    let (w, h) = (p.video.width, p.video.height);
    if (w, h) == (0, 0) {
        return;
    }
    let modes = g3_modes(p.video.no_ddc);
    let (mw, mh) = *modes.last().expect("modes");
    let list = modes
        .iter()
        .map(|(w, h)| format!("{w}x{h}"))
        .collect::<Vec<_>>()
        .join(", ");
    if w > mw || h > mh {
        let text = if p.video.no_ddc {
            format!(
                "Without DDC the G3's monitor is a multiple-scan display up to {mw}x{mh}; {w}x{h} is too large. Turn on the DDC monitor for up to 1600x1200."
            )
        } else {
            format!("The G3's ATI Rage II+ shows up to {mw}x{mh} ({list}); {w}x{h} is too large.")
        };
        push_block(v, text);
        return;
    }
    if !modes.contains(&(w, h)) {
        v.push(Issue {
            severity: Severity::Warn,
            text: format!("{w}x{h} is not a mode the G3's Mac OS offers ({list})."),
        });
    }
    let bytes = |depth: u8| {
        let bpp = match depth {
            0..=8 => 1,
            9..=16 => 2,
            _ => 4,
        };
        w * h * bpp
    };
    let vram = g3_vram_mb(p.video.vram_kb);
    let need = bytes(p.video.depth);
    if need > vram << 20 {
        let fix = match [4u32, 6].into_iter().find(|mb| need <= mb << 20) {
            Some(mb) => format!("give the chip {mb} MB"),
            None => "no video RAM option holds it".into(),
        };
        v.push(Issue {
            severity: Severity::Warn,
            text: format!(
                "{w}x{h} at {}-bit needs more than the {vram} MB of video RAM ({fix}); the Mac OS offers fewer colours at this size.",
                p.video.depth
            ),
        });
    }
}

/// The LC III's monitor: one its video senses (`builder::lciii_monitor`),
/// thousands of colours at 640x480 only, the portrait in black and white.
fn check_lciii_display(p: &Profile, v: &mut Vec<Issue>) {
    let (w, h, depth) = (p.video.width, p.video.height, p.video.depth);
    if crate::builder::lciii_monitor(p).is_none() {
        push_block(
            v,
            format!("The Macintosh LC III drives 512x384, 640x480, 640x870 (portrait) or 832x624 monitors, not {w}x{h}."),
        );
    } else if (w, h) == (640, 870) && depth > 1 {
        push_block(
            v,
            format!(
                "The 15-inch Portrait on the Macintosh LC III is black and white, not {depth}-bit."
            ),
        );
    } else if depth > 8 && (depth > 16 || (w, h) != (640, 480)) {
        push_block(
            v,
            format!("The Macintosh LC III's video shows up to 256 colours at {w}x{h} (thousands at 640x480 only), not {depth}-bit."),
        );
    }
}

/// The LC II's monitor: one its video senses (`builder::lcii_monitor`),
/// thousands of colours at 512x384 only (the ROM's modes for 512 KB of
/// video RAM).
fn check_lcii_display(p: &Profile, v: &mut Vec<Issue>) {
    let (w, h, depth) = (p.video.width, p.video.height, p.video.depth);
    if crate::builder::lcii_monitor(p).is_none() {
        push_block(
            v,
            format!("The Macintosh LC II drives 512x384 or 640x480 monitors, not {w}x{h}."),
        );
    } else if depth > 8 && (depth > 16 || (w, h) != (512, 384)) {
        push_block(
            v,
            format!("The Macintosh LC II's video shows up to 256 colours at {w}x{h} (thousands at 512x384 only), not {depth}-bit."),
        );
    }
}

/// The Power Macintosh 8500's monitor (one Control senses:
/// `pm8500::monitor_for`) and video RAM (2 or 4 MB). The Mac OS picks the
/// depth, millions of colours on all three.
fn check_pm8500_display(p: &Profile, v: &mut Vec<Issue>) {
    let (w, h) = (p.video.width, p.video.height);
    if crate::pm8500::monitor_for(w, h).is_none() {
        push_block(
            v,
            format!("The Power Macintosh 8500's Control video drives the 12-inch (512x384), 13-inch (640x480) and 17-inch multiple-scan (832x624) monitors here, not {w}x{h}."),
        );
    }
    if crate::builder::pm8500_vram_mb(p).is_none() {
        push_block(
            v,
            format!(
                "The Power Macintosh 8500 has 2 or 4 MB of video RAM, not {} KB.",
                p.video.vram_kb
            ),
        );
    }
}

/// The 7100's and 8100's monitor: the 13-inch RGB display (640x480), the
/// one their on-board video has been seen to drive.
fn check_pdm_display(p: &Profile, v: &mut Vec<Issue>) {
    let (w, h) = (p.video.width, p.video.height);
    if !matches!((w, h), (0, 0) | (640, 480)) {
        push_block(
            v,
            format!("The on-board video of the Power Macintosh 6100, 7100 and 8100 drives the 13-inch display (640x480) here, not {w}x{h}."),
        );
    }
}

/// The external SCSI bus (`Profile::scsi_external`): IDs 0 to 6 with a
/// disk or a CD-ROM there, on the 8500 (the 53C94) and the 8100 (Curio's
/// 53C94) only.
fn check_scsi_external(p: &Profile, v: &mut Vec<Issue>) {
    if p.scsi_external.is_empty() {
        return;
    }
    if !(p.is_pm8500() || p.model == "pm8100") {
        v.push(Issue {
            severity: Severity::Warn,
            text: "The external SCSI bus setting (scsi_external) is for the Power Macintosh 8100 and 8500; this model has one bus.".into(),
        });
        return;
    }
    for &id in &p.scsi_external {
        // (An empty CD-ROM drive is at ID 3 when nothing else is.)
        let used = p.scsi_disk(id).is_some()
            || p.scsi_cd.contains_key(&id.to_string())
            || id == crate::builder::CD_DRIVE_ID;
        if id > 6 {
            push_block(v, format!("External SCSI ID {id}: the IDs are 0 to 6."));
        } else if !used {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "External SCSI ID {id}: no disk or CD-ROM is at that ID, so the setting does nothing."
                ),
            });
        }
    }
}

/// Every problem with `p`, blocking ones first.
pub fn check(p: &Profile) -> Vec<Issue> {
    let mut v = Vec::new();
    let l = limits(&p.model);
    let me = name(&p.model);
    // A colour video card in a slot lifts the on-board video limits.
    let has_video_card = crate::config::nubus_video_card(p);
    // RAM.
    if !l.ram_kb.is_empty() {
        if !l.ram_kb.contains(&p.ram_kb) {
            let list: Vec<String> = l
                .ram_kb
                .iter()
                .map(|&k| crate::config::ram_text(k))
                .collect();
            push_block(
                &mut v,
                format!(
                    "{me} takes {} of RAM, not {} KB.{}",
                    list.join(", "),
                    p.ram_kb,
                    requires(|x| x.max_ram_kb > l.max_ram_kb)
                ),
            );
        }
    } else if !p.ram_kb.is_multiple_of(1024) || p.ram_kb < 1024 || p.ram_kb > l.max_ram_kb {
        push_block(
            &mut v,
            format!(
                "{me} takes 1 to {} MB of RAM in whole megabytes.",
                l.max_ram_kb / 1024
            ),
        );
    }
    if p.is_mac128k() && (!p.scsi_disks().is_empty() || !p.scsi_cds().is_empty()) {
        push_block(
            &mut v,
            format!("{me} has no SCSI port: hard disks and CD-ROMs need a later Macintosh."),
        );
    }
    // FPU and PMMU.
    if p.fpu && !l.fpu {
        push_block(
            &mut v,
            if p.model == "iisi" {
                format!(
                    "{me} has no FPU on its logic board (the 68882 went on the slot's adapter card, which is not emulated).{}",
                    requires(|x| x.fpu)
                )
            } else if matches!(p.model.as_str(), "lc580" | "centris610") {
                format!(
                    "{me} has a 68LC040, the 68040 without its FPU.{}",
                    requires(|x| x.fpu)
                )
            } else if matches!(p.model.as_str(), "classicii" | "lcii" | "lciii") {
                format!(
                    "{me} has no FPU (its 68882 socket is empty, and a fitted one is not emulated).{}",
                    requires(|x| x.fpu)
                )
            } else {
                format!("{me} has no FPU (it has a 68000).{}", requires(|x| x.fpu))
            },
        );
    }
    // Video.
    if p.video.depth > l.max_depth.max(1) && p.video != crate::config::VideoCfg::default() {
        let card = !l.nubus.is_empty();
        if l.max_depth <= 1 {
            push_block(
                &mut v,
                format!(
                    "{me} has a 1-bit black-and-white screen, not {}-bit colour.{}",
                    p.video.depth,
                    requires(|x| x.max_depth > 1)
                ),
            );
        } else if card && !has_video_card {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "{}-bit colour needs a NuBus video card; the on-board video of the {me} stops at {} bits.",
                    p.video.depth, l.max_depth
                ),
            });
        }
    }
    let (w, h) = (p.video.width, p.video.height);
    if p.model == "lciii" {
        check_lciii_display(p, &mut v);
    } else if p.model == "lcii" {
        check_lcii_display(p, &mut v);
    } else if p.is_g3() {
        check_g3_display(p, &mut v);
    } else if p.is_pm8500() {
        check_pm8500_display(p, &mut v);
    } else if p.is_pdm() {
        check_pdm_display(p, &mut v);
    } else if (w, h) != (0, 0)
        && (w > l.max_res.0 || h > l.max_res.1)
        && p.video != crate::config::VideoCfg::default()
    {
        if l.nubus.is_empty() {
            let mut text = format!(
                "{me} shows {}x{} only; {w}x{h} is too large.",
                l.max_res.0, l.max_res.1
            );
            text.push_str(&requires(|x| {
                x.max_res.0 >= w && x.max_res.1 >= h && !x.nubus.is_empty()
            }));
            v.push(Issue {
                severity: Severity::Block,
                text,
            });
        } else if !has_video_card {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "{w}x{h} needs a NuBus video card; the on-board video of the {me} is {}x{}.",
                    l.max_res.0, l.max_res.1
                ),
            });
        }
    }
    if has_video_card && (w, h) != (0, 0) {
        let need = mac_core::colorfb::card_vram_kb(w, h, u32::from(p.video.depth));
        if p.video.vram_kb > 0 && p.video.vram_kb < need {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "{w}x{h} at {}-bit needs {} MB of video RAM; the card has {} MB.",
                    p.video.depth,
                    need / 1024,
                    p.video.vram_kb / 1024
                ),
            });
        }
        if !mac_core::colorfb::screen_size_ok(w, h) {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "{w}x{h} is not a size the video card can show (even widths from 320x200 to {}x{}); it will start at 640x480.",
                    mac_core::colorfb::MAX_SCREEN.0,
                    mac_core::colorfb::MAX_SCREEN.1
                ),
            });
        } else if let Some(deepest) = mac_core::colorfb::deepest_for_width(w) {
            let bits = if deepest.storage_bits() == 32 {
                24
            } else {
                deepest.storage_bits()
            };
            if u32::from(p.video.depth) > bits {
                v.push(Issue {
                    severity: Severity::Warn,
                    text: format!(
                        "A screen {w} pixels wide stops at {bits}-bit colour: System 7 does not start in direct colour on wider screens (thousands up to 4096 pixels, millions up to 3440)."
                    ),
                });
            }
        }
    }
    // Processor clock.
    if p.cpu_boost > 1 {
        if p.model != "quadra700" {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "A faster processor clock is only available on the Macintosh Quadra 700; the {me} runs at its own speed."
                ),
            });
        } else if !crate::config::CPU_BOOSTS.contains(&p.cpu_boost) {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "The processor clock can be 1x, 2x or 4x; {}x is taken as 4x at most.",
                    p.cpu_boost
                ),
            });
        }
    }
    // Slots.
    for (slot, card) in &p.slots.nubus {
        if !l.nubus.contains(&slot.as_str()) {
            let text = if l.nubus.is_empty() {
                format!(
                    "{me} has no NuBus slots (card {card:?} in slot ${slot}).{}",
                    requires(|x| !x.nubus.is_empty())
                )
            } else {
                format!(
                    "{me} has NuBus slots {} only (card {card:?} in slot ${slot}).",
                    l.nubus.join(", ")
                )
            };
            push_block(&mut v, text);
        } else if !mac_devices::nubus::is_video_card(card) {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!("Slot ${slot}: {card:?} is not emulated yet (only anubus-gfx is)."),
            });
        }
    }
    // A NuBus Mac's on-board video and a display card.
    if !l.nubus.is_empty() {
        let card_in_slot = p.slots.nubus.iter().any(|(slot, c)| {
            l.nubus.contains(&slot.as_str()) && mac_devices::nubus::is_video_card(c)
        });
        if p.slots.onboard_video == Some(false) && !card_in_slot {
            push_block(
                &mut v,
                format!("NuBus slots: the on-board video is off and no display card is in a slot, so {me} would have no screen. Put anubus-gfx in a slot or turn the on-board video on."),
            );
        } else if card_in_slot && crate::config::nubus_onboard_video(p) {
            v.push(Issue {
                severity: Severity::Warn,
                text: "On-board video is kept beside the display card: the Mac has two screens, the on-board one in the main window and the card's in a second window.".into(),
            });
        }
    }
    for (slot, card) in &p.slots.pci {
        if !l.pci_slots.contains(&slot.as_str()) {
            let text = if l.pci_slots.is_empty() {
                format!(
                    "{me} has no PCI slots for cards (card {card:?} in slot {slot}).{}",
                    requires(|x| !x.pci_slots.is_empty())
                )
            } else {
                format!(
                    "{me} has PCI slots {} only (card {card:?} in slot {slot}).",
                    l.pci_slots.join(", ")
                )
            };
            push_block(&mut v, text);
        } else if mac_devices::pci::Card::info(card).is_none() {
            let known: Vec<&str> = mac_devices::pci::CARDS.iter().map(|c| c.name).collect();
            push_block(
                &mut v,
                format!(
                    "PCI slot {slot}: there is no card {card:?} (cards: {}).",
                    known.join(", ")
                ),
            );
        } else {
            pci_card_issues(p, slot, card, &mut v);
        }
    }
    // The G4's AGP card (`[slots] gpu`): one it takes, and only on the G4.
    if !p.slots.gpu.trim().is_empty() {
        if p.model != "g4sawtooth" {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "AGP graphics: gpu = {:?} is for the Power Mac G4; this machine has no AGP slot and does not read it.",
                    p.slots.gpu
                ),
            });
        } else if let Err(e) = crate::config::g4_agp_device(p) {
            push_block(&mut v, format!("AGP graphics: {e}."));
        } else if p.slots.agp_video
            && crate::config::g4_agp_device(p) == Ok(ppc_g4::presets::RADEON_DEVICE)
        {
            v.push(Issue {
                severity: Severity::Warn,
                text: "AGP graphics: the Radeon 7500 is newer here than the Rage 128. Mac OS X 10.2 reaches its desktop with Quartz Extreme and Mac OS 9.2.2 with ATI's 2D acceleration; under Mac OS 9 QuickDraw 3D, Quake III Arena's OpenGL and a QuickTime movie were checked, other games and longer play are untested.".into(),
            });
        }
    }
    // A G4 without its AGP Rage 128 shows only what a PCI display card
    // shows.
    // The same for a G3 without its on-board ATI.
    let own_video = crate::config::own_video(p);
    if !own_video {
        let display = p
            .slots
            .pci
            .iter()
            .any(|(slot, c)| l.pci_slots.contains(&slot.as_str()) && is_display_card(c));
        let g3 = p.model == "g3beige";
        if !display && p.is_g3bw() {
            push_block(
                &mut v,
                "PCI slots: the Blue and White G3 has no video on its board; it needs a display card in a PCI slot (the machine's own is rage128-pci in J12).".into(),
            );
        } else if !display {
            push_block(
                &mut v,
                format!(
                    "PCI slots: without the {} needs a display card in a PCI slot (anubus-gfx, rage128-pci, voodoo4 or voodoo5) to have a screen.",
                    if g3 {
                        "on-board ATI video the G3"
                    } else {
                        "AGP Rage 128 the G4"
                    }
                ),
            );
        } else if g3 {
            v.push(Issue {
                severity: Severity::Warn,
                text: "On-board video is off: the display card in the lowest PCI slot is the G3's only screen, in the main window. Open Firmware shows nothing (its console is the serial port), so the screen stays black until the Mac OS opens the card's driver. Tried with anubus-gfx under Mac OS 9.2.2.".into(),
            });
        }
    }
    // The app has a window for the machine's own video and one more: a
    // display card past those is driven by the Mac OS and shown nowhere.
    let display_cards: Vec<&str> = p
        .slots
        .pci
        .iter()
        .filter(|(slot, c)| l.pci_slots.contains(&slot.as_str()) && is_display_card(c))
        .map(|(slot, _)| slot.as_str())
        .collect();
    let windows = if own_video { 1 } else { 2 };
    if display_cards.len() > windows {
        v.push(Issue {
            severity: Severity::Warn,
            text: format!(
                "PCI slots: {} display cards, and Anubus shows {windows} of them (in slot order); the Mac OS still uses the card in slot {} as a monitor, but its picture is not shown.",
                display_cards.len(),
                display_cards[windows..].join(", ")
            ),
        });
    }
    boot_device_issues(p, &mut v);
    check_scsi_external(p, &mut v);
    if (p.is_pm8500() || p.is_pdm()) && (p.floppy1.is_some() || p.floppy2.is_some()) {
        let name = crate::config::model_info(&p.model).map_or("Power Macintosh", |m| m.name);
        v.push(Issue {
            severity: Severity::Warn,
            text: format!("The {name}'s floppy drive (SWIM3) is not emulated yet: the floppy disks are left out."),
        });
    }
    for slot in p.slots.pci_rom.keys() {
        if !p.slots.pci.contains_key(slot) {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!("PCI slot {slot}: an expansion ROM is chosen but there is no card."),
            });
        }
    }
    for (slot, disks) in &p.slots.pci_scsi {
        if p.slots.pci.get(slot).map(String::as_str) != Some("scsi-53c875") {
            push_block(
                &mut v,
                format!("PCI slot {slot}: disks are set for a SCSI card, but the slot has none."),
            );
            continue;
        }
        for (id, path) in disks {
            if !matches!(id.parse::<u8>(), Ok(0..=6)) {
                push_block(
                    &mut v,
                    format!("PCI slot {slot}: SCSI ID {id} is not 0 to 6 (7 is the card)."),
                );
                continue;
            }
            let file = crate::config::resolve(path);
            if !file.is_file() {
                push_block(
                    &mut v,
                    format!("PCI slot {slot}, SCSI ID {id}: {path} is missing."),
                );
            } else if !crate::builder::is_sparse_image(&file) {
                push_block(
                    &mut v,
                    format!(
                        "PCI slot {slot}, SCSI ID {id}: {path} is a raw image; a disk on a PCI SCSI card has to be a sparse image (written in place; Drives > Create)."
                    ),
                );
            }
        }
    }
    for (port, link) in [
        ("modem", &p.network.modem_link),
        ("printer", &p.network.printer_link),
    ] {
        if let Err(e) = crate::serial_link::Link::parse(link) {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!("The {port} port's host link is not used: {e}"),
            });
        }
    }
    if !p.network.printer_link.trim().is_empty() && p.printer {
        v.push(Issue {
            severity: Severity::Warn,
            text: "The printer port is carried to the host: the virtual ImageWriter hears nothing while it is.".into(),
        });
    }
    if p.ata_hd.is_some() && !p.is_lc580() {
        v.push(Issue {
            severity: Severity::Warn,
            text: format!(
                "{me} has no internal ATA bus: the ATA hard disk (ata_hd) is left out. It is the LC 580's."
            ),
        });
    }
    if p.is_g3bw() && !p.scsi_extra.is_empty() {
        v.push(Issue {
            severity: Severity::Warn,
            text: format!(
                "{me} has no built-in SCSI bus: the hard disks at IDs 2 to 6 are left out. IDs 0 and 1 are its ATA disks; a SCSI card in a PCI slot takes disks of its own."
            ),
        });
    }
    if p.is_g3_beige() && p.scsi_hd2.is_some() && g3_rom_is_rev_a(p) {
        v.push(Issue {
            severity: Severity::Warn,
            text: "The hard disk at ID 1 is the G3's ATA slave, which the Mac OS looks for only with the later G3 ROM (78F57389); with the first one (79D68D63) it stays unseen. Choose the other ROM in CPU, ROM & RAM."
                .into(),
        });
    }
    if p.network.ethernet
        && p.wombat().is_none()
        && !matches!(
            p.model.as_str(),
            "g3beige" | "g3bw" | "g4yikes" | "g4sawtooth"
        )
    {
        v.push(Issue {
            severity: Severity::Warn,
            text: "Ethernet is emulated only on the Wombat board's Macs (the Centris 610 and 650, the Quadra 610, 650 and 800: built-in Sonic), the Power Macintosh G3 (built-in BMAC) and G4 (built-in GMAC).".into(),
        });
    }
    check_cpu(p, &mut v);
    if !model_info(&p.model).is_some_and(|m| m.available) {
        let why =
            crate::config::not_emulated_why(&p.model).map_or(String::new(), |w| format!(": {w}"));
        push_block(&mut v, format!("{me} is not emulated yet{why}."));
    }
    let _ = l.pci;
    // The Power Macs' instruction cache: a size outside the bounds is
    // clamped when the machine is built.
    let pages = p.advanced.jit_cache_pages;
    if (p.is_g3() || p.is_g4()) && ppc_core::clamp_code_pages(pages) != pages {
        v.push(Issue {
            severity: Severity::Warn,
            text: format!(
                "The JIT instruction cache takes {} to {} pages; {} will be used, not {pages}.",
                ppc_core::MIN_CODE_PAGES,
                ppc_core::MAX_CODE_PAGES,
                ppc_core::clamp_code_pages(pages)
            ),
        });
    }
    v.sort_by_key(|i| i.severity == Severity::Warn);
    v
}

/// The processor clock and card: settable on the G4 only.
fn check_cpu(p: &Profile, v: &mut Vec<Issue>) {
    if !p.is_g4() {
        if p.cpu_mhz != 0 {
            v.push(Issue {
                severity: Severity::Warn,
                text: format!(
                    "The processor clock is set by the model; the {} runs at its own speed (only the Power Macintosh G4's clock can be chosen).",
                    name(&p.model)
                ),
            });
        }
        if !p.cpu_card.is_empty() {
            push_block(
                v,
                "A processor card can only be chosen on the Power Macintosh G4.".into(),
            );
        }
        return;
    }
    if !p.g4_preset.is_empty() && ppc_g4::presets::preset(&p.g4_preset).is_none() {
        push_block(v, format!("Unknown G4 configuration {:?}.", p.g4_preset));
    }
    let mhz = p.g4_config().mhz;
    if !ppc_g4::PLL_RATIOS
        .iter()
        .any(|(_, r)| r * ppc_g4::BUS_MHZ == mhz * 10)
    {
        push_block(
            v,
            format!(
                "{mhz} MHz is not a PLL setting of the G4's 100 MHz bus (3x to 10x in half steps)."
            ),
        );
    } else if !(350..=500).contains(&mhz) {
        v.push(Issue {
            severity: Severity::Warn,
            text: format!("The Power Macintosh G4 (AGP Graphics) shipped at 350 to 500 MHz; {mhz} MHz is outside that."),
        });
    }
    if !matches!(p.cpu_card.as_str(), "" | "750") {
        push_block(
            v,
            format!(
                "Unknown processor card {:?} (the 7400 or \"750\").",
                p.cpu_card
            ),
        );
    }
    if p.floppy1.is_some() || p.floppy2.is_some() {
        v.push(Issue {
            severity: Severity::Warn,
            text: "The Power Macintosh G4 has no floppy drive.".into(),
        });
    }
    if !p.scsi_extra.is_empty() {
        v.push(Issue {
            severity: Severity::Warn,
            text: "The Power Macintosh G4 takes hard disks at IDs 0 and 1 only (the master and slave of its ATA bus).".into(),
        });
    }
}

/// True when some issue blocks applying `p`.
pub fn blocked(p: &Profile) -> bool {
    check(p).iter().any(|i| i.severity == Severity::Block)
}

#[cfg(test)]
mod tests;
