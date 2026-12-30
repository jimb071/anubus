//! Configuration profiles: TOML files in `<repo>/configs/`, plus a pointer to
//! the last-used one. Paths inside a profile are relative to the repository
//! root unless absolute.

use mac_classic::Model;
use mac_devices::radeon_raster::Radeon3dBackend;
use mac_devices::voodoo2::raster::RasterBackend;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Mouse sensitivity choices offered in the menu.
pub const SENSITIVITIES: [f64; 5] = [0.25, 0.35, 0.5, 0.75, 1.0];
pub const DEFAULT_SENSITIVITY: f64 = 0.5;
pub const DEFAULT_LOCALTALK_PORT: u16 = 9500;

/// The Save State dialog's suggested file name: the profile's name and
/// the time, e.g. `G4_OSX_8GB 2026-12-12 18.05.32.state` (no colons,
/// which Windows refuses in names; the name made safe by `file_safe`).
pub fn state_file_name(profile: &str, at: chrono::NaiveDateTime) -> String {
    format!(
        "{} {}.state",
        file_safe(profile),
        at.format("%Y-%m-%d %H.%M.%S")
    )
}

/// The quick save's file (F5 and F9) for a profile, in `states_dir`.
pub fn quick_state_path(profile: &str) -> PathBuf {
    states_dir().join(format!("quick-{}.state", file_safe(profile)))
}

/// `name` usable as one file name on every host: the characters Windows
/// refuses (`<>:"/\|?*` and control characters) become `-`, and trailing
/// dots and spaces, which Windows drops, go. A profile named
/// "Power Macintosh 8500/120" otherwise made its states' names invalid
/// (and its quick save a path into a folder that does not exist).
pub fn file_safe(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim_end_matches(['.', ' ']);
    if s.is_empty() {
        "state".into()
    } else {
        s.into()
    }
}

/// Where captured print jobs go.
/// Where save states go (git-ignored).
pub fn states_dir() -> PathBuf {
    repo_root().join("states")
}

pub fn prints_dir() -> PathBuf {
    repo_root().join("prints")
}

/// `path` with `ext` appended when the user typed a name without any
/// extension (a save dialog returns exactly what was typed).
pub fn with_default_extension(path: PathBuf, ext: &str) -> PathBuf {
    if path.extension().is_none() {
        path.with_extension(ext)
    } else {
        path
    }
}

fn is_one_or_zero(n: &u32) -> bool {
    *n <= 1
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The processor speed-ups a profile may ask for.
pub const CPU_BOOSTS: [u32; 3] = [1, 2, 4];

/// Where a model's 256 bytes of parameter RAM are kept between sessions.
/// Every model has its own file (`pram/pram-<model>.bin`), as every real
/// machine has its own chip: the ROMs disagree about what the extended bytes
/// mean, and a Macintosh II or Quadra wipes them all when its signature is
/// missing.
/// Where the Mac OS desktop's last mode is kept for `model` (a line
/// `WIDTHxHEIGHT`), so that a window sized for the desktop opens at that
/// size before the Mac OS sets it again.
pub fn desktop_size_path(model: &str) -> PathBuf {
    let model: String = model
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    state_dir().join(format!("desktop-{model}.txt"))
}

/// The desktop mode last seen for `model`, if any.
pub fn load_desktop_size(model: &str) -> Option<(u32, u32)> {
    let text = std::fs::read_to_string(desktop_size_path(model)).ok()?;
    let (w, h) = text.trim().split_once('x')?;
    let size = (w.parse().ok()?, h.parse().ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Remember the desktop mode for `model` (best effort).
pub fn save_desktop_size(model: &str, (w, h): (u32, u32)) {
    let _ = std::fs::write(
        desktop_size_path(model),
        format!(
            "{w}x{h}
"
        ),
    );
}

pub fn pram_path(model: &str) -> PathBuf {
    let model: String = model
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    pram_dir().join(format!("pram-{model}.bin"))
}

/// The single file older builds shared between all models.
pub fn legacy_pram_path() -> PathBuf {
    pram_dir().join("pram.bin")
}

/// A PRAM image from `bytes`, brought into extended-PRAM order if an older
/// build wrote it; `None` unless it is complete and valid.
pub fn pram_from_bytes(bytes: Vec<u8>) -> Option<[u8; 256]> {
    let mut pram: [u8; 256] = bytes.try_into().ok()?;
    mac_classic::migrate_pram(&mut pram);
    mac_classic::pram_is_valid(&pram).then_some(pram)
}

/// Saved parameter RAM of `model`, if there is a complete file; otherwise
/// the file of the older builds.
pub fn load_pram(model: &str) -> Option<[u8; 256]> {
    [pram_path(model), legacy_pram_path()]
        .into_iter()
        .find_map(|path| pram_from_bytes(std::fs::read(path).ok()?))
}

pub fn save_pram(model: &str, pram: &[u8; 256]) -> Result<(), String> {
    let path = pram_path(model);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, pram).map_err(|e| format!("{}: {e}", path.display()))
}

/// `[video]`: the screen of a colour machine. Zeros mean "the model's own
/// screen" (the 512x342 1-bit built-in display of the compact Macs).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct VideoCfg {
    pub width: u32,
    pub height: u32,
    /// Bits per pixel: 1, 2, 4, 8 (CLUT), 16 or 24/32 (direct RGB).
    pub depth: u8,
    /// Video RAM in KB (0 = the model's default).
    pub vram_kb: u32,
    /// Strict mode: the video card's 2D engine is not used and every
    /// QuickDraw call runs in the guest (the default is acceleration on).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_accel: bool,
    /// Power Macintosh G3: a monitor without DDC (only its sense lines, a
    /// multiple-scan display up to 1024x768). By default the monitor
    /// answers the driver's EDID read and the Mac OS offers up to
    /// 1600x1200.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_ddc: bool,
}

/// `[slots]`: add-on cards by slot name (NuBus `"9"`..`"E"`, PDS `"pds"`),
/// each a card name such as `"anubus-gfx"` or `"ethernet"`; the Power
/// Macs' PCI slots (`[slots.pci]`: `"A1"`, `"B1"`, `"C1"` on the G3, `"2"`,
/// `"3"`, `"4"` on the G4) take the cards `mac_devices::pci::CARDS` names,
/// such as `"usb"` or `"scsi-53c875"`. Cards go in at the next start.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct SlotsCfg {
    pub nubus: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pci: BTreeMap<String, String>,
    /// `[slots.pci_rom]`: the expansion ROM file of the card in a slot. A
    /// card that needs one and has none here gets the first ROM for it in
    /// `roms/PowerPC/expansion/`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pci_rom: BTreeMap<String, String>,
    /// `[slots.pci_scsi."slot"]`: the disks on a PCI SCSI card, by SCSI ID
    /// (`"0"`..`"6"`): sparse images, used in place.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub pci_scsi: BTreeMap<String, BTreeMap<String, String>>,
    /// `voodoo2_raster`: what draws a Voodoo2's pixels, `"cpu"` (the
    /// reference, also when empty), `"compute"` or `"render"` (the host GPU;
    /// see `mac_devices::voodoo2::raster`). `VOODOO2_RASTER` in the
    /// environment wins over it. Changed while the Mac runs, it is taken at
    /// once.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub voodoo2_raster: String,
    /// `agp_video`: the G4's AGP Rage 128, its own display (on unless the
    /// profile says `false`; written only when off). Without it a display
    /// card in a PCI slot (`anubus-gfx`, `rage128-pci`, `voodoo4`,
    /// `voodoo5`) is the only screen, so the Mac OS's main one, shown in
    /// the main window.
    #[serde(skip_serializing_if = "is_true")]
    pub agp_video: bool,
    /// `gpu`: the card in the G4's AGP slot, `"rage128"` (the Rage 128,
    /// also when empty, and not written) or `"radeon7500"` (an ATI Radeon
    /// 7500, with an Open Firmware ROM Anubus builds: [`g4_agp_device`]).
    /// Taken at the next start.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub gpu: String,
    /// `radeon_3d`: what draws the AGP Radeon 7500's 3D, `"gpu"` (the
    /// host GPU, also when empty, and not written) or `"cpu"` (the
    /// reference rasteriser; see `mac_devices::radeon_raster`). Without a
    /// usable GPU the card draws on the CPU and says why. `RADEON_3D` in
    /// the environment wins over it. Changed while the Mac runs, it is
    /// taken at once.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub radeon_3d: String,
    /// `anubus_size`: the size the Anubus Virtual Display (`anubus-gfx`)
    /// starts at, as `"1920x1080"`; any size the card takes, added to its
    /// list when it is not one of the standard ones. Empty: 640x480. The
    /// Mac OS keeps its own setting once Monitors has changed the size.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub anubus_size: String,
    /// `anubus_3d`: the Anubus Virtual Display's built-in 3D engine (a
    /// Voodoo2's chips as the card's second PCI function, for the guest's
    /// 3dfx Voodoo2 drivers); on unless the profile says `false`, written
    /// only when off. It is left out whatever this says while a 3dfx card
    /// is in a slot ([`anubus_3d`]).
    #[serde(skip_serializing_if = "is_true")]
    pub anubus_3d: bool,
    /// `anubus_3d_texture_mb`: texture memory for each of that engine's
    /// two TMUs, in megabytes: 4 (a Voodoo2 card's), 8, 16 or 32
    /// ([`anubus_3d_texture_mb`]). 0, not written: 16.
    #[serde(skip_serializing_if = "is_zero")]
    pub anubus_3d_texture_mb: u32,
    /// `anubus_3d_pair`: that engine as a scan-line interleaved pair of
    /// Voodoo2 boards to the guest (a second board as the card's third
    /// PCI function), which is what 3dfx's own drivers want before they
    /// offer 1024x768 ([`anubus_3d_pair`]). Off unless the profile says
    /// `true`.
    #[serde(skip_serializing_if = "is_false")]
    pub anubus_3d_pair: bool,
    /// `onboard_video`: the machine's own display circuit. Not set: as the
    /// machine is built. `false` on the Beige G3: the on-board ATI is left
    /// out, and a display card in a PCI slot is the only screen, in the
    /// main window ([`g3_onboard_video`]). (The G4's is `agp_video`.)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub onboard_video: Option<bool>,
}

impl Default for SlotsCfg {
    fn default() -> Self {
        SlotsCfg {
            nubus: BTreeMap::new(),
            pci: BTreeMap::new(),
            pci_rom: BTreeMap::new(),
            pci_scsi: BTreeMap::new(),
            voodoo2_raster: String::new(),
            agp_video: true,
            gpu: String::new(),
            radeon_3d: String::new(),
            anubus_size: String::new(),
            anubus_3d: true,
            anubus_3d_texture_mb: 0,
            anubus_3d_pair: false,
            onboard_video: None,
        }
    }
}

