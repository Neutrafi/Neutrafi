#![allow(clippy::float_cmp)]

use super::*;
use std::cell::{Cell, RefCell};

/// Streams by id, with their app and volume, and the calls made.
#[derive(Default)]
struct Mixer {
    streams: RefCell<BTreeMap<String, (String, Vec<f32>)>>,
    lists: Cell<u32>,
    writes: Cell<u32>,
}

impl Mixer {
    fn with(streams: &[(&str, &str, f32)]) -> Self {
        let mixer = Self::default();
        for (id, app, volume) in streams {
            mixer.add(id, app, *volume);
        }
        mixer
    }

    fn add(&self, id: &str, app: &str, volume: f32) {
        let entry = (app.to_string(), vec![volume, volume / 2.0]);
        self.streams.borrow_mut().insert(id.to_string(), entry);
    }

    fn remove(&self, id: &str) {
        self.streams.borrow_mut().remove(id);
    }

    fn volume(&self, id: &str) -> f32 {
        self.streams.borrow()[id].1[0]
    }

    fn heard(&self, talking: f32) -> Vec<Heard> {
        self.streams
            .borrow()
            .iter()
            .map(|(id, (app, _))| Heard {
                id: id.clone(),
                app: app.clone(),
                peak: if app == "zoom" { talking } else { 0.8 },
            })
            .collect()
    }
}

impl DuckMixer for Mixer {
    fn streams(&self) -> Result<Vec<DuckStream>, DeviceError> {
        self.lists.set(self.lists.get() + 1);
        Ok(self
            .streams
            .borrow()
            .iter()
            .map(|(id, (app, volume))| DuckStream {
                id: id.clone(),
                app: app.clone(),
                volume: volume.clone(),
            })
            .collect())
    }

    fn set_volume(&self, id: &str, volume: &[f32]) -> Result<(), DeviceError> {
        self.writes.set(self.writes.get() + 1);
        if let Some(stream) = self.streams.borrow_mut().get_mut(id) {
            stream.1 = volume.to_vec();
        }
        Ok(())
    }
}

const TICK: Duration = Duration::from_millis(50);

struct Run {
    ducker: Ducker,
    now: Duration,
}

impl Run {
    fn new() -> Self {
        let mut ducker = Ducker::default();
        ducker.configure(settings());
        Self {
            ducker,
            now: Duration::from_secs(10),
        }
    }

    fn run(&mut self, mixer: &Mixer, seconds: f32, talking: f32) {
        for _ in 0..(seconds / TICK.as_secs_f32()).round() as u32 {
            self.now += TICK;
            self.ducker.tick(mixer, &mixer.heard(talking), self.now);
        }
    }
}

fn settings() -> DuckSettings {
    DuckSettings {
        enabled: true,
        level: 0.25,
        call_apps: vec!["Zoom".into()],
        excluded: vec!["reaper".into()],
    }
}

fn file(name: &str) -> PathBuf {
    let file = std::env::temp_dir().join(format!("nf-duck-{}-{name}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    file
}

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} is not {b}");
}

#[test]
fn the_others_are_lowered_while_the_call_app_talks_and_come_back() {
    let mixer = Mixer::with(&[
        ("1", "music", 0.8),
        ("2", "zoom", 1.0),
        ("3", "reaper", 1.0),
    ]);
    let mut run = Run::new();
    let file = file("back");
    run.ducker.open(file.clone());
    run.run(&mixer, 1.0, 0.5);
    close(mixer.volume("1"), 0.2);
    assert_eq!(mixer.volume("2"), 1.0, "the call app");
    assert_eq!(mixer.volume("3"), 1.0, "an excluded app");
    close(run.ducker.own_level("Music").expect("held"), 0.8);
    assert!(file.exists());

    // A short gap between words keeps the duck.
    run.run(&mixer, 0.2, 0.0);
    close(mixer.volume("1"), 0.2);
    run.run(&mixer, 3.0, 0.0);
    close(mixer.volume("1"), 0.8);
    close(mixer.streams.borrow()["1"].1[1], 0.4);
    assert_eq!(run.ducker.own_level("music"), None);
    assert!(!file.exists());
    // One fade down and one up, in steps, and hardly any reading.
    assert!(mixer.writes.get() <= 20, "{} writes", mixer.writes.get());
    assert!(mixer.writes.get() >= 6, "{} writes", mixer.writes.get());
    assert!(mixer.lists.get() <= 4, "{} lists", mixer.lists.get());
}

