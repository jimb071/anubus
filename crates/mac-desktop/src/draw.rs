//! Presenting a frame: the software surface and the GPU renderer, the egui
//! debug drawer and Disk Explorer over the picture, the status strip (the
//! F12 window is a window of its own: `props.rs`).

use super::*;

impl App {
    pub(crate) fn make_soft_surface(&mut self, window: &Arc<Window>) {
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        self.surface = Some(softbuffer::Surface::new(&context, window.clone()).expect("surface"));
    }

    pub(crate) fn draw(&mut self) {
        if self.gpu.is_some() {
            self.draw_gpu();
        } else {
            self.draw_soft();
        }
        // A new window's warm-up: the machine starts after the last of
        // these frames, its clock from then.
        if self.warmup > 0 {
            self.warmup -= 1;
            if self.warmup == 0 {
                self.next_frame = Instant::now();
            }
        }
    }

    /// One frame through wgpu: the raw framebuffer is decoded and scaled on
    /// the GPU; the interface is painted over black and over white into the
    /// overlay layers (see `gpu`).
    pub(crate) fn draw_gpu(&mut self) {
        let hidden = self.chrome_hidden();
        let (Some(window), Some(gpu)) = (&self.window, &mut self.gpu) else {
            return;
        };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        gpu.resize((size.width, size.height));
        let bar_h = if self.profile.status_bar && !hidden {
            statusbar::bar_height(statusbar::text_scale(size.width)).min(size.height / 2)
        } else {
            0
        };
        let view_h = size.height - bar_h;
        gpu.layers.begin();
        let mut drawn: Vec<gpu::Rect> = Vec::new();
        if bar_h > 0 {
            let mut stats = self.meter.stats;
            stats.screen = self.mac.screen_size();
            stats.mips = self.mac.mips().map(|(m, _)| m);
            stats.fd_present = [
                self.mac.floppy_data(1).is_some(),
                self.mac.floppy_data(2).is_some(),
            ];
            stats.no_floppy = !self.mac.has_floppy();
            let scale = statusbar::text_scale(size.width);
            for layer in [&mut gpu.layers.black, &mut gpu.layers.white] {
                statusbar::draw(layer, size.width, size.height, &stats, scale);
            }
            drawn.push(gpu::Rect {
                x: 0,
                y: size.height - bar_h,
                w: size.width,
                h: bar_h,
            });
        }
        if let Some(ui) = self.ui.as_mut().filter(|_| !hidden) {
            let model = ui::MenuModel {
                quit_prompt: self.quit_prompt,
                recording: self.recorder.as_ref().map(capture::Recorder::status),
                record_note: capture::record_note(),
                packing: self.pack.as_ref().map(|p| {
                    let s = p.job.status();
                    (s.text(), s.fraction())
                }),
            };
            let dctx = debug::DebugCtx {
                log: &self.debug_log,
                mem: &self.mac,
            };
            let (black, white) = (&mut gpu.layers.black, &mut gpu.layers.white);
            let (chosen, bounds) = ui.frame_layers(
                window,
                &model,
                &mut [black.as_mut_slice(), white.as_mut_slice()],
                (size.width, size.height),
                &dctx,
            );
            self.ui_pending.extend(chosen);
            drawn.extend(bounds.map(gpu::Rect::from_box));
        }
        // What changed in the picture since the renderer last had it (a
        // PCI display card's picture that did not change is not compared
        // or sent again).
        let change = self.mac.picture_change(&mut gpu.seen);
        let fb = self.mac.framebuffer();
        let colour = self.mac.color_frame();
        let mut src = if let Some(cf) = &colour {
            gpu::Source::from_color(cf)
        } else if fb.format == PixelFormat::Xrgb8888 {
            gpu::Source::xrgb(&fb)
        } else {
            gpu::Source::mono(&fb, BLACK, WHITE)
        };
        if colour.is_none() {
            src.change = change;
        }
        let dst = viewport::picture(self.scale, size.width, view_h, 0, src.width, src.height);
        self.picture = Some((dst, (src.width, src.height)));
        let smoothing = gpu::Smoothing::from_flags(self.profile.sharp, self.profile.nearest);
        if let Err(e) = gpu.present(&src, dst, smoothing, &drawn) {
            eprintln!("renderer: GPU failed ({e}); using the software path");
            self.gpu = None;
            if let Some(w) = self.window.clone() {
                self.make_soft_surface(&w);
            }
        }
    }

