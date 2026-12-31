//! The mixers inside audio interfaces on Windows: the Fireface UCX II, over
//! the MIDI ports of its class-compliant mode. The protocol is in
//! `crate::mixer::ucx2`, the ports in `midi.rs`.

use super::{device_id, midi, os, with_enumerator, WindowsBackend};
use crate::mixer::{support, ucx2, Change, InterfaceMixers, MixerState, MixerUnit, MonitorOutput};
use crate::types::DeviceError;
use std::sync::LazyLock;
use windows::Win32::Media::Audio::{eRender, DEVICE_STATE_ACTIVE};

static DESKS: LazyLock<ucx2::Desks> = LazyLock::new(Default::default);

struct Unit {
    listed: MixerUnit,
    instance: String,
    container: u128,
}

/// The UCX II units that are plugged in. Sends nothing to them.
fn units() -> Vec<Unit> {
    midi::usb_devices()
        .filter(|(vendor, product, _)| (*vendor, *product) == ucx2::ID)
        .filter_map(|(_, _, instance)| {
            Some(Unit {
                listed: ucx2::unit(instance.rsplit('\\').next()?),
                container: midi::container_of(&instance)?,
                instance,
            })
        })
        .collect()
}

fn unit_of(id: &str) -> Result<Unit, DeviceError> {
    units()
        .into_iter()
        .find(|unit| unit.listed.id == id)
        .ok_or_else(|| DeviceError::NotFound(id.to_string()))
}

/// The unit's render endpoints.
fn outputs(container: u128) -> Result<Vec<MonitorOutput>, DeviceError> {
    let support = support::of(ucx2::ID.0, ucx2::ID.1, "windows", "Output volume");
    with_enumerator(|enumerator| {
        // SAFETY: `enumerator` is live on this thread. The collection is owned and released
        // before COM is uninitialised.
        let collection =
            unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }.map_err(os)?;
        // SAFETY: GetCount writes one u32 through an out-pointer on the live collection.
        let count = unsafe { collection.GetCount() }.map_err(os)?;
        Ok((0..count)
            // SAFETY: the index is below the count of the same collection.
            .filter_map(|index| unsafe { collection.Item(index) }.ok())
            .filter(|device| midi::endpoint_container(device) == Some(container))
            .filter_map(|device| device_id(&device).ok())
            .map(|id| MonitorOutput { id, support })
            .collect())
    })
}

fn run(id: &str, changes: Option<&[Change]>) -> Result<MixerState, DeviceError> {
    let unit = unit_of(id)?;
    let plug = midi::arrived(&unit.instance).unwrap_or_default();
    let mut link = midi::link(unit.container);
    let mut state = match changes {
        None => DESKS.state(id, plug, &mut link, "windows"),
        Some(changes) => DESKS.apply(id, plug, &mut link, changes, "windows")?,
    };
    state.outputs = outputs(unit.container)?;
    Ok(state)
}

impl InterfaceMixers for WindowsBackend {
    fn list(&self) -> Result<Vec<MixerUnit>, DeviceError> {
        Ok(units().into_iter().map(|unit| unit.listed).collect())
    }

    fn state(&self, id: &str) -> Result<MixerState, DeviceError> {
        run(id, None)
    }

    fn apply(&self, id: &str, changes: &[Change]) -> Result<MixerState, DeviceError> {
        run(id, Some(changes))
    }

    fn wait(&self, id: &str) -> Result<bool, DeviceError> {
        unit_of(id)?;
        std::thread::sleep(ucx2::ASK_AGAIN);
        Ok(true)
    }
}