/// Whether a Beige G3 profile has the on-board ATI display (on unless
/// `[slots] onboard_video = false`).
pub fn g3_onboard_video(p: &Profile) -> bool {
    // (The Blue and White G3 has no video chip on its board.)
    !p.is_g3bw() && p.slots.onboard_video != Some(false)
}

/// Whether a profile has a display card in a NuBus slot (`anubus-gfx`, the
/// Anubus Virtual Display's NuBus card; `color-video` is its older name).
pub fn nubus_video_card(p: &Profile) -> bool {
    p.slots
        .nubus
        .values()
        .any(|c| mac_devices::nubus::is_video_card(c))
}

/// A NuBus Mac's on-board video (the IIci's RBV, the Quadra's DAFB) has its
/// monitor connected. With a display card in a slot only when asked for
/// (`[slots] onboard_video = true`: two screens, the card's in a second
/// window): the card is otherwise the Mac's only screen, in the main
/// window. Without a card always, unless `onboard_video = false`.
pub fn nubus_onboard_video(p: &Profile) -> bool {
    if nubus_video_card(p) {
        p.slots.onboard_video == Some(true)
    } else {
        p.slots.onboard_video != Some(false)
    }
}

/// The G4's AGP cards a profile can name (`[slots] gpu`), with their PCI
/// device IDs; the first is the default.
pub const G4_AGP_CARDS: [(&str, u16); 2] = [
    ("rage128", ppc_g4::presets::VIDEO_DEVICE),
    ("radeon7500", ppc_g4::presets::RADEON_DEVICE),
];

/// The PCI device ID of the card a G4 profile puts in the AGP slot
/// (`[slots] gpu`), or the error for a name that is none of
/// [`G4_AGP_CARDS`].
pub fn g4_agp_device(p: &Profile) -> Result<u16, String> {
    let name = p.slots.gpu.trim();
    if name.is_empty() {
        return Ok(G4_AGP_CARDS[0].1);
    }
    G4_AGP_CARDS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, d)| d)
        .ok_or_else(|| {
            format!(
                "{name:?} is not an AGP card the G4 takes ({})",
                G4_AGP_CARDS.map(|(n, _)| n).join(", ")
            )
        })
}

/// Whether the profile's machine has a display of its own: the G4's AGP
/// Rage 128 (`[slots] agp_video`), the G3's on-board ATI
/// (`[slots] onboard_video`); the others always.
pub fn own_video(p: &Profile) -> bool {
    match p.model.as_str() {
        "g4sawtooth" => p.slots.agp_video,
        "g3beige" | "g3bw" | "g4yikes" => g3_onboard_video(p),
        _ => true,
    }
}

/// Whether a profile's Anubus Virtual Display has its 3D engine: asked
/// for (`[slots] anubus_3d`, on by default) and no 3dfx card in a slot
/// (that card does the 3D then: two Voodoo2s would be taken for a
/// scan-line interleaved pair, and a Voodoo4's or Voodoo5's drivers are
/// others).
pub fn anubus_3d(p: &Profile) -> bool {
    p.slots.anubus_3d && !has_3dfx_card(p)
}

/// Whether a profile's Anubus 3D engine is a pair of boards to the guest
/// (`[slots] anubus_3d_pair`, off by default): only with the engine.
pub fn anubus_3d_pair(p: &Profile) -> bool {
    p.slots.anubus_3d_pair && anubus_3d(p)
}

/// A Voodoo2, Voodoo4 or Voodoo5 is in a PCI slot.
pub fn has_3dfx_card(p: &Profile) -> bool {
    p.slots
        .pci
        .values()
        .any(|c| matches!(c.as_str(), "voodoo2" | "voodoo4" | "voodoo5"))
}

/// The size a profile starts its Anubus Virtual Display at
/// (`[slots] anubus_size`, `"WIDTHxHEIGHT"`): `None` when not set, an
/// error for text that is not a size the card takes.
pub fn anubus_size(p: &Profile) -> Option<Result<(u32, u32), String>> {
    let text = p.slots.anubus_size.trim();
    if text.is_empty() {
        return None;
    }
    let size = text
        .split_once(['x', 'X'])
        .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
        .filter(|&(w, h)| mac_devices::anubus_gfx::size_ok(w, h));
    Some(size.ok_or_else(|| {
        format!(
            "{text:?} is not a size the Anubus Virtual Display takes (WIDTHxHEIGHT: an even width from 320 to 5120, a height from 200 to 2880)"
        )
    }))
}

fn is_true(b: &bool) -> bool {
    *b
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The sizes of texture memory the Anubus display's 3D engine can have a
/// TMU, megabytes.
pub const ANUBUS_3D_TEXTURE_MB: [u32; 4] = [4, 8, 16, 32];

/// Texture memory a TMU of a profile's Anubus 3D engine, megabytes
/// (`[slots] anubus_3d_texture_mb`): one of [`ANUBUS_3D_TEXTURE_MB`], the
/// next one up from another figure, 16 when the profile gives none.
pub fn anubus_3d_texture_mb(p: &Profile) -> u32 {
    match p.slots.anubus_3d_texture_mb {
        0 => mac_devices::anubus_gfx::ENGINE_TEX_MB,
        mb => ANUBUS_3D_TEXTURE_MB
            .into_iter()
            .find(|&s| s >= mb)
            .unwrap_or(32),
    }
}

/// The rasteriser a profile asks for its Voodoo2 cards (`voodoo2_raster`):
/// the CPU for an empty or unknown name.
pub fn voodoo2_raster(p: &Profile) -> RasterBackend {
    RasterBackend::parse(&p.slots.voodoo2_raster).unwrap_or_default()
}

/// The profile's name for a rasteriser (`voodoo2_raster`): empty for the
/// CPU, the default.
pub fn voodoo2_raster_setting(b: RasterBackend) -> String {
    match b {
        RasterBackend::Cpu => String::new(),
        RasterBackend::GpuCompute => "compute".into(),
        RasterBackend::GpuRender => "render".into(),
    }
}

/// The rasteriser the app gives a Voodoo2: the profile's, or `None` when
/// `VOODOO2_RASTER` is set (the card applies that itself when it is made).
pub fn voodoo2_raster_wanted(p: &Profile) -> Option<RasterBackend> {
    match RasterBackend::from_env() {
        Some(_) => None,
        None => Some(voodoo2_raster(p)),
    }
}

/// What a profile asks to draw the AGP Radeon's 3D (`radeon_3d`): the
/// host GPU for an empty or unknown name.
pub fn radeon_3d(p: &Profile) -> Radeon3dBackend {
    match Radeon3dBackend::parse(&p.slots.radeon_3d) {
        Some(b) => b,
        None => Radeon3dBackend::Gpu,
    }
}

/// The profile's name for the Radeon's 3D backend (`radeon_3d`): empty for
/// the GPU, the default.
pub fn radeon_3d_setting(b: Radeon3dBackend) -> String {
    match b {
        Radeon3dBackend::Gpu => String::new(),
        Radeon3dBackend::Cpu => "cpu".into(),
    }
}

/// The card in a PCI slot's expansion ROM as a profile gives it: the file
/// named in `[slots.pci_rom]`, or else, for a card that needs one, the
/// first fitting ROM in `roms/PowerPC/expansion/`. `Ok(None)`: no ROM (and
/// none needed); `Err`: why the card cannot start.
/// The ID a Power Mac's CD image is kept under when it has none yet (the
/// profile keeps CD images by SCSI ID for every model).
pub const POWER_MAC_CD_ID: u8 = 3;

/// The start-up disk a Power Mac profile asks for (`Profile::boot_device`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BootChoice {
    /// The NVRAM's own `boot-device`.
    Automatic,
    /// The internal hard disk (ATA, `hd`).
    HardDisk,
    /// The CD-ROM drive (`cd`).
    CdRom,
    /// The disk at a SCSI ID on the Beige G3's own bus (2 to 6).
    Scsi(u8),
    /// The disk at a SCSI ID on the SCSI card in a PCI slot.
    PciScsi { slot: String, id: u8 },
    /// An Open Firmware device path, written as it is.
    Path(String),
}

impl BootChoice {
    pub fn parse(s: &str) -> BootChoice {
        let s = s.trim();
        match s {
            "" | "auto" | "automatic" => BootChoice::Automatic,
            "hd" => BootChoice::HardDisk,
            "cd" => BootChoice::CdRom,
            _ => {
                let card = s.strip_prefix("pci-scsi:").and_then(|rest| {
                    let (slot, id) = rest.split_once(':')?;
                    Some(BootChoice::PciScsi {
                        slot: slot.to_string(),
                        id: id.parse().ok()?,
                    })
                });
                let bus = || {
                    let id = s.strip_prefix("scsi:")?.parse().ok()?;
                    Some(BootChoice::Scsi(id))
                };
                card.or_else(bus)
                    .unwrap_or_else(|| BootChoice::Path(s.to_string()))
            }
        }
    }

    /// The profile's text for it.
    pub fn setting(&self) -> String {
        match self {
            BootChoice::Automatic => String::new(),
            BootChoice::HardDisk => "hd".into(),
            BootChoice::CdRom => "cd".into(),
            BootChoice::Scsi(id) => format!("scsi:{id}"),
            BootChoice::PciScsi { slot, id } => format!("pci-scsi:{slot}:{id}"),
            BootChoice::Path(p) => p.clone(),
        }
    }

    /// How the Drives page names it.
    pub fn label(&self) -> String {
        match self {
            BootChoice::Automatic => "Automatic (as the Mac left it)".into(),
            BootChoice::HardDisk => "Internal hard disk".into(),
            BootChoice::CdRom => "CD-ROM drive".into(),
            BootChoice::Scsi(id) => format!("SCSI ID {id}"),
            BootChoice::PciScsi { slot, id } => format!("PCI SCSI card, slot {slot}, ID {id}"),
            BootChoice::Path(_) => "Open Firmware path".into(),
        }
    }
}

impl Profile {
    /// True with a SCSI card in PCI slot `slot` and a disk at `id` on it.
    pub fn has_card_disk(&self, slot: &str, id: u8) -> bool {
        let disks = self.slots.pci_scsi.get(slot);
        self.slots.pci.get(slot).map(String::as_str) == Some("scsi-53c875")
            && disks.is_some_and(|m| m.contains_key(&id.to_string()))
    }
}

