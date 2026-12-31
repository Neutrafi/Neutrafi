//! The iD14 MkII's mixer on Linux. It takes the same lock as the volume, backs
//! off the same way and talks through the same spare interface. The protocol
//! and what is known of the unit's state are in `crate::mixer::id14`.

use super::device::{Blocked, Found, Usbfs};
use super::id14::{self as card, Level};
use super::{Answer, Device, UsbVolumes, READ_GAP};
use crate::linux::model::Sink;
use crate::linux::pw_format::base_name;
use crate::linux::LinuxBackend;
use crate::mixer::id14::{self, Layout, HEADPHONES_SOURCE, HEADPHONE_SOURCES};
use crate::mixer::{support, Change, InterfaceMixers, MixerState, MixerUnit, MonitorOutput};
use crate::types::DeviceError;

/// Writes that share one claim of the interface, and so one time limit.
const WRITES_PER_CLAIM: usize = 32;

const FAILED: &str = "The interface did not take the request. Try again.";

struct Unit<'a> {
    found: Found,
    key: String,
    layout: Layout,
    sinks: Vec<&'a Sink>,
}

impl InterfaceMixers for LinuxBackend {
    fn list(&self) -> Result<Vec<MixerUnit>, DeviceError> {
        Ok(self.usb.mixer_list(&self.sinks()?))
    }

    fn state(&self, id: &str) -> Result<MixerState, DeviceError> {
        self.usb.mixer_state(&self.sinks()?, id)
    }

    fn apply(&self, id: &str, changes: &[Change]) -> Result<MixerState, DeviceError> {
        self.usb.mixer_apply(&self.sinks()?, id, changes)
    }

    fn wait(&self, _id: &str) -> Result<bool, DeviceError> {
        // The iD14 does not report what is turned on it.
        Ok(false)
    }
}

