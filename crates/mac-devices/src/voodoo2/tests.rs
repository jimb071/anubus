use super::*;

/// Glide reads the chuck revision from initEnable (bits 15-12) and keeps
/// the board only at 4 or more; writes leave it, and take the low bits.
#[test]
fn init_enable_reports_a_voodoo2_revision_writes_cannot_clear() {
    let mut c = Voodoo2::default();
    let reg = u32::from(INIT_ENABLE);
    assert_eq!(c.cfg.read(reg) >> 12 & 0xF, CHUCK_REVISION);
    assert_eq!(c.cfg.read(8) & 0xFF, 2, "the PCI revision ID");
    c.cfg.write(reg, 1);
    assert_eq!(c.cfg.read(reg), CHUCK_REVISION << 12 | 1);
    c.cfg.write(reg, 0);
    assert_eq!(c.cfg.read(reg) >> 12 & 0xF, CHUCK_REVISION);
}

/// Glide's `drawTriangle` (`info.c`): a right triangle of `size` pixels
/// at (x, y) with S stepping one texel a pixel along X, T along Y.
fn glide_triangle(c: &mut Voodoo2, x: u32, y: u32, size: u32) {
    let one = 1 << 4;
    for (k, v) in [x, y, x + one * size, y, x, y + one * size]
        .into_iter()
        .enumerate()
    {
        c.w(reg::VERTEX_AX + k, v);
    }
    // startS/T/W 0x034-0x03C, dS/T/WdX 0x054-0x05C, dS/T/WdY 0x074-0x07C.
    for (i, v) in [
        (0x34, 0),
        (0x38, 0),
        (0x3C, 0),
        (0x54, 1 << 18),
        (0x58, 0),
        (0x5C, 0),
        (0x74, 0),
        (0x78, 1 << 18),
        (0x7C, 0),
    ] {
        c.w(i / 4, v);
    }
    c.w(reg::TRIANGLE_CMD, 0);
}

/// Glide's `readAndSum4x4`: the RGB sums of the 4x4 block at the
/// origin read through the LFB, two RGB565 pixels a word.
fn sum4x4(c: &mut Voodoo2) -> (u32, u32, u32) {
    let (mut r, mut g, mut b) = (0, 0, 0);
    for y in 0..4u32 {
        for x in (0..4u32).step_by(2) {
            let word = c.read(0, 0x40_0000 + y * 2048 + x * 2);
            for p in [word & 0xFFFF, word >> 16] {
                r += (p >> 11 & 31) << 3;
                g += (p >> 5 & 63) << 2;
                b += (p & 31) << 3;
            }
        }
    }
    (r, g, b)
}

/// Glide's device probe (`info.c`, `initSumTables` then
/// `getTmuConfigData`): 256 grey levels drawn dithered each give a
/// 4x4 block whose sums no other level gives; the TMUs, asked for
/// their configuration (trexInit1 bit 18), render it, and the sums
/// undo the dither back to it.
#[test]
fn glide_reads_the_tmu_configuration_through_dithered_pixels() {
    let mut c = card();
    // SST_RGBSEL_C1 | SST_CC_PASS; front buffer, RGB writes, dither.
    c.w(reg::FBZ_COLOR_PATH, 2);
    c.w(reg::FBZ_MODE, 1 << 9 | 1 << 8);
    c.w(reg::LFB_MODE, 0);
    let (mut rb, mut gt) = (vec![-1i32; 0x1000], vec![-1i32; 0x1000]);
    for level in 0..=255u32 {
        c.w(reg::COLOR1, level << 16 | level << 8 | level);
        glide_triangle(&mut c, 0, 0, 36);
        let (r, g, b) = sum4x4(&mut c);
        assert_eq!(r, b, "level {level}");
        assert_eq!(rb[r as usize], -1, "level {level}: red sum {r:#x} taken");
        assert_eq!(gt[g as usize], -1, "level {level}: green sum {g:#x} taken");
        rb[r as usize] = level as i32;
        gt[g as usize] = level as i32;
    }
    // The configuration: SST_RGBSEL_TREXOUT | SST_ENTEXTUREMAP, AI88.
    c.w(reg::TREX_INIT1, 1 << 18);
    c.w(reg::FBZ_COLOR_PATH, 1 | 1 << 27);
    c.w(reg::TEX_BASE_ADDR, 0);
    c.w(reg::TEXTURE_MODE, 13 << 8);
    c.w(reg::T_LOD, 0);
    glide_triangle(&mut c, 0, 0, 36);
    let (r, g, b) = sum4x4(&mut c);
    let undo = |t: &[i32], s: u32| t[s as usize];
    let config = [undo(&rb, r), undo(&gt, g), undo(&rb, b)];
    assert!(config.iter().all(|&v| v >= 0), "sums {r:#x} {g:#x} {b:#x}");
    let config = (config[0] << 16 | config[1] << 8 | config[2]) as u32;
    assert_eq!(config, TMU_CONFIG);
    assert_ne!(config & 1 << 6, 0, "a second TMU");
}

/// Glide's TMU memory sizing (`sense`, `info.c`): words written at
/// texture base 2, 1 and 0 MB; a 4x4 RGB565 triangle textured from
/// the 2 MB one reads back its two texels through the LFB, so the TMU
/// has 4 MB.
#[test]
fn glide_sizes_tmu_memory_by_rendering_a_texel_back() {
    const SENSE: [u32; 3] = [0xBADB_EEF1, 0xF2A9_16B5, 0x92F5_6EB0];
    let mut c = card();
    c.w(reg::LFB_MODE, 0);
    c.w(reg::FBZ_MODE, 1 << 9);
    c.w(reg::FBZ_COLOR_PATH, 1 | 1 << 27);
    // SST_RGB565 | SST_TC_REPLACE | SST_TCA_REPLACE.
    c.w(
        reg::TEXTURE_MODE,
        10 << 8 | 1 << 12 | 1 << 18 | 1 << 21 | 1 << 27,
    );
    c.w(reg::T_LOD, 0);
    for (mb, word) in [(2u32, SENSE[2]), (1, SENSE[1]), (0, SENSE[0])] {
        c.w(reg::TEX_BASE_ADDR, (mb << 20) >> 3);
        c.write(0, 0x80_0000, word, !0, &mut []);
    }
    c.w(reg::TEX_BASE_ADDR, 0x20_0000 >> 3);
    glide_triangle(&mut c, 0, 0, 4);
    assert_eq!(c.read(0, 0x40_0000), SENSE[2]);
}

/// The rasterisers a test goes through one after another: the CPU's
/// first. One that cannot be had is skipped, saying so.
fn on_each_rasteriser(mut test: impl FnMut(&mut Voodoo2, &str)) {
    for backend in [
        RasterBackend::Cpu,
        RasterBackend::GpuCompute,
        RasterBackend::GpuRender,
    ] {
        let what = backend.name();
        let mut c = card();
        c.choose_raster(backend);
        if c.raster_backend() != backend {
            let note = c.raster_note.clone().unwrap_or_default();
            mac_core::fixtures::skip(&format!("{what}: {note}"));
            continue;
        }
        test(&mut c, what);
    }
}

