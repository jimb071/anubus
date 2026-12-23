use crate::*;

/// With nothing on the command line the app starts idle on the
/// configuration chooser; `--last`, `--profile`, `--no-profile` or any
/// override boots at once, as before.
#[test]
fn the_app_starts_on_the_chooser_unless_told_what_to_boot() {
    assert!(Cli::default().chooser());
    let boots = [
        Cli {
            last: true,
            ..Cli::default()
        },
        Cli {
            profile: Some("classic-7.0.1".into()),
            ..Cli::default()
        },
        Cli {
            no_profile: true,
            ..Cli::default()
        },
        Cli {
            disk: Some("x.dsk".into()),
            ..Cli::default()
        },
    ];
    for cli in boots {
        assert!(!cli.chooser());
    }
}
