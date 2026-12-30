//! Native desktop app: winit window, the F12 window for every command, native file
//! dialogs (rfd), configuration profiles in `configs/`.
//!
//! Run with no flags to open the configuration chooser:
//! `cargo run --release -p mac-desktop`. Everything can be changed in the
//! F12 window (there is no menu bar) and saved from its Configurations
//! page. Command-line flags override the loaded profile:
//!
//! ```text
//! mac-desktop [--profile NAME|PATH] [--no-profile] [--last]
//!             [--model se|sefdhd|classic|mac128k|mac512k|macplus]
//!             [--rom PATH] [--disk PATH] [--disk2 PATH] [--hda PATH]
//!             [--hda2 PATH] [--scsi ID=PATH] [--scsi-driver PATH] [--ram-kb N] [--speed N]
//!             [--fast-boot | --no-fast-boot] [--skip-chime]
//!             [--renderer auto|gpu|software]
//! ```
//!
//! * `--disk` / `--disk2`: floppy 1 / 2 (the external drive; its disk is
//!   inserted once the Finder runs). An SE reads 800K only.
//! * `--hda` / `--hda2`: SCSI ID 0 / 1. A bare HFS volume is wrapped with the
//!   Apple SCSI driver (`--scsi-driver`, default `disks/apple_scsi_driver.bin`).
//! * `--speed N`: frames per tick (1, 2, 4, 8; 0 = unthrottled).
//! * `--no-profile` starts from built-in defaults (an SE with no media).
//! * `--last` boots the last-used configuration at once. Without it (and
//!   without `--profile` or other overrides) the app opens on the
//!   Hardware Properties panel's Configurations page with the machine
//!   idle, so a configuration can be chosen before anything boots.
//!
//! Mouse: click the screen to capture it (raw relative motion, host cursor
//! hidden and locked). Middle-click, Right Ctrl, Ctrl+Alt or losing focus
//! (Alt-Tab) releases it. Keyboard goes to the Mac while captured: physical
//! keys map to ADB codes (Alt = Option, Win = Command). F6 copies the text
//! on the Mac's clipboard to the host's; F7 types the host's clipboard text
//! into the Mac (`clipboard.rs`). The function keys F5 to F9, F11 and F12
//! are the application's own (`host_key`), captured or not.
//!
//! Fast boot (profile option): the silent part of a cold boot (RAM test and
//! the ROM's 15 s SCSI wait) runs unthrottled until the ROM starts reading
//! the boot disk or shows the flashing icon. Disk images are written back on
//! eject, reboot and quit when they are raw images that changed.

mod actions;
mod app_explorer;
mod app_io;
mod app_load;
mod app_media;
mod app_profile;
mod app_state;
mod app_window;
mod app_windows;
mod audio;
mod builder;
mod capture;
mod cli;
mod clipboard;
mod clock;
mod compat;
mod config;
mod debug;
mod defaults;
mod draw;
mod event_loop;
mod explorer;
mod fastkeys;
mod g3;
mod g4;
mod gpu;
mod input;
mod machine;
mod menu;
mod pacing;
mod packcache;
mod packjob;
mod panel;
mod pdm;
mod pm8500;
mod presets;
mod printing;
mod props;
mod second;
mod serial_link;
mod statusbar;
#[cfg(test)]
mod tests;
mod ui;
mod validate;
mod viewport;
#[cfg(windows)]
mod winkeys;

use app_explorer::{archive_file, is_node_probe};
use builder::*;
use cli::*;
use clock::{local_unix_now, unix_now};
use config::Profile;
use input::{adb_code, click_may_capture, host_key, typed_into_ui, ui_owns, HostKey};
use mac_classic::Model;
use mac_core::PixelFormat;
use machine::Mac;
use menu::{Action, Scale, WindowMode};
use pacing::{Pace, Timing};
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use std::collections::HashSet;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use viewport::{best_video_mode, clamp_to_monitor, desktop_settled, window_factor, WINDOW_FRAME};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

/// The application's name, in window titles and dialogs.
const APP_NAME: &str = "Anubus";
/// The application's icon, 128x128 RGBA (made from `icon/anubus_icon.png`).
pub(crate) const ICON: &[u8] = include_bytes!("../../../icon/anubus_icon_128.rgba");

const FRAME_TIME: Duration = Duration::from_nanos(16_625_000); // 60.15 Hz
/// Frames a new window presents, with the machine held at power-on, before
/// the first instruction runs (about a third of a second): the window, the
/// GPU's device and swap chain and the sound device are set up by then, so
/// the start-up (and its chime) does not share the host with them.
const WARMUP_FRAMES: u32 = 20;
/// Wall-clock budget per tick while fast-forwarding (cold boot, unthrottled).
const FAST_SLICE: Duration = Duration::from_millis(12);
/// Give up fast boot after this many emulated frames (~90 s) regardless.
const FAST_BOOT_MAX_FRAMES: u64 = 5400;
/// Frames played in real time so the startup tone is heard.
const CHIME_FRAMES: u64 = 100;
/// How often a change of the parameter RAM is written to disk.
const PRAM_CHECK: Duration = Duration::from_secs(5);
/// How often the guest's clock is compared with the host's.
const CLOCK_CHECK: Duration = Duration::from_secs(1);
/// Restarts before the Finder that mean a restart loop.
const RESTART_LOOP: u32 = 3;
const BLACK: u32 = 0x0000_0000;
// The SE's phosphor is a slightly warm white.
const WHITE: u32 = 0x00E8_E8E0;

/// No user events yet; the event loop keeps its type for future use.
enum UserEvent {}

// ---- the application ----------------------------------------------------