/// A TMU given more than a Voodoo2's 4 MB: `texBaseAddr` reaches all
/// of it, on every rasteriser, and Glide's sizing (textures at 2, 1
/// and 0 MB) still finds its 4 MB. With 4 MB the same address is the
/// 19 bits it always was.
#[test]
fn texture_memory_beyond_4_mb_is_reached_and_glide_still_finds_4() {
    const SENSE: [u32; 3] = [0xBADB_EEF1, 0xF2A9_16B5, 0x92F5_6EB0];
    const FAR: u32 = 0x1357_9BDE;
    let textured = |c: &mut Voodoo2| {
        c.w(reg::LFB_MODE, 0);
        c.w(reg::FBZ_MODE, 1 << 9);
        c.w(reg::FBZ_COLOR_PATH, 1 | 1 << 27);
        c.w(
            reg::TEXTURE_MODE,
            10 << 8 | 1 << 12 | 1 << 18 | 1 << 21 | 1 << 27,
        );
        c.w(reg::T_LOD, 0);
    };
    let put = |c: &mut Voodoo2, at: u32, word: u32| {
        c.w(reg::TEX_BASE_ADDR, at >> 3);
        c.write(0, 0x80_0000, word, !0, &mut []);
    };
    let drawn = |c: &mut Voodoo2, at: u32| {
        c.w(reg::TEX_BASE_ADDR, at >> 3);
        glide_triangle(c, 0, 0, 4);
        c.read(0, 0x40_0000)
    };
    on_each_rasteriser(|c, what| {
        assert_eq!(c.tex_bytes(), TEX_BYTES, "{what}: a Voodoo2's");
        c.set_texture_memory(16);
        assert_eq!(c.tex_bytes(), 16 << 20, "{what}");
        textured(c);
        for (mb, word) in [(2u32, SENSE[2]), (1, SENSE[1]), (0, SENSE[0])] {
            put(c, mb << 20, word);
        }
        assert_eq!(drawn(c, 2 << 20), SENSE[2], "{what}: Glide's sizing");
        // Past 4 MB, and at the memory's last word.
        put(c, 12 << 20, FAR);
        put(c, (16 << 20) - 8, !FAR);
        assert_eq!(drawn(c, 12 << 20), FAR, "{what}: at 12 MB");
        assert_eq!(drawn(c, (16 << 20) - 8), !FAR, "{what}: the last words");
        assert_eq!(drawn(c, 0), SENSE[0], "{what}: 0 is not 12 MB");
        assert_eq!(drawn(c, 1 << 20), SENSE[1], "{what}");
        // The address wraps at the memory's size.
        assert_eq!(drawn(c, 28 << 20), FAR, "{what}: 28 MB is 12 MB of 16");
        c.sync_raster();
        assert_eq!(c.tmus[0].mem[12 << 20..][..4], FAR.to_le_bytes());

        // Fitted memory outlives a reset; its contents do not.
        c.reset();
        assert_eq!(c.tex_bytes(), 16 << 20, "{what}: after a reset");
        assert!(c.tmus[0].mem.iter().all(|&b| b == 0), "{what}");
        // The sizes there are.
        for (mb, bytes) in [(0, 4), (5, 8), (32, 32), (500, 32), (4, 4)] {
            c.set_texture_memory(mb);
            assert_eq!(c.tex_bytes(), bytes << 20, "{what}: {mb} MB asked");
        }
    });
    // A Voodoo2's own 4 MB: bits above the 19 select nothing.
    let mut c = card();
    textured(&mut c);
    put(&mut c, 0, SENSE[0]);
    put(&mut c, 12 << 20, FAR);
    assert_eq!(drawn(&mut c, 0), FAR, "12 MB is 0 of 4");
}

/// 1024x768, the most the buffers' 1024 pixels a row hold: a clear, a
/// shaded triangle over the whole picture and a depth-tested one in
/// its last corner come out on the GPU rasterisers as on the CPU, and
/// the picture shown is that size.
#[test]
fn the_rasterisers_draw_1024x768_alike() {
    let mut cpu: Option<Vec<u16>> = None;
    on_each_rasteriser(|c, what| {
        c.w(reg::VIDEO_DIMENSIONS, 768 << 16 | 1023);
        assert_eq!(c.size(), (1024, 768), "{what}");
        c.w(reg::CLIP_LEFT_RIGHT, 1024);
        c.w(reg::CLIP_LOWY_HIGHY, 768);
        c.w(reg::COLOR1, 0x0000_0040);
        c.w(reg::ZA_COLOR, 0x8000);
        c.w(reg::FBZ_COLOR_PATH, 0);
        c.w(reg::FBZ_MODE, 1 | 0x200 | 0x400 | 1 << 14);
        c.w(reg::FASTFILL_CMD, 0);
        // Less-than depth test, clipped to the picture.
        c.w(reg::FBZ_MODE, 1 | 0x10 | 1 << 5 | 0x200 | 0x400 | 1 << 14);
        c.tri([
            (0.0, 0.0, 0xFF_FF0000, 100.0),
            (1024.0, 0.0, 0xFF_00FF00, 100.0),
            (0.0, 768.0, 0xFF_0000FF, 100.0),
        ]);
        c.tri([
            (1024.0, 768.0, 0xFF_FFFFFF, 50.0),
            (1024.0, 700.0, 0xFF_FFFFFF, 50.0),
            (950.0, 768.0, 0xFF_FFFFFF, 50.0),
        ]);
        // Behind the clear's depth: not drawn.
        c.tri([
            (1024.0, 0.0, 0xFF_FFFFFF, 60000.0),
            (1024.0, 60.0, 0xFF_FFFFFF, 60000.0),
            (960.0, 0.0, 0xFF_FFFFFF, 60000.0),
        ]);
        c.sync_raster();
        assert_eq!(c.pixel(1, 1023, 767), 0xFFFF, "{what}: the last pixel");
        assert_eq!(c.depth(1023, 767), 50, "{what}");
        assert_eq!(c.pixel(1, 1023, 0), c565(0, 0, 0x40), "{what}: cleared");
        assert_eq!(c.depth(1023, 0), 0x8000, "{what}");
        assert_eq!(c.depth(1, 1), 100, "{what}");
        let px = rgb565(c.pixel(1, 2, 2));
        assert!(px.r > 220 && px.g < 30, "{what}: {px:?}");
        let px = rgb565(c.pixel(1, 1000, 10));
        assert!(px.g > 200, "{what}: {px:?}");
        let px = rgb565(c.pixel(1, 4, 750));
        assert!(px.b > 200, "{what}: {px:?}");
        let picture: Vec<u16> = (0..768)
            .flat_map(|y| (0..1024).map(move |x| (x, y)))
            .map(|(x, y)| c.pixel(1, x, y))
            .collect();
        // Shown after a swap, all 1024x768 of it.
        c.w(reg::SWAPBUFFER_CMD, 0);
        let mut out = Vec::new();
        assert_eq!(c.frame(&mut out), Some((1024, 768)), "{what}");
        assert_eq!(out.len(), 1024 * 768);
        assert_eq!(out[1024 * 768 - 1] & 0xFF_FFFF, 0xFF_FFFF, "{what}");
        match &cpu {
            None => cpu = Some(picture),
            Some(cpu) => {
                // A step of a channel apart at most, but for the few
                // pixels on an edge the GPU's own rule gives the
                // other way.
                let near = |a: u16, b: u16| {
                    let (a, b) = (rgb565(a), rgb565(b));
                    (a.r - b.r).abs() <= 8 && (a.g - b.g).abs() <= 4 && (a.b - b.b).abs() <= 8
                };
                let off = cpu
                    .iter()
                    .zip(&picture)
                    .filter(|&(&a, &b)| !near(a, b))
                    .count();
                assert!(off < 2500, "{what}: {off} pixels unlike the CPU's");
            }
        }
    });
}

/// Glide's `sst1InitMeasureSiProcess`: reset the oscillator counter
/// with the PCI counter loaded, start it, poll until the PCI counter
/// is zero, read the oscillator's count. Without the counter running
/// down the poll would never end.
#[test]
fn the_silicon_process_measurement_finishes() {
    let mut c = Voodoo2::default();
    let reg = u32::from(SI_PROCESS);
    for select in [0, 1 << 29] {
        c.cfg.write(reg, 0xFFF << 16 | select);
        assert_eq!(c.cfg.read(reg) >> 16 & 0xFFF, 0xFFF, "loaded, not running");
        c.cfg.write(reg, 0xFFF << 16 | 1 << 28 | select);
        let v = c.cfg.read(reg);
        assert_eq!(v & 0xFFF << 16, 0, "the PCI counter ran down");
        assert_eq!(v & 0xFFFF, SI_PROCESS_COUNT);
    }
}

