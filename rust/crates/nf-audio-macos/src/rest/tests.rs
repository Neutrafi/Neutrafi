use super::*;
use crate::shim::double::{calls_after, mac, session, turn, RECORDER};
use crate::{play_sweeps_through_live, set_excluded_bundles};

fn away() {
    mac().seconds_without_input = 90.0;
}

#[test]
fn rests_only_while_the_person_is_away_and_no_app_plays() {
    let _turn = turn();
    let rebuild = Mutex::new(());
    let mut rest = Rest::default();

    assert!(rest.follow(&rebuild, &[], false));
    assert!(mac().calls.is_empty(), "the person is here");

    away();
    mac().others_play = true;
    assert!(rest.follow(&rebuild, &[], false));
    assert!(mac().calls.is_empty(), "an app plays");

    mac().others_play = false;
    assert!(rest.follow(&rebuild, &[RECORDER.1], true));
    assert_eq!(mac().calls, ["mute", "listen", "pause"]);
    assert_eq!(mac().audible, [RECORDER.1], "an excluded app stays audible");
}

#[test]
fn an_app_that_starts_stays_silent_until_the_tap_runs_again() {
    let _turn = turn();
    away();
    let rebuild = Mutex::new(());
    let mut rest = Rest::default();
    rest.follow(&rebuild, &[], false);
    mac().calls.clear();

    mac().others_play = true;
    assert!(rest.follow(&rebuild, &[], true));
    assert_eq!(
        mac().calls,
        ["listen", "resume", "stop listening", "unmute"]
    );
}

#[test]
fn an_app_that_is_new_and_starts_during_the_look_is_not_missed() {
    let _turn = turn();
    away();
    let rebuild = Mutex::new(());
    let mut rest = Rest::default();
    rest.follow(&rebuild, &[], false);
    mac().calls.clear();

    // The process list changed, and the app plays once it has a listener.
    mac().plays_once_listened_to = true;
    rest.follow(&rebuild, &[], true);
    assert_eq!(
        mac().calls,
        ["listen", "resume", "stop listening", "unmute"]
    );
}

#[test]
fn goes_on_when_the_person_comes_back() {
    let _turn = turn();
    away();
    let rebuild = Mutex::new(());
    let mut rest = Rest::default();
    rest.follow(&rebuild, &[], false);
    mac().calls.clear();

    mac().seconds_without_input = 0.0;
    assert!(rest.follow(&rebuild, &[], false));
    assert_eq!(mac().calls, ["resume", "stop listening", "unmute"]);
}

#[test]
fn an_app_that_starts_while_the_rest_begins_ends_it() {
    let _turn = turn();
    away();
    mac().plays_once_listened_to = true;
    let mut rest = Rest::default();
    rest.follow(&Mutex::new(()), &[], false);
    assert_eq!(
        mac().calls,
        ["mute", "listen", "stop listening", "unmute"],
        "the IOProc never stopped"
    );
}

#[test]
fn does_not_rest_without_the_mute_tap() {
    let _turn = turn();
    away();
    mac().broken = vec!["mute"];
    let mut rest = Rest::default();
    rest.follow(&Mutex::new(()), &[], false);
    assert_eq!(mac().calls, ["mute"], "an app would be heard at full level");
}

#[test]
fn a_tap_that_does_not_start_again_is_built_again_and_the_apps_stay_silent() {
    let _turn = turn();
    let session = session();
    away();
    calls_after("pause");
    {
        let mut mac = mac();
        mac.calls.clear();
        mac.broken = vec!["resume"];
        mac.others_play = true;
    }
    wake_watcher();
    let calls = calls_after("unmute");
    let rebuilt = calls.iter().position(|call| *call == "rebuild");
    let heard = calls.iter().position(|call| *call == "unmute");
    assert_eq!(calls[..2], ["listen", "resume"]);
    assert!(rebuilt.is_some() && rebuilt < heard, "{calls:?}");
    drop(session);
}

/// macOS says first that there is a new process and 45 ms later that it plays,
/// while the watcher still waits for the end of the burst.
#[test]
fn an_app_that_plays_right_after_its_process_is_new_is_not_missed() {
    let _turn = turn();
    let session = session();
    away();
    calls_after("pause");
    mac().calls.clear();
    wake_watcher();
    assert_eq!(calls_after("listen"), ["listen"], "the new process");
    mac().others_play = true;
    wake_watcher();
    assert_eq!(
        calls_after("unmute"),
        ["listen", "listen", "resume", "stop listening", "unmute"]
    );
    drop(session);
}

#[test]
fn a_check_sweep_waits_until_the_tap_runs() {
    let _turn = turn();
    set_excluded_bundles([]);
    let session = session();
    away();
    assert_eq!(calls_after("pause").last(), Some(&"pause"));
    play_sweeps_through_live(true);
    assert!(mac().calls.contains(&"resume"), "{:?}", mac().calls);
    play_sweeps_through_live(false);
    drop(session);
}