struct App {
    mac: Mac,
    media: Media,
    profile: Profile,
    /// The profile file `profile` came from (and is saved to).
    profile_path: Option<PathBuf>,
    /// A configuration file loaded into the F12 window while the Mac runs:
    /// shown there (the panel's draft) without touching the running Mac.
    /// Apply or Start takes it (asking about a restart when it needs one);
    /// Save writes what is shown back to this file.
    shown_path: Option<PathBuf>,
    /// Which CD-ROM drives (by ID) had a disc at the last look: one that
    /// goes empty without the app asking was ejected by the Mac.
    cd_seen: [bool; 7],
    dirty: bool,
    scale: Scale,
    window_mode: WindowMode,
    /// The fullscreen mode F11 goes back to.
    last_fullscreen: WindowMode,
    /// The guest's screen size the window was last laid out for.
    last_screen: (u32, u32),
    speed: u32,
    fast_boot: bool,
    chime_frames: u64,
    /// Whether the floppy drives are at work (`Profile::fast_floppy`).
    rush: pacing::FloppyRush,
    window: Option<Arc<Window>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    /// The wgpu presenter (None: the softbuffer path draws).
    gpu: Option<gpu::Gpu>,
    /// `--renderer` / `MAC_RENDERER`: auto, gpu or software.
    renderer_pref: String,
    /// The egui F12 window with its menus (created with the window).
    ui: Option<ui::Ui>,
    /// Profile files behind the Presets menu and their names.
    preset_files: Vec<PathBuf>,
    preset_names: Vec<panel::PresetRow>,
    /// Menu ids chosen in the last drawn frame, handled in `about_to_wait`.
    ui_pending: Vec<String>,
    /// Files dropped on the window (an archive asks where to save its disk).
    drops: Vec<PathBuf>,
    /// ROM scan table and the check of the panel's draft ROM.
    rom_rows: Vec<mac_core::rom_db::RomReport>,
    rom_check: mac_core::rom_db::RomReport,
    next_frame: Instant,
    /// Frames the new window presents before the machine runs at all (see
    /// [`WARMUP_FRAMES`]).
    warmup: u32,
    /// The Mac OS desktop's screen size, as last seen with the Finder's menu
    /// bar drawn (the Desktop scale sizes the window for it).
    desktop_size: Option<(u32, u32)>,
    /// A mode the Finder's menu bar has been drawn in since that frame
    /// (not yet taken for the desktop's; see `desktop_settled`).
    desktop_seen: Option<((u32, u32), u64)>,
    /// The warm-up ends by then even without redraws (a minimised window).
    warmup_until: Instant,
    audio: Option<audio::AudioOut>,
    pcm: Vec<i16>,
    captured: bool,
    /// Raw mouse motion not yet delivered (sub-unit remainders).
    mouse_rem: (f64, f64),
    /// Last pointer position over the window, in physical pixels.
    cursor: (f64, f64),
    /// Where the last frame's picture was drawn in the window, and the
    /// guest mode it showed (`viewport`): what maps the pointer.
    picture: Option<(gpu::Rect, (u32, u32))>,
    /// ADB codes of keys the Mac currently believes are down.
    pressed: HashSet<u8>,
    ctrl_left: bool,
    /// Wheel movement in pixels (a touchpad's) not yet a whole click.
    wheel_rest: f64,
    alt: bool,
    meter: statusbar::Meter,
    /// `MAC_TIMING`: a per-second breakdown on standard error, or in the
    /// file `MAC_TIMING_LOG` names.
    timing: Option<Timing>,
    /// The video being recorded (F12 > Capture), if any.
    recorder: Option<capture::Recorder>,
    /// Captures the environment asked for (`MAC_RECORD`, `MAC_SCREENSHOT`).
    scripted: Option<capture::Scripted>,
    /// The host's clipboard being typed into the Mac (F7).
    typist: clipboard::Typist,
    /// Keys let go early while the Mac runs above 1x (`fastkeys`).
    fast_keys: fastkeys::FastKeys,
    /// A copy from the Mac's clipboard in progress (F6).
    scrap_poll: clipboard::ScrapPoll,
    /// What `timing` was started for (see `App::update_timing`).
    timing_target: config::TimingTarget,
    /// The Power Macs' instruction rate, moved with the host time to spare.
    pace: Pace,
    /// Why emulation was stopped (processor fault or restart loop).
    stopped: Option<String>,
    /// The notices to show, in order (see `notice`).
    #[cfg(not(test))]
    notices: std::cell::RefCell<Vec<(MessageLevel, String)>>,
    /// The notices given, in order: the tests' stand-in for the message
    /// boxes.
    #[cfg(test)]
    notices: std::cell::RefCell<Vec<String>>,
    /// Holds dialogs back until no repaint waits.
    dialog_gate: mac_ui::DialogGate,
    /// A disc being changed in a running 68k Mac.
    cd_change: Option<CdChange>,
    /// Started on the configuration chooser: the machine waits, idle,
    /// until a configuration is started from the panel.
    choosing: bool,
    /// The loaded configuration, when it differs from the running one
    /// (`profile`) in settings that need a cold reboot: what F12 shows
    /// and Save writes. Cold Reboot (or the footer's Reboot) starts
    /// the Mac with it; until then the running Mac is left alone. The live
    /// part of a change (removable media, the name, the application's own
    /// settings) is taken by the running Mac at once (`App::take`).
    loaded: Option<Profile>,
    /// The quit question is up (drawn in the window).
    quit_prompt: bool,
    /// The guest's own restarts seen so far (`Mac::reset_count`).
    reset_seen: u64,
    /// Tracking of disks that were ejected but whose last writes have not
    /// arrived from the machine yet.
    retiring: [Option<Tracked>; 2],
    /// Captures what the Mac prints to a serial port.
    printer: printing::Printer,
    /// LocalTalk over UDP, when switched on.
    lt: Option<mac_devices::localtalk::UdpBridge>,
    /// The serial ports carried to the host, by SCC channel (0 the printer
    /// port, 1 the modem port), and the link text each was started from.
    serial: [Option<serial_link::HostPort>; 2],
    serial_tried: [String; 2],
    /// The virtual LaserWriter on the Mac's LocalTalk.
    laser: Option<mac_devices::laserwriter::LaserWriter>,
    /// A short message shown in the title bar for a few seconds.
    toast: Option<(String, Instant)>,
    /// The image the Disk Explorer shows.
    explorer_path: Option<PathBuf>,
    /// PostScript jobs saved so far (file sequence numbers).
    ps_jobs: u32,
    /// The PRAM last written to disk.
    pram_saved: [u8; 256],
    /// The guest's clock kept with the host's (`clock::ClockSync`).
    clock: clock::ClockSync,
    next_clock_check: Instant,
    next_pram_check: Instant,
    /// The debug console's entries and what its probe reported already.
    debug_log: debug::Log,
    probe: debug::Probe,
    /// The second screen's window, while a display card is in a PCI slot.
    second: Option<second::SecondScreen>,
    /// The second screen's window was closed: not opened again until the
    /// card goes and comes back.
    second_closed: bool,
    /// The machine frame the second screen last took.
    second_frame: u64,
    /// The F12 window, a window of its own while the panel is open.
    props: Option<props::PropsWindow>,
    /// Host folders being packed on a worker thread for the configuration
    /// in `profile`: the machine is a stand-in without them, which does not
    /// run, until the worker is done (`poll_pack`).
    pack: Option<PendingPack>,
    /// The configuration taken on the chooser, being built on a worker
    /// thread (`app_load`); the machine is still the one before it.
    loading: Option<app_load::Loading>,
    /// Holds the next build back until told: a disk that is asleep.
    #[cfg(test)]
    load_gate: Option<std::sync::mpsc::Receiver<()>>,
}

