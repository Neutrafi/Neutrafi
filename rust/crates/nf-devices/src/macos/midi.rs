// CoreMIDI path for MIDI-controlled hardware volume. The C transport in
// midi.c only enumerates, sends and listens; protocol encoding, the device
// table and endpoint matching live in crate::midi_volume. Nothing is sent to
// a MIDI device unless its USB vendor/product ID is in that table.

use crate::midi_volume::levels::{asked, line_out, may_ask, reported, store};
use crate::midi_volume::{self as mv, MidiDevice, MidiEndpoint, Protocol, ANSWER_LIMIT};
use crate::mixer::ucx2;
use crate::types::{AudioDevice, DeviceError, DeviceVolume};
pub use mv::levels::knows_level;
use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const NAME_MAX: usize = 128;
const OBJECT_NOT_FOUND: i32 = -10842; // kMIDIObjectNotFound

#[repr(C)]
#[derive(Clone, Copy)]
struct FfiMidiEndpoint {
    unique_id: i32,
    device: u32,
    entity: u32,
    index: u32,
    location: u32,
    vendor_product: u32,
    is_source: u8,
    has_location: u8,
    has_vendor_product: u8,
    name: [c_char; NAME_MAX],
}

impl Default for FfiMidiEndpoint {
    fn default() -> Self {
        Self {
            unique_id: 0,
            device: 0,
            entity: 0,
            index: 0,
            location: 0,
            vendor_product: 0,
            is_source: 0,
            has_location: 0,
            has_vendor_product: 0,
            name: [0; NAME_MAX],
        }
    }
}

type Callback = extern "C" fn(i32, *const u8, usize);

unsafe extern "C" {
    fn nf_midi_list(out: *mut FfiMidiEndpoint, capacity: usize, count: *mut usize) -> i32;
    fn nf_midi_send(unique_id: i32, bytes: *const u8, length: usize) -> i32;
    fn nf_midi_listen(unique_id: i32, callback: Callback) -> i32;
    fn nf_midi_usb_ids(location: u32, vendor: *mut u16, product: *mut u16) -> i32;
}

/// Connected sources, by source unique ID. They stay connected, so that what
/// a device says about a turned knob is heard.
static LISTENERS: LazyLock<Mutex<HashMap<i32, Listener>>> = LazyLock::new(Default::default);

struct Listener {
    uid: String,
    protocol: Protocol,
    assembler: mv::SysexAssembler,
    /// When the device last said its level.
    heard: Option<Instant>,
}

struct Route {
    model: &'static MidiDevice,
    destination: i32,
    source: Option<i32>,
}

/// Level of a table device. `Ok(None)` for any device not in the table.
/// An ADI-2 is asked and waited for. A UCX II is asked once, when its source
/// is connected, and its level arrives later.
pub fn volume(device: &AudioDevice) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some(route) = route(device)? else {
        return Ok(None);
    };
    ask(&device.uid, &route, true)?;
    Ok(Some(reported(&device.uid)))
}

/// Like [`volume`], for device listings, which send as little MIDI as they
/// can: an ADI-2 is asked only when it never was, a UCX II not at all.
pub fn known_volume(device: &AudioDevice) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some(route) = route(device)? else {
        return Ok(None);
    };
    if let Protocol::RmeAdi2 { .. } = route.model.protocol {
        // A device that cannot be asked is still listed, with what is known.
        if let Err(error) = ask(&device.uid, &route, false) {
            tracing::debug!("{error}");
        }
    }
    Ok(Some(reported(&device.uid)))
}

/// Writes a level to a table device. `Ok(None)` for any device not in the
/// table. MIDI has no acknowledgement, so the returned level is the one sent.
pub fn set_volume(device: &AudioDevice, level: f32) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some(route) = route(device)? else {
        return Ok(None);
    };
    let messages = mv::messages(route.model.protocol, level)
        .ok_or_else(|| DeviceError::Invalid("volume level must be a finite number".to_string()))?;
    // Read before the first write. No answer, or no way to ask, changes
    // nothing about the write.
    if let Err(error) = ask(&device.uid, &route, false) {
        tracing::debug!("{error}");
    }
    for message in &messages {
        send(&route, message)?;
    }
    // shortcut: a UCX II dump already in flight may overwrite this with the
    // pre-write value until the device's next update; fine for a poll-driven UI.
    store(&device.uid, level.clamp(0.0, 1.0));
    Ok(Some(reported(&device.uid)))
}

/// Matches the audio device to its table entry and MIDI ports. No MIDI
/// traffic. A table device without a matching port is an error, not a
/// silent fallback.
fn route(device: &AudioDevice) -> Result<Option<Route>, DeviceError> {
    let Some(location) = mv::uid_location(&device.uid) else {
        return Ok(None);
    };
    let Some(model) = usb_ids(location).and_then(|(vendor, product)| mv::lookup(vendor, product))
    else {
        return Ok(None);
    };
    if model.protocol == Protocol::SteinbergUr824 {
        return Err(DeviceError::Unsupported(mv::LINUX_ONLY.to_string()));
    }
    route_to(location, model).map(Some)
}

