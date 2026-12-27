//! The Anubus Disk Manager's window.
//!
//! ```text
//! cargo run --release -p mac-disk-manager [-- LEFT [RIGHT]]
//! ```
//!
//! LEFT and RIGHT are disk images or folders to open in the two panes. Files
//! and folders dropped from the host's file manager go to the pane under the
//! pointer (the active pane when the pointer's place isn't known): onto a
//! disk image they are copied in; on an empty or folder pane an image or
//! folder is opened. Closing the window asks about unsaved changes.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mac_disk_manager::{browser, marktool, romtool, view, Cmd, Host, Manager};
use mac_ui::EguiWindow;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// The application's icon, 128x128 RGBA (made from `icon/anubus_dm.png`).
const ICON: &[u8] = include_bytes!("../../../icon/anubus_dm_128.rgba");

/// The native file dialogs, over the window, starting where the last one
/// ended (the current directory at first).
struct Dialogs<'a> {
    window: &'a Window,
    last_dir: &'a mut PathBuf,
}

impl Dialogs<'_> {
    /// Remember the folder of what was picked.
    fn seen(&mut self, picked: Option<PathBuf>, is_dir: bool) -> Option<PathBuf> {
        if let Some(p) = &picked {
            let dir = if is_dir {
                Some(p.as_path())
            } else {
                p.parent()
            };
            if let Some(d) = dir {
                *self.last_dir = d.to_path_buf();
            }
        }
        picked
    }
}

impl Host for Dialogs<'_> {
    fn pick_image(&mut self) -> Option<PathBuf> {
        let picked = rfd::FileDialog::new()
            .set_title("Open a Disk Image")
            .set_directory(&*self.last_dir)
            .add_filter("Disk images", &browser::IMAGE_EXTENSIONS)
            .add_filter(
                "Wrapped disk images (Disk Copy 6 and others)",
                &["bin", "hqx"],
            )
            .add_filter("All files", &["*"])
            .set_parent(self.window)
            .pick_file();
        self.seen(picked, false)
    }

    fn pick_driver(&mut self) -> Option<PathBuf> {
        let picked = rfd::FileDialog::new()
            .set_title("Choose a Driver, or a Disk Image That Has One")
            .set_directory(&*self.last_dir)
            .add_filter(
                "Drivers and disk images",
                &["bin", "drvr", "hda", "img", "hfv", "dsk"],
            )
            .add_filter("All files", &["*"])
            .set_parent(self.window)
            .pick_file();
        self.seen(picked, false)
    }

    fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
        let picked = rfd::FileDialog::new()
            .set_title(title)
            .set_directory(&*self.last_dir)
            .set_parent(self.window)
            .pick_folder();
        self.seen(picked, true)
    }

    fn save_file(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        let picked = rfd::FileDialog::new()
            .set_title("Save the Archive")
            .set_directory(dir.unwrap_or(self.last_dir))
            .set_file_name(name)
            .set_parent(self.window)
            .save_file();
        self.seen(picked, false)
    }

    fn pick_update(&mut self) -> Option<PathBuf> {
        let picked = rfd::FileDialog::new()
            .set_title("Choose an Open Firmware Updater")
            .set_directory(&*self.last_dir)
            .add_filter(
                "Updaters and firmware",
                &["smi", "bin", "hqx", "sit", "img", "dmg"],
            )
            .add_filter("All files", &["*"])
            .set_parent(self.window)
            .pick_file();
        self.seen(picked, false)
    }

    fn save_rom(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        let picked = rfd::FileDialog::new()
            .set_title("Save the Boot ROM")
            .set_directory(dir.unwrap_or(self.last_dir))
            .set_file_name(name)
            .add_filter("ROM images", &["rom"])
            .set_parent(self.window)
            .save_file();
        self.seen(picked, false)
    }

    fn save_image(&mut self, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
        let picked = rfd::FileDialog::new()
            .set_title("Save the Disk Image")
            .set_directory(dir.unwrap_or(self.last_dir))
            .set_file_name(name)
            .set_parent(self.window)
            .save_file();
        self.seen(picked, false)
    }
}

struct App {
    mgr: Manager,
    win: Option<EguiWindow>,
    /// Paths from the command line, for the panes.
    start: Vec<PathBuf>,
    /// Where the pointer was across the window (for drops), if known.
    cursor_x: Option<f64>,
    dropped: Vec<PathBuf>,
    /// Commands to run: some open a dialog, which waits until no repaint
    /// does (`mac_ui::dialog_gate`).
    pending: Vec<Cmd>,
    dialog_gate: mac_ui::DialogGate,
    title: String,
    /// Where the file dialogs open.
    last_dir: PathBuf,
}

