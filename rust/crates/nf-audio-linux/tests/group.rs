//! A group: the sound plays on the first output as ever, and on each further one
//! through a capture of the monitor of the Neutrafi sink, with its own sound.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe;
use common::session::{await_graph, drop_db, options, settled_peak, wait_for_sinks, Gain, WAIT};
use nf_audio_linux::{
    set_excluded_apps, Destination, LinuxAudioSession, SinkVolume, StereoProcessor,
};
use nf_live::{build_live_chain, LiveChain, LiveChainPublisher, LiveParams};
use std::thread;
use std::time::{Duration, Instant};

const SINE: f32 = 0.25;
/// What counts as nothing heard, in dB below the sine.
const SILENT: f32 = 60.0;

struct Chain(LiveChain);

impl StereoProcessor for Chain {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.0.prepare(sample_rate, max_frames);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.0.process(input, output, frames);
    }
}

/// A flat sound, but for the preamp of its EQ.
fn sound(preamp_db: f32) -> LiveParams {
    LiveParams {
        version: nf_live::LIVE_PARAMS_VERSION,
        process: true,
        // A disabled correction is the Neutrafi switch turned off.
        correction: nf_correction::CorrectionSettings {
            enabled: true,
            ..nf_correction::CorrectionSettings::none()
        },
        night: None,
        channel_delay_ms: [0.0, 0.0],
        bypassed: false,
        compare: false,
        auto_headroom: false,
        target: Vec::new(),
        eq: nf_eq::GlobalEq {
            preamp_db,
            ..Default::default()
        },
        compare_offset_db: 0.0,
        emulation: None,
        limiter_ceiling_dbfs: nf_live::DEFAULT_LIMITER_CEILING_DBFS,
        route: nf_live::Route::default(),
    }
}

/// A destination on `output` whose preamp is `preamp_db`, and what changes it.
fn destination(output: &str, preamp_db: f32) -> (Destination, LiveChainPublisher) {
    let (chain, publisher) = build_live_chain(&sound(preamp_db), 48_000).expect("a chain");
    let destination = Destination {
        output: output.to_owned(),
        processor: Box::new(Chain(chain)),
    };
    (destination, publisher)
}

/// A session that plays on the default output and on `destinations`.
fn start_group(
    pipe: &pipe::Pipe,
    first: &str,
    destinations: Vec<Destination>,
) -> LinuxAudioSession {
    let mut options = options(pipe);
    options.destinations = (first.to_owned(), destinations);
    LinuxAudioSession::start(Box::new(Gain(1.0)), options).expect("start the session")
}