fn route_to(location: u32, model: &'static MidiDevice) -> Result<Route, DeviceError> {
    let endpoints = endpoints()?;
    let (destination, source) =
        mv::select_endpoints(location, model, &endpoints).ok_or_else(|| {
            DeviceError::Unsupported(format!(
                "{} exposes no matching CoreMIDI port; {}",
                model.name, model.hint
            ))
        })?;
    Ok(Route {
        model,
        destination: destination.unique_id,
        source: source.map(|source| source.unique_id),
    })
}

/// What the source that the mixer is asking has sent. One question at a time:
/// `ucx2::Desks` holds its lock while it asks.
static ANSWER: Mutex<Option<(i32, Vec<u8>)>> = Mutex::new(None);

fn answer() -> std::sync::MutexGuard<'static, Option<(i32, Vec<u8>)>> {
    ANSWER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The register ports of the UCX II at one USB location, for its mixer.
pub(super) struct Link(Result<Route, String>);

/// No MIDI traffic.
pub(super) fn link(location: u32) -> Link {
    let (vendor, product) = ucx2::ID;
    let route = mv::lookup(vendor, product)
        .ok_or_else(|| ucx2::NO_PORT.to_string())
        .and_then(|model| route_to(location, model).map_err(|error| error.to_string()));
    Link(route)
}

impl ucx2::Link for Link {
    fn ask(&mut self, question: &[u8]) -> Result<Vec<u8>, String> {
        let route = self.0.as_ref().map_err(Clone::clone)?;
        let source = route.source.ok_or_else(|| ucx2::NO_PORT.to_string())?;
        // SAFETY: as in `listen`. Connecting again keeps one connection, and
        // the volume's listener, when there is one, stays as it is.
        let status = unsafe { nf_midi_listen(source, on_midi) };
        if status != 0 {
            return Err(error(route.model, "listen to", status).to_string());
        }
        *answer() = Some((source, Vec::new()));
        let sent = send(route, question);
        if sent.is_ok() {
            thread::sleep(ucx2::DUMP_LIMIT);
        }
        let heard = answer().take();
        sent.map_err(|error| error.to_string())?;
        Ok(heard.map(|(_, bytes)| bytes).unwrap_or_default())
    }

    fn send(&mut self, messages: &[Vec<u8>]) -> Result<(), String> {
        let route = self.0.as_ref().map_err(Clone::clone)?;
        messages
            .iter()
            .try_for_each(|message| send(route, message))
            .map_err(|error| error.to_string())
    }
}

/// Asks the device for its level when it has a request for it.
fn ask(uid: &str, route: &Route, fresh: bool) -> Result<(), DeviceError> {
    let Some(question) = mv::question(route.model.protocol) else {
        return Ok(());
    };
    let Some(source) = route.source else {
        return Ok(()); // no input port: write-only
    };
    let connected = listen(uid, route, source)?;
    if route.model.protocol == Protocol::RmeUcxII {
        // Its registers come in later; asking once per connection is enough.
        return if connected {
            send(route, &question)
        } else {
            Ok(())
        };
    }
    if !may_ask(uid, fresh) {
        return Ok(());
    }
    let sent = Instant::now();
    send(route, &question)?;
    while sent.elapsed() < ANSWER_LIMIT {
        let answered = LISTENERS.lock().is_ok_and(|listeners| {
            let heard = listeners.get(&source).and_then(|listener| listener.heard);
            heard.is_some_and(|heard| heard >= sent)
        });
        if answered {
            asked(uid, Some(reported(uid).level));
            return Ok(());
        }
        thread::sleep(Duration::from_millis(5));
    }
    asked(uid, None);
    Ok(())
}

/// Connects the source, unless it already is. True when it was connected now.
fn listen(uid: &str, route: &Route, source: i32) -> Result<bool, DeviceError> {
    {
        let mut listeners = LISTENERS
            .lock()
            .map_err(|_| DeviceError::Io("MIDI listener state is poisoned".to_string()))?;
        if listeners
            .get(&source)
            .is_some_and(|listener| listener.uid == uid)
        {
            return Ok(false);
        }
        let listener = Listener {
            uid: uid.to_string(),
            protocol: route.model.protocol,
            assembler: Default::default(),
            heard: None,
        };
        listeners.insert(source, listener);
    }
    // SAFETY: `on_midi` is a plain extern "C" fn with a 'static lifetime, so the shim can
    // keep the pointer. Its LISTENERS entry was inserted above, so the first callback finds it.
    let status = unsafe { nf_midi_listen(source, on_midi) };
    if status != 0 {
        forget(source);
        return Err(error(route.model, "listen to", status));
    }
    Ok(true)
}

fn forget(source: i32) {
    if let Ok(mut listeners) = LISTENERS.lock() {
        listeners.remove(&source);
    }
}

