//! The CPU, ROM & RAM page: the model's memory sizes, the speed, the G4's
//! processor and the PowerPC JIT's code cache.

use super::{badge, ellipsize, group, quickstart::rom_picker, PanelCtx};
use crate::config::{self, Profile};
use mac_core::rom_db::RomStatus;

const RAM_COMPACT: [(usize, &str); 3] = [(1024, "1 MB"), (2048, "2 MB"), (4096, "4 MB")];

const RAM_PLUS: [(usize, &str); 4] = [
    (1024, "1 MB"),
    (2048, "2 MB"),
    (2560, "2.5 MB"),
    (4096, "4 MB"),
];

const RAM_128K: [(usize, &str); 1] = [(128, "128 KB")];

const RAM_512K: [(usize, &str); 1] = [(512, "512 KB")];

const RAM_G3: [(usize, &str); 4] = [
    (32768, "32 MB"),
    (65536, "64 MB"),
    (131072, "128 MB"),
    (262144, "256 MB"),
];

/// The Power Macintosh 8500 (`validate::PM8500_RAM_KB`).
const RAM_PM8500: [(usize, &str); 7] = [
    (16384, "16 MB"),
    (32768, "32 MB"),
    (65536, "64 MB"),
    (131072, "128 MB"),
    (262144, "256 MB"),
    (524288, "512 MB"),
    (1048576, "1 GB"),
];

/// The Power Macintosh 7100 and 8100 (`validate::PDM_RAM_KB`): the
/// board's 8 MB and SIMMs.
const RAM_PDM: [(usize, &str); 6] = [
    (16384, "16 MB"),
    (24576, "24 MB"),
    (32768, "32 MB"),
    (40960, "40 MB"),
    (73728, "72 MB"),
    (131072, "128 MB"),
];

/// The Power Macintosh 6100 (`validate::PM6100_RAM_KB`): the board's
/// 8 MB alone or with a pair of SIMMs.
const RAM_PM6100: [(usize, &str); 5] = [
    (8192, "8 MB"),
    (16384, "16 MB"),
    (24576, "24 MB"),
    (40960, "40 MB"),
    (73728, "72 MB"),
];

const RAM_G3BW: [(usize, &str); 3] = [(65536, "64 MB"), (131072, "128 MB"), (262144, "256 MB")];

const RAM_G4: [(usize, &str); 8] = [
    (65536, "64 MB"),
    (131072, "128 MB"),
    (262144, "256 MB"),
    (524288, "512 MB"),
    (786432, "768 MB"),
    (1048576, "1 GB"),
    (1572864, "1.5 GB"),
    (2097152, "2 GB"),
];

const RAM_QUADRA: [(usize, &str); 4] = [
    (4096, "4 MB"),
    (8192, "8 MB"),
    (16384, "16 MB"),
    (69632, "68 MB"),
];

const RAM_QUADRA900: [(usize, &str); 7] = [
    (4096, "4 MB"),
    (8192, "8 MB"),
    (16384, "16 MB"),
    (32768, "32 MB"),
    (65536, "64 MB"),
    (131072, "128 MB"),
    (262144, "256 MB"),
];

/// The Quadra 650 and 800 and the Centris 650: 8 MB on the board and four
/// SIMMs
/// (`validate::WOMBAT_RAM_KB`).
const RAM_WOMBAT: [(usize, &str); 13] = [
    (8192, "8 MB"),
    (12288, "12 MB"),
    (16384, "16 MB"),
    (20480, "20 MB"),
    (24576, "24 MB"),
    (32768, "32 MB"),
    (40960, "40 MB"),
    (49152, "48 MB"),
    (57344, "56 MB"),
    (73728, "72 MB"),
    (90112, "88 MB"),
    (106496, "104 MB"),
    (139264, "136 MB"),
];

/// The Centris 610 and Quadra 610: 4 MB on the board and two SIMMs
/// (`validate::WOMBAT_610_RAM_KB`).
const RAM_WOMBAT_610: [(usize, &str); 9] = [
    (4096, "4 MB"),
    (8192, "8 MB"),
    (12288, "12 MB"),
    (16384, "16 MB"),
    (20480, "20 MB"),
    (24576, "24 MB"),
    (36864, "36 MB"),
    (40960, "40 MB"),
    (69632, "68 MB"),
];