/// Glide's `sst1InitMonitorDetect` waits, reading `hvRetrace`, for the
/// beam inside the picture both ways: with its 640x480 timing the beam
/// gets there within a frame, and moves along the line.
#[test]
fn the_beam_crosses_the_picture_for_monitor_detection() {
    let mut c = card();
    // SST_VREZ_640X480_60: hSyncOn 96, hSyncOff 704, vSyncOn 2,
    // vSyncOff 523, hBackPorch 38, vBackPorch 25.
    c.w(reg::H_SYNC, 704 << 16 | 96);
    c.w(reg::V_SYNC, 523 << 16 | 2);
    c.w(reg::BACK_PORCH, 25 << 16 | 38);
    let inside = |hv: u32| {
        let (v, h) = (hv & 0x1FFF, hv >> 16 & 0x7FF);
        v > 25 + 10 && v < 25 + 480 - 10 && h > 38 + 96 + 10 && h < 38 + 96 + 640 - 10
    };
    let mut seen = false;
    let mut hs = std::collections::HashSet::new();
    for _ in 0..FRAME_CYCLES / 50 {
        c.advance(50, &mut []);
        let hv = c.rd(reg::HV_RETRACE);
        hs.insert(hv >> 16);
        seen |= inside(hv);
    }
    assert!(seen, "the beam never in the picture");
    assert!(hs.len() > 100, "the horizontal position moves");
}

/// Glide's `sense` for TMU1: TMU0 passes TMU1's colour on (its
/// `textureMode` 0, written to TMU0 alone, chip 2), TMU1 textures from
/// its own memory (written at TMU number 1, `1 << 21` bytes into the
/// texture window), 4 MB of it.
#[test]
fn glide_sizes_tmu1_memory_through_tmu0() {
    const SENSE: [u32; 3] = [0xBADB_EEF1, 0xF2A9_16B5, 0x92F5_6EB0];
    let mut c = card();
    c.w(reg::LFB_MODE, 0);
    c.w(reg::FBZ_MODE, 1 << 9);
    c.w(reg::FBZ_COLOR_PATH, 1 | 1 << 27);
    c.w(
        reg::TEXTURE_MODE,
        10 << 8 | 1 << 12 | 1 << 18 | 1 << 21 | 1 << 27,
    );
    c.w(reg::T_LOD, 0);
    // TMU0 only (chip mask 2 in address bits 13-10): pass.
    c.write(0, (reg::TEXTURE_MODE * 4) as u32 | 2 << 10, 0, !0, &mut []);
    for (mb, word) in [(2u32, SENSE[2]), (1, SENSE[1]), (0, SENSE[0])] {
        c.w(reg::TEX_BASE_ADDR, (mb << 20) >> 3);
        c.write(0, 0x80_0000 | 1 << 21, word, !0, &mut []);
    }
    assert_eq!(c.tex_words, [0, 3], "TMU1's memory");
    c.w(reg::TEX_BASE_ADDR, 0x20_0000 >> 3);
    glide_triangle(&mut c, 0, 0, 4);
    assert_eq!(c.read(0, 0x40_0000), SENSE[2]);
}

/// A card with its window at 0 and initEnable set, 640x480 shown.
/// A card with its video on, on the rasteriser `VOODOO2_RASTER` names
/// (panicking if it fell back for any reason but the machine's).
fn card() -> Voodoo2 {
    let mut c = Voodoo2::default();
    let excused = c
        .raster_note
        .as_deref()
        .is_none_or(|n| n.starts_with("no GPU") || n.starts_with("built without"));
    assert!(excused, "{:?}", c.raster_note);
    c.cfg.cfg[0x40] = 1;
    c.w(reg::FBI_INIT0, 1);
    c.w(reg::VIDEO_DIMENSIONS, 480 << 16 | 640);
    c
}

impl Voodoo2 {
    fn w(&mut self, i: usize, v: u32) {
        self.write(0, (i * 4) as u32, v, !0, &mut []);
    }

    fn wf(&mut self, i: usize, v: f32) {
        self.w(i, v.to_bits());
    }

    fn rd(&mut self, i: usize) -> u32 {
        self.read(0, (i * 4) as u32)
    }

    /// The card for a test to change its buffers, texture memory or
    /// palettes directly: up to date with a GPU rasteriser, and all of
    /// it sent back before the next drawing.
    fn host(&mut self) -> &mut Self {
        self.pull_mirror();
        self.mirror_dirty = [true; 4];
        self.tex_dirty = [Some((0, self.tex_bytes())); 2];
        self.palette_dirty = [true; 2];
        self
    }

    /// A triangle through the setup unit (x, y, ARGB, z each).
    fn tri(&mut self, v: [(f32, f32, u32, f32); 3]) {
        for (k, (x, y, c, z)) in v.into_iter().enumerate() {
            self.wf(reg::S_VX, x);
            self.wf(reg::S_VY, y);
            self.w(reg::S_ARGB, c);
            self.wf(reg::S_VZ, z);
            self.w(
                if k == 0 {
                    reg::S_BEGIN_TRI_CMD
                } else {
                    reg::S_DRAW_TRI_CMD
                },
                0,
            );
        }
    }
}

/// A card gets the rasteriser `VOODOO2_RASTER` names, or says why not
/// (shown with `--nocapture`).
#[test]
fn the_rasteriser_asked_for_is_used_or_explained() {
    let c = card();
    let wanted = std::env::var("VOODOO2_RASTER")
        .ok()
        .and_then(|s| RasterBackend::parse(&s))
        .unwrap_or_default();
    eprintln!(
        "rasteriser: {} ({:?})",
        c.raster_description(),
        c.raster_note
    );
    // Falling back is for a machine without the means, not a fault.
    let excused = c
        .raster_note
        .as_deref()
        .is_some_and(|n| n.starts_with("no GPU") || n.starts_with("built without"));
    assert!(
        c.raster_backend() == wanted || excused,
        "{:?}",
        c.raster_note
    );
}

/// A rasteriser is not in a save state: a card loaded from one draws
/// with what the card in the same slot drew with (the GPU, or the CPU
/// with the same reason), and going back to the CPU clears the reason.
#[test]
fn a_loaded_card_draws_with_what_the_card_before_it_drew_with() {
    use crate::pci::{Card, PciSlots, SlotInfo};
    let slot = SlotInfo {
        name: "2",
        dev: 0x12,
        irq: 1,
    };
    let mut old = PciSlots::new();
    old.insert(slot, Card::by_name("voodoo2").unwrap());
    let (_, v) = old.voodoo2s_mut().next().unwrap();
    v.choose_raster(RasterBackend::GpuCompute);
    let (want, note) = (v.raster_backend(), v.raster_note.clone());
    assert!(
        want == RasterBackend::GpuCompute || note.is_some(),
        "on the GPU, or saying why not"
    );
    let state = postcard::to_stdvec(&old).unwrap();
    let mut loaded: PciSlots = postcard::from_bytes(&state).unwrap();
    let (_, v) = loaded.voodoo2s().next().unwrap();
    assert_eq!(v.raster_backend(), RasterBackend::Cpu, "as loaded");
    loaded.adopt_rasterisers(&old);
    let (_, v) = loaded.voodoo2s().next().unwrap();
    assert_eq!((v.raster_backend(), &v.raster_note), (want, &note));
    let (_, v) = loaded.voodoo2s_mut().next().unwrap();
    v.choose_raster(RasterBackend::Cpu);
    assert_eq!(
        (v.raster_backend(), &v.raster_note),
        (RasterBackend::Cpu, &None)
    );
}

