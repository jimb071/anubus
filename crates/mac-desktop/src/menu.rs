//! Commands. The F12 window's buttons (see `panel.rs`) hand out string ids that
//! [`parse`] turns into [`Action`]s.

use mac_classic::Model;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// 1:1: the window is sized for the guest's mode and follows it.
    X1,
    /// Doubled, the window following the guest's mode.
    X2,
    /// The window keeps its size; the picture as large as fits, aspect kept.
    Fit,
    /// The window keeps its size; the largest whole-number scale that fits.
    Integer,
    /// The window keeps its size; the picture fills it, aspect not kept.
    Stretch,
    /// Like a monitor: the window is sized for the Mac OS desktop's mode
    /// (2x when that fits the monitor, else 1x) and other modes, such as a
    /// game's, are stretched into it.
    Desktop,
}

impl Scale {
    pub fn name(self) -> &'static str {
        match self {
            Scale::X1 => "1x",
            Scale::X2 => "2x",
            Scale::Fit => "fit",
            Scale::Integer => "integer",
            Scale::Stretch => "stretch",
            Scale::Desktop => "desktop",
        }
    }

    pub fn from_name(s: &str) -> Scale {
        match s {
            "1x" => Scale::X1,
            "fit" => Scale::Fit,
            "integer" => Scale::Integer,
            "stretch" => Scale::Stretch,
            "desktop" => Scale::Desktop,
            _ => Scale::X2,
        }
    }
}

/// How the emulator's window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMode {
    /// An ordinary window, sized by the scale setting.
    Windowed,
    /// A borderless window covering the monitor (the desktop's video mode).
    Borderless,
    /// Exclusive fullscreen in the monitor's native video mode.
    Exclusive,
}