/// How far below the sine each sink plays it, in dB, all recorded at once.
fn drops(sinks: &[&'static str]) -> Vec<f32> {
    thread::sleep(Duration::from_millis(500));
    let player = client::play_sine(4, f64::from(SINE));
    // All recorders start before the first one is waited for.
    #[allow(clippy::needless_collect)]
    let recorders: Vec<_> = sinks
        .iter()
        .map(|&sink| thread::spawn(move || client::record_monitor(sink, 3)))
        .collect();
    let drops = recorders
        .into_iter()
        .map(|recorder| drop_db(SINE, settled_peak(&recorder.join().expect("recorder"))))
        .collect();
    player.join().expect("sine player");
    drops
}

/// Asserts the level of each sink, `None` for silence.
#[track_caller]
fn assert_drops(sinks: &[&'static str], wanted: &[Option<f32>]) {
    let measured = drops(sinks);
    for ((sink, measured), wanted) in sinks.iter().zip(&measured).zip(wanted) {
        let fits = match wanted {
            Some(wanted) => (measured - wanted).abs() < 0.5,
            None => *measured > SILENT,
        };
        assert!(fits, "{sink}: {measured} dB down, expected {wanted:?}");
    }
}

fn nodes_of_the_group() -> usize {
    let snap = client::snapshot();
    snap.nodes
        .values()
        .filter(|name| name.starts_with("neutrafi-group"))
        .count()
}

const BOTH: [&str; 2] = ["fake-speakers", "fake-headphones"];

#[test]
fn each_output_plays_its_own_sound_and_changes_alone() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(None);
    let (headphones, mut publisher) = destination("fake-headphones", -6.0);
    let session = start_group(&pipe, "fake-speakers", vec![headphones]);
    await_graph("the monitor feeds the group and no loop forms", |snap| {
        snap.linked("neutrafi", "neutrafi-group-monitor")
            && snap.linked("neutrafi-group", "fake-headphones")
            && !snap.linked("neutrafi-group", "neutrafi")
            && !snap.linked("neutrafi-group", "fake-speakers")
    });
    assert_drops(&BOTH, &[Some(0.0), Some(6.0)]);

    publisher.publish(&sound(-12.0)).expect("publish");
    assert_drops(&BOTH, &[Some(0.0), Some(12.0)]);

    // A bypass takes out the EQ of this destination, and so does its switch.
    let mut bypassed = sound(-12.0);
    bypassed.bypassed = true;
    publisher.publish(&bypassed).expect("publish");
    assert_drops(&BOTH, &[Some(0.0), Some(0.0)]);
    let mut off = sound(-12.0);
    off.process = false;
    publisher.publish(&off).expect("publish");
    assert_drops(&BOTH, &[Some(0.0), Some(0.0)]);

    // An excluded app plays past Neutrafi, on the first output only.
    set_excluded_apps(vec!["org.example.Sine".to_owned()]);
    assert_drops(&BOTH, &[Some(0.0), None]);
    set_excluded_apps(Vec::new());
    session.stop();
    assert_eq!(nodes_of_the_group(), 0, "the group leaves no node");
}

#[test]
fn the_sink_volume_stays_on_the_first_output_and_a_mute_silences_all() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(None);
    let (headphones, _publisher) = destination("fake-headphones", 0.0);
    let session = start_group(&pipe, "fake-speakers", vec![headphones]);
    session.set_sink_volume(SinkVolume {
        volumes: vec![0.125; 2],
        mute: false,
    });
    assert_drops(&["fake-headphones"], &[Some(0.0)]);
    session.set_sink_volume(SinkVolume {
        volumes: vec![0.125; 2],
        mute: true,
    });
    assert_drops(&BOTH, &[None, None]);
    // A group that starts while muted is silent too.
    let (headphones, _publisher) = destination("fake-headphones", 0.0);
    session.set_destinations("fake-speakers", vec![headphones]);
    assert_drops(&BOTH, &[None, None]);
    session.set_sink_volume(SinkVolume {
        volumes: vec![0.125; 2],
        mute: false,
    });
    assert_drops(&["fake-headphones"], &[Some(0.0)]);
    session.stop();
}

#[test]
fn a_destination_that_goes_away_comes_back_and_the_others_play_on() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(None);
    // Its output is not there yet.
    let (runtime, _publisher) = destination("runtime-sink", -6.0);
    let session = start_group(&pipe, "fake-speakers", vec![runtime]);
    assert_drops(&["fake-speakers"], &[Some(0.0)]);
    for _ in 0..2 {
        let node = client.create_sink("runtime-sink", 500);
        await_graph("the destination plays", |snap| {
            snap.linked("neutrafi-group", "runtime-sink")
        });
        assert_drops(&["fake-speakers", "runtime-sink"], &[Some(0.0), Some(6.0)]);
        client.destroy(node);
        await_graph("the sink is gone", |snap| snap.id("runtime-sink").is_none());
        assert_drops(&["fake-speakers"], &[Some(0.0)]);
        assert!(session.is_running());
    }
    session.stop();
}

#[test]
fn a_destination_the_sound_moves_to_does_not_play_it_twice() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    let client = Client::connect();
    let first = client.create_sink("runtime-sink", 2000);
    await_graph("the sink is up", |snap| snap.id("runtime-sink").is_some());
    client.set_configured(Some("runtime-sink"));
    let (speakers, _publisher) = destination("fake-speakers", -6.0);
    let session = start_group(&pipe, "runtime-sink", vec![speakers]);
    assert_eq!(session.info().target, "runtime-sink");
    assert_drops(&["fake-speakers"], &[Some(6.0)]);
    client.destroy(first);
    pipe::wait_for(WAIT, || session.info().target == "fake-speakers").expect("the sound moved");
    assert_drops(&["fake-speakers"], &[Some(0.0)]);
    session.stop();
}

#[test]
fn a_group_is_replaced_and_ended_while_the_first_output_plays() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(None);
    let session = start_group(&pipe, "fake-speakers", Vec::new());
    assert_drops(&BOTH, &[Some(0.0), None]);
    for preamp in [-6.0, -12.0] {
        let (headphones, _publisher) = destination("fake-headphones", preamp);
        session.set_destinations("fake-speakers", vec![headphones]);
        assert_drops(&BOTH, &[Some(0.0), Some(-preamp)]);
    }
    session.set_destinations("fake-speakers", Vec::new());
    assert_drops(&BOTH, &[Some(0.0), None]);
    assert_eq!(nodes_of_the_group(), 0);
    session.stop();
}

