//! The iD14 MkII's mixer on macOS: requests on the default control pipe, one
//! operation at a time together with the volume, and left alone after a
//! failure. The protocol and what is known are in `crate::mixer::id14`.

use super::usb::{self, FfiUsbDevice, Live};
use super::MacOsBackend;
use crate::mixer::id14::{self, Desk, Layout};
use crate::mixer::{support, Change, MixerState, MixerUnit, MonitorOutput};
use crate::types::{DeviceError, Transport as AudioTransport};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A unit that does not answer is left alone this long, twice as long after
/// each further failure, as on Linux.
const FIRST_SILENCE: Duration = Duration::from_secs(30);
const LONGEST_SILENCE: Duration = Duration::from_secs(300);
const NOT_ANSWERING: &str = "The interface does not answer. Unplug it, plug it in again, and close other apps that control it.";

#[derive(Default)]
struct Held {
    /// The registry entry of the unit, which is new after each replug.
    entry_id: u64,
    desk: Desk,
    silences: u32,
    silent_until: Option<Instant>,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Held>> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The state of this plug-in of the unit.
fn held<'a>(slot: &'a mut Option<Held>, unit: &FfiUsbDevice) -> &'a mut Held {
    if slot
        .as_ref()
        .is_some_and(|held| held.entry_id != unit.entry_id)
    {
        *slot = None;
    }
    slot.get_or_insert_with(|| Held {
        entry_id: unit.entry_id,
        ..Held::default()
    })
}

/// The first attached iD14 MkII. Sends nothing to it.
fn unit() -> Result<Option<(FfiUsbDevice, Layout)>, DeviceError> {
    // shortcut: of two units of one model only the first has a mixer.
    let found = usb::attached()?
        .into_iter()
        .find(|device| (device.vendor_id, device.product_id) == id14::ID);
    let Some(found) = found else {
        return Ok(None);
    };
    // macOS shows one output, the speakers: the headphones' level is a control.
    let layout = Layout::read(&usb::configuration(found.location_id)?, true);
    Ok(layout.map(|layout| (found, layout)))
}

fn unit_of(id: &str) -> Result<(FfiUsbDevice, Layout), DeviceError> {
    unit()?
        .filter(|_| id == id14::UNIT_ID)
        .ok_or_else(|| DeviceError::NotFound(id.to_string()))
}

/// Runs one operation, unless the unit is being left alone.
fn operate(
    held: &mut Held,
    location_id: u32,
    op: impl FnOnce(&mut Desk, &mut Live) -> Result<(), DeviceError>,
) -> Result<(), DeviceError> {
    let now = Instant::now();
    if held.silent_until.is_some_and(|until| now < until) {
        return Err(DeviceError::Io(NOT_ANSWERING.to_string()));
    }
    let _bus = usb::bus();
    let result = op(&mut held.desk, &mut Live::at(location_id));
    match &result {
        Ok(()) => held.silences = 0,
        Err(error) => {
            tracing::warn!("the interface mixer: {error}");
            let longer = 1 << held.silences.min(8);
            held.silences += 1;
            held.silent_until = Some(now + (FIRST_SILENCE * longer).min(LONGEST_SILENCE));
        }
    }
    result
}

fn shown(
    backend: &MacOsBackend,
    held: &Held,
    unit: &FfiUsbDevice,
    layout: Layout,
    notice: Option<String>,
) -> Result<MixerState, DeviceError> {
    let (vendor, product) = id14::ID;
    let mut state = held.desk.state(layout, "macos");
    state.notice = notice;
    state.outputs = backend
        .hal_devices()?
        .into_iter()
        .filter(|device| {
            device.is_output()
                && device.transport == AudioTransport::Usb
                && usb::location(&device.uid) == Some(unit.location_id)
        })
        .map(|device| MonitorOutput {
            id: device.uid,
            support: support::of(vendor, product, "macos", "Output volume"),
        })
        .collect();
    Ok(state)
}

pub(super) fn list() -> Result<Vec<MixerUnit>, DeviceError> {
    Ok(unit()?
        .map(|_| MixerUnit {
            id: id14::UNIT_ID.to_string(),
            name: id14::NAME.to_string(),
        })
        .into_iter()
        .collect())
}

pub(super) fn state(backend: &MacOsBackend, id: &str) -> Result<MixerState, DeviceError> {
    let (unit, layout) = unit_of(id)?;
    let mut slot = lock();
    let held = held(&mut slot, &unit);
    let read = operate(held, unit.location_id, |desk, live| desk.read(layout, live));
    let notice = read.err().map(|_| NOT_ANSWERING.to_string());
    shown(backend, held, &unit, layout, notice)
}

pub(super) fn apply(
    backend: &MacOsBackend,
    id: &str,
    changes: &[Change],
) -> Result<MixerState, DeviceError> {
    let (unit, layout) = unit_of(id)?;
    let mut slot = lock();
    let held = held(&mut slot, &unit);
    if held
        .silent_until
        .is_some_and(|until| Instant::now() < until)
    {
        return Err(DeviceError::Io(NOT_ANSWERING.to_string()));
    }
    let writes = held.desk.plan(layout, changes)?;
    let sent = operate(held, unit.location_id, |_, live| id14::send(live, &writes));
    if let Err(error) = sent {
        held.desk.forget(changes);
        return Err(error);
    }
    shown(backend, held, &unit, layout, None)
}
