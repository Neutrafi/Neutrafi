//! The app meter hears what an app plays, and is gone when nobody asks.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client;
use common::pipe;
use common::session::{await_graph, wait_for_sinks, WAIT};
use nf_audio_linux::{app_peaks, Listener};
use nf_devices::Heard;
use std::time::{Duration, Instant};

/// Asks like the Apps page does, until an answer passes `done`.
fn ask_until(apps: Option<&[String]>, done: impl Fn(&[Heard]) -> bool) -> Vec<Heard> {
    let deadline = Instant::now() + WAIT;
    loop {
        let heard = app_peaks(Listener::Activity, apps);
        if done(&heard) {
            return heard;
        }
        assert!(Instant::now() < deadline, "last answer: {heard:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_meter_hears_an_app_without_looking_like_a_recording() {
    client::init();
    let Some(_pipe) = pipe::start() else {
        return;
    };
    wait_for_sinks();
    let sine = client::play_sine(12, 0.5);
    let loud = |heard: &[Heard]| heard.iter().any(|app| (app.peak - 0.5).abs() < 0.05);
    let heard = ask_until(None, loud);
    assert_eq!(heard.len(), 1, "only the app: {heard:?}");
    assert_eq!(heard[0].app, "org.example.Sine");

    // The stream of the app feeds the meter, which a desktop does not count
    // as a recording.
    let app: u32 = heard[0].id.parse().expect("node id");
    await_graph("the meter taps the app", |snap| {
        // Still asked for, so the meter stays.
        app_peaks(Listener::Activity, None);
        snap.id("neutrafi-meter")
            .is_some_and(|meter| snap.links.contains(&(app, meter)))
    });

    // Nobody asks for this app: no tap, so no peak.
    let other = ["no.such.app".to_owned()];
    std::thread::sleep(Duration::from_millis(2200));
    let silent = ask_until(Some(&other), |heard| !heard.is_empty());
    std::thread::sleep(Duration::from_millis(500));
    let later = app_peaks(Listener::Activity, Some(&other));
    assert!(
        silent.iter().chain(&later).all(|app| app.peak == 0.0),
        "{silent:?} {later:?}"
    );

    // Without a question the meter goes, and its stream with it.
    await_graph("the meter is gone", |snap| {
        snap.id("neutrafi-meter").is_none()
    });
    sine.join().expect("sine thread");
}
