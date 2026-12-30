use crate::*;

/// Runs `frames` frames at the share `load` of a frame per 100 MIPS (the
/// host's cost grows with the rate), returning the rate it ends at.
fn settle(p: &mut Pace, mut mips: u32, max: u32, load: f64, frames: u32) -> u32 {
    for _ in 0..frames {
        let took = FRAME_TIME.mul_f64(load * f64::from(mips) / 100.0);
        if let Some(n) = p.next(mips, 100, max, took) {
            mips = n;
        }
    }
    mips
}

/// With room to spare the rate climbs to where the frames take about
/// the target share, never past the processor's clock; when the guest
/// gets heavier it comes down within a few frames; it never goes below
/// the starting rate.
#[test]
fn the_rate_follows_the_host_time_to_spare() {
    let mut p = Pace::new(None);
    // 20% of a frame at 100 MIPS: 350 is 70%, 400 would be 80%.
    assert_eq!(settle(&mut p, 100, 450, 0.20, 600), 350);
    // 52% at 100 (Alpha Centauri's map): 150 is 78%, and it stays.
    assert_eq!(settle(&mut Pace::new(None), 100, 450, 0.52, 600), 150);
    // A light load stops at the clock (450, a multiple of the step).
    assert_eq!(settle(&mut p, 100, 450, 0.05, 1200), 450);
    // Twice as heavy at 300: frames run over, down within three.
    let mut q = Pace::new(None);
    let after = settle(&mut q, 300, 450, 0.40, 3);
    assert_eq!(after, 200);
    // A burst of three very long frames at 450 (compiling, say) costs
    // two steps, not the whole way to the floor.
    let burst = FRAME_TIME.mul_f64(3.0);
    let mut b = Pace::new(None);
    let mut mips = 450;
    for _ in 0..3 {
        if let Some(n) = b.next(mips, 100, 450, burst) {
            mips = n;
        }
    }
    assert_eq!(mips, 350);
    // Far too heavy for long: the floor, within a fifth of a second.
    assert_eq!(settle(&mut q, 450, 450, 2.0, 12), 100);
    assert_eq!(settle(&mut q, 300, 450, 2.0, 60), 100);
    // The G3's clock (266) is not a step: it stops at 250.
    assert_eq!(settle(&mut Pace::new(None), 100, 266, 0.01, 1200), 250);
}

/// A host cost that grows slower than the rate (the Radeon's 3D on the
/// host GPU: Return to Castle Wolfenstein took 57% of a frame at 100
/// MIPS and about 74% at 200): the rate climbs past what scaling the
/// frames would predict, to where they fill the target, and stays.
#[test]
fn the_rate_climbs_by_the_cost_measured_between_two_rates() {
    let run = |base: f64, per100: f64| {
        let mut p = Pace::new(None);
        let (mut mips, mut changes) = (100, 0);
        for _ in 0..1200 {
            let took = FRAME_TIME.mul_f64(base + per100 * f64::from(mips) / 100.0);
            if let Some(n) = p.next(mips, 100, 450, took) {
                mips = n;
                changes += 1;
            }
        }
        (mips, changes)
    };
    // 57% at 100, 74% at 200, 82.5% at 250: 200, in two steps.
    assert_eq!(run(0.40, 0.17), (200, 2));
    // 60% at 100, 70% at 150, 80% at 200: 150, one step.
    assert_eq!(run(0.40, 0.20), (150, 1));
    // 90% at 100 already: nothing to try.
    assert_eq!(run(0.80, 0.10), (100, 0));
}

/// Fast floppies: the SE FDHD's drives read at their real speed, and most
/// of a start from one is reading. With the sectors' frames run flat out,
/// few are left at real time once the first sector is in.
#[test]
fn an_se_fdhd_reading_its_start_up_floppy_is_mostly_run_flat_out() {
    use mac_core::Machine;
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return;
    }
    let (Ok(rom), Ok(sys)) = (
        mac_core::fixtures::read(config::resolve("roms/68000/MacSEFDHD_B306E171.rom")),
        mac_core::fixtures::read(config::resolve("disks/System_6.0.8.dsk")),
    ) else {
        return;
    };
    let mut m = mac_classic::Mac68k::new(mac_classic::Model::SeFdhd, rom, 0x40_0000);
    m.insert_floppy(0, sys);
    let mut rush = crate::pacing::FloppyRush::default();
    let (mut fast, mut real) = (0, 0);
    while !m.finder_running() {
        // (Fast boot runs the frames before the first sector.)
        if m.boot_pacing_done() {
            if rush.busy(m.frames) {
                fast += 1;
            } else {
                real += 1;
            }
        }
        m.step_frame();
        rush.update(m.fd_io, m.frames);
        assert!(m.frames < 9000, "Finder never started");
    }
    println!("flat out {fast} frames, real time {real}");
    assert!(fast > 5 * real, "flat out {fast} frames, real time {real}");
}