/// A configuration waiting for its host folders to be packed.
struct PendingPack {
    job: packjob::PackJob,
    /// Start the machine once built (else it waits on the chooser).
    start: bool,
    /// The progress last shown in the title.
    shown: String,
}

impl App {
    fn title(&self) -> String {
        let machine = if self.profile.is_g4() {
            "Power Macintosh G4"
        } else if self.profile.is_g4_pci() {
            "Power Macintosh G4 (PCI Graphics)"
        } else if self.profile.is_g3bw() {
            "Power Macintosh G3 (Blue & White)"
        } else if self.profile.is_g3() {
            "Power Macintosh G3"
        } else if self.profile.is_quadra950() {
            "Macintosh Quadra 950"
        } else if self.profile.is_quadra900() {
            "Macintosh Quadra 900"
        } else if let Some(w) = self.profile.wombat() {
            w.name()
        } else if self.profile.is_quadra() {
            "Macintosh Quadra 700"
        } else if self.profile.is_lc580() {
            "Macintosh LC 580 / Performa 580CD"
        } else if self.profile.is_pm8500() {
            "Power Macintosh 8500/120"
        } else if self.profile.is_pdm() {
            crate::config::model_info(&self.profile.model).map_or("Power Macintosh", |m| m.name)
        } else if self.profile.mac2_board().is_some() {
            crate::config::model_info(&self.profile.model).map_or("Macintosh II", |m| m.name)
        } else {
            match self.profile.model() {
                Model::Se => "Macintosh SE",
                Model::Classic => "Macintosh Classic",
                Model::Mac128K if self.profile.ram_kb <= 128 => "Macintosh 128K",
                Model::Mac128K => "Macintosh 512K",
                Model::MacPlus => "Macintosh Plus",
                Model::SeFdhd => "Macintosh SE FDHD",
            }
        };
        let packing = self.pack.as_ref().map_or(String::new(), |p| {
            format!(
                " [{:.0}%: {}]",
                p.job.status().fraction() * 100.0,
                p.job.status().text()
            )
        });
        if self.choosing {
            let loading = self
                .loading_text()
                .map_or(String::new(), |t| format!(" [{t}]"));
            return format!(
                "{APP_NAME} — {machine} — choose a configuration to start{packing}{loading}"
            );
        }
        let star = if self.dirty { "*" } else { "" };
        let pending = if self.loaded.is_some() {
            " [cold reboot needed for some changes]"
        } else {
            ""
        };
        let cap = if self.meter.stats.off {
            " [shut down: safe to quit]"
        } else if self.captured {
            " [Captured — Middle-Click, Right Ctrl, Ctrl+Alt or Alt-Tab to release]"
        } else {
            " [click to capture the mouse; F12: menu]"
        };
        let rec = if self.recorder.is_some() {
            " [REC]"
        } else {
            ""
        };
        let toast = self
            .toast
            .as_ref()
            .map_or(String::new(), |(t, _)| format!(" — {t}"));
        format!(
            "{APP_NAME} — {machine} — {}{star}{pending}{packing}{rec}{cap}{toast}",
            self.profile.name
        )
    }

    fn update_title(&self) {
        if let Some(w) = &self.window {
            w.set_title(&self.title());
        }
    }

    /// Before any dialog: give the pointer back (a captured mouse cannot
    /// reach a dialog) and stop swallowing the Windows keys.
    fn free_pointer_for_dialog(&self) {
        if let Some(w) = &self.window {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
        }
        #[cfg(windows)]
        winkeys::set_captured(false);
    }

    /// The window a dialog belongs to: the F12 window while it has the
    /// focus (a question asked from it must open over it, not behind it
    /// over the Mac's window), else the Mac's window.
    fn dialog_parent(&self) -> Option<&Window> {
        match &self.props {
            Some(p) if p.window().has_focus() || self.window.is_none() => Some(p.window()),
            _ => self.window.as_deref(),
        }
    }

    /// A message box with an OK button. It opens from the event loop once
    /// no repaint waits (`mac_ui::dialog_gate`: opened here, it could stay
    /// out of sight with the window locked behind it), so what follows the
    /// call runs before the user has read it.
    #[cfg(not(test))]
    fn notice(&self, level: MessageLevel, text: &str) {
        self.notices.borrow_mut().push((level, text.to_string()));
    }

    /// Show the first notice that waits, and wait for the user.
    #[cfg(not(test))]
    fn show_notice(&self) {
        let mut waiting = self.notices.borrow_mut();
        if waiting.is_empty() {
            return;
        }
        let (level, text) = waiting.remove(0);
        drop(waiting);
        self.free_pointer_for_dialog();
        let mut d = MessageDialog::new()
            .set_title(APP_NAME)
            .set_description(&text)
            .set_level(level);
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        d.show();
    }

    /// In the tests nobody is there to press OK, and a message box would
    /// hold the test for ever (the Quadra 900's shut-down test stopped at
    /// "The Mac has shut down" this way): the notice is recorded instead,
    /// for the test to check.
    #[cfg(test)]
    fn notice(&self, _level: MessageLevel, text: &str) {
        self.notices.borrow_mut().push(text.to_string());
    }

    /// A notice was given that the user has not seen.
    fn notice_waiting(&self) -> bool {
        !self.notices.borrow().is_empty()
    }

    /// Ask, and wait for the answer. Like the file dialogs, only from a
    /// command (`App::ui_command`), which the event loop runs when no
    /// repaint waits.
    fn ask(&self, text: &str, buttons: MessageButtons) -> MessageDialogResult {
        self.free_pointer_for_dialog();
        let mut d = MessageDialog::new()
            .set_title(APP_NAME)
            .set_description(text)
            .set_buttons(buttons);
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        d.show()
    }

