//! Which Mac OS a disk image holds: `cargo run -p mac-core --example sysver
//! -- IMAGE...` (raw, Disk Copy 4.2, Apple-partitioned, a bare volume, or a
//! sparse `MCSPARSE` image; see `mac_core::sysver`).

fn main() {
    for path in std::env::args().skip(1) {
        match mac_core::sysver::boot_system_file(std::path::Path::new(&path)) {
            Some(s) => println!("{path}: {s}"),
            None => println!("{path}: no System Folder found"),
        }
    }
}
