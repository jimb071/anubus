//! The command line: flags that override the loaded profile.

use super::*;

/// Command-line overrides applied on top of the loaded profile.
#[derive(Default)]
pub(crate) struct Cli {
    pub(crate) profile: Option<String>,
    pub(crate) no_profile: bool,
    /// `--last`: boot the last-used configuration instead of choosing.
    pub(crate) last: bool,
    pub(crate) model: Option<Model>,
    pub(crate) rom: Option<String>,
    pub(crate) disk: Option<String>,
    pub(crate) disk2: Option<String>,
    pub(crate) hd: Option<String>,
    pub(crate) hd2: Option<String>,
    /// `--scsi ID=PATH` (ID 0 to 6).
    pub(crate) scsi: Vec<(u8, String)>,
    pub(crate) scsi_driver: Option<String>,
    pub(crate) ram_kb: Option<usize>,
    pub(crate) speed: Option<u32>,
    pub(crate) fast_boot: Option<bool>,
    pub(crate) skip_chime: bool,
    /// `--renderer auto|gpu|software`.
    pub(crate) renderer: Option<String>,
}

impl Cli {
    /// Start idle on the configuration chooser: no profile or override
    /// was named on the command line.
    pub(crate) fn chooser(&self) -> bool {
        !self.last && !self.no_profile && self.profile.is_none() && !self.any_override()
    }

    pub(crate) fn any_override(&self) -> bool {
        self.model.is_some()
            || self.rom.is_some()
            || self.disk.is_some()
            || self.disk2.is_some()
            || self.hd.is_some()
            || self.hd2.is_some()
            || !self.scsi.is_empty()
            || self.scsi_driver.is_some()
            || self.ram_kb.is_some()
            || self.speed.is_some()
            || self.fast_boot.is_some()
            || self.skip_chime
    }

    pub(crate) fn apply(&self, p: &mut Profile) {
        // The RAM first: it picks between the 128K and the 512K.
        if let Some(k) = self.ram_kb {
            p.ram_kb = k;
        }
        if let Some(m) = self.model {
            p.set_model(m);
        }
        let set = |dst: &mut Option<String>, src: &Option<String>| {
            if src.is_some() {
                dst.clone_from(src);
            }
        };
        set(&mut p.rom, &self.rom);
        set(&mut p.floppy1, &self.disk);
        set(&mut p.floppy2, &self.disk2);
        set(&mut p.scsi_hd, &self.hd);
        set(&mut p.scsi_hd2, &self.hd2);
        set(&mut p.scsi_driver, &self.scsi_driver);
        for (id, path) in &self.scsi {
            p.set_scsi_disk(*id, Some(path.clone()));
        }
        if let Some(k) = self.ram_kb {
            p.ram_kb = k;
        }
        if let Some(s) = self.speed {
            p.speed = s;
        }
        if let Some(f) = self.fast_boot {
            p.fast_boot = f;
        }
        if self.skip_chime {
            p.skip_chime = true;
        }
    }
}

/// What `--help` prints: every flag [`parse`] takes.
const USAGE: &str = "Anubus
usage: mac-desktop [OPTIONS]
With no options the app opens on its list of configurations.

Which configuration:
  --last                  start the last-used one at once
  --profile NAME|PATH     start this one (configs/NAME.toml)
  --no-profile            the built-in defaults: a Macintosh SE with no disks

What to change in it:
  --model MODEL           se, sefdhd, classic, mac128k, mac512k or macplus
                          (other models are chosen in the app or a profile)
  --rom PATH              the ROM file
  --ram-kb N              memory in KB
  --disk PATH             the floppy in drive 1
  --disk2 PATH            the floppy in drive 2
  --hda PATH, --hd PATH   the hard disk at SCSI ID 0 (the ATA master)
  --hda2 PATH             the hard disk at SCSI ID 1 (the ATA slave)
  --scsi ID=PATH          a hard disk at a SCSI ID from 0 to 6; may be repeated
  --scsi-driver PATH      the Apple SCSI driver for bare HFS volumes
  --speed N               1 real time, 2, 4 or 8 times, 0 as fast as it goes
  --fast-boot, --no-fast-boot
                          run the silent part of a cold start at full speed
  --skip-chime            do not wait for the start-up chime

  --renderer auto|gpu|software
                          how the picture reaches the screen
  -h, --help              print this and exit";

/// The command line, or the process ends: `--help` prints the usage; a
/// mistake prints what it is and the usage, with status 2.
pub(crate) fn parse_args() -> Cli {
    match parse(std::env::args().skip(1)) {
        Ok(Some(c)) => c,
        Ok(None) => {
            println!("{USAGE}");
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("{e}\n\n{USAGE}");
            std::process::exit(2);
        }
    }
}