const RAM_IICI: [(usize, &str); 6] = [
    (1024, "1 MB"),
    (4096, "4 MB"),
    (8192, "8 MB"),
    (16384, "16 MB"),
    (32768, "32 MB"),
    (65536, "64 MB"),
];

/// The IIsi: 1 MB on the board and two pairs of SIMMs.
const RAM_IISI: [(usize, &str); 5] = [
    (2048, "2 MB"),
    (5120, "5 MB"),
    (8192, "8 MB"),
    (17408, "17 MB"),
    (65536, "64 MB"),
];

/// The Classic II: 2 MB on the board and an expansion card of 2, 4 or 8
/// MB (`mac_classic::mac2::CLASSIC_II_RAM_MB`).
const RAM_CLASSIC_II: [(usize, &str); 4] = [
    (2048, "2 MB"),
    (4096, "4 MB"),
    (6144, "6 MB"),
    (10240, "10 MB"),
];

/// The LC II: 4 MB on the board and a pair of SIMMs
/// (`mac_classic::mac2::LC_II_RAM_MB`); the V8 shows 10 MB of 12.
const RAM_LC_II: [(usize, &str); 4] = [
    (4096, "4 MB"),
    (6144, "6 MB"),
    (8192, "8 MB"),
    (12288, "12 MB (10 MB usable)"),
];

/// The LC III: 4 MB on the board and one SIMM of 2, 4, 8, 16 or 32 MB
/// (`mac_classic::mac2::LC_III_RAM_MB`).
const RAM_LC_III: [(usize, &str); 6] = [
    (4096, "4 MB"),
    (6144, "6 MB"),
    (8192, "8 MB"),
    (12288, "12 MB"),
    (20480, "20 MB"),
    (36864, "36 MB"),
];

const RAM_LC_580: [(usize, &str); 4] = [
    (4096, "4 MB"),
    (8192, "8 MB"),
    (16384, "16 MB"),
    (32768, "32 MB"),
];

/// The SE/30, IIx and IIcx (`mac_classic::mac2::Board::RAM_MB`).
const RAM_GLUE: [(usize, &str); 9] = [
    (1024, "1 MB"),
    (2048, "2 MB"),
    (4096, "4 MB"),
    (5120, "5 MB"),
    (8192, "8 MB"),
    (16384, "16 MB"),
    (32768, "32 MB"),
    (65536, "64 MB"),
    (131072, "128 MB"),
];

const SPEEDS: [(u32, &str); 5] = [
    (1, "1x Real-Time (60.15 Hz)"),
    (2, "2x"),
    (4, "4x"),
    (8, "8x"),
    (0, "Unthrottled"),
];

/// The G4's configuration, processor clock and card (CPU, ROM & RAM page).
fn g4_cpu(ui: &mut egui::Ui, d: &mut Profile) {
    let current = d.g4_config();
    egui::ComboBox::from_label("Configuration (drive wiring)")
        .selected_text(if d.g4_preset.is_empty() {
            ppc_g4::presets::PRESETS[0].id
        } else {
            d.g4_preset.as_str()
        })
        .show_ui(ui, |ui| {
            for g in &ppc_g4::presets::PRESETS {
                if ui.selectable_label(d.g4_preset == g.id, g.name).clicked() {
                    d.g4_preset = g.id.into();
                    d.cpu_mhz = g.mhz;
                    d.ram_kb = g.ram_mb * 1024;
                    d.cpu_card = if g.cpu == ppc_core::CpuModel::Ppc750 {
                        "750".into()
                    } else {
                        String::new()
                    };
                }
            }
        });
    egui::ComboBox::from_label("Processor clock")
        .selected_text(format!("{} MHz", current.mhz))
        .show_ui(ui, |ui| {
            for mhz in [350, 400, 450, 500] {
                ui.selectable_value(&mut d.cpu_mhz, mhz, format!("{mhz} MHz"));
            }
        });
    egui::ComboBox::from_label("Processor card")
        .selected_text(if d.cpu_card == "750" {
            "PowerPC 750 (G3)"
        } else {
            "PowerPC 7400 (G4)"
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut d.cpu_card, String::new(), "PowerPC 7400 (G4)");
            ui.selectable_value(&mut d.cpu_card, "750".to_string(), "PowerPC 750 (G3)");
        });
    ui.label("The clock is what Open Firmware and the Mac OS report (PLL straps); Anubus runs the processor as fast as the host allows, about 100 million instructions a second.");
}

