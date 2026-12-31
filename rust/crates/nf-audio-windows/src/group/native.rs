//! The WASAPI side of a group: one thread records the apps through a process
//! loopback and plays the recording on each further output in shared mode.
//!
//! It changes no device and no setting, so when the process ends, also by a
//! crash, Windows ends the streams and the default output plays on as before.
//!
//! The thread runs at a raised priority but not as an MMCSS task, because
//! `IAudioClockAdjustment::SetSampleRate` must not be called from a real-time
//! thread. Once started it allocates, locks and logs nothing per period; it
//! opens outputs, which does, only when one comes or goes.

use super::{level_of, Destination, DestinationStatus, Level, Pacer, CUSHION_MS, MIN_BUILD};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{implement, IUnknown, Interface, Ref, GUID, PCWSTR};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, IAudioClockAdjustment, IAudioRenderClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_IN_USE,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_RATEADJUST, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, BLOB, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetEvent, SetThreadPriority, WaitForSingleObject,
    THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::System::Variant::VT_BLOB;

/// `WAVE_FORMAT_IEEE_FLOAT`.
const FLOAT_TAG: u16 = 3;
/// The audio session of the recording. A session's level in the volume mixer
/// turns down what it records too, so in the session of the streams the copies
/// would get Neutrafi's level twice.
static RECORD_SESSION: GUID = GUID::from_u128(0x2052d03a8e504c4c86f4ea9345f45611);
/// Engine buffers of the streams, in 100 ns units (200 ms): room above the most
/// a pacer lets an output hold.
const BUFFER_DURATION: i64 = 2_000_000;
/// The longest wait for recorded sound before the outputs are looked at.
const PERIOD_WAIT_MS: u32 = 20;
/// How often the default output, its mute and closed outputs are looked at.
const LOOK: Duration = Duration::from_millis(100);
/// Pause before a stream that failed is opened again.
const RETRY: Duration = Duration::from_secs(1);
/// How long a faded output plays its last buffer before it is closed.
const DRAIN: Duration = Duration::from_millis(3 * CUSHION_MS as u64);
/// How long the engine gets to record its first stream.
const ACTIVATION_WAIT_MS: u32 = 5_000;

/// Why a group cannot play at all.
#[derive(Debug, thiserror::Error)]
pub enum GroupError {
    #[error(
        "Groups need Windows 10 version 2004 (build {MIN_BUILD}) or newer. This PC runs build {0}."
    )]
    TooOld(u32),
    #[error(
        "This Windows (build {build}) cannot record the sound of the apps, so only the first output plays: {0}",
        build = windows_build()
    )]
    Record(windows::core::Error),
    #[error("The engine of the group did not start.")]
    NoThread,
}

/// The build of this Windows, or 0 when it does not say.
#[must_use]
pub fn windows_build() -> u32 {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a writable OSVERSIONINFOW with its size set, as the call requires.
    if unsafe { RtlGetVersion(&raw mut info) }.is_ok() {
        info.dwBuildNumber
    } else {
        0
    }
}

/// The running engine of a group. Dropping it fades the outputs out.
pub struct GroupEngine {
    commands: Sender<Vec<Destination>>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Vec<DestinationStatus>>>,
    thread: Option<JoinHandle<()>>,
}

impl GroupEngine {
    /// Plays what apps play, recorded at `rate`, on `destinations`. The sound of
    /// this process and of the processes it started is left out, so nothing it
    /// plays itself can come round again.
    pub fn start(rate: u32, destinations: Vec<Destination>) -> Result<Self, GroupError> {
        Self::start_without(std::process::id(), rate, destinations)
    }

    pub(super) fn start_without(
        process: u32,
        rate: u32,
        destinations: Vec<Destination>,
    ) -> Result<Self, GroupError> {
        let build = windows_build();
        if build < MIN_BUILD {
            return Err(GroupError::TooOld(build));
        }
        let (commands, received) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Vec::new()));
        let (stopping, reports) = (Arc::clone(&stop), Arc::clone(&status));
        let thread = std::thread::Builder::new()
            .name("neutrafi-group".to_string())
            .spawn(move || run(process, rate, &received, &ready, &stopping, &reports))
            .map_err(|_| GroupError::NoThread)?;
        let engine = Self {
            commands,
            stop,
            status,
            thread: Some(thread),
        };
        engine.set(destinations);
        started.recv().map_err(|_| GroupError::NoThread)??;
        Ok(engine)
    }

    /// Replaces the outputs. One that stays keeps playing, at its new level.
    pub fn set(&self, destinations: Vec<Destination>) {
        let _ = self.commands.send(destinations);
    }

    /// Each output, with why it does not play now.
    #[must_use]
    pub fn status(&self) -> Vec<DestinationStatus> {
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        status.clone()
    }
}