/// The flags in `args`; `None` when they ask for help.
fn parse(args: impl Iterator<Item = String>) -> Result<Option<Cli>, String> {
    let mut c = Cli::default();
    let mut args = args;
    while let Some(a) = args.next() {
        let mut value = |flag: &str| args.next().ok_or(format!("{flag} needs a value"));
        match a.as_str() {
            "--profile" => c.profile = Some(value("--profile")?),
            "--no-profile" => c.no_profile = true,
            "--last" => c.last = true,
            "--model" => {
                c.model = Some(match value("--model")?.as_str() {
                    "se" => Model::Se,
                    "classic" => Model::Classic,
                    // One model; the RAM says which (unless --ram-kb gives it).
                    "mac128k" => {
                        c.ram_kb.get_or_insert(128);
                        Model::Mac128K
                    }
                    "mac512k" => {
                        c.ram_kb.get_or_insert(512);
                        Model::Mac128K
                    }
                    "macplus" => Model::MacPlus,
                    "sefdhd" => Model::SeFdhd,
                    _ => {
                        return Err(
                            "--model must be se, sefdhd, classic, mac128k, mac512k or macplus"
                                .into(),
                        )
                    }
                });
            }
            "--rom" => c.rom = Some(value("--rom")?),
            "--disk" => c.disk = Some(value("--disk")?),
            "--disk2" => c.disk2 = Some(value("--disk2")?),
            "--hda2" => c.hd2 = Some(value("--hda2")?),
            "--scsi" => {
                let v = value("--scsi")?;
                match v
                    .split_once('=')
                    .and_then(|(i, p)| Some((i.parse::<u8>().ok().filter(|i| *i < 7)?, p)))
                {
                    Some((id, path)) => c.scsi.push((id, path.to_string())),
                    None => return Err("--scsi needs ID=PATH with ID 0 to 6".into()),
                }
            }
            "--scsi-driver" => c.scsi_driver = Some(value("--scsi-driver")?),
            "--hda" | "--hd" => c.hd = Some(value("--hda")?),
            "--ram-kb" => {
                c.ram_kb = Some(
                    value("--ram-kb")?
                        .parse()
                        .map_err(|_| "--ram-kb needs a number of KB")?,
                );
            }
            "--speed" => {
                c.speed = Some(
                    value("--speed")?
                        .parse()
                        .map_err(|_| "--speed needs a number")?,
                );
            }
            "--fast-boot" => c.fast_boot = Some(true),
            "--no-fast-boot" => c.fast_boot = Some(false),
            "--skip-chime" => c.skip_chime = true,
            "--renderer" => {
                let v = value("--renderer")?;
                if !["auto", "gpu", "software"].contains(&v.as_str()) {
                    return Err("--renderer must be auto, gpu or software".into());
                }
                c.renderer = Some(v);
            }
            "--help" | "-h" => return Ok(None),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Some(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Option<Cli>, String> {
        parse(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn help_is_asked_for_and_mistakes_say_what_they_are() {
        assert!(args(&["--help"]).unwrap().is_none());
        assert!(args(&["--last", "-h"]).unwrap().is_none());
        let e = |list: &[&str]| args(list).err().expect("a mistake");
        assert_eq!(e(&["--what"]), "unknown argument --what");
        assert_eq!(e(&["--rom"]), "--rom needs a value");
        assert!(e(&["--scsi", "7=a.hda"]).contains("ID 0 to 6"));
        assert!(e(&["--speed", "fast"]).contains("a number"));
        assert!(e(&["--model", "pm6100"]).contains("macplus"));
        assert!(args(&[]).unwrap().expect("no flags").chooser());
    }

    /// The usage names every flag there is, and every flag it names is one.
    #[test]
    fn the_usage_and_the_flags_agree() {
        let source = include_str!("cli.rs");
        let arms = source.split("match a.as_str() {").nth(1).unwrap();
        let arms = arms.split("mod tests").next().unwrap();
        let mut flags: Vec<&str> = arms
            .lines()
            .filter(|l| l.starts_with("            \"-"))
            .flat_map(|l| l.split("=>").next().unwrap().split('|'))
            .map(|f| f.trim().trim_matches('"'))
            .collect();
        flags.sort_unstable();
        let mut named: Vec<&str> = USAGE
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|w| w.starts_with('-'))
            .collect();
        named.sort_unstable();
        assert!(flags.len() > 15, "{flags:?}");
        assert_eq!(named, flags);
    }
}