/// Runs on a CoreMIDI thread. Keeps the latest level of the main output.
extern "C" fn on_midi(source: i32, bytes: *const u8, length: usize) {
    if bytes.is_null() {
        return;
    }
    // SAFETY: CoreMIDI's read proc passes `bytes` as one packet's data with `length` readable
    // bytes. The slice is used only inside this call. `bytes` was checked for null above.
    let bytes = unsafe { std::slice::from_raw_parts(bytes, length) };
    if let Some((from, heard)) = answer().as_mut() {
        if *from == source {
            heard.extend_from_slice(bytes);
        }
    }
    let Ok(mut listeners) = LISTENERS.lock() else {
        return;
    };
    let Some(listener) = listeners.get_mut(&source) else {
        return;
    };
    if let Some(level) = line_out(listener.protocol, &mut listener.assembler, bytes) {
        store(&listener.uid, level);
        listener.heard = Some(Instant::now());
    }
}

fn send(route: &Route, message: &[u8]) -> Result<(), DeviceError> {
    // SAFETY: `message` is a live slice for the call. The shim copies the bytes into its own
    // packet list and rejects an empty message or one over 256 bytes, so the copy stays inside
    // its 512-byte buffer.
    let status = unsafe { nf_midi_send(route.destination, message.as_ptr(), message.len()) };
    if status == 0 {
        return Ok(());
    }
    // The port may have been re-created; reconnect on the next read.
    if let Some(source) = route.source {
        forget(source);
    }
    Err(error(route.model, "send to", status))
}

fn error(model: &MidiDevice, action: &str, status: i32) -> DeviceError {
    let reason = if status == OBJECT_NOT_FOUND {
        "the MIDI port is gone".to_string()
    } else {
        format!("CoreMIDI error {status}")
    };
    DeviceError::Io(format!(
        "cannot {action} {} over MIDI: {reason}; {}",
        model.name, model.hint
    ))
}

fn usb_ids(location: u32) -> Option<(u16, u16)> {
    let (mut vendor, mut product) = (0_u16, 0_u16);
    // SAFETY: `vendor` and `product` are locals. The shim writes them only when it returns 0.
    (unsafe { nf_midi_usb_ids(location, &mut vendor, &mut product) } == 0)
        .then_some((vendor, product))
}

fn endpoints() -> Result<Vec<MidiEndpoint>, DeviceError> {
    let mut capacity = 64_usize;
    loop {
        let mut items = vec![FfiMidiEndpoint::default(); capacity];
        let mut count = 0_usize;
        // SAFETY: `items` holds `capacity` records. The shim fills at most `capacity` of them and
        // sets `count` to the total; a count above `capacity` makes the loop retry.
        let status = unsafe { nf_midi_list(items.as_mut_ptr(), items.len(), &mut count) };
        if status != 0 {
            return Err(DeviceError::Io(format!(
                "cannot list CoreMIDI devices: error {status}"
            )));
        }
        if count > capacity {
            capacity = count + 8;
            continue;
        }
        items.truncate(count);
        return Ok(items
            .iter()
            .map(|item| MidiEndpoint {
                device: item.device,
                location: (item.has_location != 0).then_some(item.location),
                vendor_product: (item.has_vendor_product != 0).then_some(item.vendor_product),
                entity: item.entity,
                index: item.index,
                is_source: item.is_source != 0,
                // SAFETY: the shim zeroes each record, then writes the name with CFStringGetCString
                // into the whole array, so it ends in a NUL. Only records below `count` are read.
                name: unsafe { CStr::from_ptr(item.name.as_ptr()) }
                    .to_string_lossy()
                    .into_owned(),
                unique_id: item.unique_id,
            })
            .collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::DeviceBackend;
    use crate::types::Transport;

    #[test]
    fn ffi_endpoint_layout_matches_c() {
        assert_eq!(std::mem::offset_of!(FfiMidiEndpoint, is_source), 24);
        assert_eq!(std::mem::offset_of!(FfiMidiEndpoint, name), 27);
        assert_eq!(std::mem::size_of::<FfiMidiEndpoint>(), 28 + NAME_MAX);
    }

    /// Read-only: enumerates CoreMIDI and matches attached USB outputs.
    /// Never sends; `route` performs no MIDI traffic.
    #[test]
    fn enumeration_and_matching_are_read_only() {
        match endpoints() {
            Ok(list) => {
                for endpoint in &list {
                    eprintln!("midi endpoint {endpoint:?}");
                }
            }
            Err(error) => eprintln!("CoreMIDI unavailable: {error}"),
        }
        let Ok(devices) = super::super::MacOsBackend::new().list_devices() else {
            return;
        };
        for device in devices
            .iter()
            .filter(|device| device.is_output() && device.transport == Transport::Usb)
        {
            let location = mv::uid_location(&device.uid);
            let ids = location.and_then(usb_ids);
            eprintln!(
                "usb output {} location={location:x?} ids={ids:x?}",
                device.uid
            );
            if ids.and_then(|(v, p)| mv::lookup(v, p)).is_none() {
                assert!(matches!(route(device), Ok(None)));
            }
        }
    }
}
