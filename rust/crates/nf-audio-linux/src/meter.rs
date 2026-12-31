//! The peak level of each app that plays, for the activity bar and for ducking.
//!
//! One capture stream on the node of each app stream, as the meters of a mixer
//! are. It names no rate and no latency and it is passive, so it changes
//! nothing about how the device runs. It runs only while somebody asks.

use crate::conn::Conn;
use crate::format::Kind;
use crate::rt::CallbackGuard;
use crate::streams::format_pod;
use crate::LinuxAudioError;
use nf_devices::Heard;
use pipewire::keys;
use pipewire::properties::properties;
use pipewire::spa::pod::Pod;
use pipewire::spa::utils::Direction;
use pipewire::stream::{StreamFlags, StreamListener, StreamRc};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the meter follows the streams that start and stop.
const TICK: Duration = Duration::from_millis(50);
/// The meter ends this long after the last question.
const IDLE: Duration = Duration::from_secs(2);

/// Who asks. Each gets the peaks since its own last question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listener {
    Activity,
    Ducking,
}

/// The loudest sample as `f32` bits, one for each listener. The bits of floats
/// that are not negative sort as the floats do.
type Peaks = Arc<[AtomicU32; 2]>;

struct Want {
    /// Lower case. `None` is every app.
    apps: Option<BTreeSet<String>>,
    asked: Instant,
}

impl Want {
    fn covers(&self, app: &str) -> bool {
        self.apps
            .as_ref()
            .is_none_or(|apps| apps.contains(&app.to_lowercase()))
    }
}

struct Meter {
    wants: [Option<Want>; 2],
    heard: BTreeMap<u32, (String, Peaks)>,
    running: bool,
}

static METER: Mutex<Meter> = Mutex::new(Meter {
    wants: [None, None],
    heard: BTreeMap::new(),
    running: false,
});

fn meter() -> std::sync::MutexGuard<'static, Meter> {
    METER
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The app streams now, with the peak of those of `apps` (`None`: all) since
/// this listener asked last; 0 for a stream that nobody asked to meter. The
/// first answer is empty: it starts the meter.
pub fn app_peaks(listener: Listener, apps: Option<&[String]>) -> Vec<Heard> {
    let slot = listener as usize;
    let mut meter = meter();
    meter.wants[slot] = Some(Want {
        apps: apps.map(|apps| apps.iter().map(|app| app.to_lowercase()).collect()),
        asked: Instant::now(),
    });
    if !meter.running {
        meter.running = std::thread::Builder::new()
            .name("nf-app-meter".into())
            .spawn(|| {
                if let Err(err) = run() {
                    tracing::debug!("app meter: {err}");
                }
                let mut meter = self::meter();
                meter.heard.clear();
                meter.running = false;
            })
            .is_ok();
    }
    meter
        .heard
        .iter()
        .map(|(id, (app, peaks))| Heard {
            id: id.to_string(),
            app: app.clone(),
            peak: f32::from_bits(peaks[slot].swap(0, Ordering::Relaxed)),
        })
        .collect()
}

/// A capture stream on one app stream. It goes when this drops.
struct Tap {
    _listener: StreamListener<Peaks>,
    _stream: StreamRc,
}

fn run() -> Result<(), LinuxAudioError> {
    let conn = Rc::new(Conn::open()?);
    conn.settle()?;
    let taps: Rc<RefCell<BTreeMap<u32, Tap>>> = Rc::default();
    // A sound server that restarts takes the connection with it. The next
    // question starts a new one.
    let lost = conn.ml.clone();
    let _core = conn
        .core
        .add_listener_local()
        .error(move |id, _seq, _res, _message| {
            if id == pipewire::core::PW_ID_CORE {
                lost.quit();
            }
        })
        .register();
    let (held, live, quit) = (conn.clone(), taps.clone(), conn.ml.clone());
    let timer = conn.ml.loop_().add_timer(move |_| {
        if !follow(&held, &mut live.borrow_mut()) {
            quit.quit();
        }
    });
    timer.update_timer(Some(TICK), Some(TICK));
    conn.ml.run();
    taps.borrow_mut().clear();
    Ok(())
}