impl WindowMode {
    pub fn name(self) -> &'static str {
        match self {
            WindowMode::Windowed => "windowed",
            WindowMode::Borderless => "borderless",
            WindowMode::Exclusive => "fullscreen",
        }
    }

    pub fn from_name(s: &str) -> WindowMode {
        match s {
            "borderless" => WindowMode::Borderless,
            "fullscreen" => WindowMode::Exclusive,
            _ => WindowMode::Windowed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    LoadConfig,
    SaveConfig,
    SaveState,
    LoadState,
    QuickSave,
    QuickLoad,
    SaveConfigAs,
    Quit,
    Preset(usize),
    /// A saved profile taken into the panel to edit, not started
    /// (before the first start; afterwards the same as `Preset`).
    PresetLoad(usize),
    SetModel(Model),
    /// Switch to the Macintosh IIci.
    SetIici,
    SetQuadra,
    SetG3,
    SetG4,
    /// Open the F12 hardware panel.
    Hardware,
    SetRam(usize),
    PickRom,
    DefaultRom,
    FastBoot,
    SkipChime,
    AltCommand,
    /// Mouse sensitivity in percent.
    Sensitivity(u32),
    StatusBar,
    /// Show or hide the debug drawer (F8).
    DebugConsole,
    /// Empty the debug console.
    DebugClear,
    PrinterCapture,
    LocalTalk,
    LaserWriter,
    OpenPrints,
    ScanRoms,
    /// Write the ROMs a scan matched into the default configurations,
    /// replacing a ROM path that is not a usable ROM of the machine too.
    ApplyRoms,
    /// Fill the default configurations whose ROM path is empty or names
    /// no file, saying so only when one changed (the ROM table's Rescan).
    FillRoms,
    FlushPrinter,
    ShowConfig,
    SoftReset,
    HardReboot,
    InsertFloppy(u8),
    /// Slot, size in KB, formatted.
    CreateFloppy(u8, usize, bool),
    EjectFloppy(u8),
    /// SCSI ID.
    MountHda(u8),
    /// SCSI ID, size in MB, formatted.
    CreateHda(u8, usize, bool),
    /// A sparse formatted disk of this many MB (host space only for written chunks).
    CreateSparseHda(u8, usize),
    /// A blank sparse disk of this many GB for a Power Mac's ATA bus (no
    /// partition map: Drive Setup in the Mac initializes it).
    CreateBigDisk(u8, u64),
    EjectHda(u8),
    /// The LC 580's internal ATA disk: mount an image, create a blank one
    /// of this many MB (sparse, unpartitioned: Internal HD Format initializes it),
    /// take it out.
    MountAta,
    CreateAta(u64),
    EjectAta,
    /// Mount a CD-ROM image (.iso, .toast) on this SCSI ID.
    MountCd(u8),
    /// Pick a host folder, pack it into a new partitioned HDA (MacBinary files
    /// decoded) and mount that on this SCSI ID.
    PackFolder(u8),
    /// A host folder as a disk whose changes go back to the folder.
    HostFolder(u8),
    /// Choose the shared host folder (the panel's check box); the ID is
    /// picked for the model.
    ShareFolder,
    /// Stop sharing the host folder.
    UnshareFolder,
    DiskExplorer,
    DuplicateImage,
    EjectCd(u8),
    Speed(u32),
    Scale(Scale),
    /// Sharp scaling (crisp pixels by area average) on or off.
    Sharp(bool),
    /// No filtering of a picture scaled by a fraction.
    Nearest(bool),
    /// The Desktop (CRT) scale's monitor size; `None`: the desktop's mode.
    Crt(Option<(u32, u32)>),
    Window(WindowMode),
}

/// Menu id string -> action.
pub fn parse(id: &str) -> Option<Action> {
    let parts: Vec<&str> = id.split('.').collect();
    Some(match parts.as_slice() {
        ["file", "load"] => Action::LoadConfig,
        ["file", "save"] => Action::SaveConfig,
        ["file", "savestate"] => Action::SaveState,
        ["file", "loadstate"] => Action::LoadState,
        ["file", "quicksave"] => Action::QuickSave,
        ["file", "quickload"] => Action::QuickLoad,
        ["file", "saveas"] => Action::SaveConfigAs,
        ["file", "quit"] => Action::Quit,
        ["preset", n] => Action::Preset(n.parse().ok()?),
        ["preset", "load", n] => Action::PresetLoad(n.parse().ok()?),
        ["cfg", "model", "se"] => Action::SetModel(Model::Se),
        ["cfg", "model", "classic"] => Action::SetModel(Model::Classic),
        ["cfg", "model", "iici"] => Action::SetIici,
        ["cfg", "model", "quadra700"] => Action::SetQuadra,
        ["cfg", "model", "g3beige"] => Action::SetG3,
        ["cfg", "model", "g4sawtooth"] => Action::SetG4,
        ["machine", "hardware"] => Action::Hardware,
        ["cfg", "ram", kb] => Action::SetRam(kb.parse().ok()?),
        ["cfg", "rom"] => Action::PickRom,
        ["cfg", "defaultrom"] => Action::DefaultRom,
        ["cfg", "fastboot"] => Action::FastBoot,
        ["cfg", "skipchime"] => Action::SkipChime,
        ["cfg", "altcmd"] => Action::AltCommand,
        ["cfg", "sens", pct] => Action::Sensitivity(pct.parse().ok()?),
        ["view", "statusbar"] => Action::StatusBar,
        ["view", "debug"] => Action::DebugConsole,
        ["debug", "clear"] => Action::DebugClear,
        ["cfg", "printer"] => Action::PrinterCapture,
        ["cfg", "localtalk"] => Action::LocalTalk,
        ["cfg", "laserwriter"] => Action::LaserWriter,
        ["machine", "prints"] => Action::OpenPrints,
        ["machine", "scanroms"] => Action::ScanRoms,
        ["machine", "applyroms"] => Action::ApplyRoms,
        ["machine", "fillroms"] => Action::FillRoms,
        ["machine", "flushprint"] => Action::FlushPrinter,
        ["cfg", "show"] => Action::ShowConfig,
        ["machine", "soft"] => Action::SoftReset,
        ["machine", "hard"] | ["machine", "cold"] => Action::HardReboot,
        ["fd", slot, "insert"] => Action::InsertFloppy(slot.parse().ok()?),
        ["fd", slot, "blank", kb] => {
            Action::CreateFloppy(slot.parse().ok()?, kb.parse().ok()?, true)
        }
        ["fd", slot, "raw", kb] => {
            Action::CreateFloppy(slot.parse().ok()?, kb.parse().ok()?, false)
        }
        ["fd", slot, "eject"] => Action::EjectFloppy(slot.parse().ok()?),
        ["hd", id, "mount"] => Action::MountHda(id.parse().ok().filter(|i| *i < 7)?),
        ["hd", id, "blank", mb] => {
            Action::CreateHda(id.parse().ok().filter(|i| *i < 7)?, mb.parse().ok()?, true)
        }
        ["hd", id, "big", gb] => Action::CreateBigDisk(
            id.parse().ok().filter(|i| *i < 2)?,
            gb.parse().ok().filter(|g| (1..=128).contains(g))?,
        ),
        ["hd", id, "sparse", mb] => {
            Action::CreateSparseHda(id.parse().ok().filter(|i| *i < 7)?, mb.parse().ok()?)
        }
        ["hd", id, "raw", mb] => {
            Action::CreateHda(id.parse().ok().filter(|i| *i < 7)?, mb.parse().ok()?, false)
        }
        ["hd", id, "eject"] => Action::EjectHda(id.parse().ok().filter(|i| *i < 7)?),
        ["hd", id, "pack"] => Action::PackFolder(id.parse().ok().filter(|i| *i < 7)?),
        ["hd", id, "folder"] => Action::HostFolder(id.parse().ok().filter(|i| *i < 7)?),
        ["ata", "mount"] => Action::MountAta,
        ["ata", "blank", mb] => {
            Action::CreateAta(mb.parse().ok().filter(|m| (20..=8192).contains(m))?)
        }
        ["ata", "eject"] => Action::EjectAta,
        ["share", "choose"] => Action::ShareFolder,
        ["share", "off"] => Action::UnshareFolder,
        ["file", "explorer"] => Action::DiskExplorer,
        ["file", "duplicate"] => Action::DuplicateImage,
        ["cd", id, "mount"] => Action::MountCd(id.parse().ok().filter(|i| *i < 7)?),
        ["cd", id, "eject"] => Action::EjectCd(id.parse().ok().filter(|i| *i < 7)?),
        ["speed", n] => Action::Speed(n.parse().ok()?),
        ["scale", "1x"] => Action::Scale(Scale::X1),
        ["scale", "2x"] => Action::Scale(Scale::X2),
        ["scale", "fit"] => Action::Scale(Scale::Fit),
        ["scale", "integer"] => Action::Scale(Scale::Integer),
        ["scale", "stretch"] => Action::Scale(Scale::Stretch),
        ["scale", "desktop"] => Action::Scale(Scale::Desktop),
        ["view", "sharp", "on"] => Action::Sharp(true),
        ["view", "sharp", "off"] => Action::Sharp(false),
        ["view", "nearest", "on"] => Action::Nearest(true),
        ["view", "nearest", "off"] => Action::Nearest(false),
        ["crt", "auto"] => Action::Crt(None),
        ["crt", size] => {
            let (w, h) = size.split_once('x')?;
            Action::Crt(Some((w.parse().ok()?, h.parse().ok()?)))
        }
        ["window", "windowed"] => Action::Window(WindowMode::Windowed),
        ["window", "borderless"] => Action::Window(WindowMode::Borderless),
        ["window", "fullscreen"] => Action::Window(WindowMode::Exclusive),
        _ => return None,
    })
}

/// Directory for file dialogs: the folder of `current`, else `fallback`.
pub fn dialog_dir(current: Option<&str>, fallback: &Path) -> PathBuf {
    current
        .map(crate::config::resolve)
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| fallback.to_path_buf())
}