impl Drop for GroupEngine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// COM for the engine thread.
struct Com;

impl Com {
    fn init() -> Self {
        // SAFETY: the engine thread is new, so no other apartment is set on it. Drop balances
        // this call.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: balances the CoInitializeEx of `init` on the same thread, after every COM
        // object of the thread is dropped.
        unsafe { CoUninitialize() };
    }
}

struct Event(HANDLE);

// SAFETY: an event handle may be set, waited for and closed from any thread; it
// is closed once, by the last owner.
unsafe impl Send for Event {}
// SAFETY: as above, the calls on an event are thread safe.
unsafe impl Sync for Event {}

impl Event {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: no security attributes and no name; the call keeps no pointer.
        unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.map(Self)
    }

    fn wait(&self, milliseconds: u32) -> bool {
        // SAFETY: the handle is open while `self` lives.
        unsafe { WaitForSingleObject(self.0, milliseconds) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(Arc<Event>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _operation: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        // SAFETY: the Arc keeps the handle open as long as this handler lives.
        unsafe { SetEvent((self.0).0) }
    }
}

fn float_stereo(rate: u32) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: FLOAT_TAG,
        nChannels: 2,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// The recording of every app but the processes of the excluded tree.
struct Recording {
    reader: IAudioCaptureClient,
    client: IAudioClient,
    ready: Event,
}

impl Recording {
    fn open(process: u32, rate: u32) -> windows::core::Result<Self> {
        let client = activate_loopback(process)?;
        let format = float_stereo(rate);
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let ready = Event::new()?;
        // SAFETY: `format` lives on this frame and Initialize copies it. The event outlives the
        // client, which is declared before it and so dropped first.
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                BUFFER_DURATION,
                0,
                &raw const format,
                Some(&raw const RECORD_SESSION),
            )?;
            client.SetEventHandle(ready.0)?;
            let reader: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self {
                reader,
                client,
                ready,
            })
        }
    }

    /// Takes every packet that waits, into `into` as stereo frames. What does
    /// not fit is left out, so a stall adds no delay.
    fn read(&self, into: &mut Vec<f32>) -> windows::core::Result<()> {
        into.clear();
        loop {
            // SAFETY: the reader is live; the call writes one u32.
            if unsafe { self.reader.GetNextPacketSize() }? == 0 {
                return Ok(());
            }
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            // SAFETY: the three out pointers are live locals. The buffer stays valid until
            // ReleaseBuffer, and holds `frames` stereo float frames as initialised.
            unsafe {
                self.reader.GetBuffer(
                    &raw mut data,
                    &raw mut frames,
                    &raw mut flags,
                    None,
                    None,
                )?;
                let room = (into.capacity() - into.len()) / 2;
                let samples = 2 * (frames as usize).min(room);
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    into.resize(into.len() + samples, 0.0);
                } else {
                    into.extend_from_slice(std::slice::from_raw_parts(data.cast(), samples));
                }
                self.reader.ReleaseBuffer(frames)?;
            }
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        // SAFETY: the client is live; stopping a stopped stream only returns an error.
        let _ = unsafe { self.client.Stop() };
    }
}

fn activate_loopback(process: u32) -> windows::core::Result<IAudioClient> {
    let mut parameters = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // Never cleared: the blob points at `parameters` on this frame, not at COM memory.
    let blob = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&raw mut parameters).cast(),
                    },
                },
            }),
        },
    });
    let done = Arc::new(Event::new()?);
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(Arc::clone(&done)).into();
    // SAFETY: the path is a constant, `blob` and the parameters it points at live until the
    // completion is waited for below, and the handler is an agile COM object.
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&raw const *blob),
            &handler,
        )
    }?;
    if !done.wait(ACTIVATION_WAIT_MS) {
        return Err(windows::Win32::Foundation::ERROR_TIMEOUT.into());
    }
    let mut result = windows::core::HRESULT(0);
    let mut activated: Option<IUnknown> = None;
    // SAFETY: the operation has completed; both out pointers are live locals.
    unsafe { operation.GetActivateResult(&raw mut result, &raw mut activated) }?;
    result.ok()?;
    activated
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?
        .cast()
}

/// The stream of one output.
struct Out {
    render: IAudioRenderClient,
    adjust: IAudioClockAdjustment,
    client: IAudioClient,
    frames: u32,
}

