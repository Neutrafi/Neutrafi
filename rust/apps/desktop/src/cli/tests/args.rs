use super::super::args::*;
use super::super::Action;
use std::ffi::OsString;

#[test]
fn percent_and_step_arguments_accept_only_their_ranges() {
    type Parser = fn(&str) -> Result<u8, String>;
    let cases: [(Parser, &str, Option<u8>); 9] = [
        (parse_percent, "0", Some(0)),
        (parse_percent, "100", Some(100)),
        (parse_percent, "101", None),
        (parse_percent, "256", None),
        (parse_app_percent, "200", Some(200)),
        (parse_app_percent, "201", None),
        (parse_step, "1", Some(1)),
        (parse_step, "0", None),
        (parse_step, "100", Some(100)),
    ];
    for (parse, input, expected) in cases {
        match expected {
            Some(value) => assert_eq!(parse(input), Ok(value), "{input}"),
            None => assert!(parse(input).is_err(), "{input}"),
        }
    }
    for bad in ["", "-1", "1.5", "ten"] {
        assert!(parse_percent(bad).is_err(), "{bad}");
        assert!(parse_app_percent(bad).is_err(), "{bad}");
        assert!(parse_step(bad).is_err(), "{bad}");
    }
    assert_eq!(
        parse_step("101").unwrap_err(),
        "expected a whole number from 1 to 100"
    );
}

#[test]
fn platform_filter_keeps_the_program_and_real_arguments() {
    assert!(filter_platform_args(Vec::new()).is_empty());
    let filtered = filter_platform_args(vec![
        OsString::from("neutrafi"),
        OsString::from("-psn_0_4242"),
        OsString::from("--hidden"),
    ]);
    assert_eq!(
        filtered,
        vec![OsString::from("neutrafi"), OsString::from("--hidden")]
    );
    let only_program = filter_platform_args(vec![OsString::from("-psn_1")]);
    assert_eq!(only_program, vec![OsString::from("-psn_1")]);
}

#[test]
fn every_shortcut_command_maps_to_its_action() {
    use Action::*;
    let cases: [(&str, Action); 23] = [
        ("output next", OutputNext),
        ("output previous", OutputPrevious),
        ("output switch-pair", OutputSwitchPair),
        (
            "output set 'Desk Speakers'",
            OutputSet {
                target: "Desk Speakers".into(),
            },
        ),
        ("volume set 40", VolumeSet { percent: 40 }),
        ("volume up", VolumeUp { step: None }),
        ("volume up 5", VolumeUp { step: Some(5) }),
        ("volume down", VolumeDown { step: None }),
        ("volume down 100", VolumeDown { step: Some(100) }),
        ("mute on", MuteOn),
        ("mute off", MuteOff),
        ("mute toggle", MuteToggle),
        ("on", NeutrafiOn),
        ("off", NeutrafiOff),
        ("toggle", NeutrafiToggle),
        (
            "profile use Night",
            ProfileUse {
                target: "Night".into(),
            },
        ),
        (
            "app volume Spotify 200",
            AppVolume {
                app: "Spotify".into(),
                percent: 200,
            },
        ),
        (
            "app mute Spotify on",
            AppMuteOn {
                app: "Spotify".into(),
            },
        ),
        (
            "app mute Spotify off",
            AppMuteOff {
                app: "Spotify".into(),
            },
        ),
        (
            "app mute Spotify toggle",
            AppMuteToggle {
                app: "Spotify".into(),
            },
        ),
        ("sync now", SyncNow),
        ("open", WindowShow),
        ("quit", AppQuit),
    ];
    for (command, expected) in cases {
        assert_eq!(
            parse_action_command(command).unwrap(),
            expected,
            "{command}"
        );
    }
    // A key must not sign in or out.
    for command in ["sync sign-out", "sync sign-in https://a.example"] {
        assert!(parse_action_command(command).is_err(), "{command}");
    }
    // A step of 0 is refused by the argument parser, not turned into an action.
    assert!(parse_action_command("volume up 0").is_err());
    assert!(parse_action_command("app volume Spotify 201").is_err());
    assert!(parse_action_command("volume up 101").is_err());
}

#[test]
fn help_and_the_new_config_file_name_the_place_of_the_icon() {
    let place = if cfg!(target_os = "macos") {
        "hidden in the menu bar"
    } else {
        "hidden in the tray"
    };
    for command in [&["output", "list"][..], &["mute"], &["app", "volume"]] {
        let args = [&["neutrafi"][..], command, &["--help"]].concat();
        let help = super::parse(&args).expect_err("help").to_string();
        assert!(help.contains(place), "{help}");
    }
    assert!(crate::config::TEMPLATE.contains(place));
}

#[test]
fn help_says_how_to_open_the_app_and_describes_every_argument() {
    let help = super::parse(&["neutrafi", "--help"])
        .expect_err("help")
        .to_string();
    assert!(help.contains("`neutrafi` opens the app"), "{help}");
    assert!(help.contains("`neutrafi --hidden`"), "{help}");

    fn silent(command: &clap::Command, path: &str) -> Vec<String> {
        let path = format!("{path} {}", command.get_name());
        let own = command
            .get_arguments()
            .filter(|arg| arg.get_help().is_none())
            .map(|arg| format!("{path} {}", arg.get_id()));
        let below = command
            .get_subcommands()
            .flat_map(|command| silent(command, &path));
        own.chain(below).collect()
    }
    let command = <crate::cli::Cli as clap::CommandFactory>::command();
    assert_eq!(silent(&command, ""), Vec::<String>::new());
}

/// The app opens the file, so it needs a path that does not depend on the
/// folder of the terminal.
#[test]
fn a_backup_command_sends_an_absolute_path_and_is_no_shortcut() {
    for (name, is_save) in [("save", true), ("restore", false)] {
        let args = ["neutrafi", "backup", name, "my.neutrafi-backup", "--json"];
        let cli = super::parse(&args).expect("parse");
        let super::super::Command::Backup { command } = cli.command else {
            panic!("a backup command");
        };
        assert!(command.json());
        let action = command.into_action().expect("action");
        let path = match &action {
            Action::BackupSave { path } if is_save => path,
            Action::BackupRestore { path } if !is_save => path,
            other => panic!("{other:?}"),
        };
        let here = std::env::current_dir().expect("folder");
        assert_eq!(std::path::Path::new(path), here.join("my.neutrafi-backup"));
        assert_eq!(action.validate(), Ok(()));
        assert!(parse_action_command(&format!("backup {name} my.neutrafi-backup")).is_err());
    }
    let relative = Action::BackupSave {
        path: "my.neutrafi-backup".to_string(),
    };
    assert!(relative.validate().is_err());
}
