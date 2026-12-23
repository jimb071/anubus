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

pub(crate) fn parse_args() -> Cli {
    let usage = "Anubus
usage: mac-desktop [--profile NAME|PATH] [--no-profile] [--last] [--model se|sefdhd|classic|mac128k|mac512k|macplus] [--rom PATH] [--disk PATH] [--disk2 PATH] [--hda PATH] [--hda2 PATH] [--scsi ID=PATH] [--scsi-driver PATH] [--ram-kb N] [--speed N] [--fast-boot|--no-fast-boot] [--skip-chime] [--renderer auto|gpu|software]";
    let mut c = Cli::default();
    let mut args = std::env::args().skip(1);
    let fail = |msg: &str| -> ! {
        eprintln!("{msg}\n{usage}");
        std::process::exit(2);
    };
    while let Some(a) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .unwrap_or_else(|| fail(&format!("{flag} needs a value")))
        };
        match a.as_str() {
            "--profile" => c.profile = Some(value("--profile")),
            "--no-profile" => c.no_profile = true,
            "--last" => c.last = true,
            "--model" => {
                c.model = Some(match value("--model").as_str() {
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
                    _ => fail("--model must be se, sefdhd, classic, mac128k, mac512k or macplus"),
                });
            }
            "--rom" => c.rom = Some(value("--rom")),
            "--disk" => c.disk = Some(value("--disk")),
            "--disk2" => c.disk2 = Some(value("--disk2")),
            "--hda2" => c.hd2 = Some(value("--hda2")),
            "--scsi" => {
                let v = value("--scsi");
                match v
                    .split_once('=')
                    .and_then(|(i, p)| Some((i.parse::<u8>().ok().filter(|i| *i < 7)?, p)))
                {
                    Some((id, path)) => c.scsi.push((id, path.to_string())),
                    None => fail("--scsi needs ID=PATH with ID 0 to 6"),
                }
            }
            "--scsi-driver" => c.scsi_driver = Some(value("--scsi-driver")),
            "--hda" | "--hd" => c.hd = Some(value("--hda")),
            "--ram-kb" => {
                c.ram_kb = Some(
                    value("--ram-kb")
                        .parse()
                        .unwrap_or_else(|_| fail("--ram-kb N")),
                );
            }
            "--speed" => {
                c.speed = Some(
                    value("--speed")
                        .parse()
                        .unwrap_or_else(|_| fail("--speed N")),
                );
            }
            "--fast-boot" => c.fast_boot = Some(true),
            "--no-fast-boot" => c.fast_boot = Some(false),
            "--skip-chime" => c.skip_chime = true,
            "--renderer" => {
                let v = value("--renderer");
                if !["auto", "gpu", "software"].contains(&v.as_str()) {
                    fail("--renderer auto|gpu|software");
                }
                c.renderer = Some(v);
            }
            other => fail(&format!("unknown argument {other}")),
        }
    }
    c
}