/// The pages of guest code the Power Macs' instruction cache can hold at
/// most for this profile: its RAM and its ROM (the G3's 4 MB ROM, the
/// G4's 16 MB flash window); `None` for the 68k Macs, which have none.
pub(crate) fn code_page_cap(p: &Profile) -> Option<usize> {
    let rom_pages = if p.is_g3() {
        1024
    } else if p.is_g4() {
        4096
    } else {
        return None;
    };
    Some(p.ram_kb / 4 + rom_pages)
}

/// Megabytes of guest code in `pages` pages of 4 KB.
fn pages_mb(pages: usize) -> usize {
    pages * 4 / 1024
}

/// The Power Macs' instruction cache (the CPU, ROM & RAM page's JIT box).
fn jit_cache(ui: &mut egui::Ui, d: &mut Profile) {
    let note = egui::Color32::from_rgb(230, 190, 60);
    let cap = code_page_cap(d);
    if cap.is_none() {
        ui.label("Used by the Power Macintosh G3 and G4 only; this model ignores it.");
    }
    let a = &mut d.advanced;
    for (n, name, host) in config::JIT_CACHE_PRESETS {
        ui.radio_value(
            &mut a.jit_cache_pages,
            n,
            format!(
                "{name}: {n} pages, {} MB of guest code ({host})",
                pages_mb(n)
            ),
        );
    }
    let preset = config::JIT_CACHE_PRESETS
        .iter()
        .any(|p| p.0 == a.jit_cache_pages);
    ui.horizontal(|ui| {
        if ui.radio(!preset, "Custom:").clicked() && preset {
            a.jit_cache_pages = 2048;
        }
        ui.add_enabled(
            !preset,
            egui::DragValue::new(&mut a.jit_cache_pages)
                .range(ppc_core::MIN_CODE_PAGES..=ppc_core::MAX_CODE_PAGES)
                .speed(64)
                .suffix(" pages"),
        );
        ui.label(format!(
            "({} to {})",
            ppc_core::MIN_CODE_PAGES,
            ppc_core::MAX_CODE_PAGES
        ));
    });
    let pages = ppc_core::clamp_code_pages(a.jit_cache_pages);
    ui.label(format!(
        "{pages} pages x 4 KB = {} MB of guest code; about {} MB of host memory for its tables.",
        pages_mb(pages),
        pages * 13 / 1024
    ));
    if let Some(cap) = cap.filter(|&c| c < pages) {
        ui.label(format!(
            "This Mac's RAM and ROM have {cap} pages: the cache holds {cap} ({} MB).",
            pages_mb(cap)
        ));
    }
    ui.label(
        "A larger cache keeps more compiled code (no evictions, fewer recompiles); a smaller one uses less host memory. Takes effect when the Mac next starts: Apply asks to restart it.",
    );
    if let Some(n) = ppc_core::code_pages_env() {
        ui.colored_label(
            note,
            format!(
                "{}={n} in the environment overrides this setting.",
                ppc_core::CODE_PAGES_ENV
            ),
        );
    }
}