    /// An open dialog that starts in the folder a file of this `kind`
    /// ("floppy", "hard-disk", "cd", "image") was last chosen from, else as
    /// [`App::pick_file`].
    fn pick_media(
        &self,
        kind: &str,
        title: &str,
        exts: &[&str],
        current: Option<&str>,
    ) -> Option<PathBuf> {
        let dir = config::dialog_dir(kind).unwrap_or_else(|| Self::start_dir(current));
        let path = self.pick_file_in(title, exts, &dir)?;
        config::remember_dialog_dir(kind, &path);
        Some(path)
    }

    /// An open dialog that starts in the folder of `current`, else in
    /// `disks/`.
    fn pick_file(&self, title: &str, exts: &[&str], current: Option<&str>) -> Option<PathBuf> {
        self.pick_file_in(title, exts, &Self::start_dir(current))
    }

    fn start_dir(current: Option<&str>) -> PathBuf {
        menu::dialog_dir(current, &config::repo_root().join("disks"))
    }

    fn pick_file_in(&self, title: &str, exts: &[&str], dir: &Path) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new()
            .set_title(title)
            .set_directory(menu::native_dir(dir));
        if !exts.is_empty() {
            d = d.add_filter("Supported files", exts);
        }
        d = d.add_filter("All files", &["*"]);
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        d.pick_file()
    }

    /// A save dialog; a name typed without an extension gets `ext`.
    fn save_file(&self, title: &str, name: &str, dir: &Path, ext: &str) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new()
            .set_title(title)
            .set_directory(menu::native_dir(dir))
            .set_file_name(name);
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        d.save_file()
            .map(|p| config::with_default_extension(p, ext))
    }

    /// Windows-key presses swallowed by the keyboard hook become Command.
    #[cfg(windows)]
    fn apply_win_keys(&mut self) {
        winkeys::refresh_hook();
        for (_right, down) in winkeys::take_win_events() {
            if !self.captured {
                continue;
            }
            const COMMAND: u8 = 0x37;
            if down && self.pressed.insert(COMMAND) {
                self.mac.key_event(COMMAND, true);
            } else if !down && self.pressed.remove(&COMMAND) {
                self.mac.key_event(COMMAND, false);
            }
        }
    }

    // -- mouse capture --

    fn capture(&mut self) {
        let Some(w) = &self.window else { return };
        w.set_cursor_visible(false);
        if w.set_cursor_grab(CursorGrabMode::Locked).is_err() {
            let _ = w.set_cursor_grab(CursorGrabMode::Confined);
        }
        self.captured = true;
        #[cfg(windows)]
        winkeys::set_captured(true);
        #[cfg(windows)]
        winkeys::install_hook();
        self.mouse_rem = (0.0, 0.0);
        self.mac.mouse_rearm();
        self.update_title();
    }

    fn release(&mut self) {
        if let Some(w) = &self.window {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
        }
        if self.captured {
            // Let go of everything the Mac thinks is held.
            for code in std::mem::take(&mut self.pressed) {
                self.mac.key_event(code, false);
            }
            self.mac.mouse_button(false);
            self.mac.other_button(1, false);
            self.mac.other_button(2, false);
            self.mac.mouse_rearm();
        }
        self.fast_keys.clear();
        self.captured = false;
        #[cfg(windows)]
        winkeys::set_captured(false);
        #[cfg(windows)]
        winkeys::remove_hook();
        self.ctrl_left = false;
        self.alt = false;
        self.update_title();
    }

    // -- disks --

    /// A monitor setting chosen in the guest (Monitors > Options) is the
    /// card's screen size from the Mac's next restart on; keep it in the
    /// profile so that a rebuilt machine starts with it too.
    ///
    /// On the G3 the profile's resolution and depth follow the mode the Mac
    /// OS uses (chosen in the guest; the machine is built without them), so
    /// the Display page shows the live mode. This does not mark the
    /// configuration changed.
    fn follow_guest_screen_choice(&mut self) {
        if let Some((w, h, depth)) = self.mac.g3_mode() {
            let v = &mut self.profile.video;
            if validate::g3_modes(v.no_ddc).contains(&(w, h))
                && (v.width, v.height, v.depth) != (w, h, depth)
            {
                (v.width, v.height, v.depth) = (w, h, depth);
            }
            return;
        }
        let Some((w, h)) = self.mac.card_selected_size() else {
            return;
        };
        if config::card_size(&self.profile.video).is_some()
            && (self.profile.video.width, self.profile.video.height) != (w, h)
        {
            self.profile.video.width = w;
            self.profile.video.height = h;
            self.dirty = true;
            self.toast = Some((
                format!("Screen {w}x{h} from the Mac's next restart"),
                Instant::now() + Duration::from_secs(6),
            ));
            self.update_title();
        }
    }

    /// Write the parameter RAM when a Control Panel changed it.
    fn save_pram_if_changed(&mut self) {
        let pram = *self.mac.pram();
        if pram != self.pram_saved && mac_classic::pram_is_valid(&pram) {
            match config::save_pram(&self.profile.model, &pram) {
                Ok(()) => self.pram_saved = pram,
                Err(e) => eprintln!("cannot save PRAM: {e}"),
            }
        }
    }

    // -- machine lifecycle --

    /// Replace the machine with one built from `new` (a hard cold reboot).
    /// On failure the current machine keeps running.
    fn reconfigure(&mut self, new: Profile) -> bool {
        self.rebuild(new, true)
    }

    /// Build the machine from `new`. With `start` false and the start-up
    /// chooser still showing, the new machine waits for Start like the one
    /// it replaces (a drive attached from the menus before the first start).
    /// Host folders whose images must be packed first are packed on a
    /// worker thread (`start_pack`): the machine is built when it is done.
    fn rebuild(&mut self, new: Profile, start: bool) -> bool {
        self.rebuild_with(new, start, builder::Prepacked::default())
    }

    /// [`App::rebuild`] with the host folders a worker packed.
    fn rebuild_with(&mut self, new: Profile, start: bool, pre: builder::Prepacked) -> bool {
        let wait = !start && self.choosing;
        // This machine, not the one being built for the chooser.
        self.loading = None;
        self.flush_media();
        match builder::begin_build(&new, pre) {
            Ok(builder::Begun::Built(mac, media, warnings)) => {
                // A pack under way for another configuration stops.
                self.pack = None;
                self.install(mac, media, new, wait);
                if !warnings.is_empty() {
                    self.notice(MessageLevel::Warning, &warnings.join("\n\n"));
                }
                true
            }
            Ok(builder::Begun::Packing { mac, media, todo }) => {
                self.install(mac, media, new, wait);
                self.start_pack(todo, !wait);
                true
            }
            Err(e) => {
                self.notice(MessageLevel::Error, &e);
                false
            }
        }
    }

    /// Make `mac` the machine, built from `new`.
    fn install(&mut self, mac: Mac, media: Media, new: Profile, wait: bool) {
        self.release();
        self.mac = mac;
        self.clock = clock::ClockSync::default();
        self.probe.reset();
        self.media = media;
        self.cd_seen = [false; 7];
        if wait {
            self.stopped = Some(CHOOSE_TEXT.to_string());
        } else {
            self.stopped = None;
            self.end_choosing();
        }
        self.loaded = None;
        self.reset_seen = self.mac.reset_count();
        self.meter = statusbar::Meter::new(0);
        self.profile = new.clone();
        self.setup_io();
        self.speed = new.speed;
        self.fast_boot = new.fast_boot;
        self.rush = pacing::FloppyRush::default();
        self.fast_keys.clear();
        self.chime_frames = if new.skip_chime { 0 } else { CHIME_FRAMES };
        self.scale = Scale::from_name(&new.scale);
        self.window_mode = WindowMode::from_name(&new.window_mode);
        // The window opens at the desktop's last mode (while the
        // Mac starts, the screen is in Open Firmware's).
        self.desktop_size = config::load_desktop_size(&new.model);
        self.desktop_seen = None;
        self.profile = new;
        self.next_frame = Instant::now();
        // On the chooser the window keeps its size and mode until
        // Start: loading a configuration only shows it.
        if !wait {
            self.apply_window_mode();
        }
        self.refresh_menus();
        self.update_title();
        self.update_timing();
    }

    /// Pack `todo` (host folders of `profile`) on a worker thread; the
    /// machine, a stand-in until then, does not run. A pack under way is
    /// stopped first. `start`: start the machine once it is built.
    fn start_pack(&mut self, todo: Vec<builder::FolderSpec>, start: bool) {
        let after = self.pack.take().map(|p| p.job);
        let job = packjob::PackJob::start(todo, after);
        self.stopped = Some(PACK_TEXT.to_string());
        self.meter.stats.paused = true;
        self.pack = Some(PendingPack {
            job,
            start,
            shown: String::new(),
        });
        self.update_title();
    }

    /// The pack under way: its progress in the title and the window, and
    /// when it is done, the machine built with its folders (and started,
    /// unless it waits on the chooser).
    fn poll_pack(&mut self) {
        // The configuration it is for is about to be replaced (or to stay,
        // when the new one cannot be built).
        if self.loading.is_some() {
            return;
        }
        let Some(p) = &mut self.pack else {
            return;
        };
        let Some(result) = p.job.poll() else {
            let s = p.job.status();
            let text = format!("{:.0} {}", s.fraction() * 100.0, s.text());
            if text != p.shown {
                p.shown = text;
                self.update_title();
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            return;
        };
        let start = p.start;
        self.pack = None;
        match result {
            Ok(pre) => {
                // Edits made meanwhile that wait for a cold reboot still do.
                let loaded = self.loaded.take();
                let profile = self.profile.clone();
                if self.rebuild_with(profile, start, pre) {
                    self.loaded = loaded.filter(|l| *l != self.profile);
                } else {
                    self.loaded = loaded;
                    self.stopped = Some(
                        "The machine could not be built with its host folders; change the configuration and start it again."
                            .into(),
                    );
                }
            }
            Err(e) => {
                self.stopped = Some(e.clone());
                self.notice(MessageLevel::Error, &e);
            }
        }
        self.update_title();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Start, stop or move the timing log when the profile's `[advanced]`
    /// setting changed it (the environment's `MAC_TIMING_LOG` and
    /// `MAC_TIMING` win over the profile, so then nothing moves).
    fn update_timing(&mut self) {
        let target = config::timing_target_env(&self.profile.advanced);
        if target != self.timing_target {
            self.timing = Timing::start(&target);
            self.timing_target = target;
        }
    }

    /// Leave the start-up chooser: the panel closes and the machine runs.
    fn end_choosing(&mut self) {
        if std::mem::take(&mut self.choosing) {
            if let Some(ui) = &mut self.ui {
                ui.panel.open = false;
            }
            self.update_title();
        }
    }

    // -- file transfer --

    /// Mount a host folder as a disk at `id`: it is packed now and at each
    /// start of the machine, and what the Mac changes on it comes back into
    /// the folder on eject, restart and quit.
    fn mount_host_folder(&mut self, id: u8) {
        let mut d = rfd::FileDialog::new()
            .set_title(format!("Mount a Host Folder at ID {id}"))
            .set_directory(menu::native_dir(&config::repo_root()));
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        let Some(folder) = d.pick_folder() else {
            return;
        };
        self.mount_host_folder_path(id, &folder, true);
    }

    /// The Advanced page's Browse: choose the timing log's file for the
    /// panel's draft (taken with Apply).
    fn pick_timing_log(&mut self) {
        let mut d = rfd::FileDialog::new()
            .set_title("Timing Log File")
            .set_directory(menu::native_dir(&config::repo_root()))
            .set_file_name(config::DEFAULT_TIMING_LOG)
            .add_filter("Log", &["log", "txt"]);
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        let Some(path) = d.save_file() else {
            return;
        };
        if let Some(draft) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) {
            draft.advanced.timing_log = true;
            draft.advanced.timing_log_path = config::store_path(&path);
        }
    }

    /// The panel's Apply (and, on the chooser, Start with `start`): take the
    /// draft as the configuration.
    ///
    /// Before the first start the machine is rebuilt and, without `start`,
    /// keeps waiting. With the Mac running the draft becomes the loaded
    /// configuration ([`App::take`]): its live part is taken at once, the
    /// rest waits for Cold Reboot. Nothing is asked.
    fn apply_draft(&mut self, start: bool) {
        let draft = self.ui.as_ref().and_then(|u| u.panel.draft.clone());
        let Some(d) = draft.filter(|d| !validate::blocked(d)) else {
            return;
        };
        if self.choosing {
            if self.take_on_chooser(d, start) {
                return;
            }
            if start && self.pack.is_some() {
                // The machine starts when its host folders are packed.
                if let Some(p) = &mut self.pack {
                    p.start = true;
                }
                self.end_choosing();
                self.apply_window_mode();
            } else if start {
                self.stopped = None;
                self.end_choosing();
                self.next_frame = Instant::now();
                // The configuration's scale and window mode, held back while
                // it was only shown.
                self.apply_window_mode();
            }
            self.update_title();
            self.adopt_shown();
            return;
        }
        self.take(d);
        self.adopt_shown();
        // The draft shows what was taken (a refused floppy keeps the old
        // setting).
        if self.shown_path.is_some() {
            // A shown configuration not taken stays shown.
            return;
        }
        let now = self.loaded.as_ref().unwrap_or(&self.profile).clone();
        if let Some(ui) = &mut self.ui {
            if ui.panel.open {
                ui.panel.draft = Some(now);
            }
        }
    }

    /// A disc at SCSI `id` can be changed while this Mac runs: the Power
    /// Macs' ATAPI drive, or a 68k Mac's drive that the Mac's own CD-ROM
    /// driver watches.
    fn cd_live(&self, id: u8) -> bool {
        matches!(self.mac, Mac::G3(_) | Mac::G4(_))
            || (self.stopped.is_none() && self.mac.cd_hot(id))
    }

    /// The panel's "Share a host folder" box: pick the folder; it keeps the
    /// ID it has, or takes the one the model gives it (the second hard disk
    /// slot on the Power Macs).
    fn share_folder(&mut self) {
        let p = self.shown_mac();
        let current = p.shared_folder().map(|(id, f)| (id, f.clone()));
        let Some(id) = current
            .as_ref()
            .map(|c| c.0)
            .or_else(|| p.shared_folder_slot())
        else {
            self.notice(
                MessageLevel::Error,
                "All seven SCSI IDs are in use. Eject a disk or a CD-ROM to share a folder.",
            );
            return;
        };
        let start = current
            .map(|c| config::repo_root().join(c.1))
            .filter(|f| f.is_dir())
            .unwrap_or_else(config::repo_root);
        let mut d = rfd::FileDialog::new()
            .set_title("Share a Host Folder with the Mac")
            .set_directory(menu::native_dir(&start));
        if let Some(w) = self.dialog_parent() {
            d = d.set_parent(w);
        }
        if let Some(folder) = d.pick_folder() {
            self.mount_host_folder_path(id, &folder, true);
        }
    }

    fn unshare_folder(&mut self) {
        let p = self.shown_mac();
        if let Some(id) = p.shared_folder().map(|s| s.0) {
            self.change_shown(|p| p.set_scsi_disk(id, None));
        }
    }

    /// After a command: the drives it changed (a disk inserted, ejected,
    /// mounted or shared from the panel's own buttons or the menus) show in
    /// the panel's draft too, so a later Apply does not undo them. Other
    /// edits in the draft stay.
    fn sync_draft_drives(&mut self, before: &Profile) {
        let now = self.loaded.as_ref().unwrap_or(&self.profile).clone();
        self.follow_drives(before, &now);
    }

    /// The drives that differ between `before` and `now`, into the draft.
    fn follow_drives(&mut self, before: &Profile, now: &Profile) {
        let Some(d) = self.ui.as_mut().and_then(|u| u.panel.draft.as_mut()) else {
            return;
        };
        macro_rules! follow {
            ($($f:ident),*) => {$(
                if before.$f != now.$f {
                    d.$f.clone_from(&now.$f);
                }
            )*};
        }
        follow!(
            floppy1,
            floppy2,
            scsi_hd,
            scsi_hd2,
            ata_hd,
            scsi_extra,
            scsi_cd,
            host_folders
        );
    }

    /// `shown`: chosen in the F12 window, so for the Mac shown there
    /// ([`App::change_shown`]); a folder dropped on the picture is for this
    /// one.
    fn mount_host_folder_path(&mut self, id: u8, folder: &Path, shown: bool) {
        let p = if shown {
            self.shown_mac()
        } else {
            &self.profile
        };
        if (p.is_g3() || p.is_g4()) && id > 1 {
            self.notice(
                MessageLevel::Error,
                "This Power Mac takes hard disks at IDs 0 and 1 only.",
            );
            return;
        }
        let name = mac_core::hostpack::mac_name(
            folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
                .as_bytes(),
            27,
        )
        .replace([' ', '/'], "_");
        let image = config::repo_root()
            .join("disks")
            .join("hostfolders")
            .join(format!("{name}_ID{id}.hda"));
        let image = config::store_path(&image);
        let folder = config::store_path(folder);
        let edit = |p: &mut Profile| {
            p.set_scsi_disk(id, Some(image));
            p.host_folders.insert(id.to_string(), folder);
        };
        if shown {
            self.change_shown(edit);
        } else {
            self.change(edit);
        }
    }

    /// A file or folder dropped on the window: a folder becomes a host
    /// folder disk, a CD image (.iso, .toast, .cdr) goes in a CD drive, a
    /// floppy-sized image in floppy drive 1, anything else on a free SCSI
    /// ID.
    fn dropped(&mut self, path: &Path) {
        // An archive (StuffIt or BinHex, also in MacBinary) is expanded
        // into a disk image first, as Insert... does, and the image is
        // then placed like any image dropped.
        if !path.is_dir() {
            if let Some((name, data)) = archive_file(path) {
                if let Some(made) = self.expand_archive(&name, &data) {
                    self.place_dropped(&made);
                }
                return;
            }
        }
        self.place_dropped(path);
    }

    /// A dropped image or folder, where [`drop_target`] puts it.
    fn place_dropped(&mut self, path: &Path) {
        let len = std::fs::metadata(path).map_or(0, |m| m.len());
        match drop_target(&self.profile, path, path.is_dir(), len) {
            DropTarget::Folder(id) => self.mount_host_folder_path(id, path, false),
            DropTarget::Cd(id) => {
                let stored = config::store_path(path);
                if !self.g3_change_cd(id, Some(stored.clone()))
                    && !self.m68k_change_cd(id, Some(stored.clone()))
                {
                    self.change(|p| p.set_scsi_cd(id, Some(stored)));
                }
            }
            DropTarget::Floppy if self.choosing => self.insert_shown(0, path),
            DropTarget::Floppy => self.insert_floppy_path(0, path),
            DropTarget::Disk(id) => {
                let stored = config::store_path(path);
                self.change(|p| p.set_scsi_disk(id, Some(stored)));
            }
            DropTarget::NoRoom => self.show_toast("No free drive for that".into()),
        }
    }

    /// Hand what the machine reports going wrong to the debug console.
    fn poll_debug(&mut self) {
        let mut sources = self.mac.debug_sources();
        sources.audio = self.audio.as_ref().map(audio::AudioOut::stats);
        let frame = self.mac.frames();
        self.probe.poll(&sources, frame, &mut self.debug_log);
    }

    /// Show or hide the debug drawer.
    pub(crate) fn toggle_debug(&mut self) {
        if let Some(ui) = self.ui.as_mut() {
            ui.debug.toggle();
        }
        if let Some(w) = self.window.as_ref() {
            w.request_redraw();
        }
    }

    /// Whether the Mac runs flat out because its floppy is being read or
    /// written (`fast_floppy`, at 1x).
    fn floppy_rush(&self) -> bool {
        self.speed == 1
            && self.profile.fast_floppy
            && self.profile.has_fast_floppy()
            && self.rush.busy(self.mac.frames())
    }

    /// Run `n` frames, timing them for the load figure, and stop emulation
    /// when the processor faults or the Mac restarts itself in a loop.
    fn run_frames(&mut self, n: u32) {
        let t = Instant::now();
        for _ in 0..n {
            let mac = &mut self.mac;
            self.typist
                .tick(&mut |code, down| mac.key_event(code, down));
            self.fast_keys
                .tick(&mut |code, down| mac.key_event(code, down));
            self.mac.step_frame();
            self.rush.update(self.mac.fd_io(), self.mac.frames());
            self.poll_scrap();
            self.pump_io();
        }
        self.meter.add_busy(t.elapsed());
        if let Some(tm) = &mut self.timing {
            tm.emu(t.elapsed(), n);
            tm.jit = self.mac.jit_stats();
            tm.counts = self.mac.jit_counts();
            tm.mips = self.mac.mips().map_or(0, |(m, _)| m);
        }
        self.poll_debug();
        if self.stopped.is_none() && self.mac.powered_off() {
            // Everything the Mac wrote goes to the files now, so quitting
            // (or leaving the window open) loses nothing.
            self.flush_media();
            let msg = "The Mac has shut down, and its disks and settings are saved: it is safe \
                       to quit.\n\nTo start it again, press F12 and click Reboot at the foot of the window."
                .to_string();
            self.release();
            self.stopped = Some(msg.clone());
            self.meter.stats.paused = true;
            self.meter.stats.off = true;
            self.update_title();
            self.notice(MessageLevel::Info, &msg);
            return;
        }
        let why = if let Some(f) = self.mac.fault() {
            Some(format!("Emulation stopped: {f}."))
        } else if self.mac.restarts() >= RESTART_LOOP && !self.mac.finder_running() {
            Some(
                "Emulation stopped: the Mac keeps restarting before the Finder starts. \
                 This usually means the disk in SCSI ID 0 is not a usable startup disk (for \
                 example an uninitialized one) and no startup floppy is inserted.\n\n\
                 Insert a startup floppy or change the disk, then press F12 and click Reboot at \
                 the foot of the window."
                    .to_string(),
            )
        } else {
            None
        };
        if let Some(msg) = why {
            self.release();
            self.stopped = Some(msg.clone());
            self.meter.stats.paused = true;
            self.notice(MessageLevel::Error, &msg);
        }
    }
}