impl Out {
    fn open(devices: &IMMDeviceEnumerator, id: &str, rate: u32) -> windows::core::Result<Self> {
        let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
        let format = float_stereo(rate);
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
            | AUDCLNT_STREAMFLAGS_RATEADJUST;
        // SAFETY: `wide` is a NUL-terminated id and `format` a live WAVEFORMATEX; both are read
        // during the calls only. Every object returned is owned here.
        unsafe {
            let device = devices.GetDevice(PCWSTR(wide.as_ptr()))?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                BUFFER_DURATION,
                0,
                &raw const format,
                None,
            )?;
            let out = Self {
                render: client.GetService()?,
                adjust: client.GetService()?,
                frames: client.GetBufferSize()?,
                client,
            };
            out.client.Start()?;
            Ok(out)
        }
    }

    fn queued(&self) -> windows::core::Result<u32> {
        // SAFETY: the client is initialised; the call writes one u32.
        unsafe { self.client.GetCurrentPadding() }
    }

    /// Writes `silence` frames, then `sound` at `level`.
    fn write(
        &self,
        queued: u32,
        silence: u32,
        sound: &[f32],
        level: &mut Level,
    ) -> windows::core::Result<()> {
        let room = self.frames.saturating_sub(queued);
        let silence = silence.min(room);
        let take = (sound.len() as u32 / 2).min(room - silence);
        if silence + take == 0 {
            return Ok(());
        }
        // SAFETY: GetBuffer gives room for the asked frames in the initialised format, two
        // floats each, until ReleaseBuffer. All of them are written before that.
        unsafe {
            let data = self.render.GetBuffer(silence + take)?;
            let samples = 2 * (silence + take) as usize;
            let buffer = std::slice::from_raw_parts_mut(data.cast::<f32>(), samples);
            let (quiet, loud) = buffer.split_at_mut(2 * silence as usize);
            quiet.fill(0.0);
            level.apply(&sound[..2 * take as usize], loud);
            self.render.ReleaseBuffer(silence + take, 0)
        }
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        // SAFETY: the client is live; stopping a stopped stream only returns an error.
        let _ = unsafe { self.client.Stop() };
    }
}

/// What an output that could not be opened or played says.
fn problem_of(error: &windows::core::Error) -> String {
    if error.code() == AUDCLNT_E_DEVICE_IN_USE {
        "Another app uses this output in exclusive mode.".to_string()
    } else {
        format!("Windows cannot play on this output now ({}).", error.code())
    }
}

/// One output of the group.
struct Lane {
    destination: Destination,
    out: Option<Out>,
    level: Level,
    pacer: Pacer,
    /// The rate the stream has now.
    rate: f64,
    problem: Option<String>,
    retry_at: Instant,
    /// Removed from the group: closed once its fade has played.
    leaves_at: Option<Instant>,
}

impl Lane {
    fn new(destination: Destination, rate: u32) -> Self {
        Self {
            destination,
            out: None,
            level: Level::new(),
            pacer: Pacer::new(rate),
            rate: f64::from(rate),
            problem: None,
            retry_at: Instant::now(),
            leaves_at: None,
        }
    }

    fn fail(&mut self, error: &windows::core::Error) {
        self.out = None;
        self.problem = Some(problem_of(error));
        self.retry_at = Instant::now() + RETRY;
    }

    fn open(&mut self, devices: &IMMDeviceEnumerator, rate: u32) {
        match Out::open(devices, &self.destination.id, rate) {
            Ok(out) => {
                self.out = Some(out);
                self.problem = None;
                self.level = Level::new();
                self.pacer = Pacer::new(rate);
                self.rate = f64::from(rate);
            }
            Err(error) => self.fail(&error),
        }
    }

    fn play(&mut self, sound: &[f32]) {
        let Some(out) = &self.out else {
            return;
        };
        let written = out.queued().and_then(|queued| {
            let feed = self.pacer.feed(queued, sound.len() as u32 / 2);
            let sound = &sound[..2 * feed.take as usize];
            out.write(queued, feed.silence, sound, &mut self.level)?;
            // Five parts in a million, about the smallest step worth a change.
            let wanted = self.pacer.rate();
            if (wanted - self.rate).abs() > wanted * 5e-6 {
                // SAFETY: the stream was opened for rate adjustment.
                unsafe { out.adjust.SetSampleRate(wanted as f32) }?;
                self.rate = wanted;
            }
            Ok(())
        });
        if let Err(error) = written {
            self.fail(&error);
        }
    }
}

/// The default output and whether it is muted.
fn default_output(devices: &IMMDeviceEnumerator) -> (Option<String>, bool) {
    // SAFETY: the enumerator is live. GetId returns a string that this call owns and frees once
    // after copying. Activate and GetMute are used on the live device only.
    unsafe {
        let Ok(device) = devices.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return (None, false);
        };
        let id = device.GetId().ok().map(|raw| {
            let id = String::from_utf16_lossy(raw.as_wide());
            CoTaskMemFree(Some(raw.0.cast_const().cast()));
            id
        });
        let muted = device
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .and_then(|volume| volume.GetMute())
            .is_ok_and(|muted| muted.as_bool());
        (id, muted)
    }
}