/// A saved state holds the buffers and the texture memory (from the
/// GPU when it drew them), and a loaded card's rasteriser starts from
/// them.
#[test]
fn a_loaded_state_brings_back_the_buffers_and_the_texture_memory() {
    let fill = |c: &mut Voodoo2, right: u32, colour: u32| {
        c.w(reg::CLIP_LEFT_RIGHT, right);
        c.w(reg::CLIP_LOWY_HIGHY, 480);
        c.w(reg::COLOR1, colour);
        c.w(reg::ZA_COLOR, 0x1234);
        c.w(reg::FBZ_MODE, 1 << 14 | 0x200 | 0x400);
        c.w(reg::FASTFILL_CMD, 0);
    };
    for backend in [
        RasterBackend::Cpu,
        RasterBackend::GpuCompute,
        RasterBackend::GpuRender,
    ] {
        let what = backend.name();
        let mut c = card();
        c.choose_raster(backend);
        if c.raster_backend() != backend {
            let note = c.raster_note.clone().unwrap_or_default();
            mac_core::fixtures::skip(&format!("{what}: {note}"));
            continue;
        }
        fill(&mut c, 640, 0x00FF_0000);
        c.tmus[1].mem[0x1234] = 0x5A;
        c.sync_raster();
        let state = postcard::to_stdvec(&c).unwrap();
        fill(&mut c, 640, 0x0000_00FF);

        let mut back: Voodoo2 = postcard::from_bytes(&state).unwrap();
        back.choose_raster(backend);
        assert_eq!(back.raster_backend(), backend, "{what}");
        assert_eq!(back.pixel(1, 400, 10), c565(255, 0, 0), "{what}");
        assert_eq!(back.depth(639, 479), 0x1234, "{what}");
        assert_eq!(back.tmus[1].mem[0x1234], 0x5A, "{what}");
        // Drawn on: the left half green, the rest as loaded.
        fill(&mut back, 320, 0x0000_FF00);
        assert_eq!(back.pixel(1, 10, 10), c565(0, 255, 0), "{what}");
        assert_eq!(back.pixel(1, 400, 10), c565(255, 0, 0), "{what}");
    }
}

/// Whether the card draws on the CPU (the pixel counters are the CPU
/// rasteriser's alone).
fn on_cpu(c: &Voodoo2) -> bool {
    c.raster_backend() == RasterBackend::Cpu
}

/// RGB565 of an 8-bit colour.
fn c565(r: u16, g: u16, b: u16) -> u16 {
    (r >> 3) << 11 | (g >> 2) << 5 | b >> 3
}

#[test]
fn init_registers_take_writes_only_with_init_enable() {
    let mut c = Voodoo2::default();
    c.w(reg::FBI_INIT1, 0x1234);
    assert_eq!(c.rd(reg::FBI_INIT1), 0, "initEnable bit 0 clear");
    c.cfg.cfg[0x40] = 1;
    c.w(reg::FBI_INIT1, 0x1234);
    assert_eq!(c.rd(reg::FBI_INIT1), 0x1234);
    // A DAC read: the value in fbiInit2 while initEnable bit 2 is set.
    c.w(reg::DAC_DATA, 7 << 8 | 0x01);
    c.w(reg::DAC_DATA, 0x800 | 5 << 8);
    c.cfg.cfg[0x40] = 5;
    assert_eq!(c.rd(reg::FBI_INIT2), 0x55);
    // The status register: FIFOs free, idle.
    let s = c.rd(reg::STATUS);
    assert_eq!(s & 0x3F, 0x3F);
    assert_eq!(s & 0x380, 0, "not busy");
    // Byte-swapped through address bit 20.
    let v = c.read(0, 0x10_0000 | (reg::FBI_INIT1 * 4) as u32);
    assert_eq!(v, 0x1234u32.swap_bytes());
}

#[test]
fn a_fast_fill_clears_the_back_buffer_and_a_swap_shows_it() {
    let mut c = card();
    c.w(reg::CLIP_LEFT_RIGHT, 640);
    c.w(reg::CLIP_LOWY_HIGHY, 480);
    c.w(reg::COLOR1, 0x00FF_0000);
    c.w(reg::ZA_COLOR, 0xFFFF);
    // Draw to the back buffer, RGB and depth writes on.
    c.w(reg::FBZ_MODE, 1 << 14 | 0x200 | 0x400);
    c.w(reg::FASTFILL_CMD, 0);
    assert_eq!(c.pixel(1, 10, 10), c565(255, 0, 0));
    assert_eq!(c.depth(639, 479), 0xFFFF);
    assert_eq!(c.pixel(0, 10, 10), 0, "the front buffer untouched");
    let mut out = Vec::new();
    assert_eq!(c.frame(&mut out), Some((640, 480)));
    assert_eq!(out[0], 0);
    c.w(reg::SWAPBUFFER_CMD, 1);
    c.frame(&mut out);
    assert_eq!(out[0], 0xFF_0000, "shown after the swap");
    assert_eq!(c.rd(reg::STATUS) >> 10 & 3, 1, "buffer 1 displayed");
}

#[test]
fn the_linear_frame_buffer_writes_and_reads_pixels() {
    let mut c = card();
    // RGB565, two pixels a word, to the front buffer.
    c.w(reg::LFB_MODE, 0);
    let o = 0x40_0000 + (5 << 11 | 4 << 1);
    c.write(0, o, 0xF800_07E0, !0, &mut []);
    assert_eq!(c.pixel(0, 4, 5), 0x07E0);
    assert_eq!(c.pixel(0, 5, 5), 0xF800);
    assert_eq!(c.read(0, o), 0xF800_07E0);
    // ARGB8888: one pixel a word.
    c.w(reg::LFB_MODE, 5);
    c.write(0, 0x40_0000 + (7 << 12 | 3 << 2), 0x8000_80FF, !0, &mut []);
    assert_eq!(c.pixel(0, 3, 7), c565(0, 0x80, 0xFF));
    // Depth: Z+Z, read back from the auxiliary buffer.
    c.w(reg::LFB_MODE, 15 | 2 << 6);
    c.write(0, 0x40_0000 + (9 << 11), 0x2222_1111, !0, &mut []);
    assert_eq!((c.depth(0, 9), c.depth(1, 9)), (0x1111, 0x2222));
    assert_eq!(c.read(0, 0x40_0000 + (9 << 11)), 0x2222_1111);
}

