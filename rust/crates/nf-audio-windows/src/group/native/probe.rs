//! Measurements on a real PC, run by hand: `cargo test -p nf-audio-windows
//! probe -- --ignored --nocapture --test-threads=1`. They play only silence and
//! tones at -60 dBFS, change no setting and take under a minute. What they copy
//! from other apps is cut to that level too.
//!
//! The helpers are this test program started again, with a part in `PART`.

use super::*;
use std::process::{Child, Command, Stdio};
use windows::Win32::Media::Audio::{IAudioStreamVolume, ISimpleAudioVolume, DEVICE_STATE_ACTIVE};

const RATE: u32 = 48_000;
/// -60 dBFS.
const QUIET: f32 = 0.001;
const PART: &str = "NF_PROBE_PART";

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_part(part: &str, value: &str) -> ChildGuard {
    let exe = std::env::current_exe().expect("test program");
    let child = Command::new(exe)
        .args(["--ignored", "--exact", "group::native::probe::part"])
        .args(["--nocapture", "--test-threads=1"])
        .env(PART, format!("{part} {value}"))
        .stderr(Stdio::inherit())
        .spawn()
        .expect("helper process");
    ChildGuard(child)
}

fn devices() -> IMMDeviceEnumerator {
    // SAFETY: COM is initialised by the caller's `Com`.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.expect("devices")
}

fn outputs(devices: &IMMDeviceEnumerator) -> (String, Vec<String>) {
    let default = default_output(devices).0.expect("a default output");
    // SAFETY: the enumerator is live; every object and string is owned and freed here.
    let others = unsafe {
        let all = devices
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .expect("outputs");
        (0..all.GetCount().expect("count"))
            .filter_map(|index| all.Item(index).ok()?.GetId().ok())
            .map(|raw| {
                let id = String::from_utf16_lossy(raw.as_wide());
                CoTaskMemFree(Some(raw.0.cast_const().cast()));
                id
            })
            .filter(|id| *id != default)
            .collect()
    };
    (default, others)
}

/// Plays `frequency` at -60 dBFS on the default output. With `bursts`, only the
/// first 20 ms of every second.
struct Tone {
    out: Out,
    frequency: f32,
    bursts: bool,
    at: u32,
    level: Level,
}

impl Tone {
    fn new(devices: &IMMDeviceEnumerator, frequency: f32, bursts: bool) -> Self {
        let id = default_output(devices).0.expect("a default output");
        let out = Out::open(devices, &id, RATE).expect("tone stream");
        let mut level = Level::new();
        level.aim(1.0, RATE);
        Self {
            out,
            frequency,
            bursts,
            at: 0,
            level,
        }
    }

    fn fill(&mut self) {
        let queued = self.out.queued().expect("padding");
        let frames = (RATE / 25).saturating_sub(queued);
        let sound: Vec<f32> = (0..frames)
            .flat_map(|frame| {
                let at = self.at + frame;
                let on = !self.bursts || (at % RATE >= RATE / 2 && at % RATE < RATE / 2 + 960);
                let turn = self.frequency * (at % RATE) as f32 / RATE as f32;
                let sample = QUIET * (std::f32::consts::TAU * turn).sin();
                [if on { sample } else { 0.0 }; 2]
            })
            .collect();
        self.at += frames;
        self.out
            .write(queued, 0, &sound, &mut self.level)
            .expect("tone");
    }

    /// Plays for `time`, filling `heard` from `recording`.
    fn play_and_record(&mut self, time: Duration, recording: &Recording) -> Vec<f32> {
        let mut heard = Vec::new();
        let mut packet = Vec::with_capacity(RATE as usize);
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.fill();
            recording.ready.wait(PERIOD_WAIT_MS);
            recording.read(&mut packet).expect("record");
            heard.extend(packet.iter().step_by(2));
        }
        heard
    }
}

/// The amplitude of `frequency` in the last second of `heard`.
fn amplitude(heard: &[f32], frequency: f32) -> f32 {
    let window = &heard[heard.len().saturating_sub(RATE as usize)..];
    let (mut re, mut im) = (0.0_f64, 0.0_f64);
    for (at, sample) in window.iter().enumerate() {
        let turn = std::f64::consts::TAU * f64::from(frequency) * at as f64 / f64::from(RATE);
        re += f64::from(*sample) * turn.cos();
        im += f64::from(*sample) * turn.sin();
    }
    (2.0 * re.hypot(im) / window.len().max(1) as f64) as f32
}