/// Matches the taps and the answer to the streams and to who still asks.
/// Returns false when nobody does.
fn follow(conn: &Conn, taps: &mut BTreeMap<u32, Tap>) -> bool {
    let graph = conn.graph.borrow();
    let mut meter = meter();
    for want in &mut meter.wants {
        if want
            .as_ref()
            .is_some_and(|want| want.asked.elapsed() > IDLE)
        {
            *want = None;
        }
    }
    if meter.wants.iter().all(Option::is_none) {
        return false;
    }
    let streams: BTreeMap<u32, &str> = graph
        .streams()
        .filter(|id| graph.format(*id) != Some(Kind::Encoded))
        .filter_map(|id| Some((id, graph.app(id)?)))
        .collect();
    meter.heard.retain(|id, _| streams.contains_key(id));
    for (id, app) in &streams {
        let entry = meter.heard.entry(*id).or_default();
        (*app).clone_into(&mut entry.0);
    }
    let wanted = |id: &u32| {
        let app = streams.get(id)?;
        let asked = meter.wants.iter().flatten().any(|want| want.covers(app));
        asked.then_some(())
    };
    taps.retain(|id, _| wanted(id).is_some());
    for id in streams.keys() {
        if taps.contains_key(id) || wanted(id).is_none() {
            continue;
        }
        let Some(serial) = graph.stream_serial(*id) else {
            continue;
        };
        match tap(conn, serial, meter.heard[id].1.clone()) {
            Ok(tap) => _ = taps.insert(*id, tap),
            Err(err) => tracing::debug!("app meter: {err}"),
        }
    }
    true
}

fn tap(conn: &Conn, serial: u64, peaks: Peaks) -> Result<Tap, LinuxAudioError> {
    let failed = |err: pipewire::Error| LinuxAudioError::PipeWire(err.to_string());
    let props = properties! {
        *keys::MEDIA_TYPE => "Audio",
        *keys::MEDIA_CATEGORY => "Capture",
        // Not "Stream/Input/Audio": a desktop would take that for a recording
        // and show that the microphone is in use.
        *keys::MEDIA_CLASS => "Stream/Input/Audio/Internal",
        *keys::NODE_NAME => "neutrafi-meter",
        *keys::TARGET_OBJECT => serial.to_string(),
        *keys::NODE_PASSIVE => "true",
        // Never a microphone when the app stream goes.
        *keys::NODE_DONT_RECONNECT => "true",
        "node.dont-fallback" => "true",
        "state.restore-props" => "false",
        "state.restore-target" => "false",
    };
    let stream = StreamRc::new(conn.core.clone(), "neutrafi-meter", props).map_err(failed)?;
    let listener = stream
        .add_local_listener_with_user_data(peaks)
        .process(|stream, peaks| {
            let _guard = CallbackGuard::enter();
            let Some(mut buffer) = stream.dequeue_buffer() else {
                return;
            };
            let Some(data) = buffer.datas_mut().first_mut() else {
                return;
            };
            let (offset, size) = {
                let chunk = data.chunk();
                (chunk.offset() as usize, chunk.size() as usize)
            };
            let Some(bytes) = data.data().and_then(|b| b.get(offset..offset + size)) else {
                return;
            };
            let peak = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .fold(0.0_f32, |peak, s| peak.max(f32::from_le_bytes(*s).abs()));
            for slot in peaks.iter() {
                slot.fetch_max(peak.to_bits(), Ordering::Relaxed);
            }
        })
        .register()
        .map_err(failed)?;
    // No rate and no channels: the stream takes what the app plays.
    let pod = format_pod(0, &[])?;
    let mut params =
        [Pod::from_bytes(&pod).ok_or_else(|| LinuxAudioError::PipeWire("format pod".into()))?];
    stream
        .connect(
            Direction::Input,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS,
            &mut params,
        )
        .map_err(failed)?;
    Ok(Tap {
        _listener: listener,
        _stream: stream,
    })
}
