//! The mixers inside audio interfaces on macOS. The iD14 MkII takes requests
//! on the default control pipe, one operation at a time together with the
//! volume, and is left alone after a failure (`crate::mixer::id14`). The
//! Fireface UCX II takes its registers over MIDI (`crate::mixer::ucx2`).

use super::usb::{self, FfiUsbDevice, Live};
use super::{midi, MacOsBackend};
use crate::mixer::id14::{self, Desk, Layout};
use crate::mixer::{self, support, ucx2, Change, MixerState, MixerUnit, MonitorOutput};
use crate::types::{DeviceError, Transport as AudioTransport};
use std::sync::{LazyLock, Mutex, MutexGuard};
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
static DESKS: LazyLock<ucx2::Desks> = LazyLock::new(Default::default);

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

/// The unit's USB outputs.
fn outputs(backend: &MacOsBackend, unit: &FfiUsbDevice) -> Result<Vec<MonitorOutput>, DeviceError> {
    let support = support::of(unit.vendor_id, unit.product_id, "macos", "Output volume");
    Ok(backend
        .hal_devices()?
        .into_iter()
        .filter(|device| {
            device.is_output()
                && device.transport == AudioTransport::Usb
                && usb::location(&device.uid) == Some(unit.location_id)
        })
        .map(|device| MonitorOutput {
            id: device.uid,
            support,
        })
        .collect())
}

fn shown(
    backend: &MacOsBackend,
    held: &Held,
    unit: &FfiUsbDevice,
    layout: Layout,
    notice: Option<String>,
) -> Result<MixerState, DeviceError> {
    let mut state = held.desk.state(layout, "macos");
    state.notice = notice;
    state.outputs = outputs(backend, unit)?;
    Ok(state)
}

/// The attached UCX II units. Sends nothing to them.
fn ucx2_units() -> Result<Vec<(MixerUnit, FfiUsbDevice)>, DeviceError> {
    Ok(usb::attached()?
        .into_iter()
        .filter(|device| (device.vendor_id, device.product_id) == ucx2::ID)
        .map(|device| (ucx2::unit(&format!("{:08x}", device.location_id)), device))
        .collect())
}

fn ucx2_of(id: &str) -> Result<FfiUsbDevice, DeviceError> {
    ucx2_units()?
        .into_iter()
        .find(|(unit, _)| unit.id == id)
        .map(|(_, device)| device)
        .ok_or_else(|| DeviceError::NotFound(id.to_string()))
}

fn ucx2_run(
    backend: &MacOsBackend,
    id: &str,
    changes: Option<&[Change]>,
) -> Result<MixerState, DeviceError> {
    let unit = ucx2_of(id)?;
    let mut link = midi::link(unit.location_id);
    let mut state = match changes {
        None => DESKS.state(id, unit.entry_id, &mut link, "macos"),
        Some(changes) => DESKS.apply(id, unit.entry_id, &mut link, changes, "macos")?,
    };
    state.outputs = outputs(backend, &unit)?;
    Ok(state)
}

pub(super) fn list() -> Result<Vec<MixerUnit>, DeviceError> {
    let mut units: Vec<MixerUnit> = unit()?
        .map(|_| MixerUnit {
            id: id14::UNIT_ID.to_string(),
            name: id14::NAME.to_string(),
        })
        .into_iter()
        .collect();
    units.extend(ucx2_units()?.into_iter().map(|(unit, _)| unit));
    Ok(units)
}

pub(super) fn wait(id: &str) -> Result<bool, DeviceError> {
    if mixer::is_id14(id) {
        return Ok(false);
    }
    ucx2_of(id)?;
    std::thread::sleep(ucx2::ASK_AGAIN);
    Ok(true)
}

pub(super) fn state(backend: &MacOsBackend, id: &str) -> Result<MixerState, DeviceError> {
    if !mixer::is_id14(id) {
        return ucx2_run(backend, id, None);
    }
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
    if !mixer::is_id14(id) {
        return ucx2_run(backend, id, Some(changes));
    }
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