/// The `boot-device` a profile writes into Open Firmware's NVRAM before the
/// start, or `None` to leave the NVRAM's. On the G4 every choice but
/// Automatic is written. The Beige G3's Open Firmware (Old World) hands
/// the start to the Mac OS in its ROM, which picks the disk by its own
/// record ([`startup_record`]), so only an Open Firmware path chosen as
/// such is written there.
pub fn boot_device_path(p: &Profile) -> Option<String> {
    let choice = BootChoice::parse(&p.boot_device);
    if p.is_g4() {
        match choice {
            BootChoice::Automatic => None,
            BootChoice::HardDisk => Some(ppc_g4::BOOT_HD.into()),
            BootChoice::CdRom => Some(ppc_g4::BOOT_CD.into()),
            BootChoice::Scsi(_) => None,
            BootChoice::PciScsi { slot, id } => ppc_g4::scsi_card_boot_path(&slot, id),
            BootChoice::Path(path) => Some(path),
        }
    } else if p.is_g3bw() {
        // Open Firmware starts this machine. The hard disks are on the
        // Ultra ATA controller (the firmware's `hd` alias is the master
        // there) and the CD-ROM drive is the master on the built-in ATA
        // bus (`cd`).
        use ppc_g3::yosemite::{BOOT_CD, BOOT_ULTRA};
        match choice {
            BootChoice::Automatic if p.scsi_hd.is_none() => Some(BOOT_CD.into()),
            BootChoice::Automatic | BootChoice::HardDisk => Some(BOOT_ULTRA.into()),
            BootChoice::CdRom => Some(BOOT_CD.into()),
            BootChoice::Scsi(_) | BootChoice::PciScsi { .. } => None,
            BootChoice::Path(path) => Some(path),
        }
    } else if p.is_g3() {
        match choice {
            BootChoice::Path(path) => Some(path),
            _ => None,
        }
    } else {
        None
    }
}

/// The start-up disk's record a Beige G3 profile puts into the extended
/// PRAM at each power-on, as the Startup Disk control panel would, or
/// `None` to leave the Mac's own: on other models, for a choice the ROM is
/// not told that way, and for a drive the profile leaves empty (the ROM
/// would wait for it before it takes another disk).
pub fn startup_record(p: &Profile) -> Option<[u8; 4]> {
    use ppc_g3::nvram::{startup_record_for_ata, startup_record_for_card, startup_record_for_scsi};
    if !p.is_g3_beige() {
        return None;
    }
    match BootChoice::parse(&p.boot_device) {
        BootChoice::HardDisk if p.scsi_hd.is_some() => Some(startup_record_for_ata(0)),
        BootChoice::CdRom if p.g3_cd().is_some() => Some(startup_record_for_ata(1)),
        BootChoice::Scsi(id @ 2..=6) if p.scsi_disk(id).is_some() => {
            Some(startup_record_for_scsi(id))
        }
        BootChoice::PciScsi {
            slot,
            id: id @ 0..=6,
        } if p.has_card_disk(&slot, id) => startup_record_for_card(&slot, id),
        _ => None,
    }
}

/// The words of the issue for a card whose expansion ROM is not found.
pub const NO_EXPANSION_ROM: &str = "needs its expansion ROM";

pub fn pci_card_rom(p: &Profile, slot: &str) -> Result<Option<(PathBuf, Vec<u8>)>, String> {
    let Some(name) = p.slots.pci.get(slot) else {
        return Ok(None);
    };
    let Some(info) = mac_devices::pci::Card::info(name) else {
        return Err(format!("there is no card {name:?}"));
    };
    if let Some(path) = p.slots.pci_rom.get(slot) {
        let path = resolve(path);
        return info.load_rom(&path).map(|b| Some((path, b)));
    }
    if !info.needs_rom {
        return Ok(None);
    }
    let dir = in_repo(&format!("roms/{}", mac_core::pci_rom::EXPANSION_DIR));
    info.find_rom(&dir).map(Some).ok_or_else(|| {
        format!(
            "the {} {NO_EXPANSION_ROM}: put a dump in roms/{} or choose the file",
            info.description,
            mac_core::pci_rom::EXPANSION_DIR
        )
    })
}

/// `[network]`: Ethernet and serial IP, beside the LocalTalk settings that
/// stay at the top level of the profile.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct NetworkCfg {
    /// Onboard or NuBus Ethernet, reaching the host's network through the
    /// built-in NAT. (`ethernet_bridge` and `serial_ip`, which older
    /// profiles have, were never used and are ignored when read.)
    pub ethernet: bool,
    /// The modem port carried to the host (`serial_link`): `listen:PORT`,
    /// `tcp:HOST:PORT`, `file:PATH`, or `""` (not connected).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub modem_link: String,
    /// The printer port carried to the host, the same way; it takes the
    /// port from printer capture while set (LocalTalk keeps it while
    /// AppleTalk is on).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub printer_link: String,
}

/// `[audio]`: the sound output.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct AudioCfg {
    /// The Mac's sound played on the host (off: silence; the Mac goes on
    /// playing). The host device's rate is used; `sample_rate`, which
    /// older profiles have, was never used and is ignored when read.
    pub enabled: bool,
}

impl Default for AudioCfg {
    fn default() -> Self {
        AudioCfg { enabled: true }
    }
}

/// `[advanced]`: the Power Macs' instruction cache and the timing log.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct AdvancedCfg {
    /// Pages of the G3's and G4's instruction cache (4 KB of guest code
    /// each; see [`JIT_CACHE_PRESETS`]). Taken when the machine is built,
    /// clamped to `ppc_core::MIN_CODE_PAGES..=MAX_CODE_PAGES` and never more
    /// than the Mac's RAM and ROM have. `PPC_JIT_PAGES` in the environment
    /// wins over it.
    pub jit_cache_pages: usize,
    /// Write the per-second timing log (`MAC_TIMING`) to `timing_log_path`.
    /// `MAC_TIMING_LOG` or `MAC_TIMING` in the environment win over it.
    pub timing_log: bool,
    /// The log's file; a relative name is inside the app's home folder, as
    /// the profile's other paths (`resolve`).
    pub timing_log_path: String,
}

impl Default for AdvancedCfg {
    fn default() -> Self {
        AdvancedCfg {
            jit_cache_pages: ppc_core::DEFAULT_CODE_PAGES,
            timing_log: false,
            timing_log_path: String::new(),
        }
    }
}

/// The instruction cache sizes the Advanced page offers: pages, name, and
/// the host it suits.
pub const JIT_CACHE_PRESETS: [(usize, &str, &str); 3] = [
    (1024, "Low", "4-8 GB host RAM"),
    (4096, "Balanced", "16 GB host RAM"),
    (8192, "High (default)", "32 GB or more host RAM"),
];

/// The timing log's file name the Advanced page suggests.
pub const DEFAULT_TIMING_LOG: &str = "timing.log";

/// Where the per-second timing lines go, and who said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimingTarget {
    Off,
    /// Standard error (`MAC_TIMING` alone).
    Stderr,
    /// A file; `true` when the environment named it.
    File(PathBuf, bool),
}

/// The timing log the environment and the profile ask for: a non-empty
/// `MAC_TIMING_LOG` (`env_log`) first, then `MAC_TIMING` (`env_timing`,
/// standard error), then the profile's `[advanced]` setting.
pub fn timing_target(env_log: Option<&str>, env_timing: bool, cfg: &AdvancedCfg) -> TimingTarget {
    if let Some(f) = env_log.filter(|f| !f.is_empty()) {
        return TimingTarget::File(PathBuf::from(f), true);
    }
    if env_timing {
        return TimingTarget::Stderr;
    }
    let path = cfg.timing_log_path.trim();
    if cfg.timing_log && !path.is_empty() {
        return TimingTarget::File(PathBuf::from(path), false);
    }
    TimingTarget::Off
}

/// [`timing_target`] with this process's environment.
pub fn timing_target_env(cfg: &AdvancedCfg) -> TimingTarget {
    let log = std::env::var_os("MAC_TIMING_LOG").map(|v| v.to_string_lossy().into_owned());
    timing_target(
        log.as_deref(),
        std::env::var_os("MAC_TIMING").is_some(),
        cfg,
    )
}

macro_rules! skip_default {
    ($($t:ty),*) => {$(
        impl $t {
            pub fn is_default(&self) -> bool {
                *self == Self::default()
            }
        }
    )*};
}
skip_default!(VideoCfg, SlotsCfg, NetworkCfg, AudioCfg, AdvancedCfg);

/// A Macintosh model of the roadmap with its canonical ROM, and whether the
/// emulator can run it yet. Only available models get a seeded profile.
#[derive(Clone, Copy, Debug)]
pub struct ModelInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub cpu: &'static str,
    /// Canonical ROM file under `roms/`.
    pub rom_file: &'static str,
    pub ram_kb: usize,
    pub available: bool,
}