/// `dir` as a file dialog takes it. Windows' `SHCreateItemFromParsingName`
/// refuses a path with a `/` in it (profiles store them so), and the dialog
/// then opens wherever Windows likes, without an error.
pub fn native_dir(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(dir.to_string_lossy().replace('/', "\\"))
    } else {
        dir.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_dialog_folder_has_no_forward_slashes() {
        let dir = native_dir(Path::new("D:/images/Old Macs"));
        assert_eq!(dir.to_str(), Some("D:\\images\\Old Macs"));
    }

    #[test]
    fn ids_parse_to_actions() {
        assert_eq!(parse("file.quit"), Some(Action::Quit));
        assert_eq!(parse("file.quicksave"), Some(Action::QuickSave));
        assert_eq!(parse("file.loadstate"), Some(Action::LoadState));
        assert_eq!(parse("preset.2"), Some(Action::Preset(2)));
        assert_eq!(parse("preset.load.3"), Some(Action::PresetLoad(3)));
        assert_eq!(parse("cfg.ram.2048"), Some(Action::SetRam(2048)));
        assert_eq!(
            parse("fd.2.blank.1440"),
            Some(Action::CreateFloppy(2, 1440, true))
        );
        assert_eq!(parse("fd.1.eject"), Some(Action::EjectFloppy(1)));
        assert_eq!(parse("hd.1.blank.40"), Some(Action::CreateHda(1, 40, true)));
        assert_eq!(parse("hd.0.raw.20"), Some(Action::CreateHda(0, 20, false)));
        assert_eq!(parse("hd.1.big.128"), Some(Action::CreateBigDisk(1, 128)));
        // (The Power Macs take hard disks at IDs 0 and 1, up to 128 GB.)
        assert_eq!(parse("hd.2.big.128"), None);
        assert_eq!(parse("hd.0.big.129"), None);
        assert_eq!(
            parse("hd.2.sparse.2047"),
            Some(Action::CreateSparseHda(2, 2047))
        );
        assert_eq!(parse("hd.7.eject"), None);
        assert_eq!(parse("ata.mount"), Some(Action::MountAta));
        assert_eq!(parse("ata.blank.250"), Some(Action::CreateAta(250)));
        assert_eq!(parse("ata.blank.9000"), None);
        assert_eq!(parse("ata.eject"), Some(Action::EjectAta));
        assert_eq!(parse("hd.2.pack"), Some(Action::PackFolder(2)));
        assert_eq!(parse("hd.7.pack"), None);
        assert_eq!(parse("cd.3.mount"), Some(Action::MountCd(3)));
        assert_eq!(parse("cd.6.eject"), Some(Action::EjectCd(6)));
        assert_eq!(parse("cd.7.mount"), None);
        assert_eq!(parse("hd.6.mount"), Some(Action::MountHda(6)));
        assert_eq!(
            parse("fd.2.raw.800"),
            Some(Action::CreateFloppy(2, 800, false))
        );
        assert_eq!(parse("cfg.altcmd"), Some(Action::AltCommand));
        assert_eq!(parse("cfg.sens.35"), Some(Action::Sensitivity(35)));
        assert_eq!(parse("view.statusbar"), Some(Action::StatusBar));
        assert_eq!(parse("view.debug"), Some(Action::DebugConsole));
        assert_eq!(parse("debug.clear"), Some(Action::DebugClear));
        assert_eq!(parse("cfg.printer"), Some(Action::PrinterCapture));
        assert_eq!(parse("cfg.localtalk"), Some(Action::LocalTalk));
        assert_eq!(parse("cfg.laserwriter"), Some(Action::LaserWriter));
        assert_eq!(parse("machine.prints"), Some(Action::OpenPrints));
        assert_eq!(parse("machine.scanroms"), Some(Action::ScanRoms));
        assert_eq!(parse("machine.applyroms"), Some(Action::ApplyRoms));
        assert_eq!(parse("machine.fillroms"), Some(Action::FillRoms));
        assert_eq!(parse("machine.flushprint"), Some(Action::FlushPrinter));
        assert_eq!(parse("hd.1.mount"), Some(Action::MountHda(1)));
        assert_eq!(parse("speed.0"), Some(Action::Speed(0)));
        assert_eq!(parse("scale.fit"), Some(Action::Scale(Scale::Fit)));
        assert_eq!(parse("nonsense"), None);
        assert_eq!(parse("preset.x"), None);
    }

    #[test]
    fn scale_names_round_trip() {
        for m in [
            WindowMode::Windowed,
            WindowMode::Borderless,
            WindowMode::Exclusive,
        ] {
            assert_eq!(WindowMode::from_name(m.name()), m);
            assert_eq!(
                parse(&format!("window.{}", m.name())),
                Some(Action::Window(m))
            );
        }
        assert_eq!(WindowMode::from_name("nonsense"), WindowMode::Windowed);
        assert_eq!(parse("scale.desktop"), Some(Action::Scale(Scale::Desktop)));
        assert_eq!(parse("view.sharp.on"), Some(Action::Sharp(true)));
        assert_eq!(parse("view.sharp.off"), Some(Action::Sharp(false)));
        assert_eq!(parse("view.sharp"), None);
        assert_eq!(parse("view.nearest.on"), Some(Action::Nearest(true)));
        assert_eq!(parse("view.nearest.off"), Some(Action::Nearest(false)));
        assert_eq!(parse("scale.integer"), Some(Action::Scale(Scale::Integer)));
        assert_eq!(parse("scale.stretch"), Some(Action::Scale(Scale::Stretch)));
        assert_eq!(parse("crt.auto"), Some(Action::Crt(None)));
        assert_eq!(
            parse("crt.1280x1024"),
            Some(Action::Crt(Some((1280, 1024))))
        );
        assert_eq!(parse("crt.big"), None);
        for s in [
            Scale::X1,
            Scale::X2,
            Scale::Fit,
            Scale::Integer,
            Scale::Stretch,
            Scale::Desktop,
        ] {
            assert_eq!(Scale::from_name(s.name()), s);
        }
    }
}