#[test]
fn the_group_plays_again_after_a_session_manager_restart() {
    let Some(mut pipe) = pipe::start() else {
        return;
    };
    wait_for_sinks();
    Client::connect().set_configured(None);
    let (headphones, _publisher) = destination("fake-headphones", -6.0);
    let session = start_group(&pipe, "fake-speakers", vec![headphones]);
    pipe.restart_wireplumber();
    await_graph("both outputs play again", |snap| {
        snap.linked("neutrafi-output", "fake-speakers")
            && snap.linked("neutrafi", "neutrafi-group-monitor")
            && snap.linked("neutrafi-group", "fake-headphones")
    });
    assert_drops(&BOTH, &[Some(0.0), Some(6.0)]);
    session.stop();
}

#[test]
fn a_new_session_plays_the_group_after_a_sound_server_restart() {
    let Some(mut pipe) = pipe::start() else {
        return;
    };
    // A thread of its own: the metadata handle of the thread dies with PipeWire.
    thread::spawn(|| {
        wait_for_sinks();
        Client::connect().set_configured(None);
    })
    .join()
    .expect("sinks");
    let (headphones, _publisher) = destination("fake-headphones", -6.0);
    let session = start_group(&pipe, "fake-speakers", vec![headphones]);
    pipe.kill_pipewire();
    pipe::wait_for(WAIT, || !session.is_running()).expect("the session ends");
    session.stop();
    pipe.start_pipewire();
    pipe.start_wireplumber("wireplumber-2");
    thread::spawn(wait_for_sinks).join().expect("sinks");
    let (headphones, _publisher) = destination("fake-headphones", -6.0);
    let session = start_group(&pipe, "fake-speakers", vec![headphones]);
    assert_drops(&BOTH, &[Some(0.0), Some(6.0)]);
    session.stop();
}

/// When the sine reaches `sink`.
fn onset(sink: &'static str) -> thread::JoinHandle<Instant> {
    thread::spawn(move || {
        for (came, block) in client::record_times(sink, 3) {
            if let Some(at) = block.iter().position(|sample| sample.abs() > SINE / 2.0) {
                return came + Duration::from_secs_f64(at as f64 / 48_000.0);
            }
        }
        panic!("{sink} heard nothing");
    })
}

#[test]
fn a_destination_stays_within_two_blocks_of_the_first_output() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(None);
    let (headphones, _publisher) = destination("fake-headphones", 0.0);
    // The same chain on both, so only the path differs.
    let (first, _first_publisher) = destination("unused", 0.0);
    let mut options = options(&pipe);
    options.destinations = ("fake-speakers".to_owned(), vec![headphones]);
    let session = LinuxAudioSession::start(first.processor, options).expect("start");
    thread::sleep(Duration::from_secs(1));
    let (speakers, headphones) = (onset("fake-speakers"), onset("fake-headphones"));
    thread::sleep(Duration::from_millis(500));
    let player = client::play_sine(2, f64::from(SINE));
    let speakers = speakers.join().expect("speakers");
    let headphones = headphones.join().expect("headphones");
    player.join().expect("sine player");
    let later = headphones.checked_duration_since(speakers).map_or_else(
        || -(speakers - headphones).as_secs_f64(),
        |d| d.as_secs_f64(),
    );
    println!("the destination is {:.1} ms later", later * 1_000.0);
    // Two blocks of the test server.
    assert!(later.abs() < 0.043, "{later} s");
    session.stop();
}

struct Panics;

impl StereoProcessor for Panics {
    fn process(&mut self, _input: &[f32], _output: &mut [f32], _frames: usize) {
        panic!("test panic");
    }
}

#[test]
fn a_destination_whose_processor_fails_is_reported() {
    let Some(pipe) = pipe::start() else { return };
    wait_for_sinks();
    Client::connect().set_configured(None);
    let broken = Destination {
        output: "fake-headphones".to_owned(),
        processor: Box::new(Panics),
    };
    let session = start_group(&pipe, "fake-speakers", vec![broken]);
    assert_drops(&BOTH, &[Some(0.0), Some(0.0)]);
    assert!(session.faulted());
    session.stop();
}