/// Every model the app knows, those not built yet included.
pub const MODELS: &[ModelInfo] = &[
    // The 1984 Macintosh and its 512 KB version (`mac_classic::Model::Mac128K`).
    ModelInfo {
        id: "mac128k",
        name: "Macintosh 128K",
        cpu: "68000",
        rom_file: "68000/Mac128-512_28BA61CE.rom",
        ram_kb: 128,
        available: true,
    },
    ModelInfo {
        id: "mac512k",
        name: "Macintosh 512K",
        cpu: "68000",
        rom_file: "68000/Mac128-512_28BA61CE.rom",
        ram_kb: 512,
        available: true,
    },
    // The Plus (`mac_classic::Model::MacPlus`): the 512K's board with a
    // 128 KB ROM, the 5380 SCSI chip at $580000 and 800K drives.
    ModelInfo {
        id: "macplus",
        name: "Macintosh Plus",
        cpu: "68000",
        rom_file: "68000/MacPlus_v3_4D1F8172.rom",
        ram_kb: 4096,
        available: true,
    },
    ModelInfo {
        id: "se",
        name: "Macintosh SE",
        cpu: "68000",
        rom_file: "MacSE_B2E362A8.rom",
        ram_kb: 4096,
        available: true,
    },
    // The SE's board with the SWIM and 1.44 MB SuperDrives
    // (`mac_classic::Model::SeFdhd`): the ROM's own floppy driver runs the
    // modelled SWIM, internal and external drive.
    ModelInfo {
        id: "sefdhd",
        name: "Macintosh SE FDHD",
        cpu: "68000",
        rom_file: "68000/MacSEFDHD_B306E171.rom",
        ram_kb: 4096,
        available: true,
    },
    ModelInfo {
        id: "classic",
        name: "Macintosh Classic",
        cpu: "68000",
        rom_file: "MacClassic_A49F9914.rom",
        ram_kb: 4096,
        available: true,
    },
    // The 68030 board of the `97221136` ROM (GLUE, VIA2), as
    // `mac_classic::mac2::MacIIci` with `Board::Se30`: the built-in
    // 512x342 screen is a slot $E card.
    ModelInfo {
        id: "se30",
        name: "Macintosh SE/30",
        cpu: "68030",
        rom_file: "68020-68030/MacIIcx_97221136.rom",
        ram_kb: 8192,
        available: true,
    },
    // The same board in the IIx (slots $9-$E) and IIcx ($9-$B): no
    // built-in video, the Anubus Virtual Display in slot $9.
    ModelInfo {
        id: "iix",
        name: "Macintosh IIx",
        cpu: "68030",
        rom_file: "68020-68030/MacIIcx_97221136.rom",
        ram_kb: 8192,
        available: true,
    },
    ModelInfo {
        id: "iicx",
        name: "Macintosh IIcx",
        cpu: "68030",
        rom_file: "68020-68030/MacIIcx_97221136.rom",
        ram_kb: 8192,
        available: true,
    },
    ModelInfo {
        id: "iici",
        name: "Macintosh IIci",
        cpu: "68030",
        rom_file: "68020-68030/MacIIci_368CADFE.rom",
        ram_kb: 8192,
        available: true,
    },
    // The IIci's decoder and RBV video with Egret, at 20 MHz and without
    // an FPU (`mac_classic::mac2::Board::Iisi`, docs/mac-iici.md).
    ModelInfo {
        id: "iisi",
        name: "Macintosh IIsi",
        cpu: "68030",
        rom_file: "68020-68030/MacIIsi_36B7FB6C.rom",
        ram_kb: 8192,
        available: true,
    },
    // The Classic II: the IIsi's Egret and 5380 with the Eagle (a V8)
    // decoder, a 68030 at 15.67 MHz without an FPU, a built-in 512x342
    // 1-bit screen and no slot (`mac_classic::mac2::Board::ClassicII`).
    ModelInfo {
        id: "classicii",
        name: "Macintosh Classic II",
        cpu: "68030",
        rom_file: "68020-68030/MacClassicII_3193670E.rom",
        ram_kb: 4096,
        available: true,
    },
    // The LC II: the V8 (the Classic II's decoder, sound and pseudo-VIA)
    // with its colour video (512 KB of video RAM; the monitor chosen by its
    // sense code), 4 MB on the board, Egret, a 68030 at 15.67 MHz without
    // an FPU, no slot here (`mac_classic::mac2::Board::LcII`).
    ModelInfo {
        id: "lcii",
        name: "Macintosh LC II",
        cpu: "68030",
        rom_file: "68020-68030/MacLCII_35C28F5F.rom",
        ram_kb: 4096,
        available: true,
    },
    // The LC III: the Sonora decoder and its built-in video (1 MB of
    // video RAM; the monitor chosen by its sense code), Egret, a 68030 at
    // 25 MHz without an FPU, no slot here (`mac_classic::mac2::Board::LcIII`).
    ModelInfo {
        id: "lciii",
        name: "Macintosh LC III",
        cpu: "68030",
        rom_file: "68020-68030/MacLCIII_ECBBC41C.rom",
        ram_kb: 4096,
        available: true,
    },
    ModelInfo {
        id: "quadra700",
        name: "Macintosh Quadra 700",
        cpu: "68040",
        rom_file: "68040/Quadra700-900_420DBFF3.rom",
        ram_kb: 8192,
        available: true,
    },
    // The Quadra 700's ROM and board logic with the 900's own I/O: Egret,
    // the SWIM and SCC IOPs, two 53C96 chips, five NuBus slots
    // (`mac_classic::quadra700::Quadra700::new_quadra900`, docs/quadra-900.md).
    ModelInfo {
        id: "quadra900",
        name: "Macintosh Quadra 900",
        cpu: "68040",
        rom_file: "68040/Quadra700-900_420DBFF3.rom",
        ram_kb: 16384,
        available: true,
    },
    // The Quadra 900's board at 33 MHz with its own board ID, for its own
    // ROM (`Quadra700::new_quadra950`, docs/quadra-900.md).
    ModelInfo {
        id: "quadra950",
        name: "Macintosh Quadra 950",
        cpu: "68040",
        rom_file: "68040/MacQuadra950_3DC27823.rom",
        ram_kb: 16384,
        available: true,
    },
    // The Wombat board: a 68040 at 33 MHz, djMEMC memory (8 MB on the
    // board and four SIMM slots), DAFB II video, the Sonic Ethernet, the
    // 53C96, the VIA ADB modem; one ROM for both machines, told apart by
    // the board ID (`Quadra700::new_wombat`, docs/quadra-800.md).
    ModelInfo {
        id: "quadra650",
        name: "Macintosh Quadra 650",
        cpu: "68040",
        rom_file: "68040/MacQuadra650_F1ACAD13.rom",
        ram_kb: 16384,
        available: true,
    },
    ModelInfo {
        id: "quadra800",
        name: "Macintosh Quadra 800",
        cpu: "68040",
        rom_file: "68040/MacQuadra650_F1ACAD13.rom",
        ram_kb: 16384,
        available: true,
    },
    // The same board and ROM in the Centris line and the small case: the
    // Centris 650 at 25 MHz; the Centris 610 (a 68LC040 at 20 MHz) and the
    // Quadra 610 (a 68040 at 25 MHz) with 4 MB on the board and two SIMM
    // slots (`mac_classic::quadra700::Wombat`).
    ModelInfo {
        id: "centris610",
        name: "Macintosh Centris 610",
        cpu: "68LC040",
        rom_file: "68040/MacQuadra650_F1ACAD13.rom",
        ram_kb: 8192,
        available: true,
    },
    ModelInfo {
        id: "quadra610",
        name: "Macintosh Quadra 610",
        cpu: "68040",
        rom_file: "68040/MacQuadra650_F1ACAD13.rom",
        ram_kb: 8192,
        available: true,
    },
    ModelInfo {
        id: "centris650",
        name: "Macintosh Centris 650",
        cpu: "68040",
        rom_file: "68040/MacQuadra650_F1ACAD13.rom",
        ram_kb: 16384,
        available: true,
    },
    // The Quadra 630 family's board with the LC 580's machine ID: a
    // 68LC040 at 33 MHz, PrimeTime II, Cuda, Valkyrie video, the 53C96 for
    // SCSI and an ATA bus (`mac_classic::q630`, docs/quadra-630.md).
    ModelInfo {
        id: "lc580",
        name: "Macintosh LC 580 / Performa 580CD",
        cpu: "68040",
        rom_file: "68040/MacLC630-Quadra630-Performa630_06684214.rom",
        ram_kb: 8192,
        available: true,
    },
    // The NuBus Power Macintoshes (`ppc-pdm`): the 601, AMIC, HMC, Curio's
    // 53C94, the on-board video, the AWACS; System 7.5.3 to the Finder
    // from a SCSI disk (see docs/power-mac-pdm.md).
    ModelInfo {
        id: "pm6100",
        name: "Power Macintosh 6100/60",
        cpu: "601",
        rom_file: "PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom",
        ram_kb: 40960,
        available: true,
    },
    ModelInfo {
        id: "pm7100",
        name: "Power Macintosh 7100/66",
        cpu: "601",
        rom_file: "PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom",
        ram_kb: 40960,
        available: true,
    },
    ModelInfo {
        id: "pm8100",
        name: "Power Macintosh 8100/80",
        cpu: "601",
        rom_file: "PowerPC/PowerMac6100-7100-8100_9FEB69B3.rom",
        ram_kb: 40960,
        available: true,
    },
    // The first PCI Power Macintosh (`ppc-tnt`): the 604, Bandit, Grand
    // Central, Control video, MESH and the 53C94, AWACS; System 7.5.3 to
    // the Finder from a SCSI disk (see docs/power-mac-8500.md).
    ModelInfo {
        id: "pm8500",
        name: "Power Macintosh 8500/120",
        cpu: "604",
        rom_file: "PowerPC/PowerMac7300-7500-8500-9500_96CD923D.rom",
        ram_kb: 65536,
        available: true,
    },
    // The Beige G3 boots Mac OS 8.5 from a CD image on its ATAPI drive
    // (`ppc-g3`; no sound, floppy, SCSI or Ethernet yet, see docs/ppc-g3.md).
    ModelInfo {
        id: "g3beige",
        name: "Power Macintosh G3 (Beige)",
        cpu: "750",
        rom_file: "PowerPC/PowerMacG3_79D68D63.rom",
        ram_kb: 65536,
        available: true,
    },
    // The Blue and White G3 (`ppc-g3`, `Board::Yosemite`): Open Firmware
    // 3.1.1 and Mac OS 9.2.2 to the Finder on a Rage 128 card in the
    // 66 MHz slot (see docs/ppc-g3.md).
    ModelInfo {
        id: "g3bw",
        name: "Power Macintosh G3 (Blue & White)",
        cpu: "750",
        rom_file: "PowerPC/PowerMacG3_BlueWhite_1.1f4.rom",
        ram_kb: 131072,
        available: true,
    },
    // The Power Macintosh G4 (PCI Graphics, "Yikes!", `PowerMac1,2`): the
    // Blue and White G3's board with a 7400, on that machine's firmware
    // (no boot ROM of its own is known here; see docs/ppc-g3.md).
    ModelInfo {
        id: "g4yikes",
        name: "Power Macintosh G4 (PCI Graphics)",
        cpu: "7400",
        rom_file: "PowerPC/PowerMacG3_BlueWhite_1.1f4.rom",
        ram_kb: 131072,
        available: true,
    },
    // The Power Macintosh G4 (AGP Graphics, "Sawtooth", `ppc-g4`): Open
    // Firmware 4.2.8f1, Mac OS 9.2.2 to the Finder from its CD on the Rage
    // 128 with the USB keyboard and mouse (see docs/ppc-g4.md).
    ModelInfo {
        id: "g4sawtooth",
        name: "Power Macintosh G4 (AGP Graphics)",
        cpu: "7400",
        rom_file: "PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom",
        ram_kb: 131072,
        available: true,
    },
];

/// Where the Beige G3's NVRAM (Open Firmware variables) and PRAM are kept
/// between sessions (git-ignored, like the PRAM files).
pub fn g3_nvram_path() -> PathBuf {
    pram_dir().join("nvram-g3beige.bin")
}

/// The NVRAM file of a `ppc-g3` model: the Beige G3's
/// ([`g3_nvram_path`]), the Blue and White G3's (its variables are in
/// another format) or the Power Mac G4 (PCI Graphics)'s (whose `nvramrc`
/// names the machine).
pub fn g3_nvram_path_for(model: &str) -> PathBuf {
    match model {
        "g3bw" => pram_dir().join("nvram-g3bw.bin"),
        "g4yikes" => pram_dir().join("nvram-g4yikes.bin"),
        _ => g3_nvram_path(),
    }
}

/// The Power Macintosh 8500's NVRAM (8 KB: Open Firmware's variables and
/// the extended PRAM) between sessions.
pub fn pm8500_nvram_path() -> PathBuf {
    pram_dir().join("nvram-pm8500.bin")
}

/// The G4's flash NVRAM (16 KB: Open Firmware's settings and the Mac OS's
/// NVRAM partitions) between sessions.
pub fn g4_nvram_path() -> PathBuf {
    pram_dir().join("nvram-g4sawtooth.bin")
}

/// Why a model in the table cannot be started yet (what is missing): a
/// model listed with `available: false` gets its reason here. Every model
/// in the table runs at present.
pub fn not_emulated_why(_id: &str) -> Option<&'static str> {
    None
}

/// The processor families of Quickstart's CPU list, in the order it shows
/// them; the Model list below it shows one family's models.
pub const CPU_GROUPS: [&str; 4] = ["68000", "68030", "68040", "PowerPC"];