#[test]
fn a_gouraud_triangle_is_filled_by_the_top_left_rule() {
    let mut c = card();
    // RGB from the iterated colour, writes on, the back buffer.
    c.w(reg::FBZ_COLOR_PATH, 0);
    c.w(reg::FBZ_MODE, 0x200 | 1 << 14);
    c.tri([
        (0.0, 0.0, 0xFF_FF0000, 0.0),
        (16.0, 0.0, 0xFF_00FF00, 0.0),
        (0.0, 16.0, 0xFF_0000FF, 0.0),
    ]);
    assert_eq!(c.triangles, 1);
    // Half of a 16x16 square, the diagonal's pixels split: 120 or 136
    // (counted by the CPU rasteriser; on the GPU, the pixels lit).
    let lit = (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .filter(|&(x, y)| c.pixel(1, x, y) != 0)
        .count() as u64;
    let pixels = if on_cpu(&c) { c.pixels } else { lit };
    assert!((120..=136).contains(&pixels), "{pixels} pixels");
    // Near A it is red, near B green, near C blue.
    let px = |x, y| rgb565(c.pixel(1, x, y));
    assert!(px(0, 0).r > 220 && px(0, 0).g < 30);
    assert!(px(14, 0).g > 200, "{:?}", px(14, 0));
    assert!(px(0, 14).b > 200, "{:?}", px(0, 14));
    // Outside the triangle nothing.
    assert_eq!(c.pixel(1, 15, 15), 0);
    // An adjacent triangle shares the diagonal without overdraw: the
    // two cover the square's 256 pixels exactly once.
    c.tri([
        (16.0, 0.0, 0xFF_FFFFFF, 0.0),
        (16.0, 16.0, 0xFF_FFFFFF, 0.0),
        (0.0, 16.0, 0xFF_FFFFFF, 0.0),
    ]);
    if on_cpu(&c) {
        assert_eq!(c.pixels, 256, "the square exactly once");
    }
    let lit = (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .filter(|&(x, y)| c.pixel(1, x, y) != 0)
        .count();
    assert_eq!(lit, 256, "the square covered");
}

#[test]
fn the_depth_buffer_keeps_the_nearer_triangle() {
    let mut c = card();
    c.w(reg::CLIP_LEFT_RIGHT, 640);
    c.w(reg::CLIP_LOWY_HIGHY, 480);
    c.w(reg::ZA_COLOR, 0xFFFF);
    c.w(reg::FBZ_MODE, 0x200 | 0x400);
    c.w(reg::FASTFILL_CMD, 0);
    // Less-than depth test, RGB and depth writes.
    c.w(reg::FBZ_MODE, 0x10 | 1 << 5 | 0x200 | 0x400);
    let quad = |c: &mut Voodoo2, argb: u32, z: f32| {
        c.tri([
            (0.0, 0.0, argb, z),
            (8.0, 0.0, argb, z),
            (0.0, 8.0, argb, z),
        ]);
        c.tri([
            (8.0, 0.0, argb, z),
            (8.0, 8.0, argb, z),
            (0.0, 8.0, argb, z),
        ]);
    };
    quad(&mut c, 0xFF_00FF00, 1000.0);
    quad(&mut c, 0xFF_FF0000, 5000.0);
    assert_eq!(c.pixel(0, 2, 2), c565(0, 255, 0), "the farther one fails");
    assert_eq!(c.depth(2, 2), 1000);
    if on_cpu(&c) {
        assert!(c.rd(reg::FBI_ZFUNC_FAIL) >= 64);
    }
    quad(&mut c, 0xFF_0000FF, 10.0);
    assert_eq!(c.pixel(0, 2, 2), c565(0, 0, 255), "the nearer one passes");
}

/// The pixels a triangle writes are exactly those whose centres its
/// edge functions take in (the top-left rule on the edges), for
/// triangles of every shape and sub-pixel position: the rasteriser's
/// per-row terms and its stop at the end of each row's run change
/// nothing.
#[test]
fn the_pixels_of_a_triangle_are_those_its_edge_functions_cover() {
    let mut c = card();
    c.w(reg::FBZ_COLOR_PATH, 0);
    c.w(reg::FBZ_MODE, 0x200);
    let mut seed = 0x1234_5678u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f32::from((seed >> 16) as u16 % 4096) / 64.0
    };
    for n in 0..300 {
        let mut v: Vec<(f32, f32)> = (0..3).map(|_| (next(), next())).collect();
        // Now and then on whole and half pixels, and slivers.
        if n % 5 == 0 {
            v.iter_mut()
                .for_each(|p| *p = (p.0.round(), (p.1 * 2.0).round() / 2.0));
        }
        if n % 7 == 0 {
            v[2] = (v[0].0 + 0.01, v[1].1);
        }
        c.host().color[0].fill(0);
        c.tri([
            (v[0].0, v[0].1, 0xFF_FFFFFF, 0.0),
            (v[1].0, v[1].1, 0xFF_FFFFFF, 0.0),
            (v[2].0, v[2].1, 0xFF_FFFFFF, 0.0),
        ]);
        // The rule, pixel by pixel over the whole of the box.
        let p: Vec<(f64, f64)> = v
            .iter()
            .map(|&(x, y)| (f64::from(x), f64::from(y)))
            .collect();
        let (a, b, cc) = (p[0], p[1], p[2]);
        let area = (b.0 - a.0) * (cc.1 - a.1) - (cc.0 - a.0) * (b.1 - a.1);
        let s = area.signum();
        let inside = |x: f64, y: f64| {
            area != 0.0
                && [(a, b), (b, cc), (cc, a)].iter().all(|&(p, q)| {
                    let e = ((q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0)) * s;
                    let (dx, dy) = ((q.0 - p.0) * s, (q.1 - p.1) * s);
                    e > 0.0 || (e == 0.0 && (dy < 0.0 || (dy == 0.0 && dx > 0.0)))
                })
        };
        for y in 0..72 {
            for x in 0..72 {
                let want = inside(x as f64 + 0.5, y as f64 + 0.5);
                assert_eq!(
                    c.pixel(0, x, y) != 0,
                    want,
                    "triangle {n} {v:?}, pixel ({x}, {y})"
                );
            }
        }
    }
}

/// With no chroma key and no alpha test, a pixel behind is dropped at
/// the depth test before its texel is looked up, counted as the depth
/// test's; with a chroma key, which comes first, the key throws it
/// away and counts it.
#[test]
fn a_pixel_behind_counts_as_the_first_test_it_fails() {
    let mut c = card();
    c.w(reg::CLIP_LEFT_RIGHT, 640);
    c.w(reg::CLIP_LOWY_HIGHY, 480);
    c.w(reg::ZA_COLOR, 0xFFFF);
    c.w(reg::FBZ_MODE, 0x200 | 0x400);
    c.w(reg::FASTFILL_CMD, 0);
    c.w(reg::FBZ_MODE, 0x10 | 1 << 5 | 0x200 | 0x400);
    let quad = |c: &mut Voodoo2, argb: u32, z: f32| {
        c.tri([
            (0.0, 0.0, argb, z),
            (8.0, 0.0, argb, z),
            (0.0, 8.0, argb, z),
        ]);
        c.tri([
            (8.0, 0.0, argb, z),
            (8.0, 8.0, argb, z),
            (0.0, 8.0, argb, z),
        ]);
    };
    quad(&mut c, 0xFF_00FF00, 1000.0);
    // In, chroma, depth, alpha, out (the CPU rasteriser's counters).
    let counts = |c: &mut Voodoo2, want: [u32; 5]| {
        if on_cpu(c) {
            let got = [
                reg::FBI_PIXELS_IN,
                reg::FBI_CHROMA_FAIL,
                reg::FBI_ZFUNC_FAIL,
                reg::FBI_AFUNC_FAIL,
                reg::FBI_PIXELS_OUT,
            ]
            .map(|r| c.rd(r));
            assert_eq!(got, want, "in, chroma, depth, alpha, out");
        }
    };
    c.w(reg::NOP_CMD, 1);
    quad(&mut c, 0xFF_FF0000, 5000.0);
    counts(&mut c, [64, 0, 64, 0, 0]);
    assert_eq!(c.pixel(0, 2, 2), c565(0, 255, 0));
    // The red key: the same pixels fail it first.
    c.w(reg::CHROMA_KEY, 0xFF_0000);
    c.w(reg::FBZ_MODE, 0x10 | 1 << 5 | 0x200 | 0x400 | 2);
    c.w(reg::NOP_CMD, 1);
    quad(&mut c, 0xFF_FF0000, 5000.0);
    counts(&mut c, [64, 64, 0, 0, 0]);
    // Nearer, in another colour: all through.
    c.w(reg::NOP_CMD, 1);
    quad(&mut c, 0xFF_0000FF, 10.0);
    counts(&mut c, [64, 0, 0, 0, 64]);
    assert_eq!(c.pixel(0, 2, 2), c565(0, 0, 255));
}

/// TMU0's combine unit reads TMU1's output only when its colour or
/// alpha keeps "other" or blends by other's alpha; otherwise TMU1 is
/// not asked for a texel.
#[test]
fn tmu0_reads_tmu1_only_when_its_combine_uses_it() {
    let unit = |mode: u32, init1: u32| {
        let mut regs = vec![0; 64];
        regs[0] = mode;
        regs[reg::TREX_INIT1 - reg::TEXTURE_MODE] = init1;
        TexUnit::new(0, &regs, false)
    };
    // Zero other in colour and alpha, add the local texel: TMU0 alone.
    let alone = 1 << 12 | 1 << 18 | 1 << 21 | 1 << 27;
    assert!(!unit(alone, 0).uses_other());
    // Glide's reset state passes "other" through.
    assert!(unit(0, 0).uses_other());
    // Colour zeroed but scaled by other's alpha (msel 2); or the
    // alpha not zeroed.
    assert!(unit(alone | 2 << 14, 0).uses_other());
    assert!(unit(alone & !(1 << 21), 0).uses_other());
    // Sending the configuration: no texels at all.
    assert!(!unit(0, 1 << 18).uses_other());
}

/// A texture whose level of detail is held to one level by tLOD's
/// limits shows that level whatever its rate, filtered as the mode
/// says, by the shortcut that skips the rate (same filter for
/// magnified and minified) and by the full path (different filters)
/// alike.
#[test]
fn a_level_of_detail_held_by_its_limits_picks_that_level() {
    let draw = |lodmin: u32, lodmax: u32, mode_filter: u32| {
        let mut c = card();
        // Level 0 (256x256 RGB565) red, level 1 blue.
        for (i, px) in c.host().tmus[0]
            .mem
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .enumerate()
        {
            let v: u16 = if i < 256 * 256 {
                0xF800
            } else if i < 256 * 256 + 128 * 128 {
                0x001F
            } else {
                0
            };
            px.copy_from_slice(&v.to_le_bytes());
        }
        let tmode = 10 << 8 | 1 << 12 | 1 << 18 | 1 << 21 | 1 << 27 | 1 | mode_filter;
        let tmu0 = |c: &mut Voodoo2, i: usize, v: u32| {
            c.write(0, ((i * 4) | 2 << 10) as u32, v, !0, &mut []);
        };
        tmu0(&mut c, reg::TEXTURE_MODE, tmode);
        tmu0(&mut c, reg::T_LOD, 1 << 20 | lodmax << 6 | lodmin);
        tmu0(&mut c, reg::TEX_BASE_ADDR, 0);
        let unit = TexUnit::new(0, &c.tmus[0].regs, false);
        c.w(reg::FBZ_COLOR_PATH, 1 | 1 << 27);
        c.w(reg::FBZ_MODE, 0x200);
        // 32x32 pixels over 32x32 texels: a rate of one.
        let corners = [
            (0.0, 0.0, 0.0, 0.0),
            (32.0, 0.0, 32.0, 0.0),
            (0.0, 32.0, 0.0, 32.0),
            (32.0, 32.0, 32.0, 32.0),
        ];
        for tri in [[0, 1, 2], [1, 3, 2]] {
            for (k, &i) in tri.iter().enumerate() {
                let (x, y, s, t) = corners[i];
                c.wf(reg::S_VX, x);
                c.wf(reg::S_VY, y);
                c.wf(reg::S_WTMU0, 1.0);
                c.wf(reg::S_S_W0, s);
                c.wf(reg::S_T_W0, t);
                c.w(
                    if k == 0 {
                        reg::S_BEGIN_TRI_CMD
                    } else {
                        reg::S_DRAW_TRI_CMD
                    },
                    0,
                );
            }
        }
        (unit.lod_fixed, c.pixel(0, 10, 10))
    };
    // Held at level 0 or level 1 (4 quarters), the same filters.
    assert_eq!(draw(0, 0, 0), (true, 0xF800));
    assert_eq!(draw(4, 4, 0), (true, 0x001F));
    assert_eq!(draw(4, 4, 6), (true, 0x001F));
    // Bilinear minified, point magnified: the rate is worked out,
    // and the limits still hold it at level 1.
    assert_eq!(draw(4, 4, 2), (false, 0x001F));
    // Free between levels 0 and 1: a rate of one is level 0.
    assert_eq!(draw(0, 4, 0), (false, 0xF800));
}

#[test]
fn a_textured_triangle_samples_its_texture_with_perspective() {
    let mut c = card();
    // TMU0: a 256x256 RGB565 texture, base 0, the level 0 only, point
    // sampled, wrapping; its combine passes the texel (zero other,
    // add clocal) and the FBI takes the texture's colour.
    let tmode = 10 << 8 | 1 << 12 | 1 << 18 | 1 << 21 | 1 << 27 | 1;
    c.write(
        0,
        ((reg::TEXTURE_MODE * 4) | 2 << 10) as u32,
        tmode,
        !0,
        &mut [],
    );
    c.write(0, ((reg::T_LOD * 4) | 2 << 10) as u32, 1 << 20, !0, &mut []);
    c.write(
        0,
        ((reg::TEX_BASE_ADDR * 4) | 2 << 10) as u32,
        0,
        !0,
        &mut [],
    );
    // Texels: a 2x2 checker of 128-texel squares, written through the
    // texture window to TMU0 (TMU number 0 in word bits 20-19; two
    // texels a word).
    for t in 0..256u32 {
        for s in (0..256u32).step_by(2) {
            let colour = |s: u32| {
                if (s / 128 + t / 128).is_multiple_of(2) {
                    0xF800
                } else {
                    0x001F
                }
            };
            let v = colour(s) | colour(s + 1) << 16;
            let addr = 0x80_0000 | t << 9 | (s / 2) << 2;
            c.write(0, addr, v, !0, &mut []);
        }
    }
    c.w(reg::FBZ_COLOR_PATH, 1 | 1 << 27);
    c.w(reg::FBZ_MODE, 0x200);
    // A 64x64 square mapped to the whole texture, W = 1 everywhere.
    let corners = [
        (0.0, 0.0, 0.0, 0.0),
        (64.0, 0.0, 256.0, 0.0),
        (0.0, 64.0, 0.0, 256.0),
        (64.0, 64.0, 256.0, 256.0),
    ];
    for tri in [[0, 1, 2], [1, 3, 2]] {
        for (k, &i) in tri.iter().enumerate() {
            let (x, y, s, t) = corners[i];
            c.wf(reg::S_VX, x);
            c.wf(reg::S_VY, y);
            c.wf(reg::S_WTMU0, 1.0);
            c.wf(reg::S_S_W0, s);
            c.wf(reg::S_T_W0, t);
            c.w(
                if k == 0 {
                    reg::S_BEGIN_TRI_CMD
                } else {
                    reg::S_DRAW_TRI_CMD
                },
                0,
            );
        }
    }
    assert_eq!(c.pixel(0, 5, 5), 0xF800, "top left red");
    assert_eq!(c.pixel(0, 40, 5), 0x001F, "top right blue");
    assert_eq!(c.pixel(0, 40, 40), 0xF800, "bottom right red");
}

#[test]
fn a_palette_texture_and_alpha_blending() {
    let mut c = card();
    // Palette entry 3 = green, through TMU0's NCC table 0 I register.
    c.write(
        0,
        (((reg::NCC_TABLE0 + 4 + 1) * 4) | (2 << 10)) as u32,
        0x8000_0000 | 2 << 23 | 0x00FF00,
        !0,
        &mut [],
    );
    assert_eq!(c.tmus[0].palette[3], 0x00FF00);
    // Blending: source alpha / one minus source alpha over red.
    c.w(reg::COLOR1, 0x00FF_0000);
    c.w(reg::CLIP_LEFT_RIGHT, 16);
    c.w(reg::CLIP_LOWY_HIGHY, 16);
    c.w(reg::FBZ_MODE, 0x200);
    c.w(reg::FASTFILL_CMD, 0);
    c.w(reg::ALPHA_MODE, 0x10 | 1 << 8 | 5 << 12);
    c.tri([
        (0.0, 0.0, 0x80_0000FF, 0.0),
        (16.0, 0.0, 0x80_0000FF, 0.0),
        (0.0, 16.0, 0x80_0000FF, 0.0),
    ]);
    let p = rgb565(c.pixel(0, 2, 2));
    assert!(
        (100..160).contains(&p.r) && (100..160).contains(&p.b),
        "{p:?}"
    );
}

/// Glide's command FIFO: 8 KB at 2 MB in frame memory, filled in order
/// to near its end, then a JMP back to the start holding the FIFO's
/// frame-memory word address, then more packets from the start. The
/// read pointer (a frame-memory byte address) follows execution round
/// the ring, as Glide waits on it before reusing space.
#[test]
fn the_command_fifo_wraps_through_a_jump_to_its_start() {
    let mut c = card();
    let base = 0x20_0000u32;
    // Start page 0x200, end page 0x201: two 4 KB pages.
    c.w(reg::CMD_FIFO_BASE_ADDR, 0x201 << 16 | 0x200);
    c.w(reg::FBI_INIT7, 0x100);
    let put = |c: &mut Voodoo2, at: u32, v: u32| c.write(0, 0x20_0000 + at * 4, v, !0, &mut []);
    // Type 1 packets writing colour0, one word each, to near the end.
    let words = 0x2000 / 4;
    let mut at = 0;
    let mut n = 0u32;
    while at + 4 < words {
        put(&mut c, at, 1 | (reg::COLOR0 as u32) << 3 | 1 << 16);
        put(&mut c, at + 1, n);
        at += 2;
        n += 1;
    }
    assert_eq!(c.r(reg::COLOR0), n - 1);
    assert_eq!(c.rd(reg::CMD_FIFO_RD_PTR), base + at * 4);
    // JMP local to the FIFO's start (frame-memory word address).
    put(&mut c, at, 3 << 3 | (base >> 2) << 6);
    assert_eq!(c.rd(reg::CMD_FIFO_RD_PTR), base, "back at the start");
    put(&mut c, 0, 1 | (reg::COLOR0 as u32) << 3 | 1 << 16);
    put(&mut c, 1, 0xABCD);
    assert_eq!(c.r(reg::COLOR0), 0xABCD, "the packet after the jump ran");
    assert_eq!(c.rd(reg::CMD_FIFO_RD_PTR), base + 8);
}

/// Glide's `grBufferClear` at 640x480, double buffered: the depth
/// buffer (after the two colour buffers of 150 pages each) cleared by
/// an SGRAM fill of 15 rows of 10 pages; the colour buffers untouched.
#[test]
fn an_sgram_fill_clears_the_depth_buffer_as_glide_asks() {
    let mut c = card();
    c.w(reg::FBI_INIT2, 150 << 11);
    c.w(reg::FBI_INIT1, 10 << 4);
    c.host().aux.fill(0x1234);
    c.color[0].fill(0x0F0F);
    c.w(reg::BLT_DST_XY, 300 << 16);
    c.w(reg::BLT_SIZE, (15 * 10 - 1) << 16 | 511);
    c.w(reg::BLT_COLOR, 0xFFFF);
    c.w(reg::BLT_COMMAND, 3 | 1 << 31);
    for (x, y) in [(0, 0), (639, 0), (0, 479), (639, 479), (320, 240)] {
        assert_eq!(c.depth(x, y), 0xFFFF, "({x}, {y})");
    }
    assert_eq!(c.depth(0, 480), 0x1234, "below the screen");
    assert_eq!(c.pixel(0, 320, 240), 0x0F0F, "the colour buffer");
    // The back buffer's second tile row, page 150 + 10.
    c.w(reg::BLT_DST_XY, 160 << 16);
    c.w(reg::BLT_SIZE, 9 << 16 | 511);
    c.w(reg::BLT_COLOR, 0x07E0);
    c.w(reg::BLT_COMMAND, 3 | 1 << 31);
    assert_eq!(c.pixel(1, 0, 32), 0x07E0);
    assert_eq!(c.pixel(1, 639, 63), 0x07E0);
    assert_ne!(c.pixel(1, 0, 31), 0x07E0);
}

/// One board of a pair says so in `fbiInit5` (bit 14, what Glide's
/// `sst1InitSli` looks for), through a reset and a save state; a
/// single board never does.
#[test]
fn a_board_of_a_pair_reports_the_pair() {
    let mut c = card();
    assert_eq!(c.rd(reg::FBI_INIT5) & 1 << 14, 0);
    c.set_paired(true);
    assert!(c.paired());
    assert_ne!(c.rd(reg::FBI_INIT5) & 1 << 14, 0);
    c.reset();
    assert_ne!(c.rd(reg::FBI_INIT5) & 1 << 14, 0, "after a reset");
    let state = postcard::to_stdvec(&c).unwrap();
    let mut back: Voodoo2 = postcard::from_bytes(&state).unwrap();
    assert_ne!(back.rd(reg::FBI_INIT5) & 1 << 14, 0, "after a save state");
    back.set_paired(false);
    assert_eq!(back.rd(reg::FBI_INIT5) & 1 << 14, 0);
}

/// Scan-line interleave at 1024x768 as Glide sets it up on a pair
/// (`fbiInit1` bit 23, 32 tiles across, 208 pages a buffer,
/// `videoDimensions` two lines more than the picture): 768 lines are
/// shown, and a memory page is 64 picture lines, so the depth clear
/// (12 rows of 16 pages) covers the picture, on every rasteriser.
#[test]
fn an_interleaved_pairs_picture_is_768_lines_and_a_page_64_of_them() {
    on_each_rasteriser(|c, what| {
        c.w(reg::VIDEO_DIMENSIONS, 770 << 16 | 1023);
        assert_eq!(c.size(), (1024, 770), "{what}: one board");
        c.w(reg::FBI_INIT1, 1 << 23 | 1 << 24);
        c.w(reg::FBI_INIT2, 208 << 11);
        assert_eq!(c.size(), (1024, 768), "{what}");
        c.host().aux.fill(0x1234);
        c.w(reg::BLT_DST_XY, 416 << 16);
        c.w(reg::BLT_SIZE, (12 * 16 - 1) << 16 | 511);
        c.w(reg::BLT_COLOR, 0xFFFF);
        c.w(reg::BLT_COMMAND, 3 | 1 << 31);
        c.sync_raster();
        for (x, y) in [(0, 0), (1023, 0), (0, 767), (1023, 767), (512, 400)] {
            assert_eq!(c.depth(x, y), 0xFFFF, "{what}: ({x}, {y})");
        }
        assert_eq!(c.depth(0, 768), 0x1234, "{what}: the next row of pages");
    });
}

/// With the Y origin at the bottom, Glide gives a pair the height as
/// the origin (768, where one board gets 767), so a line keeps its
/// parity: the picture's lines are 1 to 768 of the frame, and line 0
/// is not shown. With the origin at the top they are 0 to 767.
#[test]
fn an_interleaved_pair_drawing_from_the_bottom_shows_lines_1_to_768() {
    let mut c = card();
    c.choose_raster(RasterBackend::Cpu);
    c.w(reg::VIDEO_DIMENSIONS, 770 << 16 | 1023);
    c.w(reg::FBI_INIT1, 1 << 23 | 1 << 24);
    c.w(reg::FBI_INIT3, 768 << 22);
    let front = c.front;
    c.color[front][0] = 0xF800;
    c.color[front][BUF] = 0x07E0;
    c.color[front][768 * BUF] = 0x001F;
    let mut out = Vec::new();
    c.w(reg::FBZ_MODE, 1 << 17);
    assert_eq!(c.frame(&mut out), Some((1024, 768)));
    assert_eq!(out[0], 0x0000_FF00, "the frame's line 1 first");
    assert_eq!(out[767 * 1024], 0x0000_00FF, "its line 768 last");
    c.w(reg::FBZ_MODE, 0);
    assert_eq!(c.frame(&mut out), Some((1024, 768)));
    assert_eq!(out[0], 0x00FF_0000, "the frame's line 0 first");
    assert_eq!(out[1024], 0x0000_FF00);
}

/// A card taking commands through a FIFO at frame-memory page 0x100.
fn fifo_card() -> (Voodoo2, impl FnMut(&mut Voodoo2, u32)) {
    let mut c = card();
    c.w(reg::CMD_FIFO_BASE_ADDR, 0x0110 << 16 | 0x0100);
    c.w(reg::FBI_INIT7, 0x100);
    let mut at = 0u32;
    let put = move |c: &mut Voodoo2, v: u32| {
        c.write(0, 0x20_0000 + at * 4, v, !0, &mut []);
        at += 1;
    };
    (c, put)
}

/// Glide's `grBufferSwap` with the command FIFO on: the swap written
/// straight to the register only counts as pending (status bits
/// 30-28); the copy in the FIFO swaps, once.
#[test]
fn a_swap_written_beside_the_fifo_only_counts_as_pending() {
    let (mut c, mut put) = fifo_card();
    let front = c.front;
    c.w(reg::SWAPBUFFER_CMD, 0);
    assert_eq!(c.front, front, "no swap yet");
    assert_eq!(c.rd(reg::STATUS) >> 28 & 7, 1, "one pending");
    put(&mut c, 1 | (reg::SWAPBUFFER_CMD as u32) << 3 | 1 << 16);
    put(&mut c, 0);
    assert_ne!(c.front, front, "swapped");
    assert_eq!(c.swaps, 1);
    assert_eq!(c.rd(reg::STATUS) >> 28 & 7, 0);
}

/// Glide downloads textures through the FIFO: a type 5 packet to the
/// texture port (space 3). The texels land in the TMU's memory and a
/// textured triangle shows them.
#[test]
fn a_texture_download_through_the_fifo_reaches_the_tmu() {
    let (mut c, mut put) = fifo_card();
    // Two RGB565 texels, red and green, at texture offset 0.
    put(&mut c, 5 | 1 << 3 | 3 << 30);
    put(&mut c, 0);
    put(
        &mut c,
        u32::from(c565(0, 255, 0)) << 16 | u32::from(c565(255, 0, 0)),
    );
    // Draw with it: RGB565, replace, front buffer.
    c.w(
        reg::TEXTURE_MODE,
        10 << 8 | 1 << 12 | 1 << 18 | 1 << 21 | 1 << 27,
    );
    c.w(reg::T_LOD, 0);
    c.w(reg::TEX_BASE_ADDR, 0);
    c.w(reg::FBZ_COLOR_PATH, 1 | 1 << 27);
    c.w(reg::FBZ_MODE, 1 << 9);
    glide_triangle(&mut c, 0, 0, 4);
    assert_eq!(c.pixel(0, 0, 0), c565(255, 0, 0));
    assert_eq!(c.pixel(0, 1, 0), c565(0, 255, 0));
}

/// A quad as a two-triangle strip through the FIFO (type 3, begin then
/// three vertices) with back faces culled: the strip's second triangle
/// winds the other way, and counts as front facing all the same.
#[test]
fn a_culled_strip_draws_both_triangles_of_a_quad() {
    let (mut c, mut put) = fifo_card();
    put(&mut c, 1 | (reg::COLOR1 as u32) << 3 | 1 << 16);
    put(&mut c, 0x00FF_FFFF);
    put(&mut c, 1 | (reg::FBZ_COLOR_PATH as u32) << 3 | 1 << 16);
    put(&mut c, 2);
    put(&mut c, 1 | (reg::FBZ_MODE as u32) << 3 | 1 << 16);
    put(&mut c, 1 << 9);
    // Command 1 (a new strip), 4 vertices, XY only; cull on (bit 23),
    // negative areas (bit 24): the first triangle's is positive.
    put(&mut c, 3 | 1 << 3 | 4 << 6 | 1 << 23 | 1 << 24);
    for (x, y) in [(10.0f32, 10.0f32), (30.0, 10.0), (10.0, 30.0), (30.0, 30.0)] {
        put(&mut c, x.to_bits());
        put(&mut c, y.to_bits());
    }
    let white = c565(255, 255, 255);
    assert_eq!(c.pixel(0, 12, 12), white, "the first triangle");
    assert_eq!(c.pixel(0, 27, 27), white, "the second triangle");
}

/// A fan sent a vertex a packet, as the 3dfx OpenGL renderer sends
/// Quake II's walls (command 1 with the first, command 2 with each
/// next), culled by sign: setup mode bit 18 set culls negative areas
/// and keeps this quad (positive area: x right, y down, clockwise on
/// screen); clear, it culls positive ones and the quad goes.
#[test]
fn fan_culling_goes_by_the_sign_of_the_area() {
    for (negative, drawn) in [(true, true), (false, false)] {
        let (mut c, mut put) = fifo_card();
        put(&mut c, 1 | (reg::COLOR1 as u32) << 3 | 1 << 16);
        put(&mut c, 0x00FF_FFFF);
        put(&mut c, 1 | (reg::FBZ_COLOR_PATH as u32) << 3 | 1 << 16);
        put(&mut c, 2);
        put(&mut c, 1 | (reg::FBZ_MODE as u32) << 3 | 1 << 16);
        put(&mut c, 1 << 9);
        // Fan (bit 22), cull on (bit 23), the sign (bit 24).
        let mode = 1 << 22 | 1 << 23 | u32::from(negative) << 24;
        for (k, (x, y)) in [(10.0f32, 10.0f32), (30.0, 10.0), (30.0, 30.0), (10.0, 30.0)]
            .into_iter()
            .enumerate()
        {
            let cmd = if k == 0 { 1 } else { 2 };
            put(&mut c, 3 | cmd << 3 | 1 << 6 | mode);
            put(&mut c, x.to_bits());
            put(&mut c, y.to_bits());
        }
        let want = if drawn { c565(255, 255, 255) } else { 0 };
        assert_eq!(
            c.pixel(0, 25, 15),
            want,
            "the first triangle, negative {negative}"
        );
        assert_eq!(
            c.pixel(0, 15, 25),
            want,
            "the second triangle, negative {negative}"
        );
    }
}

#[test]
fn the_command_fifo_runs_register_and_vertex_packets() {
    let mut c = card();
    c.w(reg::CMD_FIFO_BASE_ADDR, 0x0010_0000);
    c.w(reg::FBI_INIT7, 0x100);
    let mut at = 0u32;
    let mut put = |c: &mut Voodoo2, v: u32| {
        c.write(0, 0x20_0000 + at * 4, v, !0, &mut []);
        at += 1;
    };
    // Type 1: colour1 then the clip registers, then fbzMode and a
    // fast fill (type 1, one register each).
    put(&mut c, 1 | (reg::COLOR1 as u32) << 3 | 1 << 16);
    put(&mut c, 0x0000_FF00);
    put(
        &mut c,
        1 | (reg::CLIP_LEFT_RIGHT as u32) << 3 | 0x8000 | 2 << 16,
    );
    put(&mut c, 32);
    put(&mut c, 32);
    put(&mut c, 1 | (reg::FBZ_MODE as u32) << 3 | 1 << 16);
    put(&mut c, 0x200);
    put(&mut c, 1 | (reg::FASTFILL_CMD as u32) << 3 | 1 << 16);
    put(&mut c, 0);
    assert_eq!(c.fills, 1);
    assert_eq!(c.pixel(0, 31, 31), c565(0, 255, 0));
    // Type 3: an independent triangle, XY and packed ARGB.
    put(&mut c, 3 | 3 << 6 | 3 << 10 | 1 << 28);
    for (x, y) in [(40.0f32, 40.0f32), (56.0, 40.0), (40.0, 56.0)] {
        put(&mut c, x.to_bits());
        put(&mut c, y.to_bits());
        put(&mut c, 0xFF_FFFFFF);
    }
    assert_eq!(c.triangles, 1);
    assert_eq!(c.pixel(0, 42, 42), 0xFFFF);
    // Type 5: two pixels into the frame buffer.
    c.w(reg::LFB_MODE, 0);
    put(&mut c, 5 | 1 << 3);
    put(&mut c, 100 << 11 | 50 << 1);
    put(&mut c, 0x1234_5678);
    assert_eq!(c.pixel(0, 50, 100), 0x5678);
}

#[test]
fn fog_from_the_table_and_the_y_origin_flip() {
    let mut c = card();
    // Fog: every table entry 255 (full fog colour).
    for k in 0..32 {
        c.w(reg::FOG_TABLE + k, 0xFF00_FF00);
    }
    c.w(reg::FOG_COLOR, 0x0000_00FF);
    c.w(reg::FOG_MODE, 1);
    c.w(reg::FBZ_MODE, 0x200 | 1 << 17);
    // Y origin at 479: y = 0 is the bottom row.
    c.w(reg::FBI_INIT3, 479 << 22);
    let w = |c: &mut Voodoo2| c.wf(reg::S_WB, 0.5);
    for (k, (x, y)) in [(0.0f32, 0.0f32), (8.0, 0.0), (0.0, 8.0)]
        .into_iter()
        .enumerate()
    {
        c.wf(reg::S_VX, x);
        c.wf(reg::S_VY, y);
        c.w(reg::S_ARGB, 0xFF_FF0000);
        w(&mut c);
        c.w(
            if k == 0 {
                reg::S_BEGIN_TRI_CMD
            } else {
                reg::S_DRAW_TRI_CMD
            },
            0,
        );
    }
    assert_eq!(c.pixel(0, 1, 1), 0, "not at the top");
    assert_eq!(
        c.pixel(0, 1, 478),
        c565(0, 0, 255),
        "at the bottom, fogged blue"
    );
}
