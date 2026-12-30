//! The winit event loop: the window's life, its events and the
//! emulation's pace between them (`ApplicationHandler` for the app).

use super::*;

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let factor = if self.scale == Scale::X1 { 1 } else { 2 };
        let (sw, sh) = self.mac.screen_size();
        let bar = self.bar_height(sw * factor);
        let attrs = Window::default_attributes()
            .with_title(self.title())
            .with_inner_size(PhysicalSize::new(sw * factor, sh * factor + bar));
        let attrs = mac_ui::window::with_icon(attrs, mac_ui::window::icon(ICON));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        self.ui = Some(ui::Ui::new(&window));
        if self.choosing {
            let profile = self.profile.clone();
            if let Some(ui) = &mut self.ui {
                ui.panel.open_configurations(&profile);
            }
        }
        #[cfg(windows)]
        winkeys::install(&window);
        if self.renderer_pref != "software" {
            match gpu::Gpu::new(window.clone()) {
                Ok(g) => {
                    eprintln!("renderer: GPU, {}", g.info);
                    self.gpu = Some(g);
                }
                Err(e) => eprintln!("renderer: software (GPU unavailable: {e})"),
            }
        }
        if self.gpu.is_none() {
            self.make_soft_surface(&window);
        }
        self.window = Some(window);
        // Clamp a large guest screen to the monitor, or go fullscreen.
        if self.window_mode == WindowMode::Windowed {
            self.apply_scale();
        } else {
            self.apply_window_mode();
        }
        self.refresh_menus();
        self.next_frame = Instant::now();
        self.warmup = WARMUP_FRAMES;
        self.warmup_until = Instant::now() + Duration::from_secs(1);
    }

    /// Quitting while host folders are packed: the worker is stopped (the
    /// image it was replacing is left as it was) and waited for a moment.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(p) = self.pack.take() {
            if !p.job.stop(Some(Duration::from_secs(5))) {
                eprintln!("packing still busy at quit; its image is left as it was");
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {}
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let (true, DeviceEvent::MouseMotion { delta }) = (self.captured, event) {
            // Modern mice report far more counts than a 1989 Mac expects.
            let k = self.profile.mouse_sensitivity;
            // Optionally by the picture's scale too, so the Mac's pointer
            // keeps pace with the hand at any size of the picture.
            let delta = match (self.profile.pointer_follows_scale, self.picture) {
                (true, Some((pic, guest))) => viewport::delta_to_guest(pic, guest, delta),
                _ => delta,
            };
            self.mouse_rem.0 += delta.0 * k;
            self.mouse_rem.1 += delta.1 * k;
            let (dx, dy) = (self.mouse_rem.0.trunc(), self.mouse_rem.1.trunc());
            if dx != 0.0 || dy != 0.0 {
                self.mouse_rem.0 -= dx;
                self.mouse_rem.1 -= dy;
                self.mac.mouse_move(
                    dx.clamp(-2000.0, 2000.0) as i16,
                    dy.clamp(-2000.0, 2000.0) as i16,
                );
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::RedrawRequested) {
            self.dialog_gate.painted();
        }
        // The second screen's window: drawn, closed, and nothing else (the
        // input stays with the main window).
        if self.second.as_ref().is_some_and(|s| s.id() == id) {
            self.second_screen_event(event);
            return;
        }
        if self.props.as_ref().is_some_and(|p| p.id() == id) {
            self.props_event(event);
            return;
        }
        if let WindowEvent::CursorMoved { position, .. } = &event {
            self.cursor = (position.x, position.y);
        }
        match event {
            WindowEvent::CloseRequested => self.request_quit(event_loop),
            WindowEvent::RedrawRequested => {
                let t = Instant::now();
                self.draw();
                if let Some(tm) = &mut self.timing {
                    tm.draw(t.elapsed());
                }
            }
            // The F12 window gets the mouse and keyboard while the Mac does not.
            _ if !self.captured
                && self
                    .ui
                    .as_mut()
                    .zip(self.window.as_ref())
                    .is_some_and(|(ui, w)| {
                        let (consumed, repaint) = ui.on_event(w, &event);
                        // Draw the menus now, not at the next emulated
                        // frame (or, with the Mac stopped, a quarter of a
                        // second later): that was the lag in the menus.
                        if repaint {
                            w.request_redraw();
                        }
                        (consumed && ui_owns(&event))
                            || (ui.wants_keyboard() && typed_into_ui(&event))
                    }) => {}
            WindowEvent::Focused(false) => self.release(),
            WindowEvent::DroppedFile(path) => self.drops.push(path),
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                let down = event.state == ElementState::Pressed;
                // The application's own keys, captured or not: the Mac
                // never sees them.
                if let Some(key) = host_key(code) {
                    if down && !event.repeat {
                        self.host_key_pressed(key);
                    }
                    return;
                }
                if !self.captured || event.repeat {
                    return; // the Mac generates its own key repeat
                }
                match code {
                    KeyCode::ControlLeft => self.ctrl_left = down,
                    KeyCode::AltLeft | KeyCode::AltRight => self.alt = down,
                    _ => {}
                }
                if down && (code == KeyCode::ControlRight || (self.ctrl_left && self.alt)) {
                    self.release();
                    return;
                }
                if let Some(adb) = adb_code(code, self.profile.alt_command) {
                    if down {
                        self.pressed.insert(adb);
                    } else {
                        self.pressed.remove(&adb);
                    }
                    // Above 1x an ordinary key is let go after a few of
                    // the Mac's frames, or it would repeat (`fastkeys`).
                    let fast = self.speed != 1 || self.fast_boot || self.floppy_rush();
                    if self.fast_keys.key(adb, down, fast) {
                        self.mac.key_event(adb, down);
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                match (self.captured, button) {
                    (false, MouseButton::Left) if down => {
                        if self.click_may_capture() {
                            self.capture();
                        }
                    }
                    // The G4's USB mouse has three buttons, so there the
                    // middle one is the Mac's (Right Ctrl and Ctrl+Alt
                    // still release); elsewhere it releases.
                    (true, MouseButton::Middle) if self.mac.has_usb_mouse() => {
                        self.mac.other_button(2, down);
                    }
                    (true, MouseButton::Middle) if down => self.release(),
                    (true, MouseButton::Left) => self.mac.mouse_button(down),
                    (true, MouseButton::Right) => self.mac.other_button(1, down),
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.captured => {
                // Clicks up; a touchpad's pixels, 40 to a click.
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y / 40.0,
                };
                self.wheel_rest += lines;
                let clicks = self.wheel_rest.trunc();
                self.wheel_rest -= clicks;
                if clicks != 0.0 {
                    self.mac.wheel(clicks as i32);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        // A command may open a dialog, and a notice is one: both wait until
        // no repaint does (`mac_ui::dialog_gate`).
        #[cfg(not(test))]
        if self.notice_waiting() || !self.ui_pending.is_empty() || !self.drops.is_empty() {
            if !self.dialog_gate.ready(now) {
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
            }
            if self.notice_waiting() {
                self.show_notice();
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
            }
        }
        if let Some(tm) = &mut self.timing {
            tm.tick(now);
        }
        self.refresh_panel_roms();
        self.step_cd_change();
        for path in std::mem::take(&mut self.drops) {
            self.dropped(&path);
        }
        for id in std::mem::take(&mut self.ui_pending) {
            let before = self.loaded.as_ref().unwrap_or(&self.profile).clone();
            self.ui_command(event_loop, &id);
            self.sync_draft_drives(&before);
        }
        self.sync_props(event_loop);
        // The Disk Explorer lists the drives the profile has now.
        if self.ui.as_ref().is_some_and(|u| u.explorer.open) {
            let sources = self.explorer_sources();
            if let Some(ui) = &mut self.ui {
                ui.explorer_sources = sources;
            }
        }
        #[cfg(windows)]
        self.apply_win_keys();
        if now >= self.next_clock_check {
            self.next_clock_check = now + CLOCK_CHECK;
            if self.stopped.is_none() && !self.mac.powered_off() {
                let host = clock::host_now_mac(local_unix_now());
                self.clock.check(&mut self.mac, host);
            }
        }
        if now >= self.next_pram_check {
            self.next_pram_check = now + PRAM_CHECK;
            self.save_pram_if_changed();
            self.follow_guest_screen_choice();
        }
        // The guest's screen changed size (a restart with another monitor
        // setting, a game switching modes): lay the window out again, at
        // 1x and 2x ("Resize Window") only. With Fit, Integer Scale and
        // Stretch the window keeps its size and the picture is scaled
        // into it (`viewport`): a game that switches to 640x480, or a 3dfx
        // card taking the screen over, does not shrink the window.
        // Not on the chooser: a configuration loaded there (another model,
        // another screen size) only shows, and the window keeps its size
        // until Start lays it out.
        let screen = self.mac.screen_size();
        if screen != self.last_screen && !self.choosing {
            let first = self.last_screen == (0, 0);
            self.last_screen = screen;
            if !first && self.scale.resizes_window() {
                self.apply_scale();
            }
        }
        // Desktop: a mode in which the Finder's menu bar stays drawn is the
        // desktop's, and the window takes its size; other modes (a game's)
        // stretch. "Stays": a game switching modes has the Mac OS redraw the
        // Finder's menu bar at the new size for a moment before the game
        // covers the screen (Alpha Centauri's 1024x768 was taken for the
        // desktop), so the bar must be there for DESKTOP_SETTLE frames.
        if self.scale == Scale::Desktop
            && self.profile.crt_size().is_none()
            && self.desktop_size != Some(screen)
        {
            let frame = self.mac.frames();
            self.desktop_seen = match self.desktop_seen {
                _ if !self.mac.finder_running() => None,
                Some((mode, since)) if mode == screen => Some((mode, since)),
                _ => Some((screen, frame)),
            };
            if let Some((mode, since)) = self.desktop_seen {
                if desktop_settled(since, frame) {
                    self.desktop_size = Some(mode);
                    config::save_desktop_size(&self.profile.model, mode);
                    self.desktop_seen = None;
                    self.apply_scale();
                }
            }
        }
        self.notice_guest_ejects();
        self.notice_guest_cd_ejects();
        self.collect_ejected();
        self.sync_second_screen(event_loop);
        self.poll_load();
        self.poll_pack();
        if self.toast.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.toast = None;
            self.update_title();
        }
        if self.ui.as_ref().is_some_and(ui::Ui::wants_repaint) {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        let counters = self.counters();
        if self.meter.update(now, self.mac.frames(), counters) {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        if self.stopped.is_some() {
            // Nothing runs; keep the window alive and the strip current.
            let ms = if self.loading_text().is_some() {
                30
            } else {
                250
            };
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(ms)));
            return;
        }
        if self.warmup > 0 && now >= self.warmup_until {
            self.warmup = 0;
            self.next_frame = now;
        }
        if self.warmup > 0 {
            // The new window settles first: present, run nothing.
            if let Some(w) = &self.window {
                w.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + FRAME_TIME));
            return;
        }
        let boot_ff = self.fast_boot && self.mac.frames() >= self.chime_frames;
        let rush = self.floppy_rush();
        if boot_ff || rush || self.speed == 0 {
            // Run flat out in short slices (keeping the window responsive).
            let start = Instant::now();
            while start.elapsed() < FAST_SLICE && self.stopped.is_none() {
                self.run_frames(1);
                self.record_frames(1);
                self.pcm.clear();
                self.mac.drain_audio(&mut self.pcm); // silent while fast-forwarding
                                                     // (A playing CD moves on as the Mac does.)
                let frames = u32::from(self.stopped.is_none());
                self.mac.mix_cd_audio(&mut self.pcm, frames);
                self.record_audio();
                if boot_ff
                    && (self.mac.boot_pacing_done() || self.mac.frames() > FAST_BOOT_MAX_FRAMES)
                {
                    self.fast_boot = false;
                    self.next_frame = Instant::now();
                    break;
                }
                if rush && !boot_ff && !self.floppy_rush() {
                    // The floppy is quiet: real time from here.
                    self.next_frame = Instant::now();
                    break;
                }
            }
            if let Some(w) = &self.window {
                w.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::Poll);
            return;
        }
        if now >= self.next_frame {
            let t = Instant::now();
            self.run_frames(self.speed.max(1));
            if self.speed == 1 && self.stopped.is_none() {
                self.pace.frame(&mut self.mac, t.elapsed());
            }
            if self.stopped.is_none() {
                self.record_frames(self.speed.max(1));
            }
            self.pcm.clear();
            self.mac.drain_audio(&mut self.pcm);
            let frames = if self.stopped.is_none() {
                self.speed.max(1)
            } else {
                0
            };
            self.mac.mix_cd_audio(&mut self.pcm, frames);
            self.record_audio();
            // Sound output off (`[audio] enabled`): the host is sent
            // silence, so the stream keeps its pace; a recording above
            // still has the Mac's sound.
            if !self.profile.audio.enabled {
                self.pcm.fill(0);
            }
            if let (Some(out), true) = (&self.audio, self.speed == 1) {
                out.push(
                    &self.pcm,
                    self.mac.audio_sample_rate(),
                    self.mac.audio_channels(),
                );
            }
            self.next_frame += FRAME_TIME;
            // Never try to catch up more than a few frames after a stall.
            if self.next_frame + FRAME_TIME * 4 < now {
                self.next_frame = now;
            }
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
    }
}
