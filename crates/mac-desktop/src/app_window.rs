//! The window's chrome: menus, presets, the window mode and scale, the
//! status bar's height and counters.

use super::*;

impl App {
    /// The egui menus follow the profile on every frame; just redraw.
    pub(crate) fn refresh_menus(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    pub(crate) fn set_presets(&mut self, profiles: &[(PathBuf, Profile)]) {
        self.preset_files = profiles.iter().map(|(p, _)| p.clone()).collect();
        self.preset_names = profiles
            .iter()
            .map(|(path, p)| panel::PresetRow::of(path, p))
            .collect();
    }

    /// The F12 window and the status strip are hidden: a fullscreen mode with
    /// the mouse captured shows the Mac's screen alone (so a guest screen of
    /// the monitor's own size is shown pixel for pixel). Releasing the mouse
    /// brings them back.
    pub(crate) fn chrome_hidden(&self) -> bool {
        self.window_mode != WindowMode::Windowed && self.captured
    }

    /// Put the window into the chosen mode: windowed, a borderless window
    /// over the whole monitor, or exclusive fullscreen in the monitor's
    /// native video mode (borderless when the system offers no such mode).
    pub(crate) fn apply_window_mode(&self) {
        let Some(w) = &self.window else { return };
        let fullscreen = match self.window_mode {
            WindowMode::Windowed => None,
            WindowMode::Borderless => Some(Fullscreen::Borderless(w.current_monitor())),
            WindowMode::Exclusive => Some(
                w.current_monitor()
                    .and_then(|m| {
                        let native = m.size();
                        let modes: Vec<_> = m.video_modes().collect();
                        let pick = best_video_mode(
                            &modes
                                .iter()
                                .map(|v| {
                                    (
                                        v.size().width,
                                        v.size().height,
                                        v.refresh_rate_millihertz(),
                                        v.bit_depth(),
                                    )
                                })
                                .collect::<Vec<_>>(),
                            (native.width, native.height),
                        )?;
                        modes.into_iter().nth(pick)
                    })
                    .map_or(Fullscreen::Borderless(None), Fullscreen::Exclusive),
            ),
        };
        let was = w.fullscreen().is_some();
        w.set_fullscreen(fullscreen);
        if self.window_mode == WindowMode::Windowed && (was || w.fullscreen().is_none()) {
            self.apply_scale();
        }
        w.request_redraw();
    }

    pub(crate) fn set_window_mode(&mut self, mode: WindowMode) {
        self.window_mode = mode;
        if mode != WindowMode::Windowed {
            self.last_fullscreen = mode;
        }
        self.profile.window_mode = mode.name().into();
        self.dirty = true;
        self.apply_window_mode();
        self.refresh_menus();
        self.update_title();
    }

    pub(crate) fn apply_scale(&self) {
        let Some(w) = &self.window else { return };
        if self.window_mode != WindowMode::Windowed {
            return;
        }
        // Desktop: sized for the Mac OS desktop's mode once it is known,
        // whatever mode is on the screen now.
        // (A CRT size set in the profile wins, and is never changed by the
        // Mac.)
        let (sw, sh) = match (self.scale, self.profile.crt_size(), self.desktop_size) {
            (Scale::Desktop, Some(crt), _) => crt,
            (Scale::Desktop, None, Some(d)) => d,
            _ => self.mac.screen_size(),
        };
        // The monitor less room for the title bar and the taskbar: the
        // window's picture and its status strip must fit in what is left.
        let monitor = w
            .current_monitor()
            .map(|m| (m.size().width, m.size().height.saturating_sub(WINDOW_FRAME)));
        let wanted = match self.scale {
            Scale::X1 => 1,
            Scale::X2 | Scale::Fit | Scale::Integer | Scale::Stretch | Scale::Desktop => 2,
        };
        // A big guest screen (up to 5120x1440) is not doubled past the monitor.
        let mut factor = window_factor(wanted, (sw, sh), monitor);
        while factor > 1
            && monitor.is_some_and(|(_, mh)| sh * factor + self.bar_height(sw * factor) > mh)
        {
            factor -= 1;
        }
        let bar = self.bar_height(sw * factor);
        // The window's size is the user's with Fit, Integer Scale and
        // Stretch; a maximised window keeps its size with every scale.
        let keeps = matches!(self.scale, Scale::Fit | Scale::Integer | Scale::Stretch);
        if w.is_maximized() {
            return;
        }
        if !keeps || w.inner_size().width < sw {
            let (ww, wh) = clamp_to_monitor(viewport::window_size((sw, sh), factor, bar), monitor);
            let _ = w.request_inner_size(PhysicalSize::new(ww, wh));
        } else {
            // Keep the strip's room when it is switched on or off.
            let width = w.inner_size().width;
            let _ = w.request_inner_size(PhysicalSize::new(
                width,
                w.inner_size().height.max(sh + bar),
            ));
        }
    }

    /// Height of the status strip for a window `width` wide (0 when hidden).
    pub(crate) fn bar_height(&self, width: u32) -> u32 {
        if self.profile.status_bar {
            statusbar::bar_height(statusbar::text_scale(width))
        } else {
            0
        }
    }

    pub(crate) fn counters(&self) -> statusbar::Counters {
        let io = self.mac.fd_io();
        let tx = self.mac.scc_frames_sent();
        let (hd, cd) = self.mac.disk_io();
        statusbar::Counters {
            fd: [(io[0][0], io[0][1]), (io[1][0], io[1][1])],
            scsi: hd,
            cd,
            scc_tx: tx,
            net: self
                .lt
                .as_ref()
                .map(|b| (b.port(), b.sent, b.received, b.peers())),
            eth: self.mac.ethernet_bytes(),
            prn: (self.profile.printer || self.laser.is_some()).then(|| {
                let (lb, lj, la) = self
                    .laser
                    .as_ref()
                    .map_or((0, 0, false), |l| (l.bytes, l.job_count, l.busy));
                (
                    self.printer.bytes + lb,
                    self.printer.jobs + lj,
                    self.printer.active() || la,
                )
            }),
        }
    }
}