/// The model Quickstart switches to when a family is chosen in its CPU
/// list: an emulated one, the family's best known.
pub fn cpu_group_default(group: &str) -> &'static str {
    match group {
        "68000" => "se",
        "68030" => "iici",
        "68040" => "quadra700",
        _ => "g3beige",
    }
}

/// The family of the model `id` (a model not in the table counts as the
/// 68000's, as `Profile::default` is the SE).
pub fn model_cpu_group(id: &str) -> &'static str {
    model_info(id).map_or("68000", |m| cpu_group(m.cpu))
}

/// The group of [`CPU_GROUPS`] a model's processor (`ModelInfo::cpu`) is
/// in: the 68020 with the 68030, the 68LC040 with the 68040, every
/// PowerPC (601, 603, 604, 750, 7400) together.
pub fn cpu_group(cpu: &str) -> &'static str {
    match cpu {
        "68000" => "68000",
        "68020" | "68030" => "68030",
        "68040" | "68LC040" => "68040",
        _ => "PowerPC",
    }
}

/// The machine on the Wombat board that model `id` names: the Quadra 650
/// and 800, the Centris 650 and 610 and the Quadra 610.
pub fn wombat_model(id: &str) -> Option<mac_classic::quadra700::Wombat> {
    use mac_classic::quadra700::Wombat;
    match id {
        "quadra650" => Some(Wombat::Quadra650),
        "quadra800" => Some(Wombat::Quadra800),
        "centris650" => Some(Wombat::Centris650),
        "centris610" => Some(Wombat::Centris610),
        "quadra610" => Some(Wombat::Quadra610),
        _ => None,
    }
}

pub fn model_info(id: &str) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|m| m.id == id)
}

/// What a scan of `roms/` found, one line per ROM.
pub fn rom_scan_text() -> String {
    let found = mac_core::rom_db::scan_dir(&repo_root().join("roms"));
    if found.is_empty() {
        return "No ROM files in roms/.".into();
    }
    found
        .iter()
        .map(|r| {
            let file = r
                .path
                .as_ref()
                .and_then(|p| p.file_name())
                .map_or(String::new(), |n| n.to_string_lossy().into_owned());
            match crate::defaults::rom_machines(r) {
                Some(machines) => format!("{file}: {} ({machines})", r.summary()),
                None => format!("{file}: {}", r.summary()),
            }
        })
        .collect::<Vec<_>>()
        .join(
            "
",
        )
}

/// The folders searched for ROMs: `roms/` and the profile's own search paths.
pub fn rom_roots(p: &Profile) -> Vec<PathBuf> {
    let mut v = vec![repo_root().join("roms")];
    v.extend(p.rom_search.iter().map(|s| resolve(s)));
    v
}

/// The ROM check for a profile: its configured ROM file when that exists,
/// else the best ROM for the model anywhere under the search folders, found by
/// header checksum and CRC32 whatever the file is called (see `mac_core::rom_db`).
pub fn rom_status(p: &Profile) -> mac_core::rom_db::RomReport {
    if let Some(path) = &p.rom {
        if resolve(path).is_file() {
            return mac_core::rom_db::check_file(Some(&p.model), &resolve(path));
        }
    }
    let mut r = mac_core::rom_db::best_for_model_in(&rom_roots(p), &p.model);
    if let (Some(path), Some(found)) = (&p.rom, &r.path) {
        r.detail = format!("{path} not found; using {} ({})", found.display(), r.detail);
    }
    r
}

/// A machine configuration.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    /// A line about the configuration, shown on the Configurations page.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// `"se"` or `"classic"`.
    pub model: String,
    pub ram_kb: usize,
    /// ROM image; the model's default under `roms/` when absent.
    pub rom: Option<String>,
    /// Extra folders searched (recursively) for ROM images, besides `roms/`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rom_search: Vec<String>,
    pub floppy1: Option<String>,
    pub floppy2: Option<String>,
    /// SCSI ID 0 (boot disk).
    pub scsi_hd: Option<String>,
    /// SCSI ID 1.
    pub scsi_hd2: Option<String>,
    /// The internal ATA (IDE) hard disk: the master on the LC 580's ATA
    /// bus. The ROM's own ATA driver starts from it. A blank one is
    /// initialized with the Performa CD's Internal HD Format (or Drive
    /// Setup).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ata_hd: Option<String>,
    /// Further SCSI disks by ID ("2" to "6").
    pub scsi_extra: BTreeMap<String, String>,
    /// CD-ROM images (.iso, .toast, hybrid HFS) by SCSI ID ("0" to "6").
    pub scsi_cd: BTreeMap<String, String>,
    /// Host folders mounted as disks by SCSI ID: the disk image at that ID
    /// is packed from the folder when the machine starts, and what the Mac
    /// changes on it is copied back into the folder on eject, restart and
    /// quit.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub host_folders: BTreeMap<String, String>,
    /// Apple SCSI driver used to wrap bare HFS volumes.
    pub scsi_driver: Option<String>,
    pub fast_boot: bool,
    pub skip_chime: bool,
    /// Run flat out while a floppy drive modelled at its real speed (the SE
    /// FDHD's) reads or writes (see `has_fast_floppy`).
    pub fast_floppy: bool,
    /// Left Alt / Windows key act as Command and Right Alt as Option (else
    /// both Alt keys are Option).
    pub alt_command: bool,
    /// Scale applied to raw mouse motion before it reaches the Mac (one of
    /// [`SENSITIVITIES`]).
    pub mouse_sensitivity: f64,
    /// Show the status strip under the screen.
    pub status_bar: bool,
    /// Capture what the Mac prints to its serial printer port (ImageWriter)
    /// into `prints/`.
    pub printer: bool,
    /// Bridge LocalTalk (printer port, AppleTalk) to other instances over UDP
    /// on 127.0.0.1.
    pub localtalk: bool,
    /// First UDP port of the LocalTalk "cable" (a range of 8 ports).
    pub localtalk_port: u16,
    /// A virtual LaserWriter on the Mac's LocalTalk (PostScript jobs go to
    /// `prints/`); it only listens while the guest has LocalTalk active.
    pub laserwriter: bool,
    /// A 68881/68882 (or the 68040's built-in) FPU is present.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fpu: bool,
    /// How many times faster than the real machine's clock the processor
    /// runs (1 = authentic; 2 or 4 on the Quadra 700). Timers, the 60 Hz
    /// tick and the clock keep real time.
    #[serde(skip_serializing_if = "is_one_or_zero")]
    pub cpu_boost: u32,
    /// Colour screen settings (colour models).
    #[serde(skip_serializing_if = "VideoCfg::is_default")]
    pub video: VideoCfg,
    /// Add-on cards.
    #[serde(skip_serializing_if = "SlotsCfg::is_default")]
    pub slots: SlotsCfg,
    /// Ethernet and serial IP.
    #[serde(skip_serializing_if = "NetworkCfg::is_default")]
    pub network: NetworkCfg,
    /// Sound output.
    #[serde(skip_serializing_if = "AudioCfg::is_default")]
    pub audio: AudioCfg,
    /// The G4's ready-made configuration (`ppc_g4::presets` id): drive
    /// wiring and defaults. Empty: `g4-sawtooth-450`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub g4_preset: String,
    /// Processor clock in MHz (0 = the model's own). Set on the G4 (PLL
    /// straps Open Firmware reads); the other models run at their fixed
    /// clock.
    #[serde(skip_serializing_if = "is_zero")]
    pub cpu_mhz: u32,
    /// Processor card on the G4: empty for the 7400, "750" for a G3 card.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cpu_card: String,
    /// Frames per tick: 1, 2, 4, 8, or 0 for unthrottled.
    pub speed: u32,
    /// `"fit"` (the default: the window keeps its size, the picture is
    /// scaled into it with its aspect ratio), `"integer"`, `"stretch"`,
    /// `"1x"` or `"2x"` (the window is sized for the guest's mode and
    /// follows it) or `"desktop"` (see `menu::Scale`, `viewport`).
    pub scale: String,
    /// The Desktop (CRT) scale's monitor, `"WIDTHxHEIGHT"`: the window is
    /// sized for it and every mode the Mac uses is stretched into it. Empty
    /// (the default): the Mac OS desktop's mode, as seen on the screen.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub crt: String,
    /// Sharp: a picture enlarged by a fraction (the Fit and Desktop scales
    /// in a freely sized window) is drawn as an area average instead of
    /// bilinear: each Mac pixel a flat block, only the window pixel on its
    /// edge blended (`gpu::picture_filter`, `gpu::sharp_tap`). Placement is
    /// the scale's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sharp: bool,
    /// Nearest: no filtering of a picture scaled by a fraction (each Mac
    /// pixel a block, the blocks of uneven width). Wins over `sharp`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nearest: bool,
    /// The captured mouse's movement is divided by the picture's scale
    /// (`viewport::delta_to_guest`), so the Mac's pointer keeps pace with
    /// the hand whatever the size of the picture. Off: every count of the
    /// host's mouse is a Mac pixel times `mouse_sensitivity`, as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pointer_follows_scale: bool,
    /// `"windowed"`, `"borderless"` (a window covering the monitor) or
    /// `"fullscreen"` (exclusive, the monitor's native mode).
    pub window_mode: String,
    /// The Power Macs' instruction cache and the timing log.
    #[serde(skip_serializing_if = "AdvancedCfg::is_default")]
    pub advanced: AdvancedCfg,
    /// The Power Macs' start-up disk ([`BootChoice`]): empty for the
    /// NVRAM's own `boot-device` (what Open Firmware or the Startup Disk
    /// control panel left there), `hd`, `cd`, `scsi:<id>` (the Beige G3's
    /// bus), `pci-scsi:<slot>:<id>`, or an Open Firmware path written as it
    /// is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub boot_device: String,
    /// The start-up disk of the Macs that start from SCSI (the 68k Macs,
    /// the Power Macintosh 6100 to 8500): the ID of the hard disk or CD-ROM
    /// drive to start from, put into PRAM's start-up record at each power-on as the Startup Disk
    /// control panel would (`Mac::set_startup_scsi_id`). `None` leaves the
    /// guest's own choice, and with none the ROM takes the disk with the
    /// highest ID that has a System.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_scsi_id: Option<u8>,
    /// The Power Macintosh 8500: the SCSI IDs whose disk or CD-ROM drive
    /// is on the external bus (the 53C94) rather than the internal one
    /// (MESH). An ID is on one bus only.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub scsi_external: BTreeSet<u8>,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            name: "Macintosh SE".into(),
            description: String::new(),
            model: "se".into(),
            ram_kb: 4096,
            rom: None,
            rom_search: Vec::new(),
            floppy1: None,
            floppy2: None,
            scsi_hd: None,
            scsi_hd2: None,
            ata_hd: None,
            scsi_extra: BTreeMap::new(),
            scsi_cd: BTreeMap::new(),
            host_folders: BTreeMap::new(),
            scsi_driver: None,
            fast_boot: true,
            skip_chime: false,
            fast_floppy: true,
            alt_command: true,
            mouse_sensitivity: DEFAULT_SENSITIVITY,
            status_bar: true,
            printer: true,
            localtalk: false,
            localtalk_port: DEFAULT_LOCALTALK_PORT,
            laserwriter: true,
            fpu: false,
            cpu_boost: 1,
            video: VideoCfg::default(),
            slots: SlotsCfg::default(),
            network: NetworkCfg::default(),
            audio: AudioCfg::default(),
            g4_preset: String::new(),
            cpu_mhz: 0,
            cpu_card: String::new(),
            speed: 1,
            scale: "fit".into(),
            crt: String::new(),
            sharp: false,
            nearest: false,
            pointer_follows_scale: false,
            window_mode: "windowed".into(),
            advanced: AdvancedCfg::default(),
            boot_device: String::new(),
            startup_scsi_id: None,
            scsi_external: BTreeSet::new(),
        }
    }
}