impl UsbVolumes {
    /// The first interface with a mixer behind `sinks`. Sends nothing.
    fn mixer_unit<'a>(&self, sinks: &'a [Sink]) -> Option<Unit<'a>> {
        // shortcut: of two units of one model only the first has a mixer.
        let found = sinks.iter().find_map(|sink| {
            let found = self.attached(sink)?;
            ((found.vendor_id, found.product_id) == id14::ID).then_some(found)
        })?;
        let sinks: Vec<&Sink> = sinks
            .iter()
            .filter(|sink| {
                self.attached(sink)
                    .is_some_and(|other| other.folder == found.folder)
            })
            .collect();
        // Without an output of their own, the headphones' level is a control.
        let own_output = sinks
            .iter()
            .any(|sink| card::level_of(&found, sink) == Some(Level::Headphones));
        let layout = Layout::read(&found.configuration().ok()?, !own_output)?;
        let key = found.folder.to_string_lossy().into_owned();
        Some(Unit {
            found,
            key,
            layout,
            sinks,
        })
    }

    fn mixer_list(&self, sinks: &[Sink]) -> Vec<MixerUnit> {
        self.mixer_unit(sinks)
            .map(|_| MixerUnit {
                id: id14::UNIT_ID.to_string(),
                name: id14::NAME.to_string(),
            })
            .into_iter()
            .collect()
    }

    fn mixer_of<'a>(&self, sinks: &'a [Sink], id: &str) -> Result<Unit<'a>, DeviceError> {
        self.mixer_unit(sinks)
            .filter(|_| id == id14::UNIT_ID)
            .ok_or_else(|| DeviceError::NotFound(id.to_string()))
    }

    /// What is known of the mixer now. Sends nothing.
    fn mixer_shown(&self, unit: &Unit<'_>, notice: Option<&str>) -> MixerState {
        let (vendor, product) = id14::ID;
        let mut devices = self.lock();
        let device = Self::entry(&mut devices, &unit.key, &unit.found);
        let mut state = device.desk.state(unit.layout, "linux");
        state.notice = notice.map(str::to_string);
        state.outputs = unit
            .sinks
            .iter()
            .filter_map(|sink| {
                let function = match card::level_of(&unit.found, sink)? {
                    Level::Monitor => "Output volume",
                    Level::Headphones => "Headphone level",
                };
                Some(MonitorOutput {
                    id: base_name(&sink.name).to_string(),
                    support: support::of(vendor, product, "linux", function),
                })
            })
            .collect();
        state
    }

    /// Reads what the unit reports and returns the mixer.
    fn mixer_state(&self, sinks: &[Sink], id: &str) -> Result<MixerState, DeviceError> {
        let unit = self.mixer_of(sinks, id)?;
        let layout = unit.layout;
        let read = self.mixer_op(&unit, |device, transport, now| {
            // Refreshes that come in a burst get the last answer.
            if device
                .mixer_read
                .is_some_and(|at| now.saturating_duration_since(at) < READ_GAP)
            {
                return Ok(());
            }
            device.desk.read(layout, transport)?;
            device.mixer_read = Some(now);
            Ok(())
        });
        Ok(self.mixer_shown(&unit, read.err()))
    }

    fn mixer_apply(
        &self,
        sinks: &[Sink],
        id: &str,
        changes: &[Change],
    ) -> Result<MixerState, DeviceError> {
        let unit = self.mixer_of(sinks, id)?;
        let writes = {
            let mut devices = self.lock();
            let now = self.clock.now();
            let device = Self::entry(&mut devices, &unit.key, &unit.found);
            if device.silent(now) {
                let reason = Blocked::NotAnswering.reason();
                return Err(DeviceError::Io(reason.to_string()));
            }
            device.desk.plan(unit.layout, changes)?
        };
        for chunk in writes.chunks(WRITES_PER_CLAIM) {
            let sent = self.mixer_op(&unit, |_, transport, _| id14::send(transport, chunk));
            if let Err(reason) = sent {
                let mut devices = self.lock();
                let device = Self::entry(&mut devices, &unit.key, &unit.found);
                device.desk.forget(changes);
                return Err(DeviceError::Io(reason.to_string()));
            }
        }
        for change in changes {
            if let Change::Choice { control, option } = change {
                if control == HEADPHONES_SOURCE {
                    self.headphones_chosen(&unit, *option);
                }
            }
        }
        Ok(self.mixer_shown(&unit, None))
    }

    /// The user's choice wins over the headphones' own signal: Neutrafi neither
    /// routes them again nor puts the old route back.
    fn headphones_chosen(&self, unit: &Unit<'_>, option: usize) {
        let mut devices = self.lock();
        let device = Self::entry(&mut devices, &unit.key, &unit.found);
        device.chosen_source = Some(option);
        device.routed = None;
        device.route_failed = None;
    }

    /// One operation on the unit, after the quiet time when there is one.
    fn mixer_op(
        &self,
        unit: &Unit<'_>,
        mut op: impl FnMut(&mut Device, &mut Usbfs<'_>, std::time::Instant) -> Result<(), DeviceError>,
    ) -> Result<(), &'static str> {
        loop {
            let mut devices = self.lock();
            let now = self.clock.now();
            let device = Self::entry(&mut devices, &unit.key, &unit.found);
            for sink in &unit.sinks {
                device.note_rate(sink, now);
            }
            if device.silent(now) {
                return Err(Blocked::NotAnswering.reason());
            }
            if let Some(left) = device.quiet(now) {
                drop(devices);
                self.clock.sleep(left);
                continue;
            }
            let mut transport = self.transport(&unit.found);
            let outcome = match op(device, &mut transport, now) {
                Ok(()) => {
                    device.failures = 0;
                    device.silences = 0;
                    return Ok(());
                }
                Err(_) => Answer::Blocked(transport.blocked.map_or(FAILED, Blocked::reason)),
            };
            return match device.record(Ok(outcome), transport.timed_out, self.clock.now()) {
                Ok(Answer::Blocked(reason)) => Err(reason),
                _ => Err(FAILED),
            };
        }
    }
}

/// What the Headphones output says when the mixer sends the headphones
/// something else.
pub(super) fn elsewhere(chosen: Option<usize>) -> Option<String> {
    let (name, sources) = HEADPHONE_SOURCES.get(chosen?)?;
    (*sources != card::OWN_SOURCES).then(|| {
        format!(
            "The mixer sends the headphones {name}, so they do not play what goes to this output."
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::DRIVEN;
    use crate::mixer::support;

    #[test]
    fn the_matrix_lists_every_device_that_linux_drives() {
        for (vendor, product) in DRIVEN {
            assert!(
                support::lists(*vendor, *product, "linux", "Output volume"),
                "{vendor:04x}:{product:04x} is not in supported-interfaces.json"
            );
        }
    }
}