/// The status shown while the app waits on the configuration chooser.
const CHOOSE_TEXT: &str =
    "Choose a configuration in the Hardware Properties panel and press Start.";

/// The status while host folders are packed before the machine starts.
const PACK_TEXT: &str = "Packing the host folder; the Mac starts when it is ready.";

/// Pick the profile to start with: `--profile`, `--no-profile`, or the
/// last-used one; then apply the command-line overrides.
fn startup(cli: &Cli) -> (Option<PathBuf>, Profile) {
    let (path, mut profile) = if cli.no_profile {
        (None, Profile::default())
    } else if let Some(name) = &cli.profile {
        config::seed_defaults();
        let Some(path) = config::find_profile(name) else {
            eprintln!(
                "no such profile {name:?}; profiles are in {}",
                config::configs_dir().display()
            );
            std::process::exit(2);
        };
        match config::load(&path) {
            Ok(p) => (Some(path), p),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(2);
            }
        }
    } else {
        config::startup_profile()
    };
    cli.apply(&mut profile);
    if !cli.no_profile {
        if let (Some(p), false) = (&path, cli.any_override()) {
            config::set_last_used(p);
        }
    }
    (path, profile)
}

impl App {
    /// The application around a built machine (`audio` is the host's sound
    /// output; tests pass `None`).
    fn new(
        mac: Mac,
        media: Media,
        profile: Profile,
        profile_path: Option<PathBuf>,
        choosing: bool,
        renderer_pref: String,
        audio: Option<audio::AudioOut>,
    ) -> App {
        let presets = config::list_profiles();
        let rom_check = config::rom_status(&profile);
        let timing_target = config::timing_target_env(&profile.advanced);
        App {
            mac,
            media,
            scale: Scale::from_name(&profile.scale),
            window_mode: WindowMode::from_name(&profile.window_mode),
            last_screen: (0, 0),
            last_fullscreen: match WindowMode::from_name(&profile.window_mode) {
                WindowMode::Windowed => WindowMode::Borderless,
                m => m,
            },
            speed: profile.speed,
            fast_boot: profile.fast_boot,
            chime_frames: if profile.skip_chime { 0 } else { CHIME_FRAMES },
            rush: pacing::FloppyRush::default(),
            profile,
            profile_path,
            shown_path: None,
            cd_seen: [false; 7],
            dirty: false,
            window: None,
            surface: None,
            gpu: None,
            renderer_pref,
            ui: None,
            preset_files: presets.iter().map(|(p, _)| p.clone()).collect(),
            preset_names: presets
                .iter()
                .map(|(path, p)| panel::PresetRow::of(path, p))
                .collect(),
            ui_pending: Vec::new(),
            drops: Vec::new(),
            rom_rows: Vec::new(),
            rom_check,
            next_frame: Instant::now(),
            warmup: 0,
            desktop_size: None,
            desktop_seen: None,
            warmup_until: Instant::now(),
            audio,
            pcm: Vec::new(),
            captured: false,
            mouse_rem: (0.0, 0.0),
            cursor: (0.0, 0.0),
            picture: None,
            pressed: HashSet::new(),
            typist: clipboard::Typist::default(),
            fast_keys: fastkeys::FastKeys::default(),
            scrap_poll: clipboard::ScrapPoll::default(),
            ctrl_left: false,
            wheel_rest: 0.0,
            alt: false,
            meter: statusbar::Meter::new(0),
            timing: Timing::start(&timing_target),
            recorder: None,
            scripted: capture::Scripted::from_env(),
            timing_target,
            pace: Pace::new(
                std::env::var("MAC_MIPS")
                    .ok()
                    .and_then(|v| v.trim().parse().ok()),
            ),
            stopped: choosing.then(|| CHOOSE_TEXT.to_string()),
            notices: Default::default(),
            dialog_gate: Default::default(),
            cd_change: None,
            choosing,
            loaded: None,
            quit_prompt: false,
            reset_seen: 0,
            retiring: [None, None],
            printer: printing::Printer::new(config::prints_dir()),
            lt: None,
            serial: [None, None],
            serial_tried: [String::new(), String::new()],
            laser: None,
            toast: None,
            explorer_path: None,
            ps_jobs: 0,
            pram_saved: [0; 256],
            clock: clock::ClockSync::default(),
            next_clock_check: Instant::now() + CLOCK_CHECK,
            next_pram_check: Instant::now() + PRAM_CHECK,
            debug_log: debug::Log::default(),
            probe: debug::Probe::default(),
            second: None,
            second_closed: false,
            second_frame: 0,
            props: None,
            pack: None,
            loading: None,
            #[cfg(test)]
            load_gate: None,
        }
    }
}