/// The CRT sizes the Display page offers (the Mac OS's usual modes).
pub const CRT_SIZES: [(u32, u32); 6] = [
    (640, 480),
    (800, 600),
    (832, 624),
    (1024, 768),
    (1152, 870),
    (1280, 1024),
];

impl Profile {
    /// The Desktop (CRT) scale's fixed monitor size, if one is set (see
    /// `crt`); `None` for "the desktop's mode" or text that is not a size.
    pub fn crt_size(&self) -> Option<(u32, u32)> {
        let (w, h) = self.crt.split_once(['x', 'X'])?;
        let (w, h) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
        (w >= 320 && h >= 200 && w <= 8192 && h <= 8192).then_some((w, h))
    }

    /// The monitor the Mac's video card has plugged in, when the profile
    /// fixes one: the CRT size with the Desktop (CRT) scale. Its EDID
    /// prefers that size and offers nothing larger (`ddc::edid_for`);
    /// `None` is the default multiple-scan monitor.
    pub fn monitor(&self) -> Option<(u32, u32)> {
        if self.scale == "desktop" {
            self.crt_size()
        } else {
            None
        }
    }

    /// The Macintosh IIci (the compact Macs are `model()`).
    pub fn is_iici(&self) -> bool {
        self.model == "iici"
    }

    /// The machines `mac_classic::mac2::MacIIci` runs, by logic board: the
    /// IIci, the IIsi, the Classic II, the LC II, the LC III, and the SE/30, IIx and
    /// IIcx (the `97221136` ROM).
    pub fn mac2_board(&self) -> Option<mac_classic::mac2::Board> {
        use mac_classic::mac2::Board;
        Some(match self.model.as_str() {
            "iici" => Board::Iici,
            "iisi" => Board::Iisi,
            "classicii" => Board::ClassicII,
            "lcii" => Board::LcII,
            "lciii" => Board::LcIII,
            "se30" => Board::Se30,
            "iix" => Board::Iix,
            "iicx" => Board::Iicx,
            _ => return None,
        })
    }

    /// The Macintosh Quadra 700, 900, 950, 650 or 800, or a Centris
    /// (`mac_classic::quadra700`).
    pub fn is_quadra(&self) -> bool {
        matches!(self.model.as_str(), "quadra700" | "quadra900" | "quadra950")
            || self.wombat().is_some()
    }

    /// Which machine on the Wombat board, if any.
    pub fn wombat(&self) -> Option<mac_classic::quadra700::Wombat> {
        wombat_model(&self.model)
    }

    /// The Macintosh Quadra 900's board: the Quadra 900 or the 950.
    pub fn is_quadra900(&self) -> bool {
        matches!(self.model.as_str(), "quadra900" | "quadra950")
    }

    /// The Macintosh Quadra 950 (on the Quadra 900's board).
    pub fn is_quadra950(&self) -> bool {
        self.model == "quadra950"
    }

    /// The Macintosh LC 580 / Performa 580CD (`mac_classic::q630`).
    pub fn is_lc580(&self) -> bool {
        self.model == "lc580"
    }

    /// A `ppc-g3` machine: the Beige G3, the Blue and White G3, or the
    /// Power Mac G4 (PCI Graphics) on the Blue and White's board.
    pub fn is_g3(&self) -> bool {
        matches!(self.model.as_str(), "g3beige" | "g3bw" | "g4yikes")
    }

    /// The Beige Power Macintosh G3 ("Gossamer"), the `ppc-g3` machine
    /// with a SCSI bus (MESH) beside its ATA disks.
    pub fn is_g3_beige(&self) -> bool {
        self.model == "g3beige"
    }

    /// A machine on the Blue and White G3's board ("Yosemite"): that G3,
    /// or the Power Mac G4 (PCI Graphics).
    pub fn is_g3bw(&self) -> bool {
        matches!(self.model.as_str(), "g3bw" | "g4yikes")
    }

    /// The Power Mac G4 (PCI Graphics, "Yikes!"): the Blue and White G3's
    /// board with a 7400. Not [`Profile::is_g4`], which is the Sawtooth.
    pub fn is_g4_pci(&self) -> bool {
        self.model == "g4yikes"
    }

    /// The Power Macintosh 8500/120 (`ppc-tnt`): SCSI disks on two buses,
    /// as the 68k Macs' are configured.
    pub fn is_pm8500(&self) -> bool {
        self.model == "pm8500"
    }

    /// The NuBus Power Macintoshes (`ppc-pdm`): the 6100, the 7100 and
    /// the 8100.
    pub fn is_pdm(&self) -> bool {
        matches!(self.model.as_str(), "pm6100" | "pm7100" | "pm8100")
    }

    /// Whether the model has a floppy drive the emulator drives: not the
    /// Sawtooth G4 or the Blue and White G3's board (none built in), nor
    /// the LC 580, the 8500 or the 7100 and 8100 (their SWIM2 or SWIM3
    /// is not emulated). The pages leave out floppy rows where it is
    /// false.
    pub fn has_floppy(&self) -> bool {
        !(self.is_g4()
            || self.is_g3bw()
            || self.is_pm8500()
            || self.is_pdm()
            || self.model == "lc580")
    }

    /// Whether Fast boot (and so Skip chime) does anything: it runs the
    /// start-up flat out until the machine first reads its start-up disk,
    /// which only the compact Macs and the Mac II family report. The
    /// Quadras' board, the LC 580 and the Power Macs report it done at
    /// once, so the option would stop on its first frame; the page does
    /// not offer it there.
    pub fn has_fast_boot(&self) -> bool {
        !(self.is_quadra()
            || self.model == "lc580"
            || self.is_g3()
            || self.is_g4()
            || self.is_pm8500()
            || self.is_pdm())
    }

    /// Whether Fast floppies does anything: only the SE FDHD's drives turn
    /// at their real speed; the others' reads take no time.
    pub fn has_fast_floppy(&self) -> bool {
        self.model == "sefdhd"
    }

    /// The Power Macintosh G4 (Sawtooth).
    pub fn is_g4(&self) -> bool {
        self.model == "g4sawtooth"
    }

    /// The G4's preset (drive wiring and defaults), with the profile's own
    /// RAM, clock and processor card.
    pub fn g4_config(&self) -> ppc_g4::presets::G4Preset {
        let mut g =
            *ppc_g4::presets::preset(&self.g4_preset).unwrap_or(&ppc_g4::presets::PRESETS[0]);
        g.ram_mb = self.ram_kb / 1024;
        if self.cpu_mhz != 0 {
            g.mhz = self.cpu_mhz;
        }
        if !self.cpu_card.is_empty() || !self.g4_preset.is_empty() {
            g.cpu = if self.cpu_card == "750" {
                ppc_core::CpuModel::Ppc750
            } else {
                ppc_core::CpuModel::Ppc7400
            };
        }
        // The desktop puts a hard disk wherever the profile names one.
        g.hd = true;
        g.hd2 = true;
        g.cd = true;
        g.agp_video = self.slots.agp_video;
        g.agp_device = g4_agp_device(self).unwrap_or(ppc_g4::presets::VIDEO_DEVICE);
        g
    }

    /// The CD image of the G3: the `scsi_cd` entry with the lowest ID (the
    /// drive is ATAPI; the profile keeps one list of CD images).
    pub fn g3_cd(&self) -> Option<String> {
        self.scsi_cds().into_iter().min().map(|(_, p)| p)
    }

    pub fn model(&self) -> Model {
        match self.model.as_str() {
            "classic" => Model::Classic,
            "mac128k" | "mac512k" => Model::Mac128K,
            "macplus" => Model::MacPlus,
            "sefdhd" => Model::SeFdhd,
            _ => Model::Se,
        }
    }

    /// The Macintosh 128K or 512K (`mac128k`, `mac512k`).
    pub fn is_mac128k(&self) -> bool {
        matches!(self.model.as_str(), "mac128k" | "mac512k")
    }

    /// The Macintosh Plus (`macplus`).
    pub fn is_macplus(&self) -> bool {
        self.model == "macplus"
    }

    pub fn set_model(&mut self, m: Model) {
        self.model = match m {
            Model::Se => "se",
            Model::Classic => "classic",
            // The RAM size says which (128 KB or 512 KB).
            Model::Mac128K if self.ram_kb <= 128 => "mac128k",
            Model::Mac128K => "mac512k",
            Model::MacPlus => "macplus",
            Model::SeFdhd => "sefdhd",
        }
        .into();
    }

    /// All configured SCSI disks as (ID, path), lowest ID first.
    pub fn scsi_disks(&self) -> Vec<(u8, String)> {
        let mut v = Vec::new();
        if let Some(p) = &self.scsi_hd {
            v.push((0, p.clone()));
        }
        if let Some(p) = &self.scsi_hd2 {
            v.push((1, p.clone()));
        }
        for (id, p) in &self.scsi_extra {
            if let Ok(id @ 2..=6) = id.parse::<u8>() {
                v.push((id, p.clone()));
            }
        }
        v
    }

    /// All configured CD-ROM images as (ID, path), lowest ID first.
    pub fn scsi_cds(&self) -> Vec<(u8, String)> {
        self.scsi_cd
            .iter()
            .filter_map(|(i, p)| match i.parse::<u8>() {
                Ok(id @ 0..=6) => Some((id, p.clone())),
                _ => None,
            })
            .collect()
    }

    /// Put a CD-ROM image at SCSI `id` (replacing any disk there) or clear it.
    /// The Power Macs have one CD-ROM drive: a disc put in replaces the
    /// one there, whatever its ID.
    pub fn set_scsi_cd(&mut self, id: u8, path: Option<String>) {
        match path {
            Some(p) => {
                self.set_scsi_disk(id, None);
                if self.is_g3() || self.is_g4() {
                    self.scsi_cd.clear();
                }
                self.scsi_cd.insert(id.to_string(), p);
            }
            None => {
                self.scsi_cd.remove(&id.to_string());
            }
        }
    }

