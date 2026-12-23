//! Hot-insert a floppy into the IIci and list the mounted volumes.
//!   FLOPPY=disks/X.dsk cargo run --release -p mac-classic --example iici_floppy
use mac_classic::mac2::MacIIci;
use mac_core::Machine;
fn vols(m: &MacIIci) -> Vec<(String, u16)> {
    let mut out = Vec::new();
    let mut v = m.bus.l32(0x356) & 0xFF_FFFF; // VCBQHdr.qHead is at $356+2
    let mut v2 = m.bus.l32(0x358) & 0xFF_FFFF;
    let _ = &mut v;
    for _ in 0..16 {
        if v2 == 0 || v2 >= 0x80_0000 {
            break;
        }
        let n = m.bus.l8(v2 + 44) as usize;
        let name: String = (0..n.min(27))
            .map(|i| m.bus.l8(v2 + 45 + i as u32) as char)
            .collect();
        out.push((name, m.bus.l16(v2 + 78)));
        v2 = m.bus.l32(v2) & 0xFF_FFFF;
    }
    out
}
fn main() {
    let rom = std::fs::read("roms/68020-68030/MacIIci_368CADFE.rom").unwrap();
    let hda = std::fs::read("disks/System_7.0.1.hda").unwrap();
    let mut m = MacIIci::new(rom, 8 << 20);
    m.bus.scsi.attach_disk(0, hda);
    for _ in 0..6000 {
        m.step_frame();
    }
    println!("before: {:?}", vols(&m));
    let img = std::fs::read(std::env::var("FLOPPY").unwrap()).unwrap();
    println!("insert ok: {}", m.insert_floppy_now(1, img));
    for f in 0..600 {
        m.step_frame();
        if f % 100 == 99 {
            println!(
                "+{f}: {:?} fd_io {:?} ctl {:?}",
                vols(&m),
                m.fd_io,
                m.control_log
            );
        }
    }
}
