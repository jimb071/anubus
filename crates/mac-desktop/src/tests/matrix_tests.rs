//! The test matrix (docs/test-matrix.md): what its configurations share. Each
//! family's tests are in a module of their own.

use crate::*;
use mac_classic::{Guest68k, Mac68k};
use mac_core::image::framebuffer_png;
use mac_core::Machine;

mod classic;
mod compact;
mod defaults;
mod iici;
mod ppc;
mod quadra;

fn shot(m: &Mac68k, name: &str) {
    let p = std::env::temp_dir().join(format!("matrix-{name}.png"));
    let _ = std::fs::write(p, framebuffer_png(&m.framebuffer()));
}

/// `RawMouse` ($82C): (h, v).
fn mouse(m: &mut Mac68k) -> (i32, i32) {
    (
        i32::from(m.g16(0x82E) as i16),
        i32::from(m.g16(0x82C) as i16),
    )
}

fn run(m: &mut Mac68k, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// Move the pointer to (x, y) with the ADB mouse, closed loop.
fn point(m: &mut Mac68k, x: i32, y: i32) {
    for _ in 0..100 {
        let (h, v) = mouse(m);
        let (dx, dy) = (x - h, y - v);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            return;
        }
        m.mouse_move(
            (dx / 2 + dx.signum()).clamp(-20, 20) as i16,
            (dy / 2 + dy.signum()).clamp(-20, 20) as i16,
        );
        run(m, 4);
    }
    panic!("the pointer did not reach {x},{y}: {:?}", mouse(m));
}

fn click(m: &mut Mac68k, x: i32, y: i32) {
    point(m, x, y);
    m.mouse_button(true);
    run(m, 6);
    m.mouse_button(false);
    run(m, 6);
}

/// The screen's bytes in a rectangle (1-bit, rows of 64 bytes).
fn area(m: &Mac68k, x0: u32, y0: u32, x1: u32, y1: u32) -> Vec<u8> {
    let fb = m.framebuffer();
    (y0..y1)
        .flat_map(|y| {
            let row = (y * fb.stride) as usize;
            fb.data[row + (x0 / 8) as usize..row + (x1 / 8) as usize].to_vec()
        })
        .collect()
}

/// Fraction of black pixels in a rectangle.
fn black(m: &Mac68k, x0: u32, y0: u32, x1: u32, y1: u32) -> f64 {
    let a = area(m, x0, y0, x1, y1);
    let ones: u32 = a.iter().map(|b| b.count_ones()).sum();
    f64::from(ones) / (a.len() * 8) as f64
}

fn finder(m: &mut Mac68k, max: u32) -> u32 {
    let mut f = 0;
    while !m.finder_running() {
        m.step_frame();
        f += 1;
        assert!(f < max, "no Finder after {f} frames");
    }
    f
}

/// Every file under `under` (a path's first parts) in an HFS image:
/// its path below them, its data fork, and its resource fork with bytes
/// 16 to 127 cleared (the Finder writes its own record there as it
/// copies). The Finder's own desktop files are left out.
fn files_under(
    image: &dyn mac_core::hfs_read::Disk,
    under: &[&str],
) -> Vec<(String, Vec<u8>, Vec<u8>)> {
    let v = mac_core::hfs_read::Volume::open(image).expect("an HFS volume");
    let mut out: Vec<_> = v
        .entries()
        .iter()
        .filter(|e| !e.dir)
        .filter_map(|e| {
            let path = v.path(e);
            let rest = path.get(under.len()..)?;
            if !path.iter().zip(under).all(|(a, b)| a == b) {
                return None;
            }
            if rest.len() == 1 && rest[0].starts_with("Desktop") {
                return None;
            }
            let mut rsrc = v.read(e, true).expect("a resource fork");
            rsrc.iter_mut().take(128).skip(16).for_each(|b| *b = 0);
            Some((rest.join("/"), v.read(e, false).expect("a data fork"), rsrc))
        })
        .collect();
    out.sort();
    out
}

fn iici(a: &mut App) -> &mut mac_classic::mac2::MacIIci {
    match &mut a.mac {
        Mac::Iici(m) => m,
        _ => panic!("not an IIci"),
    }
}

fn png(name: &str, w: u32, h: u32, px: &[u32]) {
    let rgba: Vec<[u8; 4]> = px
        .iter()
        .map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 0xFF])
        .collect();
    let path = std::env::temp_dir().join(format!("matrix-{name}.png"));
    let _ = std::fs::write(path, mac_core::image::encode_rgba_png(w, h, &rgba));
}

/// Run `frames` frames of any 68k machine.
fn grun(m: &mut impl mac_core::Machine, frames: u32) {
    for _ in 0..frames {
        m.step_frame();
    }
}

/// The pointer (`RawMouse`, low memory) to (x, y), closed loop, on any
/// 68k machine.
fn gpoint<M: mac_core::Machine + mac_classic::media68k::Guest68k>(m: &mut M, x: i32, y: i32) {
    for _ in 0..100 {
        let (h, v) = (
            i32::from(m.g16(0x82E) as i16),
            i32::from(m.g16(0x82C) as i16),
        );
        let (dx, dy) = (x - h, y - v);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            return;
        }
        m.mouse_move(
            (dx / 2 + dx.signum()).clamp(-20, 20) as i16,
            (dy / 2 + dy.signum()).clamp(-20, 20) as i16,
        );
        grun(m, 2);
    }
}

/// Press at (x0, y0), move to (x1, y1), release: a menu choice or a drag.
fn gdrag<M: mac_core::Machine + mac_classic::media68k::Guest68k>(
    m: &mut M,
    (x0, y0): (i32, i32),
    (x1, y1): (i32, i32),
) {
    gpoint(m, x0, y0);
    m.mouse_button(true);
    grun(m, 30);
    gpoint(m, x1, y1);
    grun(m, 10);
    m.mouse_button(false);
}

/// The main screen's picture as 0RGB pixels, and its width.
fn gpicture(m: &impl mac_core::Machine) -> (Vec<u32>, usize) {
    let mut px = Vec::new();
    let f = m.color_frame().expect("a colour picture");
    f.to_xrgb(&mut px);
    (px, f.width as usize)
}