#[test]
fn without_a_call_app_or_a_voice_the_mixer_is_left_alone() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let mut run = Run::new();
    run.run(&mixer, 1.0, 0.01);
    run.ducker.configure(DuckSettings {
        call_apps: Vec::new(),
        ..settings()
    });
    assert!(!run.ducker.active());
    run.run(&mixer, 1.0, 0.9);
    assert_eq!((mixer.lists.get(), mixer.writes.get()), (0, 0));
}

#[test]
fn a_level_set_while_lowered_is_the_one_that_comes_back() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let mut run = Run::new();
    run.run(&mixer, 1.0, 0.5);
    assert!(run.ducker.set_level(&mixer, "Music", 0.4).expect("set"));
    close(mixer.volume("1"), 0.1);
    close(run.ducker.own_level("music").expect("held"), 0.4);
    assert!(!run.ducker.set_level(&mixer, "other", 0.4).expect("set"));
    run.run(&mixer, 3.0, 0.0);
    close(mixer.volume("1"), 0.4);
}

#[test]
fn a_change_in_another_mixer_is_the_users_level() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let mut run = Run::new();
    run.run(&mixer, 1.0, 0.5);
    mixer.add("1", "music", 0.6);
    run.run(&mixer, 3.0, 0.0);
    close(mixer.volume("1"), 0.6);
}

#[test]
fn a_new_stream_of_a_lowered_app_starts_lowered_and_gets_the_users_level() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let mut run = Run::new();
    run.run(&mixer, 1.0, 0.5);
    // The mixer remembered the lowered volume for the next stream.
    mixer.add("4", "music", 0.2);
    run.run(&mixer, 0.1, 0.5);
    close(mixer.volume("4"), 0.2);
    run.run(&mixer, 3.0, 0.0);
    close(mixer.volume("4"), 0.8);
    close(mixer.volume("1"), 0.8);
}

#[test]
fn a_stream_that_ends_while_lowered_gets_its_level_when_the_app_plays_again() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let mut run = Run::new();
    let file = file("ended");
    run.ducker.open(file.clone());
    run.run(&mixer, 1.0, 0.5);
    mixer.remove("1");
    run.run(&mixer, 3.0, 0.0);
    close(run.ducker.own_level("music").expect("kept"), 0.8);
    assert!(file.exists() && run.ducker.active());
    mixer.add("5", "music", 0.2);
    run.run(&mixer, 0.5, 0.0);
    close(mixer.volume("5"), 0.8);
    assert!(!file.exists() && run.ducker.own_level("music").is_none());
}

#[test]
fn after_a_crash_the_next_start_puts_the_level_back() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let file = file("crash");
    let mut run = Run::new();
    run.ducker.open(file.clone());
    run.run(&mixer, 1.0, 0.5);
    drop(run);
    close(mixer.volume("1"), 0.2);

    let mut next = Run::new();
    next.ducker.configure(DuckSettings::default());
    next.ducker.open(file.clone());
    assert!(next.ducker.active());
    next.run(&mixer, 0.2, 0.0);
    close(mixer.volume("1"), 0.8);
    close(mixer.streams.borrow()["1"].1[1], 0.4);
    assert!(!file.exists() && !next.ducker.active());
}

#[test]
fn a_quit_puts_every_level_back_at_once() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let mut run = Run::new();
    let file = file("quit");
    run.ducker.open(file.clone());
    run.run(&mixer, 1.0, 0.5);
    run.ducker.release(&mixer);
    close(mixer.volume("1"), 0.8);
    assert!(!file.exists());
}

#[test]
fn a_lowered_level_comes_back_when_the_file_cannot_be_written_any_more() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let mut run = Run::new();
    run.run(&mixer, 1.0, 0.5);
    close(mixer.volume("1"), 0.2);
    run.ducker.file = Some(std::env::temp_dir().join("nf-duck-no-folder/x/levels.json"));
    run.run(&mixer, 0.1, 0.5);
    close(mixer.volume("1"), 0.8);
}

#[test]
fn nothing_is_lowered_when_the_levels_cannot_be_saved() {
    let mixer = Mixer::with(&[("1", "music", 0.8), ("2", "zoom", 1.0)]);
    let mut run = Run::new();
    run.ducker
        .open(std::env::temp_dir().join("nf-duck-no-folder/x/levels.json"));
    run.run(&mixer, 1.0, 0.5);
    assert_eq!(mixer.writes.get(), 0);
    close(mixer.volume("1"), 0.8);
}
