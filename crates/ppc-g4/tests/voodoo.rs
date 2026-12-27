//! 3dfx cards under Mac OS 9.2.2 on the Sawtooth G4, started from a disk
//! made for the test: the System Folder of an installed Mac OS 9.2.2
//! (`G4_SYSTEM_DISK`, default `disks/G4_9.2.2_Sparse_2047MB_ID0.hda`, read
//! only) with the cards' extensions added to its Extensions folder, packed
//! into a new HFS volume (its System Folder blessed) behind that disk's
//! ATA driver partitions. The extensions are the ones unpacked into
//! `disks/Macintosh/Drivers/3dfx/` (MacVoodoo's for the Voodoo4/5,
//! 3dfx's Voodoo2 beta 5 for the Voodoo2). Skipped without the disk, the
//! extensions or the cards' ROMs, and in debug builds.

use std::path::{Path, PathBuf};

use mac_core::hfs_tree::{TreeDir, TreeFile};

/// Two tests at a time: each holds a start-up disk of 70 to 480 MB (Quake
/// II's) and a 256 MB machine.
static ROOM: [std::sync::Mutex<()>; 2] = [const { std::sync::Mutex::new(()) }; 2];

fn two_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::TryLockError::{Poisoned, WouldBlock};
    loop {
        for place in &ROOM {
            match place.try_lock() {
                Ok(held) => return held,
                Err(Poisoned(e)) => return e.into_inner(),
                Err(WouldBlock) => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The lit pictures of the demo a Quake II test looks at before it stops:
/// the last one is checked. (The demo is well under way at the fourth; with
/// `G4_SHOTS`, which saves them, twelve.)
fn demo_pictures() -> u32 {
    if std::env::var_os("G4_SHOTS").is_some() {
        12
    } else {
        4
    }
}

fn repo(rel: &str) -> PathBuf {
    mac_core::fixtures::locate(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
}

fn drivers() -> PathBuf {
    repo("disks/Macintosh/Drivers/3dfx")
}

/// A file from a MacBinary image.
fn macbinary(path: &Path) -> Option<TreeFile> {
    let bytes = mac_core::fixtures::read(path).ok()?;
    let mb = mac_core::macbinary::decode(&bytes, true)?;
    Some(TreeFile {
        name: mac_core::hfs_read::mac_roman(&mb.name),
        file_type: mb.file_type,
        creator: mb.creator,
        flags: mb.flags,
        created: mb.created,
        modified: mb.modified,
        data: mb.data,
        rsrc: mb.rsrc,
    })
}

/// A file from its data fork and a `.rsrc` file beside it.
fn forks(path: &Path, file_type: &[u8; 4], creator: &[u8; 4]) -> Option<TreeFile> {
    let data = mac_core::fixtures::read(path).ok()?;
    let mut rsrc_path = path.as_os_str().to_owned();
    rsrc_path.push(".rsrc");
    let rsrc = std::fs::read(&rsrc_path).unwrap_or_default();
    Some(TreeFile {
        name: path.file_name()?.to_string_lossy().into_owned(),
        file_type: *file_type,
        creator: *creator,
        flags: 0,
        created: 0,
        modified: 0,
        data,
        rsrc,
    })
}

/// A start-up disk: the installed system's System Folder with `extensions`
/// added, packed into a new blessed HFS volume behind the source disk's ATA
/// driver partitions.
fn system_disk(extensions: Vec<TreeFile>) -> Option<Vec<u8>> {
    system_disk_with(extensions, |_| {})
}

/// [`system_disk`], letting `edit` change the System Folder before it is
/// packed.
fn system_disk_with(extensions: Vec<TreeFile>, edit: impl FnOnce(&mut TreeDir)) -> Option<Vec<u8>> {
    let src = std::env::var_os("G4_SYSTEM_DISK")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo("disks/G4_9.2.2_Sparse_2047MB_ID0.hda"));
    if !mac_core::fixtures::exists(&src) {
        return None;
    }
    let image = mac_core::sparse::SparseImage::open_read_only(&src).ok()?;
    let vol = mac_core::hfs_read::Volume::open(&image).ok()?;
    let id = vol.children(2).find(|e| e.name == "System Folder")?.id;
    let tmp_scratch = mac_core::fixtures::ScratchDir::new("voodoo-system");
    let tmp = tmp_scratch.path().to_path_buf();
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).ok()?;
    mac_core::hfs_read::export(&vol, &[id], &tmp);
    let (mut system, _) = mac_core::hostpack::load_folder(&tmp.join("System Folder")).ok()?;
    let _ = std::fs::remove_dir_all(&tmp);
    system.name = "System Folder".into();
    let ext = system.dirs.iter_mut().find(|d| d.name == "Extensions")?;
    ext.files.extend(extensions);
    edit(&mut system);
    let root = TreeDir {
        name: "Voodoo Test".into(),
        files: Vec::new(),
        dirs: vec![system],
    };
    let mut hfs = mac_core::hfs_tree::build_tree_free("Voodoo Test", &root, 0, 64 << 20).ok()?;
    drop(root);
    // The Mac OS starts only from a volume with boot blocks ('LK'): the
    // source volume's, which the builder leaves out.
    hfs[..1024].copy_from_slice(&boot_blocks(&image)?);
    let head = mac_core::hda::ata_driver_head_of_file(&src)?;
    let disk = mac_core::hda::build_hda_on_head(&head, &hfs, "Voodoo Test").ok()?;
    if let Some(path) = std::env::var_os("VOODOO_DISK_OUT") {
        std::fs::write(path, &disk).unwrap();
    }
    Some(disk)
}

/// The boot blocks (the first 1024 bytes) of the first `Apple_HFS`
/// partition of a partitioned disk.
fn boot_blocks(disk: &mac_core::sparse::SparseImage) -> Option<[u8; 1024]> {
    let mut block = [0u8; 512];
    for n in 1..64u64 {
        disk.read_at(n * 512, &mut block).ok()?;
        if &block[..2] != b"PM" {
            break;
        }
        if &block[48..57] == b"Apple_HFS" {
            let start = u64::from(u32::from_be_bytes(block[8..12].try_into().ok()?));
            let mut bb = [0u8; 1024];
            disk.read_at(start * 512, &mut bb).ok()?;
            return (&bb[..2] == b"LK").then_some(bb);
        }
    }
    None
}

/// A menu bar in an XRGB picture `w` wide: its bottom line (row 19) nearly
/// all dark, the bar above it (row 4) mostly light.
fn has_menu_bar(w: u32, px: &[u32]) -> bool {
    let row = |y: u32| px.get((y * w) as usize..((y + 1) * w) as usize);
    let (Some(line), Some(bar)) = (row(19), row(4)) else {
        return false;
    };
    let dark = |p: &&u32| **p & 0xFF_FFFF < 0x30_3030;
    line.iter().filter(dark).count() > (w as usize) * 95 / 100
        && bar.iter().filter(|p| !dark(p)).count() > (w as usize) / 2
}

/// The Finder's menu bar on the built-in Rage 128 or on a PCI card's
/// screen (the Mac OS puts it on whichever display it makes the main one).
fn menu_bar(m: &ppc_g4::Sawtooth) -> bool {
    if let Some((w, _, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) {
        if m.bus.rage.as_ref().is_some_and(|r| r.mode().is_some()) && has_menu_bar(w, &px) {
            return true;
        }
    }
    let mut out = Vec::new();
    matches!(m.bus.bridges[1].slots.second_screen(&mut out), Some(Some((w, _))) if has_menu_bar(w, &out))
}

fn save(name: &str, w: u32, h: u32, px: &[u32]) {
    if let Some(dir) = std::env::var_os("G4_SHOTS") {
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in px {
            ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        std::fs::write(PathBuf::from(dir).join(name), ppm).unwrap();
    }
}

/// A G4 with `card` (and its ROM) in slot 4 and `disk` on the ATA bus, not
/// yet started.
fn g4_boot(card: &str, card_rom: Option<Vec<u8>>, disk: Vec<u8>) -> ppc_g4::Sawtooth {
    g4_boot_on(card, card_rom, disk, true)
}

/// [`g4_boot`], with or without the AGP Rage 128 (without it the card is
/// the only display, so the Mac OS's main screen).
fn g4_boot_on(
    card: &str,
    card_rom: Option<Vec<u8>>,
    disk: Vec<u8>,
    rage: bool,
) -> ppc_g4::Sawtooth {
    let rom = mac_core::fixtures::read(repo("roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom"))
        .expect("the G4 ROM");
    let mut m = ppc_g4::Sawtooth::new(256);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    let c = mac_devices::pci::Card::by_name(card).unwrap();
    assert!(m.insert_pci_card_with_rom("4", c, card_rom));
    assert!(m.sync_slot_probe());
    if rage {
        m.bus.attach_rage128_as(0x524C);
    }
    m.attach_disk(0, 0, disk);
    m
}

/// [`g4_boot`], started to the Finder.
fn g4_with(card: &str, card_rom: Option<Vec<u8>>, disk: Vec<u8>) -> ppc_g4::Sawtooth {
    finder(g4_boot(card, card_rom, disk), card)
}

/// Run `m` to the Finder's menu bar on either screen, then 3 G more.
fn finder(m: ppc_g4::Sawtooth, card: &str) -> ppc_g4::Sawtooth {
    let mut m = m;
    let mut at = 0;
    while !menu_bar(&m) {
        if at >= 20_000 {
            if let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) {
                save(&format!("{card}-stuck.ppm"), w, h, &px);
            }
            panic!("no Finder after {at} M instructions (pc {:08x})", m.cpu.pc);
        }
        m.run(250_000_000);
        at += 250;
    }
    eprintln!("{card}: the Finder after {at} M instructions");
    m.run(3_000_000_000);
    m
}

fn skip_debug() -> bool {
    if cfg!(debug_assertions) {
        mac_core::fixtures::skip("debug build (run with --release)");
        return true;
    }
    false
}

fn expansion_rom(card: &str) -> Option<Vec<u8>> {
    let info = mac_devices::pci::Card::info(card)?;
    let found = info.find_rom(&repo("roms").join(mac_core::pci_rom::EXPANSION_DIR));
    if found.is_none() {
        mac_core::fixtures::skip(&format!(
            "missing the expansion ROM for the {card} card (roms/PowerPC/expansion)"
        ));
    }
    found.map(|f| f.1)
}

/// A Voodoo4 or Voodoo5 with its MacVoodoo ROM in slot 4 and MacVoodoo's
/// extensions (`3dfx Graphics Accelerator`, Glide 2.x/3.x, the OpenGL
/// renderer, RAVE) in the System Folder. Open Firmware runs the card's
/// FCode (640x480 at 8 bits); then the Mac OS driver opens the card: it
/// writes 1 to I/O register 38 and needs bit 22 back, finds the monitor
/// through the VGA ports in the card's PCI I/O space (the blank bit, the
/// DAC's sense comparator), sets the desktop (32 bits a pixel), loads the
/// colour table and runs on the vertical sync's falling-edge interrupt.
/// The Mac OS reaches the Finder on the Rage 128 with the card as a second
/// screen. Not yet: a picture on it (QuickDraw draws through the card's
/// command FIFO, not modelled; see `docs/ppc-g4.md`). `G4_SHOTS` saves
/// both screens.
#[test]
fn mac_os_opens_the_voodoo4_and_voodoo5_driver() {
    if skip_debug() {
        return;
    }
    let _room = two_at_a_time();
    let Some(files) = macvoodoo_extensions() else {
        return;
    };
    let Some(disk) = system_disk(files) else {
        mac_core::fixtures::skip(
            "missing an installed Mac OS 9.2.2 disk for the system (G4_SYSTEM_DISK)",
        );
        return;
    };
    for card in ["voodoo4", "voodoo5"] {
        let Some(card_rom) = expansion_rom(card) else {
            continue;
        };
        let mut m = g4_boot(card, Some(card_rom), disk.clone());
        // Past where the Finder came up before the driver opened (8.5 G).
        m.run(16_000_000_000);
        if let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) {
            save(&format!("{card}-rage.ppm"), w, h, &px);
        }
        let mut out = Vec::new();
        let shot = m.bus.bridges[1].slots.second_screen(&mut out);
        if let Some(Some((w, h))) = shot {
            save(&format!("{card}-second.ppm"), w, h, &out);
        }
        let Some(mac_devices::pci::Card::Vsa(v)) = m.pci_card("4") else {
            panic!("the card");
        };
        use mac_devices::vsa100::io;
        let lit = (0..512).filter(|&i| v.palette(i) != 0).count();
        eprintln!(
            "{card}: {} reads, {} writes; vidProcCfg {:08x}, screen {:08x}, {lit} colour table entries lit; picture {shot:?}",
            v.reads,
            v.writes,
            v.io(io::VID_PROC_CFG),
            v.io(io::VID_SCREEN_SIZE)
        );
        let start = v.io(io::VID_DESKTOP_START_ADDR) as usize;
        let drawn = v.mem[start..start + 2560 * 480].iter().any(|&b| b != 0);
        eprintln!(
            "{card}: desktop at {start:x}, stride {:x}, drawn {drawn}; command FIFO writes {}, 2D register writes {}",
            v.io(io::VID_DESKTOP_OVERLAY_STRIDE),
            v.fifo_writes,
            v.r2d_writes
        );
        eprintln!(
            "{card}: command FIFO packets run {}, 2D commands by number {:?}",
            v.cmd_packets, v.commands_2d
        );
        assert!(
            v.writes > 100_000,
            "{card}: the driver opened and loads the colour table"
        );
        assert_eq!(
            v.io(io::REG_38) & 1,
            1,
            "{card}: the driver's register 38 handshake"
        );
        assert_ne!(
            v.io(io::VID_PROC_CFG) & 0x80,
            0,
            "{card}: the desktop on (the monitor found)"
        );
        assert!(menu_bar(&m), "{card}: the Finder, on the Rage 128");
        // The desktop on the card: the Mac OS pattern's purple nearly
        // everywhere (blue over red), drawn through the command FIFO.
        let purple = out
            .iter()
            .filter(|&&p| (p & 0xFF) > 0x80 && (p & 0xFF) > (p >> 16 & 0xFF))
            .count();
        assert!(
            purple > out.len() * 3 / 4,
            "{card}: the desktop on the card ({purple} of {} pixels)",
            out.len()
        );
    }
}

/// MacVoodoo's extensions for the Voodoo3/4/5 (`3dfx Graphics
/// Accelerator`, Glide 2.x and 3.x, its 3dfx OpenGL Renderer 1.1.3, RAVE),
/// from the MacBinary files in `MacVoodoo.smi volume/parts`.
fn macvoodoo_extensions() -> Option<Vec<TreeFile>> {
    let parts = drivers().join("MacVoodoo.smi volume/parts");
    let names = [
        "3dfx Graphics Accelerator.bin",
        "3dfx GlideLib2.x.bin",
        "3dfx GlideLib3.x.bin",
        "3dfx OpenGL Renderer.bin",
        "3Dfx Rave.bin",
    ];
    let files: Option<Vec<TreeFile>> = names.iter().map(|n| macbinary(&parts.join(n))).collect();
    if files.is_none() {
        mac_core::fixtures::skip(
            "MacVoodoo's extensions not unpacked in disks/Macintosh/Drivers/3dfx",
        );
    }
    files
}

/// Finder flag: invisible.
const INVISIBLE: u16 = 0x4000;

/// Quake II for the Mac (1999), installed: the application and libraries
/// unpacked from the CD's installer into `disks/Macintosh/.../Quake2-Mac-1999/
/// unpacked/Quake 2` (MacBinary; see `docs/ppc-g4.md`) and the CD's
/// `baseq2` paks from `Quake2.iso`. Set up for the OpenGL renderer and the
/// first demo: `config.cfg` selects `vid_ref gl`, and `autoexec.cfg`
/// replaces the start-up demo loop (`d1`, which begins with a cinematic the
/// install leaves on the CD) with `demo1.dm2`. Returns the folder's files
/// and its `baseq2`, for Startup Items.
fn quake2() -> Option<(Vec<TreeFile>, TreeDir)> {
    let base = repo("disks/Macintosh/Games/Quake2-Mac-1999");
    let iso = base.join("Quake2.iso");
    let installed = base.join("unpacked/Quake 2");
    if !mac_core::fixtures::exists(&iso) || !installed.is_dir() {
        return None;
    }
    let (mut q2, _) = mac_core::hostpack::load_folder(&installed).ok()?;
    let cd = mac_core::hfs_read::open_file(&iso).ok()?;
    let vol = mac_core::hfs_read::Volume::open(cd.as_ref()).ok()?;
    let dir = |parent: u32, name: &str| vol.children(parent).find(|e| e.name == name).map(|e| e.id);
    let cd_base = dir(dir(2, "Quake2InstallData")?, "baseq2")?;
    let baseq2 = q2.dirs.iter_mut().find(|d| d.name == "baseq2")?;
    for e in vol.children(cd_base).filter(|e| e.name.ends_with(".pak")) {
        baseq2.files.push(TreeFile {
            name: e.name.clone(),
            file_type: e.file_type,
            creator: e.creator,
            flags: 0,
            created: e.created,
            modified: e.modified,
            data: vol.read(e, false)?,
            rsrc: Vec::new(),
        });
    }
    let config = baseq2.files.iter_mut().find(|f| f.name == "config.cfg")?;
    let renderer = std::env::var("Q2_REF").unwrap_or_else(|_| "gl".into());
    let text = String::from_utf8_lossy(&config.data)
        .replace("set vid_ref \"soft\"", &format!("set vid_ref \"{renderer}\""))
        // `logfile 2`: the console to `qconsole.log`, flushed line by line,
        // from before the renderer starts (`autoexec.cfg` runs after it).
        + "set logfile \"2\"\r\n";
    // `Q2_GL_MODE`: the OpenGL renderer's mode (3 is 640x480, 4 800x600,
    // 6 1024x768); the file as installed has none and the renderer takes 3.
    // A test asks for one through `GL_MODE`.
    let mode = match GL_MODE.get() {
        0 => std::env::var("Q2_GL_MODE").ok(),
        n => Some(n.to_string()),
    };
    let text = match mode {
        Some(mode) => text + &format!("set gl_mode \"{mode}\"\r\n"),
        None => text,
    };
    config.data = text.into_bytes();
    baseq2.files.push(TreeFile {
        name: "autoexec.cfg".into(),
        file_type: *b"TEXT",
        creator: *b"ttxt",
        flags: 0,
        created: 0,
        modified: 0,
        data: b"alias d1 \"demomap demo1.dm2\"\r\n".to_vec(),
        rsrc: Vec::new(),
    });
    let baseq2 = q2
        .dirs
        .remove(q2.dirs.iter().position(|d| d.name == "baseq2")?);
    // The Finder opens everything in Startup Items: hide the libraries so
    // that only the application starts.
    for f in &mut q2.files {
        if f.file_type != *b"APPL" {
            f.flags |= INVISIBLE;
        }
    }
    Some((q2.files, baseq2))
}

/// Quake II's console log (`baseq2/qconsole.log`, in Startup Items), read
/// from the start-up disk as the Mac OS left it.
fn quake_console(m: &ppc_g4::Sawtooth) -> Option<String> {
    startup_items_file(m, &["baseq2", "qconsole.log"])
}

/// A text file under Startup Items on the start-up disk as the Mac OS
/// left it (`path` from there).
fn startup_items_file(m: &ppc_g4::Sawtooth, path: &[&str]) -> Option<String> {
    let image = m.bus.keylargo.ata[0].ata.drives[0]
        .as_ref()?
        .image
        .as_ref()?;
    let vol = mac_core::hfs_read::Volume::open(image).ok()?;
    let mut id = 2;
    for name in ["System Folder", "Startup Items"].iter().chain(path) {
        id = vol.children(id).find(|e| e.name == *name)?.id;
    }
    let data = vol.read(vol.entry(id)?, false)?;
    Some(String::from_utf8_lossy(&data).replace('\r', "\n"))
}

/// Where the Voodoo2 beta 5 "3dfx OpenGL Renderer" reads the GL name of a
/// texture from the engine's texture object (`lwz rD,0x20(rA)` after
/// loading the object from the plug-in record's +0x1C): code-section
/// offsets of those loads (the code section starts at 2368 in the file).
/// Mac OS 9.2.2's OpenGLEngine 1.2.4 keeps the name at +0x24 (+0x20 holds
/// 1.0), so every texture lands under one key and none is ever found at
/// draw time (see docs/ppc-g4.md).
const RENDERER_NAME_LOADS: [usize; 12] = [
    0x6AAC, 0x6B04, 0x6B58, 0x6BB0, 0xA194, 0x192B8, 0x1937C, 0x19508, 0x19520, 0x19A98, 0x19AB4,
    0x19B8C,
];

/// The same loads in MacVoodoo's "3dfx OpenGL Renderer" 1.1.3 (code
/// section at 2480 in the file): the texture lookup (one function, `6EA4`,
/// where the beta 5 renderer had four copies inline and a fifth for the
/// default texture), the chain search when a texture is deleted, and
/// three places a texture object's name is passed on. Found by following
/// each register loaded from +0x1C to its +0x20 loads; it reads +0x24
/// nowhere.
const MACVOODOO_NAME_LOADS: [usize; 5] = [0x6EB8, 0x19CF8, 0x19E8C, 0x1A208, 0x1A24C];

/// Make the renderer on the test disk read the texture name at +0x24:
/// `loads` are code-section offsets of `lwz rD,0x20(rA)`, the section at
/// `code` in the file.
fn patch_name_loads(files: &mut [TreeFile], code: usize, loads: &[usize]) {
    let r = files
        .iter_mut()
        .find(|f| f.name == "3dfx OpenGL Renderer")
        .expect("the renderer");
    for at in loads {
        let o = code + at + 2;
        assert_eq!(r.data[o..o + 2], [0, 0x20], "the load at {at:x}");
        r.data[o + 1] = 0x24;
    }
}

/// The start-up disk for Quake II on the Voodoo2: the Voodoo2 extensions,
/// no ATI OpenGL renderer, Quake II in Startup Items. `None` (with the
/// reason given) when something it needs is missing. With
/// `Q2_PATCH_RENDERER` set, the copy of the renderer on the disk reads the
/// texture name at +0x24 ([`RENDERER_NAME_LOADS`]), and Quake II draws
/// textured.
fn quake2_disk() -> Option<Vec<u8>> {
    let mut files = voodoo2_extensions()?;
    if std::env::var_os("Q2_PATCH_RENDERER").is_some() {
        patch_name_loads(&mut files, 2368, &RENDERER_NAME_LOADS);
    }
    quake2_disk_with(files)
}

/// The start-up disk for Quake II on the Voodoo4/5: MacVoodoo's
/// extensions, its renderer patched to find textures under Mac OS 9.2.2
/// ([`MACVOODOO_NAME_LOADS`]), no ATI OpenGL renderer, Quake II in Startup
/// Items. `VOODOO_DISK_OUT` writes it out (for the app's test profile).
fn quake2_macvoodoo_disk() -> Option<Vec<u8>> {
    let mut files = macvoodoo_extensions()?;
    patch_name_loads(&mut files, 2480, &MACVOODOO_NAME_LOADS);
    quake2_disk_with(files)
}

/// The system with `files` in its Extensions folder, without ATI's
/// OpenGL renderer, Quake II in Startup Items.
fn quake2_disk_with(files: Vec<TreeFile>) -> Option<Vec<u8>> {
    let Some((q2_files, baseq2)) = quake2() else {
        mac_core::fixtures::skip(
            "Quake II not unpacked (disks/Macintosh/Games/Quake2-Mac-1999/unpacked, Quake2.iso)",
        );
        return None;
    };
    let disk = system_disk_with(files, |system| {
        // Without ATI's renderer: AGL picks it for the Rage 128's display
        // (Quake II draws through DrawSprocket in a window on it), and the
        // Rage 128's 3D engine is not what this test is about.
        let ext = system
            .dirs
            .iter_mut()
            .find(|d| d.name == "Extensions")
            .unwrap();
        ext.files.retain(|f| f.name != "OpenGLRendererATI");
        let items = system
            .dirs
            .iter_mut()
            .find(|d| d.name == "Startup Items")
            .unwrap();
        items.files.extend(q2_files);
        items.dirs.push(baseq2);
    });
    if disk.is_none() {
        mac_core::fixtures::skip(
            "missing an installed Mac OS 9.2.2 disk for the system (G4_SYSTEM_DISK)",
        );
    }
    disk
}

/// The Voodoo2 under Quake II: a start-up disk with the Voodoo2 extensions
/// and Quake II in Startup Items, set for OpenGL and the first demo. The
/// Mac OS reaches the Finder, Quake II starts, AGL picks the 3dfx OpenGL
/// renderer, Glide sizes and sets up the card, and the demo draws through
/// the command FIFO (depth clears by the 2D engine's fill, one swap a
/// frame); the picture comes through the pass-through, mostly lit. The
/// renderer as shipped finds none of its textures under Mac OS 9.2.2's
/// OpenGL 1.2.4 and draws everything untextured; `Q2_PATCH_RENDERER` runs
/// it with the texture name read where that engine keeps it, and the
/// picture is textured (see `quake2_disk` and `docs/ppc-g4.md`).
/// `G4_SHOTS` (a folder) saves the pass-through and the main screen along
/// the way; `Q2_ROUNDS` (default 120) bounds the run, in rounds of 500 M
/// instructions; it stops after [`demo_pictures`]. `VOODOO2_RASTER` (`render`,
/// `compute`) draws on the host GPU.
#[test]
fn quake2_draws_through_the_voodoo2() {
    if skip_debug() {
        return;
    }
    let _room = two_at_a_time();
    let Some(disk) = quake2_disk() else {
        return;
    };
    let mut m = g4_with("voodoo2", None, disk);
    let rounds: u32 = std::env::var("Q2_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let mut out = Vec::new();
    let mut shots = 0;
    let mut lit = 0.0;
    if let Some(mac_devices::pci::Card::Voodoo2(v)) = m.pci_card("4") {
        eprintln!(
            "rasteriser: {} ({:?})",
            v.raster_description(),
            v.raster_note
        );
    }
    for round in 0..rounds {
        m.run(500_000_000);
        let shot = m.bus.bridges[1].slots.passthrough(&mut out);
        let pc = m.cpu.pc;
        let Some(mac_devices::pci::Card::Voodoo2(v)) = m.pci_card("4") else {
            panic!("the card");
        };
        eprintln!(
            "round {round}: {} writes, {} triangles, {} pixels, {} fills, {} swaps, pass-through {shot:?}, pc {pc:08x}",
            v.writes, v.triangles, v.pixels, v.fills, v.swaps
        );
        let swaps = v.swaps;
        if round % 4 == 3 {
            if let Some((w, h, px)) = m.bus.rage.as_ref().and_then(|r| r.frame_xrgb()) {
                save(&format!("q2-main-{round:03}.ppm"), w, h, &px);
            }
        }
        if let Some((w, h)) = shot {
            if swaps > 0 {
                save(&format!("q2-voodoo-{round:03}.ppm"), w, h, &out);
                lit = out.iter().filter(|&&p| p & 0xFF_FFFF != 0).count() as f64 / out.len() as f64;
                // (The game swaps while it still loads, in the dark.)
                shots += u32::from(lit > 0.5);
                if shots >= demo_pictures() {
                    break;
                }
            }
        }
    }
    if let Some(log) = quake_console(&m) {
        eprintln!("qconsole.log:\n{log}");
    }
    let Some(mac_devices::pci::Card::Voodoo2(v)) = m.pci_card("4") else {
        panic!("the card");
    };
    eprintln!("{}", v.describe());
    for d in v.drawn.iter().rev().take(4).rev() {
        eprintln!("   {d:x?}");
    }
    for e in v.events.iter().rev().take(8).rev() {
        eprintln!("   {e}");
    }
    assert!(v.triangles > 0, "Quake II drew triangles on the Voodoo2");
    assert!(v.swaps > 0, "Quake II swapped the Voodoo2's buffers");
    assert!(shots > 0, "the pass-through showed the Voodoo2's picture");
    assert!(
        lit > 0.5,
        "the picture is the 3D view ({:.0}% lit)",
        lit * 100.0
    );
}

/// What a VSA-100 card has been sent (bring-up diagnostics).
fn vsa_report(v: &mac_devices::vsa100::Vsa100) {
    use mac_devices::vsa100::io;
    let t = &v.traffic;
    let e = v.engine();
    eprintln!(
        "3D engine: {} triangles, {} pixels, {} fills, {} swaps; vidProcCfg {:08x}, desktop at {:x}, stride {:x}",
        e.triangles,
        e.pixels,
        e.fills,
        e.swaps,
        v.io(io::VID_PROC_CFG),
        v.io(io::VID_DESKTOP_START_ADDR),
        v.io(io::VID_DESKTOP_OVERLAY_STRIDE)
    );
    let (unpacks, packs, runs) = e.raster_copies();
    if unpacks > 0 {
        eprintln!(
            "render backend: {runs} runs of triangles; {unpacks} rectangles into the targets, {packs} back, over {} swaps",
            e.swaps
        );
    }
    for d in e.drawn.iter().rev().take(3).rev() {
        eprintln!("   {d:x?}");
    }
    eprintln!(
        "packets by type {:?}; FIFO area writes by hole counting {:?}; packets 5 by space {:?}",
        t.packets, t.fifo_area_writes, t.packet5_spaces
    );
    eprintln!(
        "command FIFO registers written (offset: count): {:x?}",
        t.cmd
    );
    eprintln!("3D registers written (offset from 200000: count, last value):");
    for (off, (n, last)) in &t.r3d {
        eprintln!("   {off:06x}: {n:>9} {last:08x}");
    }
    if !t.elsewhere.is_empty() {
        eprintln!(
            "BAR 0 pages not decoded (reads, writes): {:x?}",
            t.elsewhere
        );
    }
}

/// A Voodoo5's second chip after a run: MacVoodoo's driver must have set
/// it up (function 1's windows placed, its memory timing copied from the
/// master's through the shared I/O window). Whether the renderer then
/// had the two chips share the picture (`sliCtrl` on both, the second
/// snooping the master's windows) is reported; when it did, both must
/// have drawn every triangle.
fn second_chip_report(card: &str, v: &mac_devices::vsa100::Vsa100) {
    use mac_devices::voodoo2::reg::SLI_CTRL;
    use mac_devices::vsa100::{cfg, io};
    let Some(s) = v.slave() else {
        assert_ne!(card, "voodoo5", "a Voodoo5 has a second chip");
        return;
    };
    let sli = |c: &mac_devices::vsa100::Vsa100| c.engine().reg_value(SLI_CTRL);
    eprintln!(
        "second chip: {} reads, {} writes; cfgInitEnable {:08x}, cfgPciDecode {:08x}, dramInit1 {:08x}; sliCtrl {:08x} (master {:08x}), cfgVideoCtrl0 {:08x}; {} triangles, {} fills",
        s.reads,
        s.writes,
        s.cfg_reg(cfg::INIT_ENABLE),
        s.cfg_reg(cfg::PCI_DECODE),
        s.io(io::DRAM_INIT1),
        sli(s),
        sli(v),
        v.cfg_reg(cfg::VIDEO_CTRL0),
        s.engine().triangles,
        s.engine().fills,
    );
    assert!(
        s.cfg_reg(0x10) != 0 && s.io(io::DRAM_INIT1) != 0,
        "{card}: the driver set the second chip up"
    );
    if sli(v) & sli(s) & 1 << 26 != 0 {
        assert_eq!(
            s.engine().triangles,
            v.engine().triangles,
            "{card}: both chips drew the picture"
        );
    } else {
        eprintln!("{card}: the renderer drew with the master alone (scan-line interleaving off)");
    }
}

/// Distinct colours in a picture (an untextured, flat-shaded one has few).
fn colours(px: &[u32]) -> usize {
    let mut seen: Vec<u32> = px.iter().map(|p| p & 0xFF_FFFF).collect();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

/// Quake II on a VSA-100 card (`voodoo4`, `voodoo5`) with MacVoodoo's
/// extensions and its renderer patched to find its textures
/// ([`quake2_macvoodoo_disk`]). The card is the only display (no AGP Rage
/// 128; with two, DrawSprocket asks which to use, `Q2_RAGE` keeps it):
/// AGL picks MacVoodoo's renderer ("3dfx Voodoo 3"), Glide writes command
/// FIFO 0 by hole counting, the 3D engine draws 15-bit tiled buffers and
/// a swap shows the next through the overlay. Saves the card's screen
/// (`G4_SHOTS`) and `captures/quake2-<card>-textured-<rasteriser>.ppm`
/// (the picture checked, the round it is from in a comment); reports what
/// the card was sent. `Q2_ROUNDS` (default 40) bounds the run in rounds of
/// 500 M instructions; it stops at a lit, shaded picture past round 15
/// (the demo under way). Textured is checked on the triangles: most are
/// drawn with texturing on. `VOODOO2_RASTER` (`compute`, `render`) draws
/// on the host GPU; the picture is then compared with the CPU's from the
/// same round, when a run on the CPU left one.
fn quake2_draws_through_a_vsa100(card: &str) {
    if skip_debug() {
        return;
    }
    let _room = two_at_a_time();
    let Some(card_rom) = expansion_rom(card) else {
        return;
    };
    let Some(disk) = quake2_macvoodoo_disk() else {
        return;
    };
    let rage = std::env::var_os("Q2_RAGE").is_some();
    let mut m = finder(g4_boot_on(card, Some(card_rom), disk, rage), card);
    let rounds: u32 = std::env::var("Q2_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let mut out = Vec::new();
    let mut best: Option<(usize, f64, u32, u32, Vec<u32>, u32)> = None;
    let raster = match m.pci_card("4") {
        Some(mac_devices::pci::Card::Vsa(v)) => {
            eprintln!(
                "rasteriser: {} ({:?})",
                v.raster_description(),
                v.raster_note()
            );
            v.raster_backend()
        }
        _ => panic!("the card"),
    };
    // `Q2_BENCH`: each round's host time and rate, and what the JIT's
    // counters gained in it (thousands; those under 100,000 left out).
    let bench = std::env::var_os("Q2_BENCH").is_some();
    let mut counts = m.cpu.jit_counts();
    let mut stats = m.cpu.jit_stats().unwrap_or_default();
    for round in 0..rounds {
        let t = std::time::Instant::now();
        m.run(500_000_000);
        if bench {
            let secs = t.elapsed().as_secs_f64();
            let now = m.cpu.jit_counts();
            let gained: Vec<String> = now
                .iter()
                .zip(&counts)
                .filter(|(a, b)| a.2 - b.2 >= 100_000)
                .map(|(a, b)| format!("{} {} {}k", a.0, a.1, (a.2 - b.2) / 1000))
                .collect();
            counts = now;
            let s = m.cpu.jit_stats().unwrap_or_default();
            eprintln!(
                "bench round {round}: {secs:.2} s, {:.0} MIPS; compiled {}, entered {}k, in blocks {}k, stepped {}k; {}",
                500.0 / secs,
                s[0] - stats[0],
                (s[1] - stats[1]) / 1000,
                (s[2] - stats[2]) / 1000,
                (s[3] - stats[3]) / 1000,
                gained.join(", ")
            );
            stats = s;
        }
        let shot = m.bus.bridges[1].slots.second_screen(&mut out);
        let pc = m.cpu.pc;
        let Some(mac_devices::pci::Card::Vsa(v)) = m.pci_card("4") else {
            panic!("the card");
        };
        let e = v.engine();
        let (triangles, pixels, swaps) = (e.triangles, e.pixels, e.swaps);
        eprintln!(
            "round {round}: {} writes, {} packets, {triangles} triangles, {pixels} pixels, {swaps} swaps, picture {shot:?}, pc {pc:08x}",
            v.writes, v.cmd_packets
        );
        if let Some(Some((w, h))) = shot {
            if round % 4 == 3 {
                save(&format!("q2-{card}-{round:03}.ppm"), w, h, &out);
            }
            if swaps > 0 {
                let lit =
                    out.iter().filter(|&&p| p & 0xFF_FFFF != 0).count() as f64 / out.len() as f64;
                let n = colours(&out);
                if best.as_ref().is_none_or(|b| n > b.0) {
                    best = Some((n, lit, w, h, out.clone(), round));
                }
                if round >= 15 && n > 500 && lit > 0.5 {
                    break;
                }
            }
        }
    }
    if let Some(log) = quake_console(&m) {
        eprintln!("qconsole.log:\n{log}");
    }
    let Some(mac_devices::pci::Card::Vsa(v)) = m.pci_card("4") else {
        panic!("the card");
    };
    vsa_report(v);
    second_chip_report(card, v);
    let e = v.engine();
    assert!(e.triangles > 0, "{card}: Quake II drew triangles");
    assert!(e.swaps > 0, "{card}: Quake II swapped buffers");
    assert_eq!(
        v.raster_backend(),
        raster,
        "{card}: the rasteriser it started with"
    );
    let Some((n, lit, w, h, px, round)) = best else {
        panic!("{card}: no picture on the card after a swap");
    };
    // The picture checked, kept where the captures go.
    let mut ppm = format!("P6\n# round {round}\n{w} {h}\n255\n").into_bytes();
    for p in &px {
        ppm.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
    }
    let captures = repo("captures");
    let name = |b: RasterBackend| format!("quake2-{card}-textured-{}.ppm", b.name());
    if std::fs::create_dir_all(&captures).is_ok() {
        let _ = std::fs::write(captures.join(name(raster)), &ppm);
    }
    if raster != RasterBackend::Cpu {
        let cpu = std::fs::read(captures.join(name(RasterBackend::Cpu))).ok();
        compare_with_cpu(card, raster, &ppm, cpu.as_deref());
    }
    let textured = e.textured as f64 / e.triangles as f64;
    eprintln!(
        "{card}: best picture {n} colours, {:.0}% lit; {:.0}% of the triangles textured",
        lit * 100.0,
        textured * 100.0
    );
    assert!(lit > 0.5, "{card}: the 3D view ({:.0}% lit)", lit * 100.0);
    assert!(n > 500, "{card}: a shaded picture ({n} colours)");
    // The renderer as shipped never textures (it finds none of its
    // textures under OpenGL 1.2.4); patched, nearly everything is.
    assert!(
        textured > 0.5,
        "{card}: textured ({:.0}% of the triangles)",
        textured * 100.0
    );
    resumes_from_a_state(card, &mut m, raster);
}

/// A state saved with the demo under way, loaded after the game has run
/// on: the card draws with the rasteriser it had (a GPU's copy of the
/// card's memory made anew from the state's), and the game runs on to
/// the same picture and the same count of triangles as it did the first
/// time from there.
fn resumes_from_a_state(card: &str, m: &mut ppc_g4::Sawtooth, raster: RasterBackend) {
    let run_on = |m: &mut ppc_g4::Sawtooth| {
        m.run(500_000_000);
        let mut px = Vec::new();
        let size = m.bus.bridges[1].slots.second_screen(&mut px);
        let Some(mac_devices::pci::Card::Vsa(v)) = m.pci_card("4") else {
            panic!("the card");
        };
        let e = v.engine();
        (size, px, e.triangles, e.swaps, v.raster_backend())
    };
    m.sync_rasterisers();
    let state = m.save_state();
    let first = run_on(m);
    m.load_state(&state).expect("the state loads");
    drop(state);
    let second = run_on(m);
    eprintln!(
        "{card}: from the state, {} triangles and {} swaps both times: {}",
        first.2,
        first.3,
        (first.2, first.3) == (second.2, second.3)
    );
    assert_eq!(second.4, raster, "{card}: the rasteriser it had");
    assert_eq!((second.2, second.3), (first.2, first.3), "{card}");
    assert_eq!(second.0, first.0, "{card}: the picture's size");
    let differ = first
        .1
        .iter()
        .zip(&second.1)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differ, 0, "{card}: pixels that differ after the state");
}

use mac_devices::voodoo2::raster::RasterBackend;

/// A P6 picture's header (its first three lines: the magic, the round,
/// the size) and where its pixels start.
fn ppm_head(p: &[u8]) -> Option<(String, usize)> {
    let mut at = 0;
    let mut lines = Vec::new();
    while lines.len() < 4 {
        let end = at + p.get(at..)?.iter().position(|&b| b == b'\n')?;
        lines.push(String::from_utf8_lossy(&p[at..end]).into_owned());
        at = end + 1;
    }
    Some((lines[..3].join(" "), at))
}

/// A GPU rasteriser's Quake II picture against the CPU's (`cpu`, a P6
/// file with its round in a comment), when both are from the same round:
/// how many pixels differ and by how much. The compute shader is the
/// CPU's arithmetic in `f32` (a few pixels a little off); the render
/// pipeline blends Quake II's lightmap pass at 8 bits a channel and
/// without dither, so most of a lit wall is a step or two of the
/// format off.
fn compare_with_cpu(card: &str, raster: RasterBackend, gpu: &[u8], cpu: Option<&[u8]>) {
    let Some(cpu) = cpu else {
        eprintln!("{card}: no CPU picture to compare with (run without VOODOO2_RASTER first)");
        return;
    };
    let (Some((hg, ag)), Some((hc, ac))) = (ppm_head(gpu), ppm_head(cpu)) else {
        eprintln!("{card}: a picture without its round");
        return;
    };
    if hg != hc {
        eprintln!("{card}: the CPU picture is from elsewhere ({hc} against {hg}), not compared");
        return;
    }
    let (g, c) = (&gpu[ag..], &cpu[ac..]);
    let pixels = g.len().min(c.len()) / 3;
    let (mut differ, mut far, mut within8, mut within24, mut most) =
        (0usize, 0usize, 0usize, 0usize, 0i32);
    for k in 0..pixels {
        let d = (0..3)
            .map(|i| (i32::from(g[k * 3 + i]) - i32::from(c[k * 3 + i])).abs())
            .max()
            .unwrap_or(0);
        differ += usize::from(d > 0);
        within8 += usize::from(d <= 8);
        within24 += usize::from(d <= 24);
        far += usize::from(d > 32);
        most = most.max(d);
    }
    let pct = |n: usize| n as f64 * 100.0 / pixels.max(1) as f64;
    eprintln!(
        "{card} {}: against the CPU ({hg}): {differ} of {pixels} pixels differ ({:.1}%), {:.1}% within 8 levels, {:.1}% within 24, {far} by more than 32, at most {most}",
        raster.name(),
        pct(differ),
        pct(within8),
        pct(within24)
    );
    // Quake II draws 15 bits a pixel: a step of the format is 8 levels.
    // The compute shader is within one at nearly every pixel; the render
    // pipeline within three.
    let near = match raster {
        RasterBackend::GpuCompute => within8,
        _ => within24,
    };
    assert!(
        pct(near) >= 99.0 && pct(far) <= 1.0,
        "{card} {}: {:.1}% within 8 levels, {:.1}% within 24, {:.1}% beyond 32",
        raster.name(),
        pct(within8),
        pct(within24),
        pct(far)
    );
}

#[test]
fn quake2_draws_through_the_voodoo4() {
    quake2_draws_through_a_vsa100("voodoo4");
}

#[test]
fn quake2_draws_through_the_voodoo5() {
    quake2_draws_through_a_vsa100("voodoo5");
}

/// 3dfx's Voodoo2 beta 5 extensions (Glide 2.x and 3.x, the OpenGL renderer,
/// RAVE).
fn voodoo2_extensions() -> Option<Vec<TreeFile>> {
    let dir = drivers().join("3dfx.sit unpacked/Voodoo2 beta 5/Into Extensions Folder");
    let files: Option<Vec<TreeFile>> = [
        ("3dfx GlideLib2.x", b"shlb", b"3DFx"),
        ("3Dfx GlideLib3.x", b"shlb", b"3Dfx"),
        ("3dfx OpenGL Renderer", b"shlb", b"gld1"),
        ("3dfx Rave", b"shlb", b"tnsl"),
    ]
    .iter()
    .map(|(n, t, c)| forks(&dir.join(n), t, c))
    .collect();
    if files.is_none() {
        mac_core::fixtures::skip(
            "the Voodoo2 extensions not unpacked in disks/Macintosh/Drivers/3dfx",
        );
    }
    files
}

#[test]
fn mac_os_starts_with_a_voodoo2_and_its_extensions() {
    if skip_debug() {
        return;
    }
    let _room = two_at_a_time();
    let Some(files) = voodoo2_extensions() else {
        return;
    };
    let Some(disk) = system_disk(files) else {
        mac_core::fixtures::skip(
            "missing an installed Mac OS 9.2.2 disk for the system (G4_SYSTEM_DISK)",
        );
        return;
    };
    let mut m = g4_with("voodoo2", None, disk);
    let Some(mac_devices::pci::Card::Voodoo2(v)) = m.pci_card("4") else {
        panic!("the card");
    };
    eprintln!(
        "voodoo2: {} reads, {} writes, {} triangles, {} swaps",
        v.reads, v.writes, v.triangles, v.swaps
    );
    use mac_devices::pci::PciCard;
    let init_enable = v
        .config()
        .read(u32::from(mac_devices::voodoo2::INIT_ENABLE));
    assert!(v.reads > 0, "the extensions read the card");
    assert_eq!(
        init_enable >> 12 & 0xF,
        mac_devices::voodoo2::CHUCK_REVISION,
        "the FBI revision Glide reads"
    );
}

/// Quake II on a G4 with no AGP Rage 128, a Voodoo5 and the Anubus Virtual
/// Display at 5120x1440: the machine the user plays on.
///
/// The Mac OS makes the display card in the lowest slot its main screen
/// (the menu bar), and Quake II draws on the main screen whatever
/// DrawSprocket's "Please select a display:" is answered. So the Voodoo5
/// goes in slot 2 and the Anubus display in slot 4: the question comes up
/// on the Voodoo5's screen with it selected (the small square; the wide
/// rectangle is the Anubus display), Return takes it, and AGL picks
/// MacVoodoo's renderer. Checks that the Voodoo5 then shows full-screen
/// 3D and has the monitor ([`mac_devices::pci::PciSlots::passthrough`]:
/// what the desktop's main window shows), and that the Anubus display's
/// picture is not converted again while it does.
///
/// `Q2_ANUBUS_FIRST` puts the Anubus display in slot 2 and the Voodoo5 in
/// slot 4, as the user had them, clicks the small square and OK, and only
/// reports: the game then draws 640x480 at the top left of the 5120x1440
/// main screen with Apple's software renderer ("GL_RENDERER: Generic"),
/// and nothing reaches the Voodoo5.
#[test]
fn quake2_on_a_voodoo5_beside_the_anubus_display() {
    use mac_devices::pci::{Card, PictureChange};
    if skip_debug() {
        return;
    }
    let _room = two_at_a_time();
    let Some(card_rom) = expansion_rom("voodoo5") else {
        return;
    };
    let Some(disk) = quake2_macvoodoo_disk() else {
        return;
    };
    let rom = mac_core::fixtures::read(repo("roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom"))
        .expect("the G4 ROM");
    let anubus_first = std::env::var_os("Q2_ANUBUS_FIRST").is_some();
    let mut m = ppc_g4::Sawtooth::new(256);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    // (In slot order, as the desktop puts them in: the first is its main
    // window's screen.)
    let voodoo = Card::by_name("voodoo5").unwrap();
    let anubus = Card::by_name("anubus-gfx").unwrap();
    let (aslot, vslot, a_nth) = if anubus_first {
        assert!(m.insert_pci_card("2", anubus));
        assert!(m.insert_pci_card_with_rom("4", voodoo, Some(card_rom)));
        ("2", "4", 0)
    } else {
        assert!(m.insert_pci_card_with_rom("2", voodoo, Some(card_rom)));
        assert!(m.insert_pci_card("4", anubus));
        ("4", "2", 1)
    };
    assert!(m.sync_slot_probe());
    m.attach_disk(0, 0, disk);
    match m.pci_card(aslot) {
        Some(Card::Anubus(a)) => assert!(a.start_at(5120, 1440)),
        _ => panic!("the card"),
    }
    // The desktop's reader of the Anubus display: its copy and token.
    let (mut desk, mut seen) = (Vec::new(), u64::MAX);
    let (mut out, mut small) = (Vec::new(), Vec::new());
    let light = |px: &[u32], w: usize, x: usize, y: usize| {
        let p = px[y * w + x];
        (p >> 16 & 0xFF) > 0xC0 && (p >> 8 & 0xFF) > 0xC0 && (p & 0xFF) > 0xC0
    };
    let mut asked = None;
    let mut same = 0;
    let mut took_over = None;
    for round in 0..70u32 {
        m.run(500_000_000);
        let slots = &mut m.bus.bridges[1].slots;
        let shown = slots
            .nth_screen_update(a_nth, &mut desk, &mut seen)
            .flatten();
        let game = slots.passthrough(&mut out);
        let voodoo_shows = slots.nth_screen(1 - a_nth, &mut small).flatten();
        let Some(Card::Vsa(v)) = m.pci_card(vslot) else {
            panic!("the card");
        };
        let e = v.engine();
        let (triangles, swaps) = (e.triangles, e.swaps);
        eprintln!(
            "round {round}: Anubus {shown:?}, Voodoo5 {voodoo_shows:?}, has the monitor: {game:?}, {triangles} triangles, {swaps} swaps"
        );
        if asked.is_none() {
            // The dialog on the main screen: light grey between its
            // buttons and at its left edge.
            if anubus_first {
                if desk.len() == 5120 * 1440
                    && light(&desk, 5120, 2560, 480)
                    && light(&desk, 5120, 2420, 262)
                {
                    asked = Some(round);
                    // The small square (the Voodoo5's screen), then OK.
                    assert!(m.click_at(2665, 343), "the pointer at the square");
                    m.click_at(2607, 477);
                }
            } else if voodoo_shows == Some((640, 480))
                && game.is_none()
                && has_menu_bar(640, &small)
                && light(&small, 640, 320, 300)
                && light(&small, 640, 180, 300)
                && !light(&small, 640, 100, 400)
            {
                asked = Some(round);
                save("q2-voodoo5-anubus-picker.ppm", 640, 480, &small);
                // The Voodoo5's screen is selected: Return.
                m.key_event(0x24, true);
                m.run(20_000_000);
                m.key_event(0x24, false);
            }
            continue;
        }
        if let Some(size) = game {
            assert_eq!(size, (640, 480));
            if took_over.is_none() {
                took_over = Some(round);
            }
            if shown.is_some_and(|s| s.1 == PictureChange::Same) {
                same += 1;
            }
            if round % 4 == 0 {
                save(&format!("q2-voodoo5-anubus-{round:03}.ppm"), 640, 480, &out);
            }
            if took_over.is_some_and(|r| round >= r + 12) && swaps > 200 {
                break;
            }
        }
    }
    if let Some(log) = quake_console(&m) {
        eprintln!(
            "qconsole.log:
{log}"
        );
    }
    eprintln!(
        "asked in round {asked:?}; the Voodoo5 took the monitor in round {took_over:?}; {same} rounds without a change on the Anubus display"
    );
    if anubus_first {
        if desk.len() == 5120 * 1440 {
            let mut corner = Vec::new();
            for y in 0..600usize {
                corner.extend_from_slice(&desk[y * 5120..y * 5120 + 800]);
            }
            save("q2-anubus-first-corner.ppm", 800, 600, &corner);
        }
        return;
    }
    assert!(asked.is_some(), "DrawSprocket asked for a display");
    let Some(Card::Vsa(v)) = m.pci_card(vslot) else {
        panic!("the card");
    };
    let e = v.engine();
    assert!(
        e.triangles > 0 && e.swaps > 0,
        "Quake II drew on the Voodoo5"
    );
    assert!(v.shows_3d(), "the Voodoo5 shows full-screen 3D");
    assert!(took_over.is_some(), "the Voodoo5 has the monitor");
    let lit = out.iter().filter(|&&p| p & 0xFF_FFFF != 0).count() as f64 / out.len() as f64;
    assert!(lit > 0.5, "the 3D view ({:.0}% lit)", lit * 100.0);
    assert!(
        same >= 6,
        "the Anubus display is idle under the game ({same})"
    );
}

/// Quake II on a G4 whose only card is the Anubus Virtual Display with its
/// 3D engine (`AnubusGfx::set_3d`: a Voodoo2's chips as the card's second
/// PCI function): no AGP Rage 128, no 3dfx card. The disk is the Voodoo2
/// test's ([`quake2_disk`]: 3dfx's Voodoo2 extensions, Quake II in Startup
/// Items). Open Firmware finds the second function, the Mac OS's desktop
/// is on the card, DrawSprocket has one display and asks nothing, AGL
/// picks the 3dfx OpenGL renderer, Glide finds the engine and the demo
/// draws through it; the picture comes from the engine
/// ([`mac_devices::pci::PciSlots::passthrough`], what the desktop's main
/// window shows). `Q2_PATCH_RENDERER` as for the Voodoo2: textured.
#[test]
fn quake2_draws_through_the_anubus_displays_3d_engine() {
    quake2_through_the_engine(std::env::var_os("Q2_PAIR").is_some(), 0);
}

/// The same with the engine as a pair of boards (scan-line interleave)
/// and `gl_mode 6` in Quake II's configuration: Glide finds the second
/// board, accepts 1024x768 and the demo draws at that size. A single
/// engine refuses the mode (`ref_gl::R_SetMode() - invalid mode`) and
/// the renderer falls back to 640x480.
#[test]
fn quake2_draws_at_1024x768_through_the_anubus_displays_paired_3d_engine() {
    quake2_through_the_engine(true, 6);
}

thread_local! {
    /// The renderer mode [`quake2`] writes into `config.cfg` (0: none, or
    /// `Q2_GL_MODE`'s), for this thread's test.
    static GL_MODE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn quake2_through_the_engine(pair: bool, gl_mode: u32) {
    use mac_devices::pci::Card;
    if skip_debug() {
        return;
    }
    let _room = two_at_a_time();
    GL_MODE.set(gl_mode);
    let disk = quake2_disk();
    GL_MODE.set(0);
    let Some(disk) = disk else {
        return;
    };
    let rom = mac_core::fixtures::read(repo("roms/PowerPC/PowerMacG4_Sawtooth_4.2.8f1.rom"))
        .expect("the G4 ROM");
    let mut m = ppc_g4::Sawtooth::new(256);
    m.bus.mips = 100;
    assert!(m.load_rom(&rom));
    let mut card = Card::by_name("anubus-gfx").unwrap();
    let Card::Anubus(a) = &mut card else {
        panic!("the card");
    };
    a.set_3d(true);
    a.set_3d_pair(pair);
    assert!(a.start_at(1024, 768));
    assert!(m.insert_pci_card("4", card));
    assert!(m.sync_slot_probe());
    m.attach_disk(0, 0, disk);
    let rounds: u32 = std::env::var("Q2_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let (mut out, mut desk) = (Vec::new(), Vec::new());
    let (mut shots, mut lit, mut size) = (0, 0.0, None);
    for round in 0..rounds {
        m.run(500_000_000);
        let slots = &m.bus.bridges[1].slots;
        let shot = slots.passthrough(&mut out);
        let screen = slots.nth_screen(0, &mut desk).flatten();
        if shot.is_some() {
            size = shot;
        }
        let Some(Card::Anubus(a)) = m.pci_card("4") else {
            panic!("the card");
        };
        let v = a.engine().expect("the 3D engine");
        eprintln!(
            "round {round}: screen {screen:?}, {} writes, {} triangles, {} swaps, the engine's picture {shot:?}",
            v.writes, v.triangles, v.swaps
        );
        let swaps = v.swaps;
        if round % 4 == 3 {
            if let Some((w, h)) = screen {
                save(&format!("q2-anubus3d-screen-{round:03}.ppm"), w, h, &desk);
            }
        }
        if let Some((w, h)) = shot {
            if swaps > 0 {
                save(&format!("q2-anubus3d-{round:03}.ppm"), w, h, &out);
                lit = out.iter().filter(|&&p| p & 0xFF_FFFF != 0).count() as f64 / out.len() as f64;
                // (The game swaps while it still loads, in the dark.)
                shots += u32::from(lit > 0.5);
                if shots >= demo_pictures() {
                    break;
                }
            }
        }
    }
    let log = quake_console(&m).unwrap_or_default();
    eprintln!("qconsole.log:\n{log}");
    let Some(Card::Anubus(a)) = m.pci_card("4") else {
        panic!("the card");
    };
    let v = a.engine().expect("the 3D engine");
    eprintln!("{}", v.describe());
    if gl_mode == 6 {
        assert!(!log.contains("invalid mode"), "Quake II took the mode");
        assert_eq!(size, Some((1024, 768)), "the engine's picture");
    }
    if let Some(second) = a.second() {
        eprintln!("the second board: {}", second.describe());
    }
    assert!(
        v.triangles > 0,
        "Quake II drew triangles on the card's engine"
    );
    assert!(v.swaps > 0, "Quake II swapped the engine's buffers");
    assert!(shots > 0, "the engine's picture is shown");
    assert!(lit > 0.5, "the 3D view ({:.0}% lit)", lit * 100.0);
}