    /// The ID the Power Macs' one CD-ROM drive's disc is kept under: the
    /// disc's own, or [`POWER_MAC_CD_ID`] (not 0 or 1, the hard disks).
    pub fn power_mac_cd_id(&self) -> u8 {
        self.scsi_cds()
            .into_iter()
            .map(|(id, _)| id)
            .min()
            .unwrap_or(POWER_MAC_CD_ID)
    }

    /// The disk at SCSI `id`, if configured.
    pub fn scsi_disk(&self, id: u8) -> Option<&String> {
        match id {
            0 => self.scsi_hd.as_ref(),
            1 => self.scsi_hd2.as_ref(),
            _ => self.scsi_extra.get(&id.to_string()),
        }
    }

    /// The shared host folder: the lowest-numbered host folder disk, as
    /// (SCSI ID, folder).
    pub fn shared_folder(&self) -> Option<(u8, &String)> {
        self.host_folders
            .iter()
            .filter_map(|(id, f)| Some((id.parse::<u8>().ok().filter(|i| *i < 7)?, f)))
            .min_by_key(|(id, _)| *id)
    }

    /// The ID a new shared host folder takes: the second hard disk slot
    /// (ID 1) on the Power Macs, whatever is there; on the others the first
    /// ID with neither a disk nor a CD-ROM, `None` when all seven are taken.
    pub fn shared_folder_slot(&self) -> Option<u8> {
        if self.is_g3() || self.is_g4() {
            return Some(1);
        }
        (0u8..7)
            .find(|&i| self.scsi_disk(i).is_none() && !self.scsi_cd.contains_key(&i.to_string()))
    }

    /// Set or clear the disk at SCSI `id` (0 to 6).
    pub fn set_scsi_disk(&mut self, id: u8, path: Option<String>) {
        if path.is_some() {
            self.scsi_cd.remove(&id.to_string());
        }
        // Another image (or none) at the ID ends its host folder link.
        if self.scsi_disk(id) != path.as_ref() {
            self.host_folders.remove(&id.to_string());
        }
        match (id, path) {
            (0, p) => self.scsi_hd = p,
            (1, p) => self.scsi_hd2 = p,
            (id, Some(p)) => {
                self.scsi_extra.insert(id.to_string(), p);
            }
            (id, None) => {
                self.scsi_extra.remove(&id.to_string());
            }
        }
    }

    /// A usable ROM for this model found by scanning the search folders.
    fn found_rom(&self) -> Option<PathBuf> {
        let r = rom_status(self);
        r.status.usable().then_some(r.path).flatten()
    }

    /// The ROM path in use.
    pub fn rom_path(&self) -> PathBuf {
        match &self.rom {
            // The IIci ROM may only exist where it was found for the tests.
            Some(p) if resolve(p).is_file() => resolve(p),
            Some(p) => self.found_rom().unwrap_or_else(|| resolve(p)),
            // The model's canonical file (`MODELS`), where the dialog asking
            // for a ROM points when none was found.
            None => self.found_rom().unwrap_or_else(|| {
                let file = model_info(&self.model).map_or("MacSE_B2E362A8.rom", |m| m.rom_file);
                in_repo(&format!("roms/{file}"))
            }),
        }
    }

    pub fn driver_path(&self) -> PathBuf {
        self.scsi_driver
            .as_deref()
            .map_or_else(|| in_repo("disks/apple_scsi_driver.bin"), resolve)
    }

    /// One line per setting, for the "Show Configuration" dialog.
    pub fn summary(&self) -> String {
        let opt = |o: &Option<String>| o.clone().unwrap_or_else(|| "(none)".into());
        format!(
            "Profile: {}\nModel: {}\nRAM: {} KB\nROM: {}\nFloppy 1: {}\nFloppy 2: {}\nSCSI HD (ID 0): {}\nSCSI HD (ID 1): {}\nOther SCSI disks: {}\nFast boot: {}\nSkip chime: {}\nAlt = Command: {}\nMouse sensitivity: {}x\nStatus bar: {}\nPrinter capture: {}\nLocalTalk over UDP: {} (port {})\nVirtual LaserWriter: {}\nSpeed: {}\nScale: {}",
            self.name,
            self.model,
            self.ram_kb,
            self.rom_path().display(),
            opt(&self.floppy1),
            opt(&self.floppy2),
            opt(&self.scsi_hd),
            opt(&self.scsi_hd2),
            self.scsi_extra
                .iter()
                .map(|(i, p)| format!("ID {i} {p}"))
                .collect::<Vec<_>>()
                .join(", "),
            self.fast_boot,
            self.skip_chime,
            self.alt_command,
            self.mouse_sensitivity,
            self.status_bar,
            self.printer,
            self.localtalk,
            self.localtalk_port,
            self.laserwriter,
            if self.speed == 0 {
                "unthrottled".to_string()
            } else {
                format!("{}x", self.speed)
            },
            self.scale,
        )
    }
}

/// The folder the app keeps its files under (`configs/`, `roms/`,
/// `disks/`, `pram/`, `states/`, `captures/`, `prints/`), and that
/// relative paths in profiles start from. The first of:
/// - `ANUBUS_HOME`, when set;
/// - the nearest folder at or above the executable that holds `configs/`
///   or `roms/` (a copy of the app with its folders beside it, or a build
///   in the checkout's own `target/`);
/// - the checkout the app was built from, while it exists (a build whose
///   output is elsewhere);
/// - the executable's own folder.
///
/// Tests use the checkout always. Worked out once.
pub fn repo_root() -> PathBuf {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let checkout = build_checkout();
        if cfg!(test) {
            return checkout;
        }
        let exe = std::env::current_exe().ok();
        data_root(
            std::env::var_os("ANUBUS_HOME").map(PathBuf::from),
            exe.as_deref(),
            &checkout,
        )
    })
    .clone()
}

/// `<repo>/crates/mac-desktop` -> `<repo>`: the checkout this was built
/// from.
fn build_checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// [`repo_root`]'s choice, from `ANUBUS_HOME`, the executable's path and
/// the checkout.
fn data_root(home: Option<PathBuf>, exe: Option<&Path>, checkout: &Path) -> PathBuf {
    if let Some(h) = home.filter(|h| !h.as_os_str().is_empty()) {
        return h;
    }
    let holds = |d: &Path| d.join("configs").is_dir() || d.join("roms").is_dir();
    if let Some(dir) = exe.and_then(Path::parent) {
        if let Some(found) = dir.ancestors().find(|d| holds(d)) {
            return found.to_path_buf();
        }
    }
    if checkout.is_dir() {
        return checkout.to_path_buf();
    }
    exe.and_then(Path::parent)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

pub fn configs_dir() -> PathBuf {
    repo_root().join("configs")
}

/// Where the desktop's last mode is kept between sessions: `configs/`. In this
/// crate's tests, an empty folder of the test process's own, so that the
/// machine tests start from a Mac's first power-on whatever the user's
/// sessions left (a saved G4 NVRAM stopped Mac OS 9.2.2 starting from its
/// CD in a test).
pub fn state_dir() -> PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join(format!("mac-desktop-test-state-{}", std::process::id()))
    } else {
        configs_dir()
    }
}

/// Where the machines' PRAM and the Power Macs' NVRAM are kept between
/// sessions: `pram/` at the repository root (git-ignored but for its
/// README), made when first needed. Files older builds kept in `configs/`
/// (`pram-*.bin`, `pram.bin`, `nvram-*.bin`) are moved there the first
/// time. In this crate's tests, [`state_dir`].
pub fn pram_dir() -> PathBuf {
    if cfg!(test) {
        return state_dir();
    }
    let dir = repo_root().join("pram");
    static MOVED: std::sync::Once = std::sync::Once::new();
    MOVED.call_once(|| {
        let _ = std::fs::create_dir_all(&dir);
        move_pram_files(&configs_dir(), &dir);
    });
    dir
}

/// Move the PRAM and NVRAM files from `from` to `to`, keeping any already
/// in `to` (best effort).
fn move_pram_files(from: &Path, to: &Path) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let ours =
            name.ends_with(".bin") && (name.starts_with("pram") || name.starts_with("nvram-"));
        if ours && !to.join(&name).exists() {
            let _ = std::fs::rename(e.path(), to.join(&name));
        }
    }
}

/// A profile path as a file path: relative paths are under the repo root.
pub fn resolve(p: &str) -> PathBuf {
    let path = Path::new(p);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        in_repo(p)
    }
}

/// `rel` in the repository. In this crate's tests, a ROM or disk that is
/// not in the checkout's `roms/` or `disks/` is looked for where
/// `mac_core::fixtures::locate` finds it (`ANUBUS_FIXTURES_DIR`), so that a
/// test that checks a file and then opens, copies or boots it uses the
/// same file; the app itself only looks in the repository.
fn in_repo(rel: &str) -> PathBuf {
    let path = repo_root().join(rel);
    if cfg!(test) {
        mac_core::fixtures::locate(path)
    } else {
        path
    }
}