fn main() {
    let cli = parse_args();
    let renderer_pref = cli
        .renderer
        .clone()
        .or_else(|| std::env::var("MAC_RENDERER").ok())
        .unwrap_or_else(|| "auto".into());
    let (mut profile_path, mut profile) = startup(&cli);
    let choosing = cli.chooser();
    if choosing && !profile.rom_path().is_file() {
        // Only something to show while choosing: any saved configuration
        // whose ROM is there will do, rather than asking for a ROM now.
        if let Some((path, p)) = config::list_profiles()
            .into_iter()
            .find(|(_, p)| p.rom_path().is_file())
        {
            profile_path = Some(path);
            profile = p;
        }
    }
    for line in config::rom_scan_text().lines() {
        eprintln!("ROM scan: {line}");
    }

    // A missing ROM is the one thing the app cannot start without: ask for it.
    while !profile.rom_path().is_file() {
        let answer = MessageDialog::new()
            .set_title(APP_NAME)
            .set_description(format!(
                "ROM image not found:\n{}\n\nChoose a {} ROM file.",
                profile.rom_path().display(),
                if profile.is_g4() {
                    "Power Macintosh G4 Sawtooth (CRC32 EF98482C)"
                } else if profile.is_g3bw() {
                    // (The Power Mac G4 (PCI Graphics) runs on it too.)
                    "Power Macintosh G3 Blue & White boot (1.1f4, CRC32 35C1363F)"
                } else if profile.is_g3() {
                    "Power Macintosh G3 (79D68D63)"
                } else if profile.is_pm8500() {
                    "Power Macintosh 7500/8500/9500 (96CD923D or 9630C68B)"
                } else if profile.is_pdm() {
                    "Power Macintosh 6100/7100/8100 (9FEB69B3)"
                } else if profile.is_quadra950() {
                    "Macintosh Quadra 950 (3DC27823)"
                } else if profile.wombat().is_some() {
                    "Macintosh Quadra 610/650/800 or Centris (F1ACAD13)"
                } else if profile.is_quadra() {
                    "Macintosh Quadra 700/900 (420DBFF3)"
                } else if profile.is_lc580() {
                    "Macintosh LC 580 / Quadra 630 family (06684214)"
                } else if profile.is_iici() {
                    "Macintosh IIci (368CADFE)"
                } else if profile.model == "iisi" {
                    "Macintosh IIsi (36B7FB6C)"
                } else if profile.model == "classicii" {
                    "Macintosh Classic II (3193670E)"
                } else if profile.model == "lcii" {
                    "Macintosh LC II (35C28F5F)"
                } else if profile.model == "lciii" {
                    "Macintosh LC III (ECBBC41C)"
                } else if profile.mac2_board().is_some() {
                    "Macintosh SE/30, IIx or IIcx (97221136)"
                } else {
                    match profile.model() {
                        Model::Se => "Macintosh SE (B2E362A8)",
                        Model::Classic => "Macintosh Classic (A49F9914)",
                        Model::Mac128K => "Macintosh 128K/512K (28BA61CE)",
                        Model::MacPlus => "Macintosh Plus (4D1F8172)",
                        Model::SeFdhd => "Macintosh SE FDHD (B306E171)",
                    }
                }
            ))
            .set_buttons(MessageButtons::OkCancel)
            .show();
        if answer != MessageDialogResult::Ok {
            std::process::exit(1);
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Select ROM Image")
            .add_filter("ROM images", &["rom", "bin"])
            .pick_file()
        {
            profile.rom = Some(config::store_path(&p));
        }
    }

    // Host folders whose images must be packed are packed on a worker once
    // the window is up: the machine is a stand-in until then.
    let built = match builder::begin_build(&profile, builder::Prepacked::default()) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{e}");
            MessageDialog::new()
                .set_title(APP_NAME)
                .set_description(&e)
                .set_level(MessageLevel::Error)
                .show();
            // On the chooser the configuration is only shown: another saved
            // one that can be built will do, so the app still opens and the
            // broken one can be fixed or another picked.
            let fallback = choosing
                .then(|| {
                    config::list_profiles()
                        .into_iter()
                        .filter(|(path, _)| Some(path) != profile_path.as_ref())
                        .find_map(|(path, p)| {
                            builder::begin_build(&p, builder::Prepacked::default())
                                .ok()
                                .map(|b| (path, p, b))
                        })
                })
                .flatten();
            let Some((path, p, b)) = fallback else {
                std::process::exit(1);
            };
            eprintln!("showing {} instead", path.display());
            profile_path = Some(path);
            profile = p;
            b
        }
    };
    let (mac, media, warnings, todo) = match built {
        builder::Begun::Built(mac, media, warnings) => (mac, media, warnings, None),
        builder::Begun::Packing { mac, media, todo } => (mac, media, Vec::new(), Some(todo)),
    };
    for w in &warnings {
        eprintln!("warning: {w}");
    }

    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .expect("event loop");
    let mut app = App::new(
        mac,
        media,
        profile,
        profile_path,
        choosing,
        renderer_pref,
        audio::AudioOut::start(),
    );
    app.setup_io();
    if let Some(todo) = todo {
        app.start_pack(todo, !choosing);
    }
    event_loop.run_app(&mut app).expect("run");
}
