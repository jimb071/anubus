//! The app's other windows: the F12 settings window (`props.rs`) and the
//! second screen's (`second.rs`), opened, fed and given their events.

use super::*;

impl App {
    /// Open, update or close the second screen's window: open while the
    /// machine has a display card in a PCI slot (unless its window was
    /// closed), a new picture each machine frame, closed without the card.
    pub(crate) fn sync_second_screen(&mut self, event_loop: &ActiveEventLoop) {
        if !self.mac.has_second_screen() {
            self.second = None;
            self.second_closed = false;
            return;
        }
        if self.second.is_none() && !self.second_closed && self.window.is_some() {
            let title = format!("{} - second screen", self.title());
            match second::SecondScreen::open(event_loop, &title) {
                Ok(s) => {
                    self.second = Some(s);
                    // Back to the main window, which has the input.
                    if let Some(w) = &self.window {
                        second::SecondScreen::refocus(w);
                    }
                }
                Err(e) => {
                    eprintln!("second screen: {e}");
                    self.second_closed = true;
                }
            }
        }
        let frame = self.mac.frames();
        if frame == self.second_frame {
            return;
        }
        self.second_frame = frame;
        let mac = &mut self.mac;
        if let Some(s) = &mut self.second {
            s.update(self.scale.resizes_window(), |out, seen| {
                mac.second_screen_update(out, seen).flatten()
            });
        }
    }

    /// Open or close the F12 window with the panel, and have it drawn again
    /// when egui asks or what it shows may have changed.
    pub(crate) fn sync_props(&mut self, event_loop: &ActiveEventLoop) {
        let open = self.ui.as_ref().is_some_and(|u| u.panel.open);
        match (open, self.props.is_some()) {
            (true, false) if self.window.is_some() => {
                match props::open(event_loop, "Anubus Settings (F12)") {
                    Ok(p) => self.props = Some(p),
                    Err(e) => {
                        eprintln!("settings window: {e}");
                        if let Some(ui) = &mut self.ui {
                            ui.panel.open = false;
                        }
                    }
                }
            }
            (false, true) => {
                self.props = None;
                // The draft goes with the window; a shown file with it.
                self.shown_path = None;
                // Back to the Mac.
                if let Some(w) = &self.window {
                    w.focus_window();
                }
            }
            _ => {}
        }
        if let Some(p) = &self.props {
            p.tick();
        }
    }

    /// An event for the F12 window: drawn, closed (Cancel), F12 closes it
    /// too, and the rest goes to egui.
    pub(crate) fn props_event(&mut self, event: WindowEvent) {
        match &event {
            WindowEvent::RedrawRequested => {
                self.draw_props();
                return;
            }
            WindowEvent::CloseRequested => {
                if let Some(ui) = &mut self.ui {
                    ui.panel.open = false;
                }
                return;
            }
            WindowEvent::KeyboardInput { event: k, .. }
                if k.state == ElementState::Pressed
                    && !k.repeat
                    && k.physical_key == PhysicalKey::Code(KeyCode::F12) =>
            {
                self.toggle_panel();
                return;
            }
            _ => {}
        }
        if let Some(p) = &mut self.props {
            p.on_event(&event);
        }
    }

    /// Draw the F12 window: the panel with what it reads of the app.
    pub(crate) fn draw_props(&mut self) {
        // What waits for a cold reboot: the configuration shown against
        // the running one.
        let cold = self.cold_sections();
        let loading = self.loading_text();
        let (Some(props), Some(ui)) = (self.props.as_mut(), self.ui.as_mut()) else {
            return;
        };
        let model = ui::MenuModel {
            quit_prompt: false,
            recording: self.recorder.as_ref().map(capture::Recorder::status),
            record_note: capture::record_note(),
            packing: None,
        };
        let raster = self.mac.voodoo2_status();
        // The picture's place in the main window and the Mac pixel under
        // the host's pointer there, for the Display page.
        let view = self
            .picture
            .zip(self.window.as_ref())
            .map(|((pic, guest), w)| {
                let size = w.inner_size();
                panel::ViewStatus {
                    window: (size.width, size.height),
                    picture: pic,
                    guest,
                    pointer: viewport::to_guest(pic, guest, self.cursor),
                    nearest: viewport::to_guest_clamped(pic, guest, self.cursor),
                }
            });
        let mut pctx = panel::PanelCtx {
            profile: &self.profile,
            presets: &self.preset_names,
            loaded: self.shown_path.as_deref().or(self.profile_path.as_deref()),
            rom_rows: &self.rom_rows,
            rom_check: &self.rom_check,
            idle: self.choosing,
            effective: match &self.loading {
                Some(l) => &l.profile,
                None => self.loaded.as_ref().unwrap_or(&self.profile),
            },
            loading: loading.as_deref(),
            unsaved: self.dirty,
            raster: &raster,
            radeon_3d: if self.choosing {
                None
            } else {
                self.mac.radeon_3d()
            },
            cold,
            view,
        };
        let panel = &mut ui.panel;
        let chosen = props.draw(|eui, out| panel.show(eui, &model, &mut pctx, out));
        self.ui_pending.extend(chosen);
    }

    pub(crate) fn second_screen_event(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => {
                if let Some(s) = &mut self.second {
                    s.present(self.scale);
                }
            }
            WindowEvent::CloseRequested => {
                self.second = None;
                self.second_closed = true;
            }
            // A click in it gives the focus back to the main window, which
            // has the mouse and keyboard (moving and sizing it by its frame
            // is left alone).
            WindowEvent::MouseInput { .. } => {
                if let Some(w) = &self.window {
                    second::SecondScreen::refocus(w);
                }
            }
            _ => {}
        }
    }
}
