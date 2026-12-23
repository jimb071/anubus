use crate::config::{
    timing_target, AdvancedCfg, Profile, TimingTarget, DEFAULT_TIMING_LOG, JIT_CACHE_PRESETS,
};
use crate::*;
use std::path::PathBuf;

/// A profile without `[advanced]` (every profile before it) loads with
/// the defaults; a default one writes no `[advanced]`; set values come
/// back as they were written.
#[test]
fn the_advanced_settings_default_and_round_trip() {
    let a = AdvancedCfg::default();
    assert_eq!(a.jit_cache_pages, 8192);
    assert_eq!(a.jit_cache_pages, ppc_core::DEFAULT_CODE_PAGES);
    assert!(!a.timing_log);
    assert!(a.timing_log_path.is_empty());
    let old: Profile = toml::from_str(
        "model = \"g4sawtooth\"
ram_kb = 131072",
    )
    .expect("parses");
    assert_eq!(old.advanced, AdvancedCfg::default());
    let text = toml::to_string(&Profile::default()).expect("serializes");
    assert!(!text.contains("[advanced]"), "{text}");
    let mut p = Profile::default();
    p.advanced.jit_cache_pages = 4096;
    p.advanced.timing_log = true;
    p.advanced.timing_log_path = "logs/t.log".into();
    let text = toml::to_string(&p).expect("serializes");
    assert!(text.contains("[advanced]"), "{text}");
    assert!(text.contains("jit_cache_pages = 4096"), "{text}");
    let back: Profile = toml::from_str(&text).expect("parses");
    assert_eq!(back, p);
    // Only part of the section written: the rest is the default.
    let part: Profile = toml::from_str(
        "[advanced]
timing_log = true",
    )
    .expect("parses");
    assert_eq!(part.advanced.jit_cache_pages, 8192);
    assert!(part.advanced.timing_log);
}

/// The presets are inside the bounds, the default is the last and
/// largest, and the cap follows the Power Macs' RAM and ROM.
#[test]
fn the_cache_presets_and_cap_are_in_bounds() {
    for (n, _, _) in JIT_CACHE_PRESETS {
        assert_eq!(ppc_core::clamp_code_pages(n), n);
        assert!((ppc_core::MIN_CODE_PAGES..=ppc_core::MAX_CODE_PAGES).contains(&n));
    }
    assert_eq!(
        JIT_CACHE_PRESETS.map(|p| p.0),
        [1024, 4096, ppc_core::DEFAULT_CODE_PAGES]
    );
    let mut p = Profile {
        model: "g3beige".into(),
        ram_kb: 32768,
        ..Profile::default()
    };
    assert_eq!(panel::code_page_cap(&p), Some(8192 + 1024));
    p.model = "g4sawtooth".into();
    p.ram_kb = 131072;
    assert_eq!(panel::code_page_cap(&p), Some(32768 + 4096));
    p.model = "se".into();
    assert_eq!(panel::code_page_cap(&p), None);
    // A size outside the bounds is a warning on a Power Mac only.
    let warns = |p: &Profile| {
        validate::check(p)
            .iter()
            .any(|i| i.text.contains("JIT instruction cache"))
    };
    p.advanced.jit_cache_pages = 100;
    assert!(!warns(&p));
    p.model = "g4sawtooth".into();
    assert!(warns(&p));
    p.advanced.jit_cache_pages = 16384;
    assert!(!warns(&p));
    p.advanced.jit_cache_pages = 16385;
    assert!(warns(&p));
}

/// `MAC_TIMING_LOG` first, then `MAC_TIMING`, then the profile; the
/// profile's log needs both the switch and a file name.
#[test]
fn the_environment_wins_over_the_profiles_timing_log() {
    let on = AdvancedCfg {
        timing_log: true,
        timing_log_path: "ui.log".into(),
        ..AdvancedCfg::default()
    };
    let off = AdvancedCfg::default();
    let file = |p: &str, env| TimingTarget::File(PathBuf::from(p), env);
    assert_eq!(
        timing_target(Some("env.log"), true, &on),
        file("env.log", true)
    );
    assert_eq!(
        timing_target(Some("env.log"), false, &off),
        file("env.log", true)
    );
    assert_eq!(timing_target(None, true, &on), TimingTarget::Stderr);
    assert_eq!(timing_target(Some(""), true, &on), TimingTarget::Stderr);
    assert_eq!(timing_target(Some(""), false, &on), file("ui.log", false));
    assert_eq!(timing_target(None, false, &on), file("ui.log", false));
    assert_eq!(timing_target(None, false, &off), TimingTarget::Off);
    let no_name = AdvancedCfg {
        timing_log: true,
        timing_log_path: "  ".into(),
        ..AdvancedCfg::default()
    };
    assert_eq!(timing_target(None, false, &no_name), TimingTarget::Off);
    let switched_off = AdvancedCfg {
        timing_log_path: DEFAULT_TIMING_LOG.into(),
        ..AdvancedCfg::default()
    };
    assert_eq!(timing_target(None, false, &switched_off), TimingTarget::Off);
}

/// The timing log is changed while the Mac runs; the cache size waits
/// for a restart.
#[test]
fn the_timing_log_applies_at_once_and_the_cache_size_at_restart() {
    let cur = config::model_profile(config::model_info("g4sawtooth").unwrap());
    let mut new = cur.clone();
    new.advanced.timing_log = true;
    new.advanced.timing_log_path = "t.log".into();
    assert_eq!(
        live_edits(&cur, &new, |_| true),
        Some(LiveEdits {
            timing: Some((true, "t.log".into())),
            ..LiveEdits::default()
        })
    );
    new.advanced.jit_cache_pages = 1024;
    assert_eq!(live_edits(&cur, &new, |_| true), None);
}