#[test]
#[ignore = "runs only as a helper of the probes below"]
fn part() {
    let Ok(part) = std::env::var(PART) else {
        return;
    };
    let _com = Com::init();
    let devices = devices();
    match part.split_once(' ') {
        Some(("tone", frequency)) => {
            let mut tone = Tone::new(&devices, frequency.parse().expect("frequency"), false);
            // Ends by itself, in case the probe is killed before it can end it.
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(60) {
                tone.fill();
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        Some(("engine", output)) => engine_part(&devices, output),
        _ => {}
    }
}

/// The loop of the engine for one output, telling what its buffer and rate do.
fn engine_part(devices: &IMMDeviceEnumerator, output: &str) {
    let recording = Recording::open(std::process::id(), RATE).expect("recording");
    let destination = Destination {
        id: output.to_string(),
        gain: 1.0,
    };
    let mut lane = Lane::new(destination, RATE);
    lane.open(devices, RATE);
    assert_eq!(lane.problem, None);
    let mut sound = Vec::with_capacity(RATE as usize / 2);
    let start = Instant::now();
    let mut report_at = start + Duration::from_secs(3);
    let (mut low, mut high, mut dry, mut frames) = (u32::MAX, 0, 0, 0_u64);
    let (mut packets, mut largest) = (0_u32, 0);
    while start.elapsed() < Duration::from_secs(34) {
        recording.ready.wait(PERIOD_WAIT_MS);
        recording.read(&mut sound).expect("record");
        frames += sound.len() as u64 / 2;
        largest = largest.max(sound.len() / 2);
        // A recording about 200 ppm slow: the rate has to follow it, or the
        // output's buffer drains by ten frames a second.
        packets += u32::from(!sound.is_empty());
        if packets % 10 == 0 {
            sound.truncate(sound.len().saturating_sub(2));
        }
        lane.level.aim(1.0, RATE);
        let queued = lane.out.as_ref().expect("open").queued().expect("padding");
        // Another app may be playing on this PC: never pass it on loudly.
        sound
            .iter_mut()
            .for_each(|sample| *sample = sample.clamp(-QUIET, QUIET));
        lane.play(&sound);
        assert_eq!(lane.problem, None);
        if start.elapsed() > Duration::from_secs(1) && !sound.is_empty() {
            low = low.min(queued);
            high = high.max(queued);
            dry += u32::from(queued == 0);
        }
        if Instant::now() >= report_at {
            report_at += Duration::from_secs(5);
            eprintln!(
                "engine {:>2} s: queued before write {low}..{high} frames, dry {dry}, \
                 rate {:.2}, recorded {:.0} frames/s, largest piece {largest}",
                start.elapsed().as_secs(),
                lane.rate,
                frames as f64 / start.elapsed().as_secs_f64(),
            );
            (low, high) = (u32::MAX, 0);
        }
    }
}

#[test]
#[ignore = "opens streams on a real PC"]
fn probe_recording() {
    let _com = Com::init();
    let devices = devices();
    eprintln!("Windows build {}", windows_build());
    // SAFETY: only reads the default output's volume.
    unsafe {
        let device = devices
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .expect("default");
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).expect("volume");
        eprintln!(
            "default output volume {:.3}, muted {}",
            volume.GetMasterVolumeLevelScalar().expect("level"),
            volume.GetMute().expect("mute").as_bool()
        );
    }
    let other = start_part("tone", "1000");
    let mut tone = Tone::new(&devices, 1500.0, false);
    std::thread::sleep(Duration::from_millis(1500));
    let second = Duration::from_millis(1500);
    let without = |process| Recording::open(process, RATE).expect("process loopback");

    let heard = tone.play_and_record(second, &without(other.0.id()));
    eprintln!(
        "without the helper: helper 1000 Hz {:.6}, ours 1500 Hz {:.6}, {} frames in 1.5 s",
        amplitude(&heard, 1000.0),
        amplitude(&heard, 1500.0),
        heard.len()
    );
    assert!(amplitude(&heard, 1500.0) > QUIET * 0.3);
    assert!(amplitude(&heard, 1000.0) < QUIET * 0.05);

    let heard = tone.play_and_record(second, &without(std::process::id()));
    eprintln!(
        "without our tree: helper {:.6}, ours {:.6}, {} frames",
        amplitude(&heard, 1000.0),
        amplitude(&heard, 1500.0),
        heard.len()
    );
    assert!(amplitude(&heard, 1500.0) < QUIET * 0.05);
    assert!(amplitude(&heard, 1000.0) < QUIET * 0.05);

    let recording = without(other.0.id());
    // SAFETY: the stream is live; the volumes are of this test's own stream and session,
    // only lowered, and put back.
    unsafe {
        let stream: IAudioStreamVolume = tone.out.client.GetService().expect("stream volume");
        stream.SetAllVolumes(&[0.5, 0.5]).expect("lower");
        let heard = tone.play_and_record(second, &recording);
        eprintln!("stream volume 0.5: ours {:.6}", amplitude(&heard, 1500.0));
        stream.SetAllVolumes(&[1.0, 1.0]).expect("restore");
        let session: ISimpleAudioVolume = tone.out.client.GetService().expect("session volume");
        let before = session.GetMasterVolume().expect("session level");
        session
            .SetMasterVolume(before * 0.5, std::ptr::null())
            .expect("lower");
        let heard = tone.play_and_record(second, &recording);
        eprintln!("session volume x0.5: ours {:.6}", amplitude(&heard, 1500.0));
        session
            .SetMasterVolume(before, std::ptr::null())
            .expect("restore");

        // Does our own level in the volume mixer also turn down what we record?
        // We play silence and listen to the helper only.
        tone.frequency = 0.0;
        let sleeper = sleeper();
        let recording = without(sleeper.0.id());
        let heard = tone.play_and_record(second, &recording);
        eprintln!(
            "helper, our level {before:.2}: {:.6}",
            amplitude(&heard, 1000.0)
        );
        session
            .SetMasterVolume(before * 0.5, std::ptr::null())
            .expect("lower");
        let heard = tone.play_and_record(second, &recording);
        eprintln!("helper, our level x0.5: {:.6}", amplitude(&heard, 1000.0));
        session
            .SetMasterVolume(before, std::ptr::null())
            .expect("restore");
    }
}

/// A process that plays nothing, for a recording that is to leave nothing out.
fn sleeper() -> ChildGuard {
    ChildGuard(
        Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .expect("sleeper"),
    )
}

#[test]
#[ignore = "plays on a second output of a real PC"]
fn probe_engine() {
    let _com = Com::init();
    let devices = devices();
    let (default, others) = outputs(&devices);
    eprintln!("default {default}\nothers {others:?}");

    // The public engine: a second output, the default one and one that is not there.
    let engine = GroupEngine::start(
        RATE,
        others
            .iter()
            .chain([&default, &"{0.0.0.00000000}.{gone}".to_string()])
            .map(|id| Destination {
                id: id.clone(),
                // Silence: the engine would copy whatever this PC plays.
                gain: 0.0,
            })
            .collect(),
    )
    .expect("engine");
    std::thread::sleep(Duration::from_millis(500));
    for status in engine.status() {
        eprintln!("{}: {:?}", status.id, status.problem);
    }
    drop(engine);

    // With one output only, the copy goes there too: the delay is still the
    // copy's, but one clock cannot show drift.
    let output = others.first().unwrap_or(&default);
    eprintln!("the copy plays on {output}");
    let _engine = start_part("engine", output);
    // Records every app: the bursts themselves and the copy the helper plays.
    let sleeper = sleeper();
    let mut tone = Tone::new(&devices, 1000.0, true);
    let recording = Recording::open(sleeper.0.id(), RATE).expect("process loopback");
    let heard = tone.play_and_record(Duration::from_secs(36), &recording);
    let mut onsets = Vec::new();
    let mut quiet = usize::MAX / 2;
    for (at, sample) in heard.iter().enumerate() {
        if sample.abs() > QUIET * 0.3 {
            if quiet > RATE as usize / 100 {
                onsets.push(at);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    let delays: Vec<f64> = onsets
        .windows(2)
        .filter(|pair| pair[1] - pair[0] < RATE as usize / 3)
        .map(|pair| (pair[1] - pair[0]) as f64 * 1000.0 / f64::from(RATE))
        .collect();
    eprintln!(
        "{} onsets; copy follows after ms: {delays:.1?}",
        onsets.len()
    );
}
