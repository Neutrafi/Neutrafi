//! What a listener hears when the sound moves to another output: it fades out
//! there, and in on the new one at nearly the same time.
#![allow(clippy::panic)] // harness helpers panic with the graph on failure
#![cfg(target_os = "linux")]

mod common;

use common::client::{self, Client};
use common::pipe;
use common::session::{start_session, wait_for_sinks, WAIT};
use nf_audio_linux::{dropout_snapshot, play_on};
use std::thread;
use std::time::{Duration, Instant};

const SWITCHES: usize = 8;
/// A sample below this is silence. A sine that starts or stops without a fade
/// jumps over it nearly always.
const SILENCE: f32 = 0.004;
/// The samples of silence that end a sound: 2 ms, longer than any zero crossing.
const PAUSE: usize = 96;
/// The silence between the two outputs, or the time both play, is shorter than this.
const SHORT: Duration = Duration::from_millis(60);

/// The start or the end of a sound: when, and how loud its first or last sample is.
#[derive(Clone, Copy, Debug)]
struct Edge {
    at: Instant,
    starts: bool,
    level: f32,
}

fn edges(blocks: &[(Instant, Vec<f32>)]) -> Vec<Edge> {
    let mut edges = Vec::new();
    let (mut last, mut quiet): (Option<(Instant, f32)>, usize) = (None, 0);
    for (came, block) in blocks {
        for (index, sample) in block.iter().enumerate() {
            let before = Duration::from_secs_f64((block.len() - index) as f64 / 48_000.0);
            let (at, level) = (*came - before, sample.abs());
            if level > SILENCE {
                if last.is_none() {
                    let starts = true;
                    edges.push(Edge { at, starts, level });
                }
                (last, quiet) = (Some((at, level)), 0);
            } else if let Some((at, level)) = last {
                quiet += 1;
                if quiet > PAUSE {
                    let starts = false;
                    edges.push(Edge { at, starts, level });
                    last = None;
                }
            }
        }
    }
    edges
}

/// The time between the end on the old output and the start on the new one, for a
/// switch asked for at `asked` that fades out and in, else `None`. The new one can
/// be first: it starts while the old one still plays its last block.
fn soft_switch(asked: Instant, old: &[Edge], new: &[Edge]) -> Option<Duration> {
    let end = old.iter().find(|edge| !edge.starts && edge.at > asked)?;
    let start = new.iter().find(|edge| edge.starts && edge.at > asked)?;
    let soft = end.level < 0.02 && start.level < 0.02;
    soft.then(|| start.at.max(end.at) - start.at.min(end.at))
}

/// The outputs that the session manager plays on when Neutrafi is gone, in order.
fn remembered_outputs() -> Vec<String> {
    let folder = std::env::var("XDG_STATE_HOME").expect("state folder");
    let file = std::fs::read_to_string(format!("{folder}/wireplumber/default-nodes"));
    let file = file.unwrap_or_default();
    let mut outputs: Vec<(&str, &str)> = file
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.starts_with("default.configured.audio.sink"))
        .collect();
    outputs.sort_unstable();
    // WirePlumber 0.4 also has the current one at the top of the list.
    outputs.dedup_by_key(|(_, name)| *name);
    outputs.iter().map(|(_, name)| (*name).to_owned()).collect()
}

/// The gap of each soft switch, out of [`SWITCHES`], and all edges for the
/// report. `switch` moves the sound to an output.
fn soft_switches(switch: impl Fn(&Client, &str)) -> Option<(Vec<Duration>, [Vec<Edge>; 2])> {
    let pipe = pipe::start()?;
    wait_for_sinks();
    let client = Client::connect();
    client.set_configured(Some("fake-speakers"));
    let session = start_session(&pipe, 1.0);
    let player = client::play_sine(7, 0.25);
    thread::sleep(Duration::from_millis(500));
    let speakers = thread::spawn(|| client::record_times("fake-speakers", 5));
    let headphones = thread::spawn(|| client::record_times("fake-headphones", 5));
    thread::sleep(Duration::from_millis(800));
    let before = dropout_snapshot();
    let outputs = ["fake-headphones", "fake-speakers"];
    let mut asked = Vec::new();
    for output in outputs.iter().cycle().take(SWITCHES) {
        asked.push(Instant::now());
        switch(&client, output);
        pipe::wait_for(WAIT, || session.info().target == *output).expect("the output moved");
        thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(dropout_snapshot(), before, "a switch counts no dropout");
    let remembered = || remembered_outputs() == ["neutrafi", outputs[1], outputs[0]];
    let remembered = pipe::wait_for(WAIT, remembered);
    remembered.expect("the session manager knows the outputs, the last one first");
    let speakers = edges(&speakers.join().expect("recorder"));
    let headphones = edges(&headphones.join().expect("recorder"));
    player.join().expect("sine player");
    session.stop();

    let mut gaps: Vec<Duration> = Vec::new();
    for (index, asked) in asked.into_iter().enumerate() {
        let (old, new) = if index % 2 == 0 {
            (&speakers, &headphones)
        } else {
            (&headphones, &speakers)
        };
        gaps.extend(soft_switch(asked, old, new).filter(|gap| *gap < SHORT));
    }
    Some((gaps, [speakers, headphones]))
}

/// A choice in Neutrafi. PipeWire itself leaves 15 to 45 ms of silence and cuts
/// the sound hard.
#[test]
fn a_switch_fades_out_and_in_without_a_pause() {
    let switch = |_: &Client, output: &str| assert!(play_on(output), "the output moved");
    let Some((gaps, edges)) = soft_switches(switch) else {
        return;
    };
    assert_eq!(gaps.len(), SWITCHES, "{gaps:?}; {edges:?}");
}

/// A choice in the system settings. The session manager can take the app away
/// from Neutrafi for a moment, more often on a busy computer, so only some of
/// these switches have to be soft.
#[test]
fn a_new_system_default_moves_the_sound_too() {
    let switch = |client: &Client, output: &str| {
        client.set_configured(Some(output));
        client.sync();
    };
    let Some((gaps, edges)) = soft_switches(switch) else {
        return;
    };
    assert!(!gaps.is_empty(), "{edges:?}");
}