impl App {
    fn run(&mut self, cmds: Vec<Cmd>, event_loop: &ActiveEventLoop) {
        let Some(win) = &self.win else {
            return;
        };
        let any = !cmds.is_empty();
        for c in cmds {
            self.mgr.run(
                c,
                &mut Dialogs {
                    window: win.window(),
                    last_dir: &mut self.last_dir,
                },
            );
        }
        if self.mgr.quit {
            event_loop.exit();
            return;
        }
        let title = self.mgr.title();
        if title != self.title {
            win.window().set_title(&title);
            self.title = title;
        }
        if any {
            win.window().request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.win.is_some() {
            return;
        }
        match EguiWindow::open(
            event_loop,
            mac_ui::Options {
                title: "Anubus Disk Manager",
                icon: ICON,
                size: (1200.0, 760.0),
                min_size: (720.0, 420.0),
                background: 0x001B_1B1B,
                refresh: Duration::from_secs(2),
            },
        ) {
            Ok(w) => self.win = Some(w),
            Err(e) => {
                eprintln!("mac-disk-manager: no window: {e}");
                event_loop.exit();
                return;
            }
        }
        let cmds = std::mem::take(&mut self.start)
            .into_iter()
            .take(2)
            .enumerate()
            .map(|(i, p)| Cmd::OpenPath(i, p))
            .collect();
        self.pending = cmds;
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(win) = &mut self.win else {
            return;
        };
        match &event {
            WindowEvent::CloseRequested => {
                self.pending.push(Cmd::Quit);
                return;
            }
            WindowEvent::DroppedFile(p) => self.dropped.push(p.clone()),
            WindowEvent::CursorMoved { position, .. } => self.cursor_x = Some(position.x),
            WindowEvent::CursorLeft { .. } => self.cursor_x = None,
            WindowEvent::RedrawRequested => {
                let mgr = &mut self.mgr;
                let cmds = win.draw(|ui, out| {
                    view::keys(ui.ctx(), mgr, out);
                    view::show(ui, mgr, out);
                });
                self.pending.extend(cmds);
                self.dialog_gate.painted();
                return;
            }
            _ => {}
        }
        win.on_event(&event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if !self.dropped.is_empty() {
            let width = self
                .win
                .as_ref()
                .map_or(1.0, |w| f64::from(w.window().inner_size().width));
            let pane = self
                .cursor_x
                .map_or(self.mgr.active, |x| view::pane_at(x, width));
            let paths = std::mem::take(&mut self.dropped);
            self.pending.push(Cmd::Drop(pane, paths));
        }
        if !self.pending.is_empty() {
            if !self.dialog_gate.ready(Instant::now()) {
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
            }
            let cmds = std::mem::take(&mut self.pending);
            self.run(cmds, event_loop);
        }
        if let Some(w) = &self.win {
            w.tick();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + Duration::from_millis(250),
        ));
    }
}

/// Run the command the first argument names, if it names one: its report.
fn command() -> Option<Result<String, String>> {
    let mut args = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned());
    let name = args.next()?;
    let args: Vec<String> = args.collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        let usage = match name.as_str() {
            "extract-rom" => romtool::USAGE,
            "mark-driver" => marktool::USAGE,
            _ => return None,
        };
        return Some(Ok(format!("{usage}\n")));
    }
    match name.as_str() {
        "extract-rom" => Some(romtool::parse(&args).and_then(|r| romtool::run(&r))),
        "mark-driver" => Some(marktool::parse(&args).and_then(|r| marktool::run(&r))),
        _ => None,
    }
}

fn main() {
    if let Some(result) = command() {
        match result {
            Ok(report) => print!("{report}"),
            Err(e) => {
                eprintln!("mac-disk-manager: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let start: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if start.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Anubus Disk Manager
usage: mac-disk-manager [LEFT [RIGHT]]  (disk images or folders to open)
       {}
       {}",
            romtool::USAGE.trim_start_matches("usage: "),
            marktool::USAGE.trim_start_matches("usage: ")
        );
        return;
    }
    // (An option is not a file to open: say so, not in a dialog later.)
    if let Some(a) = start
        .iter()
        .find(|a| a.to_string_lossy().starts_with('-') && !a.exists())
    {
        eprintln!(
            "mac-disk-manager: unknown option {} (--help lists them)",
            a.display()
        );
        std::process::exit(2);
    }
    let event_loop = match EventLoop::new() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("mac-disk-manager: {e}");
            std::process::exit(1);
        }
    };
    let mut app = App {
        mgr: Manager::default(),
        win: None,
        start,
        cursor_x: None,
        dropped: Vec::new(),
        pending: Vec::new(),
        dialog_gate: Default::default(),
        title: String::new(),
        last_dir: std::env::current_dir().unwrap_or_default(),
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("mac-disk-manager: {e}");
        std::process::exit(1);
    }
}