/// The CPU, ROM & RAM page: the processor and the emulation speed beside
/// the memory, the Power Macs' JIT cache, and the ROM with the ROMs found.
pub(super) fn cpu_page(
    ui: &mut egui::Ui,
    body_h: f32,
    d: &mut Profile,
    pc: &PanelCtx<'_>,
    out: &mut Vec<String>,
    rom_table_dirty: &mut bool,
) {
    ui.heading("CPU, ROM & RAM");
    ui.columns(2, |c| {
        group(&mut c[0], "CPU", |ui| {
            let cpu = config::model_info(&d.model).map_or("68000", |m| m.cpu);
            ui.label(format!("Processor: {cpu} (set by the model)"));
            if d.model == "g4sawtooth" {
                g4_cpu(ui, d);
            }
            if d.model == "iisi" {
                ui.label("No FPU: the IIsi's 68882 went on the adapter card of its slot.");
            } else if d.model == "classicii" {
                ui.label("No FPU: the Classic II's 68882 socket is empty.");
            } else if d.model == "lcii" {
                ui.label("No FPU: the LC II's 68882 socket (on a processor-direct card) is empty.");
            } else if d.model == "lciii" {
                ui.label("No FPU: the LC III's 68882 socket is empty.");
            } else if d.model == "lc580" {
                ui.label("No FPU: the LC 580's processor is a 68LC040.");
            } else if !(d.is_g3() || d.is_g4() || d.is_pm8500() || d.is_pdm()) {
                ui.checkbox(&mut d.fpu, "FPU (68881/68882)");
            }
            if matches!(
                d.model.as_str(),
                "iici"
                    | "iisi"
                    | "classicii"
                    | "lcii"
                    | "lciii"
                    | "quadra700"
                    | "quadra900"
                    | "quadra950"
                    | "lc580"
                    | "se30"
                    | "iix"
                    | "iicx"
            ) || d.wombat().is_some()
            {
                ui.label("PMMU: built into the processor (always present)");
            }
            if d.model == "quadra700" {
                let label = |n: u32| match n {
                    0 | 1 => "1x (25 MHz, as the real machine)".to_string(),
                    n => format!("{n}x ({} MHz)", 25 * n),
                };
                egui::ComboBox::from_label("Processor clock")
                    .selected_text(label(d.cpu_boost))
                    .show_ui(ui, |ui| {
                        for n in config::CPU_BOOSTS {
                            ui.selectable_value(&mut d.cpu_boost, n, label(n));
                        }
                    });
                ui.label(egui::RichText::new("A faster clock makes everything the Mac computes and draws faster; timers, the 60 Hz tick, sound and the clock keep real time. It needs a host that can keep up (the status bar shows the speed).").weak());
            }
        });
        group(&mut c[1], "Memory", |ui| {
            let sizes: &[(usize, &str)] = if d.model == "iici" {
                &RAM_IICI
            } else if d.model == "iisi" {
                &RAM_IISI
            } else if d.model == "classicii" {
                &RAM_CLASSIC_II
            } else if d.model == "lcii" {
                &RAM_LC_II
            } else if d.model == "lciii" {
                &RAM_LC_III
            } else if d.model == "lc580" {
                &RAM_LC_580
            } else if matches!(d.model.as_str(), "se30" | "iix" | "iicx") {
                &RAM_GLUE
            } else if d.model == "quadra700" {
                &RAM_QUADRA
            } else if matches!(d.model.as_str(), "quadra900" | "quadra950") {
                &RAM_QUADRA900
            } else if matches!(d.model.as_str(), "centris610" | "quadra610") {
                &RAM_WOMBAT_610
            } else if d.wombat().is_some() {
                &RAM_WOMBAT
            } else if d.is_pm8500() {
                &RAM_PM8500
            } else if d.model == "pm6100" {
                &RAM_PM6100
            } else if d.is_pdm() {
                &RAM_PDM
            } else if d.is_g3bw() {
                &RAM_G3BW
            } else if d.model == "g3beige" {
                &RAM_G3
            } else if d.model == "g4sawtooth" {
                &RAM_G4
            } else if d.model == "mac128k" {
                &RAM_128K
            } else if d.model == "mac512k" {
                &RAM_512K
            } else if d.model == "macplus" {
                &RAM_PLUS
            } else {
                &RAM_COMPACT
            };
            egui::ComboBox::from_label("RAM")
                .selected_text(
                    sizes
                        .iter()
                        .find(|s| s.0 == d.ram_kb)
                        .map_or(format!("{} KB", d.ram_kb), |s| s.1.to_string()),
                )
                .show_ui(ui, |ui| {
                    for (kb, label) in sizes {
                        ui.selectable_value(&mut d.ram_kb, *kb, *label);
                    }
                });
        });
        c[1].add_space(6.0);
        group(&mut c[1], "Emulation Speed", |ui| {
            egui::ComboBox::from_label("Speed")
                .selected_text(
                    SPEEDS
                        .iter()
                        .find(|s| s.0 == d.speed)
                        .map_or("custom", |s| s.1),
                )
                .show_ui(ui, |ui| {
                    for (n, label) in SPEEDS {
                        ui.selectable_value(&mut d.speed, n, label);
                    }
                });
        });
    });
    ui.add_space(6.0);
    if d.is_g3() || d.is_g4() {
        group(ui, "JIT Instruction Cache (guest code pages)", |ui| {
            jit_cache(ui, d)
        });
        ui.add_space(6.0);
    }
    group(ui, "ROM", |ui| {
        rom_picker(ui, d, out);
        badge(ui, pc.rom_check);
        let mut paths = d.rom_search.join("; ");
        let width = (ui.available_width() - 200.0).clamp(120.0, 360.0);
        ui.horizontal(|ui| {
            ui.label("Extra ROM folders:");
            if ui
                .add(egui::TextEdit::singleline(&mut paths).desired_width(width))
                .changed()
            {
                d.rom_search = paths
                    .split(';')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            if ui
                .button("Rescan")
                .on_hover_text(
                    "Scan the ROM folders again, and fill the default configurations whose ROM is not set or not there",
                )
                .clicked()
            {
                *rom_table_dirty = true;
                out.push("machine.fillroms".into());
            }
        });
        if ui
            .button("Apply Matched ROMs to Defaults")
            .on_hover_text(
                "Scan roms/ and write the ROM found for each machine into its default configuration in configs/                  where that configuration names no ROM, a file that is not there, or a file that is not a ROM of the machine.                  A ROM chosen on purpose is kept.",
            )
            .clicked()
        {
            out.push("machine.applyroms".into());
            *rom_table_dirty = true;
        }
        ui.label(
            egui::RichText::new(
                "roms/ and these folders are searched recursively; ROMs are known by header checksum and CRC32, whatever their names. Click one to use it.",
            )
            .weak(),
        );
        // The table takes the room left under it in the visible page (at
        // least a few rows), scrolling only when there are more ROMs.
        let used = ui.cursor().min.y - ui.clip_rect().min.y;
        let room = (body_h - used - 16.0).max(90.0);
        egui::ScrollArea::vertical()
            .id_salt("rom_table")
            .max_height(room)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("roms").striped(true).show(ui, |ui| {
                    ui.strong("File");
                    ui.strong("Status");
                    ui.strong("Header");
                    ui.strong("CRC32");
                    ui.end_row();
                    for r in pc.rom_rows {
                        let full = r
                            .path
                            .as_ref()
                            .map_or(String::new(), |p| config::store_path(p));
                        let file = full.rsplit('/').next().unwrap_or(&full);
                        // A clickable label (a selectable one would stretch the
                        // column over the whole row and push Status off the edge).
                        if ui
                            .add(egui::Label::new(ellipsize(file, 30)).sense(egui::Sense::click()))
                            .on_hover_text(format!("{full}\nClick to use this ROM"))
                            .clicked()
                        {
                            d.rom = Some(full.clone());
                        }
                        ui.label(match r.status {
                            RomStatus::Verified => "Verified",
                            RomStatus::AlternateRevision => "Alternate",
                            RomStatus::BadChecksum => "Bad checksum",
                            RomStatus::WrongModel => "Wrong model",
                            RomStatus::Unrecognized => "Unknown",
                            RomStatus::Missing => "Missing",
                        });
                        ui.label(r.header.map_or(String::new(), |h| format!("{h:08X}")));
                        ui.label(r.crc32.map_or(String::new(), |c| format!("{c:08X}")));
                        ui.end_row();
                    }
                });
            });
    });
}