/// The form stored in a profile: relative to the repo root when inside it.
pub fn store_path(p: &Path) -> String {
    p.strip_prefix(repo_root())
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

pub fn load(path: &Path) -> Result<Profile, String> {
    if let Some(p) = builtin_at(path) {
        return Ok(p);
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn save(path: &Path, profile: &Profile) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = toml::to_string_pretty(profile).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// An amount of RAM as the app writes it: "512 KB", "2.5 MB", "4 MB".
pub fn ram_text(kb: usize) -> String {
    if kb == 2560 {
        "2.5 MB".into() // the Plus's and SE's mixed banks
    } else if kb < 1024 || !kb.is_multiple_of(1024) {
        format!("{kb} KB")
    } else {
        format!("{} MB", kb / 1024)
    }
}

/// The profile a model starts with: its ROM and its default RAM; the
/// colour models also an FPU, a colour screen, and (most of them) Ethernet.
/// Its drives are empty: the disks are the user's to choose.
pub fn model_profile(m: &ModelInfo) -> Profile {
    let colour = m.cpu != "68000";
    Profile {
        name: format!("{} ({})", m.name, ram_text(m.ram_kb)),
        model: m.id.into(),
        ram_kb: m.ram_kb,
        rom: Some(format!("roms/{}", m.rom_file)),
        fpu: colour
            && !matches!(
                m.id,
                "lcii" | "iisi" | "classicii" | "lciii" | "lc580" | "centris610"
            ),
        // The IIci and Quadra 700 start at 8 bits; the Quadra's 2 MB of video RAM
        // allows 16 and 24 bits at 640x480 too (validate.rs). The SE/30 has
        // the compact Macs' 512x342 1-bit screen (its built-in video), and
        // so has the Classic II.
        video: if colour && !matches!(m.id, "se30" | "classicii") {
            let (width, height) = if m.id == "g4sawtooth" {
                (800, 600)
            } else {
                (640, 480)
            };
            VideoCfg {
                width,
                height,
                depth: 8,
                vram_kb: 0,
                no_accel: false,
                no_ddc: false,
            }
        } else {
            VideoCfg::default()
        },
        network: NetworkCfg {
            ethernet: colour
                && !matches!(
                    m.id,
                    "lcii"
                        | "iici"
                        | "iisi"
                        | "classicii"
                        | "lciii"
                        | "lc580"
                        | "quadra700"
                        | "quadra900"
                        | "quadra950"
                        | "g4sawtooth"
                        | "pm8500"
                        | "pm6100"
                        | "pm7100"
                        | "pm8100"
                        | "se30"
                        | "iix"
                        | "iicx"
                ),
            ..NetworkCfg::default()
        },
        // The IIx and IIcx have no built-in video: their screen is the
        // Anubus Virtual Display in the first slot.
        slots: if matches!(m.id, "iix" | "iicx") {
            SlotsCfg {
                nubus: [("9".to_string(), "anubus-gfx".to_string())].into(),
                ..SlotsCfg::default()
            }
        } else if matches!(m.id, "g3bw" | "g4yikes") {
            // The machine's display is the Rage 128 card in its 66 MHz
            // slot.
            SlotsCfg {
                pci: [("J12".to_string(), "rage128-pci".to_string())].into(),
                ..SlotsCfg::default()
            }
        } else {
            SlotsCfg::default()
        },
        ..Profile::default()
    }
}

/// The profiles seeded into `configs/`: the three hand-made ones plus one
/// per roadmap model the emulator can already run.
pub fn default_profiles() -> Vec<(&'static str, Profile)> {
    let mut v = base_profiles();
    // One per runnable model (the SE and Classic have the base ones).
    for m in MODELS
        .iter()
        .filter(|m| m.available && !matches!(m.id, "se" | "classic"))
    {
        let file: &'static str = Box::leak(format!("{}.toml", m.id).into_boxed_str());
        v.push((file, model_profile(m)));
    }
    // One per era, from `presets` (only the models that run).
    v.extend(crate::presets::seed_profiles());
    v
}

fn base_profiles() -> Vec<(&'static str, Profile)> {
    vec![
        (
            "se-6.0.3.toml",
            Profile {
                name: "Macintosh SE (4 MB, System 6.0.3)".into(),
                floppy1: Some("disks/System_6.0.3.dsk".into()),
                ..Profile::default()
            },
        ),
        (
            "classic-6.0.8.toml",
            Profile {
                name: "Macintosh Classic (4 MB, System 6.0.8)".into(),
                model: "classic".into(),
                floppy1: Some("disks/System_6.0.8.dsk".into()),
                ..Profile::default()
            },
        ),
        (
            "classic-7.0.1.toml",
            Profile {
                name: "Macintosh Classic (4 MB, System 7.0.1 HD)".into(),
                model: "classic".into(),
                scsi_hd: Some("disks/System_7.0.1.hda".into()),
                ..Profile::default()
            },
        ),
    ]
}

/// Write the default profiles for any that are missing from an otherwise
/// empty `configs/` directory.
pub fn seed_defaults() {
    let dir = configs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let marker = dir.join(".seeded");
    let seeded = std::fs::read_to_string(&marker).unwrap_or_default();
    let first_run = list_profiles().is_empty();
    let mut names: Vec<String> = seeded.lines().map(str::to_string).collect();
    // The ROMs found in `roms/`, read only when a profile is written.
    let mut matches = None;
    for (file, mut p) in default_profiles() {
        // A file that exists is never overwritten; one that was deleted
        // stays deleted (it is in the marker); an empty directory gets all.
        let known = names.iter().any(|n| n == file);
        if (first_run || !known) && !dir.join(file).exists() {
            // A new default profile names the ROM the scan matched to its
            // model when its own canonical file is not there.
            let found = matches.get_or_insert_with(|| {
                crate::defaults::matched_roms(&mac_core::rom_db::scan_tree(&[
                    repo_root().join("roms")
                ]))
            });
            crate::defaults::fill_rom(&mut p, found, crate::defaults::RomFill::EmptyOrMissing);
            let _ = save(&dir.join(file), &p);
        }
        if !known {
            names.push(file.to_string());
        }
    }
    let _ = std::fs::write(&marker, names.join("\n"));
}

/// The folder name in the path of a configuration that is part of the app
/// and in no file ([`builtin_path`]).
const BUILTIN: &str = "<built-in>";

/// The app's own configurations as they ship (file name, profile), each
/// model's default first: what the Quickstart offers, all with empty drives
/// (the SE and Classic of [`base_profiles`], which name disks, are only
/// files in `configs/`). The files of these names in `configs/` are copies,
/// which the user may have changed.
pub fn builtin_profiles() -> &'static [(&'static str, Profile)] {
    static ALL: std::sync::OnceLock<Vec<(&'static str, Profile)>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let bare = |file, model| (file, model_profile(model_info(model).expect("a model")));
        let mut v = vec![bare("se.toml", "se"), bare("classic.toml", "classic")];
        v.extend(default_profiles().into_iter().skip(base_profiles().len()));
        v
    })
}

/// What stands for the path of the built-in configuration `file`: [`load`]
/// reads it, it can be the last one used, and Save asks for a name (it is
/// not in `configs/`).
pub fn builtin_path(file: &str) -> PathBuf {
    repo_root().join(BUILTIN).join(file)
}

/// Whether `path` is a [`builtin_path`].
pub fn is_builtin(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|d| d == BUILTIN)
}

/// The built-in configuration at `path`. A ROM that is not there under its
/// usual name is left out (the best one found is used).
fn builtin_at(path: &Path) -> Option<Profile> {
    if !is_builtin(path) {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    // The SE's and Classic's entries were named after a system until
    // 2026-12-28; one of them can be the last configuration used.
    let name = match name {
        "se-6.0.3.toml" => "se.toml",
        "classic-6.0.8.toml" | "classic-7.0.1.toml" => "classic.toml",
        n => n,
    };
    let (_, p) = builtin_profiles().iter().find(|(f, _)| *f == name)?;
    let mut p = p.clone();
    if p.rom.as_deref().is_some_and(|r| !resolve(r).is_file()) {
        p.rom = None;
    }
    Some(p)
}

/// The profile `--profile NAME` means: a path, or a file in `configs/` or in
/// the folders of test profiles there, with or without `.toml`.
pub fn find_profile(name: &str) -> Option<PathBuf> {
    let dir = configs_dir();
    let file = format!("{name}.toml");
    [
        PathBuf::from(name),
        dir.join(name),
        dir.join(&file),
        dir.join("matrix").join(name),
        dir.join("matrix").join(&file),
        dir.join("test").join(name),
        dir.join("test").join(&file),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// All profiles in `configs/`, sorted by file name: what the app offers. The
/// folders in it are not looked into, so the test profiles
/// (`configs/matrix/`, `configs/test/`) are not offered.
pub fn list_profiles() -> Vec<(PathBuf, Profile)> {
    let Ok(rd) = std::fs::read_dir(configs_dir()) else {
        return Vec::new();
    };
    let mut v: Vec<(PathBuf, Profile)> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .filter_map(|p| load(&p).ok().map(|prof| (p, prof)))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn last_file() -> PathBuf {
    configs_dir().join(".last")
}

pub fn set_last_used(path: &Path) {
    // Tests save configurations to temporary files: the user's own
    // last-used pointer is not theirs to move.
    if cfg!(test) {
        return;
    }
    let _ = std::fs::write(last_file(), store_path(path));
}

/// Where the folder last used in each kind of media dialog is kept
/// (`floppy = "D:/disks"`, one line per kind).
fn dialog_dirs_file() -> PathBuf {
    state_dir().join(".folders")
}

fn dialog_dirs(file: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

/// The folder a file was last chosen from in dialogs of `kind`, if it is
/// still there.
pub fn dialog_dir(kind: &str) -> Option<PathBuf> {
    dialog_dir_in(&dialog_dirs_file(), kind)
}

fn dialog_dir_in(file: &Path, kind: &str) -> Option<PathBuf> {
    let dir = resolve(dialog_dirs(file).get(kind)?);
    dir.is_dir().then_some(dir)
}

/// Keep the folder of `chosen` for the next dialog of `kind`, in this
/// session and later ones.
pub fn remember_dialog_dir(kind: &str, chosen: &Path) {
    remember_dialog_dir_in(&dialog_dirs_file(), kind, chosen);
}

fn remember_dialog_dir_in(file: &Path, kind: &str, chosen: &Path) {
    let Some(dir) = chosen.parent() else {
        return;
    };
    let mut dirs = dialog_dirs(file);
    let dir = store_path(dir);
    if dirs.get(kind) == Some(&dir) {
        return;
    }
    dirs.insert(kind.to_string(), dir);
    if let Ok(text) = toml::to_string(&dirs) {
        let _ = std::fs::write(file, text);
    }
}

/// The last-used profile, else the Classic System 7.0.1 one, else the first.
pub fn startup_profile() -> (Option<PathBuf>, Profile) {
    seed_defaults();
    if let Ok(name) = std::fs::read_to_string(last_file()) {
        let path = resolve(name.trim());
        if let Ok(p) = load(&path) {
            return (Some(path), p);
        }
    }
    let all = list_profiles();
    let pick = all
        .iter()
        .find(|(p, _)| p.file_name().is_some_and(|n| n == "classic-7.0.1.toml"))
        .or_else(|| all.first())
        .cloned();
    match pick {
        Some((path, p)) => (Some(path), p),
        None => (None, Profile::default()),
    }
}

/// FNV-1a taken over 64-bit words (then the last bytes one by one), to
/// tell within a session whether a disk image changed. A word at a time is
/// about eight times faster than the byte-wise hash: 2.3 s for a 2.7 GB
/// host folder disk became about 0.3 s. Never stored, so its values need
/// not match any other FNV.
pub fn fnv(data: &[u8]) -> u64 {
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let (words, rest) = data.as_chunks::<8>();
    for w in words {
        h = (h ^ u64::from_le_bytes(*w)).wrapping_mul(PRIME);
    }
    for &b in rest {
        h = (h ^ u64::from(b)).wrapping_mul(PRIME);
    }
    h
}

/// Video RAM (KB) for a NuBus colour card: the profile's `vram_kb`, else
/// 32 MB when the profile names a screen size (the card then offers every
/// size as a monitor setting), 4 MB otherwise.
pub fn card_vram_kb(v: &VideoCfg) -> usize {
    if v.vram_kb > 0 {
        return v.vram_kb as usize;
    }
    if v.width == 0 {
        return 4096;
    }
    // Room for every monitor setting the guest can choose (up to 5120x1440
    // at 16 bits, 3840x1600 at 32).
    32 * 1024
}

/// The screen size of a NuBus colour card's monitor: the profile's
/// `[video]` width and height when they are a size a card can show, else
/// `None` (the multi-resolution card that starts at 640x480).
pub fn card_size(v: &VideoCfg) -> Option<(u32, u32)> {
    mac_core::colorfb::screen_size_ok(v.width, v.height).then_some((v.width, v.height))
}

#[cfg(test)]
mod tests;
