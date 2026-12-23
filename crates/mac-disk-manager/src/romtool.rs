//! `mac-disk-manager extract-rom`: the boot ROM held in one of Apple's Open
//! Firmware updaters, built on the host (`mac_core::fw_update`) and written
//! only when every check passes.
//!
//! ```text
//! mac-disk-manager extract-rom UPDATE [OUT.rom] [--model NAME] [--force]
//! ```
//!
//! UPDATE is the updater as downloaded (a `.smi` in MacBinary or BinHex, a
//! `.smi.sit`, a decoded disk image) or its firmware file. Without OUT the
//! ROM is only described. NAME chooses the machine of an updater that
//! builds the ROM of several (Open Firmware 4.x: `Sawtooth` for the Power
//! Mac G4 (AGP Graphics)). An existing OUT is kept unless `--force`.

use std::path::{Path, PathBuf};

/// What the command was asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub update: PathBuf,
    pub out: Option<PathBuf>,
    pub model: Option<String>,
    pub force: bool,
}

/// The usage line.
pub const USAGE: &str =
    "usage: mac-disk-manager extract-rom UPDATE [OUT.rom] [--model NAME] [--force]";

/// The command's arguments (after `extract-rom`).
pub fn parse(args: &[String]) -> Result<Request, String> {
    let mut r = Request::default();
    let mut paths = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--model" => r.model = Some(it.next().ok_or("--model needs a name")?.clone()),
            "--force" => r.force = true,
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => paths.push(PathBuf::from(a)),
        }
    }
    let mut paths = paths.into_iter();
    r.update = paths.next().ok_or(USAGE)?;
    r.out = paths.next();
    if paths.next().is_some() {
        return Err(USAGE.into());
    }
    Ok(r)
}

/// Build the ROM, describe it and write it to the request's file. The
/// report on success; nothing is written on any error.
pub fn run(r: &Request) -> Result<String, String> {
    let built = mac_core::fw_update::rom_in_update(&r.update, r.model.as_deref())
        .map_err(|e| format!("{}: {e}", r.update.display()))?;
    let mut report = describe(&built);
    if let Some(out) = &r.out {
        write(out, &built.rom, r.force)?;
        report.push_str(&format!("written to {}\n", out.display()));
    }
    Ok(report)
}

/// What was built and every check it passed.
pub fn describe(r: &mac_core::fw_update::ScriptRom) -> String {
    let mut s = format!(
        "BootROM for {}, {} ({:08X}), {} bytes, CRC32 {:08X}\n",
        r.machine,
        r.version(),
        r.date,
        r.rom.len(),
        mac_core::rom_db::crc32(&r.rom)
    );
    for x in &r.sections {
        s.push_str(&format!(
            "  {:06X}: {:6X} bytes from the file, Adler-32 {:08X} over {:X}: verified\n",
            x.offset, x.loaded, x.adler32, x.summed
        ));
    }
    if !r.models.is_empty() {
        s.push_str(&format!("  models in the file: {}\n", r.models.join(", ")));
    }
    // The registry knows a build by its CRC32; a model whose image is not
    // registered shares the header word of one that is.
    let crc = mac_core::rom_db::crc32(&r.rom);
    match mac_core::rom_db::identify(&r.rom) {
        Some(e) if e.crc32.is_none_or(|c| c == crc) => {
            s.push_str(&format!("  registry: {} {}\n", e.name, e.revision));
        }
        Some(e) => s.push_str(&format!(
            "  registry: not known (the same build as the {} {}, another model's image)\n",
            e.name, e.revision
        )),
        None => s.push_str("  registry: not known\n"),
    }
    s
}

/// Write `rom` to `out`, refusing a file already there unless `force`.
fn write(out: &Path, rom: &[u8], force: bool) -> Result<(), String> {
    if out.exists() && !force {
        return Err(format!(
            "{}: already exists (--force replaces it)",
            out.display()
        ));
    }
    std::fs::write(out, rom).map_err(|e| format!("{}: {e}", out.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_command_line_is_read() {
        let r = parse(&args(&["u.smi.bin", "out.rom", "--model", "Sawtooth"])).expect("ok");
        assert_eq!(r.update, PathBuf::from("u.smi.bin"));
        assert_eq!(r.out, Some(PathBuf::from("out.rom")));
        assert_eq!(r.model.as_deref(), Some("Sawtooth"));
        assert!(!r.force);
        assert!(parse(&args(&["u", "--force"])).expect("ok").force);
        assert!(parse(&[]).is_err());
        assert!(parse(&args(&["u", "--model"])).is_err());
        assert!(parse(&args(&["u", "--what"])).is_err());
        assert!(parse(&args(&["a", "b", "c"])).is_err());
    }

    #[test]
    fn a_rom_is_written_only_when_it_checks_out_and_never_over_a_file() {
        let dir = mac_core::fixtures::ScratchDir::new("extract-rom");
        let fw = dir.join("firmware");
        std::fs::write(
            &fw,
            mac_core::fw_update::synthetic_binary(&["Alpha", "Beta"]),
        )
        .expect("write");
        let out = dir.join("out.rom");
        let mut r = Request {
            update: fw.clone(),
            out: Some(out.clone()),
            model: None,
            force: false,
        };
        // Several models and none chosen: nothing written.
        assert!(run(&r).unwrap_err().contains("choose one of Alpha, Beta"));
        assert!(!out.exists());
        r.model = Some("alpha".into());
        let report = run(&r).expect("built");
        assert!(
            report.starts_with("BootROM for Alpha, $0001.2345"),
            "{report}"
        );
        assert!(
            report.contains("verified") && report.contains("written to"),
            "{report}"
        );
        assert_eq!(std::fs::read(&out).expect("written").len(), 0x1_0000);
        // Not over the file just written, unless forced.
        assert!(run(&r).unwrap_err().contains("already exists"));
        r.force = true;
        r.model = Some("Beta".into());
        run(&r).expect("replaced");
        assert_eq!(
            &std::fs::read(&out).expect("written")[0x3F08..0x3F0C],
            b"Beta"
        );
        // A damaged file: refused, the old ROM kept.
        let mut bad = mac_core::fw_update::synthetic_binary(&["Alpha"]);
        let n = bad.len();
        bad[n - 10] ^= 1;
        std::fs::write(&fw, bad).expect("write");
        assert!(run(&r).unwrap_err().contains("damaged"));
        assert_eq!(&std::fs::read(&out).expect("kept")[0x3F08..0x3F0C], b"Beta");
    }
}
