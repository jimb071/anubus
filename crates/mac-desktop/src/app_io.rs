//! Serial links, printing and the debug drawer's probe: the app's I/O
//! pumped each frame.

use super::*;

impl App {
    /// (Re)create the printer capture and the LocalTalk bridge from the profile.
    pub(crate) fn setup_io(&mut self) {
        self.finish_print_job();
        self.lt = None;
        self.laser = self
            .profile
            .laserwriter
            .then(|| mac_devices::laserwriter::LaserWriter::new(std::process::id() as u8));
        if self.profile.localtalk {
            match mac_devices::localtalk::UdpBridge::open(self.profile.localtalk_port) {
                Ok(b) => {
                    self.show_toast(format!("LocalTalk on UDP port {}", b.port()));
                    self.lt = Some(b);
                }
                Err(e) => {
                    self.profile.localtalk = false;
                    self.notice(
                        MessageLevel::Warning,
                        &format!(
                            "LocalTalk could not open UDP ports {}-{}: {e}",
                            self.profile.localtalk_port,
                            self.profile.localtalk_port + mac_devices::localtalk::SPAN - 1
                        ),
                    );
                }
            }
        }
        self.sync_serial_links();
        self.refresh_menus();
    }

    /// Start, change or stop the serial ports' host links to match the
    /// profile (a link whose text is unchanged keeps its connection).
    pub(crate) fn sync_serial_links(&mut self) {
        for ch in 0..2 {
            let want = if ch == 0 {
                &self.profile.network.printer_link
            } else {
                &self.profile.network.modem_link
            };
            if want.trim() == self.serial_tried[ch] {
                continue;
            }
            let want = want.trim().to_string();
            let port = if ch == 0 {
                "Printer port"
            } else {
                "Modem port"
            };
            self.serial[ch] = None;
            match serial_link::HostPort::start(&want) {
                Ok(Some(p)) => {
                    self.show_toast(format!("{port}: {}", p.link.describe()));
                    self.serial[ch] = Some(p);
                }
                Ok(None) => {}
                Err(e) => self.notice(MessageLevel::Warning, &format!("{port}: {e}")),
            }
            self.serial_tried[ch] = want;
        }
    }

    pub(crate) fn show_toast(&mut self, text: String) {
        self.toast = Some((text, Instant::now() + Duration::from_secs(8)));
        self.update_title();
    }

    /// Save any print job in progress.
    pub(crate) fn finish_print_job(&mut self) {
        if let Some(lw) = &mut self.laser {
            lw.flush();
            let jobs = lw.take_jobs();
            for ps in jobs {
                self.save_postscript(&ps);
            }
        }
        if let Some(files) = self.printer.finish(unix_now()) {
            self.job_saved(&files);
        }
    }

    pub(crate) fn job_saved(&mut self, files: &[PathBuf]) {
        let pages = files.len().saturating_sub(1);
        let name = files
            .first()
            .and_then(|f| f.file_name())
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        self.show_toast(format!(
            "Print job saved to prints/: {name} ({pages} page{})",
            if pages == 1 { "" } else { "s" }
        ));
    }

    /// Move serial and LocalTalk traffic between the Mac and the outside
    /// world; called after every emulated frame.
    pub(crate) fn pump_io(&mut self) {
        let scc = self.mac.scc();
        // Ports carried to the host trade their bytes first.
        let mut errors = Vec::new();
        for (ch, port) in self.serial.iter_mut().enumerate() {
            if let Some(p) = port {
                errors.extend(p.pump(scc, ch));
            }
        }
        let linked = [self.serial[0].is_some(), self.serial[1].is_some()];
        // The printer is always "ready" when capture is on, and the ports
        // that carry LocalTalk or a host link are left alone.
        let capture = self.profile.printer;
        let b_async = !scc.is_sdlc(0);
        let mut bytes = Vec::new();
        if !linked[1] {
            scc.set_cts(1, capture);
            bytes = scc.take_tx_bytes(1);
        }
        if !linked[0] {
            scc.set_cts(0, capture && b_async);
            bytes.extend(scc.take_tx_bytes(0));
        }
        let frames = scc.take_tx_frames(0);
        for e in errors {
            self.notice(MessageLevel::Warning, &e);
        }
        if capture {
            self.printer.feed(&bytes);
            if let Some(files) = self.printer.tick(unix_now()) {
                self.job_saved(&files);
            }
        }
        let mut from_net = Vec::new();
        if let Some(lt) = &mut self.lt {
            for f in &frames {
                lt.send(f);
            }
            from_net = lt.poll();
            for f in &from_net {
                self.mac.scc().push_rx_frame(0, f);
            }
        }
        if let Some(lw) = &mut self.laser {
            // The printer hears its own Mac, and other instances' node
            // probes (so nodes stay unique); what it says goes to its own
            // Mac only, bar its own probes and defences of its node.
            for f in &frames {
                lw.receive(f);
            }
            for f in from_net.iter().filter(|f| is_node_probe(f)) {
                lw.receive(f);
            }
            let sdlc = self.mac.scc().is_sdlc(0);
            let mut jobs = Vec::new();
            for f in lw.tick() {
                if sdlc {
                    self.mac.scc().push_rx_frame(0, &f);
                }
                if is_node_probe(&f) {
                    if let Some(lt) = &mut self.lt {
                        lt.send(&f);
                    }
                }
            }
            jobs.extend(lw.take_jobs());
            for ps in jobs {
                self.save_postscript(&ps);
            }
        }
    }

    pub(crate) fn save_postscript(&mut self, ps: &[u8]) {
        self.ps_jobs += 1;
        match printing::save_postscript(&config::prints_dir(), unix_now(), self.ps_jobs, ps) {
            Ok(files) => {
                let name = files
                    .first()
                    .and_then(|f| f.file_name())
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned());
                self.show_toast(format!("PostScript job saved to prints/: {name}"));
            }
            Err(e) => eprintln!("cannot save the PostScript job: {e}"),
        }
    }
}