    pub(crate) fn draw_soft(&mut self) {
        let hidden = self.chrome_hidden();
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else {
            return;
        };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else {
            return;
        };
        let bar_h = if self.profile.status_bar && !hidden {
            statusbar::bar_height(statusbar::text_scale(size.width)).min(size.height / 2)
        } else {
            0
        };
        let view_h = size.height - bar_h;
        let fb = self.mac.framebuffer();
        // A colour display (CLUT or direct RGB) is converted to 0x00RRGGBB
        // words once per frame; the 1-bit screen is sampled directly.
        let mut rgb: Vec<u32> = Vec::new();
        let colour = self.mac.color_frame();
        let (fw, fh) = if let Some(cf) = &colour {
            cf.to_xrgb(&mut rgb);
            (cf.width, cf.height)
        } else if fb.format == PixelFormat::Xrgb8888 {
            for y in 0..fb.height {
                let row = &fb.data[(y * fb.stride) as usize..];
                rgb.extend(
                    row.as_chunks::<4>()
                        .0
                        .iter()
                        .take(fb.width as usize)
                        .map(|p| u32::from_le_bytes(*p) & 0x00FF_FFFF),
                );
            }
            (fb.width, fb.height)
        } else {
            (fb.width, fb.height)
        };
        let direct = !rgb.is_empty();
        // A picture larger than its area is shrunk to fit (aspect kept).
        let pr = viewport::picture(self.scale, size.width, view_h, 0, fw, fh);
        self.picture = Some((pr, (fw, fh)));
        let (dw, dh, ox, oy) = (pr.w, pr.h, pr.x, pr.y);
        buf.fill(0x0010_1010);
        let smoothing = gpu::Smoothing::from_flags(self.profile.sharp, self.profile.nearest);
        let sharp = gpu::picture_sampling(fw, fh, pr, smoothing) == gpu::Filter::Sharp;
        if sharp && !direct {
            // The 1-bit screen as words, for the filter.
            for y in 0..fh {
                let row = &fb.data[(y * fb.stride) as usize..];
                rgb.extend((0..fw).map(|x| {
                    let bit = (row[(x / 8) as usize] >> (7 - x % 8)) & 1;
                    if bit != 0 {
                        BLACK
                    } else {
                        WHITE
                    }
                }));
            }
        }
        // (Elsewhere the software path samples the nearest pixel, as it did
        // before Sharp: Fit is not filtered here.)
        let rows = if sharp {
            gpu::sharp_scale(&rgb, (fw, fh), &mut buf, size.width, pr);
            0
        } else {
            dh
        };
        for y in 0..rows {
            let sy = y * fh / dh;
            let dst = ((oy + y) * size.width + ox) as usize;
            if direct {
                let row = &rgb[(sy * fw) as usize..];
                for x in 0..dw {
                    buf[dst + x as usize] = row[(x * fw / dw) as usize];
                }
            } else {
                let row = &fb.data[(sy * fb.stride) as usize..];
                for x in 0..dw {
                    let sx = x * fw / dw;
                    let bit = (row[(sx / 8) as usize] >> (7 - sx % 8)) & 1;
                    buf[dst + x as usize] = if bit != 0 { BLACK } else { WHITE };
                }
            }
        }
        if bar_h > 0 {
            let mut stats = self.meter.stats;
            stats.screen = self.mac.screen_size();
            stats.mips = self.mac.mips().map(|(m, _)| m);
            stats.fd_present = [
                self.mac.floppy_data(1).is_some(),
                self.mac.floppy_data(2).is_some(),
            ];
            stats.no_floppy = !self.mac.has_floppy();
            statusbar::draw(
                &mut buf,
                size.width,
                size.height,
                &stats,
                statusbar::text_scale(size.width),
            );
        }
        if let (Some(ui), Some(window), false) = (self.ui.as_mut(), self.window.as_ref(), hidden) {
            let model = ui::MenuModel {
                quit_prompt: self.quit_prompt,
                recording: self.recorder.as_ref().map(capture::Recorder::status),
                record_note: capture::record_note(),
                packing: self.pack.as_ref().map(|p| {
                    let s = p.job.status();
                    (s.text(), s.fraction())
                }),
            };
            let dctx = debug::DebugCtx {
                log: &self.debug_log,
                mem: &self.mac,
            };
            let chosen = ui.frame(window, &model, &mut buf, (size.width, size.height), &dctx);
            self.ui_pending.extend(chosen);
        }
        let _ = buf.present();
    }
}