fn update(lanes: &mut Vec<Lane>, next: Vec<Destination>, rate: u32) {
    for lane in lanes.iter_mut() {
        let stays = next.iter().find(|d| d.id == lane.destination.id);
        match stays {
            Some(destination) => {
                lane.destination = destination.clone();
                lane.leaves_at = None;
            }
            None => lane.leaves_at = lane.leaves_at.or(Some(Instant::now() + DRAIN)),
        }
    }
    for destination in next {
        if lanes
            .iter()
            .all(|lane| lane.destination.id != destination.id)
        {
            lanes.push(Lane::new(destination, rate));
        }
    }
}

fn run(
    process: u32,
    rate: u32,
    commands: &Receiver<Vec<Destination>>,
    ready: &SyncSender<Result<(), GroupError>>,
    stop: &AtomicBool,
    status: &Mutex<Vec<DestinationStatus>>,
) {
    let _com = Com::init();
    // SAFETY: the pseudo handle of this thread is always valid.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    // SAFETY: COM is initialised on this thread, and the object is dropped before `_com`.
    let devices: windows::core::Result<IMMDeviceEnumerator> =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) };
    let (devices, recording) = match devices
        .and_then(|devices| Recording::open(process, rate).map(|recording| (devices, recording)))
    {
        Ok(opened) => opened,
        Err(error) => {
            let _ = ready.send(Err(GroupError::Record(error)));
            return;
        }
    };
    let mut recording = Some(recording);
    let mut record_at = Instant::now();
    let mut lanes: Vec<Lane> = Vec::new();
    let mut sound: Vec<f32> = Vec::with_capacity(2 * rate as usize / 5);
    let mut default = (None, false);
    let mut look_at = Instant::now();
    let mut stops_at = None;
    let mut ready = Some(ready);
    loop {
        if let Ok(next) = commands.try_recv() {
            update(&mut lanes, next, rate);
            look_at = Instant::now();
        }
        if stops_at.is_none() && stop.load(Ordering::Acquire) {
            stops_at = Some(Instant::now() + DRAIN);
        }
        let now = Instant::now();
        if stops_at.is_some_and(|at| now >= at) {
            return;
        }
        lanes.retain(|lane| lane.leaves_at.is_none_or(|at| now < at));
        if now >= look_at {
            look_at = now + LOOK;
            default = default_output(&devices);
            for lane in &mut lanes {
                if lane.out.is_none() && lane.leaves_at.is_none() && now >= lane.retry_at {
                    lane.open(&devices, rate);
                }
            }
            if recording.is_none() && now >= record_at {
                recording = Recording::open(process, rate).ok();
                record_at = now + RETRY;
            }
            report(&lanes, recording.is_some(), status);
        }
        for lane in &mut lanes {
            let leaves = stops_at.is_some() || lane.leaves_at.is_some();
            let level = if leaves {
                0.0
            } else {
                level_of(&lane.destination, default.0.as_deref(), default.1)
            };
            lane.level.aim(level, rate);
        }
        if let Some(ready) = ready.take() {
            // The outputs are open now, so their state can be asked at once.
            report(&lanes, true, status);
            let _ = ready.send(Ok(()));
        }
        match &recording {
            Some(open) => {
                open.ready.wait(PERIOD_WAIT_MS);
                if open.read(&mut sound).is_err() {
                    recording = None;
                    record_at = Instant::now() + RETRY;
                    sound.clear();
                }
            }
            None => {
                std::thread::sleep(Duration::from_millis(u64::from(PERIOD_WAIT_MS)));
                sound.clear();
            }
        }
        for lane in &mut lanes {
            lane.play(&sound);
        }
    }
}

/// Publishes the state when it changed. A reader that holds it gets it next time.
fn report(lanes: &[Lane], records: bool, status: &Mutex<Vec<DestinationStatus>>) {
    let problem = |lane: &Lane| {
        if records {
            lane.problem.clone()
        } else {
            Some("Windows cannot record the sound of the apps now.".to_string())
        }
    };
    let Ok(mut status) = status.try_lock() else {
        return;
    };
    let kept = || lanes.iter().filter(|lane| lane.leaves_at.is_none());
    let same = status.len() == kept().count()
        && status
            .iter()
            .zip(kept())
            .all(|(old, lane)| old.id == lane.destination.id && old.problem == problem(lane));
    if !same {
        *status = kept()
            .map(|lane| DestinationStatus {
                id: lane.destination.id.clone(),
                problem: problem(lane),
            })
            .collect();
    }
}

#[cfg(test)]
mod probe;
