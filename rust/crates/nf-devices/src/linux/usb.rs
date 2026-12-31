//! The output's own USB volume on Linux, through usbfs. The protocols live in
//! `crate::usb_volume`; this file picks the devices and keeps the requests rare,
//! because a unit under load can stop answering until it is replugged.

pub(super) mod device;
mod hidraw;
mod id14;
mod mixer;
mod usbfs;

use super::model::{parse_sample_spec, Sink};
use super::pw_format::base_name;
use crate::types::{DeviceError, DeviceVolume, Transport as AudioTransport};
use crate::usb_volume::{self as uv, Family, Sessions, UsbVolumeControl};
use device::{Blocked, Clock, Found, SystemClock, Usb, Usbfs};
use id14::Level;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

/// Of the audio interfaces only these go over usbfs here, by exact model: the
/// iD14 MkII and the iD24. Other iD models may refuse requests on the spare
/// interface, and the first iD14 is reported to lock up from them. The kernel's
/// driver holds the controls of other devices: `alsa.rs` sets those. DACs with
/// their maker's own volume (`uv::maker_control`) are driven too, over usbfs or
/// hidraw, since the kernel does not know it. The udev rule in
/// `packaging/linux` names the same models.
const DRIVEN: &[(u16, u16)] = &[(0x2708, 0x0008), (0x2708, 0x000d)];

/// Whether the kernel's own driver for this device is loaded, which then sets
/// it: `hid-topping` adds ALSA controls for the E2x2, and a report of ours
/// would pass them by.
pub(super) fn kernel_sets(found: &Found) -> bool {
    (found.vendor_id, found.product_id) == uv::TOPPING_E2X2 && found.hid_driver("topping")
}

/// Reads closer together than this get the last answer.
const READ_GAP: Duration = Duration::from_millis(200);
/// A device that changes its sample rate is left alone for this long.
const RATE_QUIET: Duration = Duration::from_secs(2);
/// A device that does not answer is left alone for this long, twice as long
/// after each further failure. Asking again and again only makes it worse.
const FIRST_SILENCE: Duration = Duration::from_secs(30);
const LONGEST_SILENCE: Duration = Duration::from_secs(300);

/// What the output's own control says.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Answer {
    /// The output has no control that Neutrafi drives over USB.
    None,
    Level(DeviceVolume),
    /// It has one, but it cannot be used now, for the reason in the text.
    Blocked(&'static str),
}

type Outcome = Result<Answer, DeviceError>;

/// What is remembered about one plugged-in device.
#[derive(Debug, Default)]
struct Device {
    identity: u64,
    /// The sample rate each of its sinks had when it was last used.
    rates: BTreeMap<String, f64>,
    quiet_until: Option<Instant>,
    last: BTreeMap<Level, (Instant, Outcome)>,
    /// The headphone route Neutrafi changed, until it has put it back.
    routed: Option<Routed>,
    /// Why the headphones could not get their own signal.
    route_failed: Option<&'static str>,
    /// Failed operations and silences since the last one that worked.
    failures: u32,
    silences: u32,
    silent_until: Option<Instant>,
    logged: BTreeSet<&'static str>,
    /// What is known of the mixer. A replugged device starts with none.
    desk: crate::mixer::id14::Desk,
    mixer_read: Option<Instant>,
    /// What the user chose for the headphones in the mixer.
    chosen_source: Option<usize>,
}

#[derive(Clone, Debug)]
struct Routed {
    /// The card's `sysfs.path`, to find the device again.
    path: String,
    had: [u8; 2],
}

impl Device {
    fn note_rate(&mut self, sink: &Sink, now: Instant) {
        let rate = parse_sample_spec(&sink.sample_specification).1;
        let seen = self.rates.insert(base_name(&sink.name).to_string(), rate);
        if seen.is_some_and(|seen| (seen - rate).abs() > 0.5) {
            self.quiet_until = Some(now + RATE_QUIET);
        }
    }

    /// How much of the quiet time is left.
    fn quiet(&self, now: Instant) -> Option<Duration> {
        let left = self.quiet_until?.checked_duration_since(now)?;
        (!left.is_zero()).then_some(left)
    }

    fn silent(&self, now: Instant) -> bool {
        self.silent_until.is_some_and(|until| now < until)
    }

    /// Keeps the outcome of an operation. A timeout, or a second failed
    /// transfer in a row, starts a silence.
    fn record(&mut self, mut outcome: Outcome, timed_out: Option<bool>, now: Instant) -> Outcome {
        if let Some(timed_out) = timed_out {
            self.failures += 1;
            if timed_out || self.failures >= 2 || self.silences > 0 {
                let longer = 1 << self.silences.min(8);
                self.silences += 1;
                self.silent_until = Some(now + (FIRST_SILENCE * longer).min(LONGEST_SILENCE));
                outcome = Ok(Answer::Blocked(Blocked::NotAnswering.reason()));
            }
        } else if match &outcome {
            Ok(Answer::Level(_)) => true,
            // The unit answered, only with no level.
            Ok(Answer::Blocked(reason)) => [id14::NO_LEVEL, uv::UNREADABLE].contains(reason),
            _ => false,
        } {
            self.failures = 0;
            self.silences = 0;
        }
        if let Ok(Answer::Blocked(reason)) = &outcome {
            if self.logged.insert(reason) {
                tracing::warn!("Cannot use the USB volume of an output: {reason}");
            }
        }
        outcome
    }
}

#[derive(Debug)]
pub(super) struct UsbVolumes {
    pub(super) sysfs_root: PathBuf,
    pub(super) dev_root: PathBuf,
    pub(super) usb: Box<dyn Usb>,
    pub(super) clock: Box<dyn Clock>,
    sessions: Sessions,
    /// Keyed by the device's sysfs folder, so all its sinks share one entry.
    /// The lock is held during transfers, so they never meet.
    devices: Mutex<BTreeMap<String, Device>>,
}

impl UsbVolumes {
    pub(super) fn new(
        sysfs_root: PathBuf,
        dev_root: PathBuf,
        usb: Box<dyn Usb>,
        clock: Box<dyn Clock>,
    ) -> Self {
        Self {
            sysfs_root,
            dev_root,
            usb,
            clock,
            sessions: Sessions::new(),
            devices: Mutex::new(BTreeMap::new()),
        }
    }

    /// The one of this process: every backend shares its sessions.
    pub(super) fn system() -> Arc<Self> {
        static SYSTEM: OnceLock<Arc<UsbVolumes>> = OnceLock::new();
        Arc::clone(SYSTEM.get_or_init(|| {
            Arc::new(Self::new(
                PathBuf::from("/sys"),
                PathBuf::from("/dev/bus/usb"),
                Box::new(usbfs::SystemUsb),
                Box::new(SystemClock),
            ))
        }))
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Device>> {
        self.devices
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn attached(&self, sink: &Sink) -> Option<Found> {
        if sink.transport() != AudioTransport::Usb {
            return None;
        }
        let path = sink.properties.get("sysfs.path")?.as_str()?;
        device::find(&self.sysfs_root, path)
    }

    /// The device and the level of `sink`, when Neutrafi drives one over USB.
    fn level_of(&self, sink: &Sink) -> Result<(Found, String, Level), Answer> {
        let (found, key) = self.driven(sink)?;
        match id14::level_of(&found, sink) {
            Some(level) => Ok((found, key, level)),
            None => Err(Answer::Blocked(id14::OTHER_PROFILE)),
        }
    }

    /// The device of `sink`, when Neutrafi drives it over USB. The error is
    /// the answer for an output that it does not drive: nothing for most, a
    /// reason for an iD model whose own volume macOS does set.
    fn driven(&self, sink: &Sink) -> Result<(Found, String), Answer> {
        let Some(found) = self.attached(sink) else {
            return Err(Answer::None);
        };
        let id = (found.vendor_id, found.product_id);
        let maker = uv::is_maker_model(id.0, id.1, &found.product) && !kernel_sets(&found);
        if DRIVEN.contains(&id) || maker {
            let key = found.folder.to_string_lossy().into_owned();
            return Ok((found, key));
        }
        let id_family = [Family::AudientId { confirmed: true }];
        Err(if uv::in_families(id.0, id.1, &id_family) {
            static LOGGED: Once = Once::new();
            let reason = Blocked::Model.reason();
            LOGGED.call_once(|| tracing::info!("{reason}"));
            Answer::Blocked(reason)
        } else {
            Answer::None
        })
    }

    fn entry<'a>(
        devices: &'a mut BTreeMap<String, Device>,
        key: &str,
        found: &Found,
    ) -> &'a mut Device {
        let device = devices.entry(key.to_string()).or_default();
        if device.identity != found.identity() {
            *device = Device {
                identity: found.identity(),
                ..Device::default()
            };
        }
        device
    }

    /// The level of the output's own control.
    pub(super) fn read(&self, sink: &Sink) -> Outcome {
        let (found, key, level) = match self.level_of(sink) {
            Ok(driven) => driven,
            Err(answer) => return Ok(answer),
        };
        let mut devices = self.lock();
        let now = self.clock.now();
        let device = Self::entry(&mut devices, &key, &found);
        device.note_rate(sink, now);
        if device.silent(now) {
            return Ok(Answer::Blocked(Blocked::NotAnswering.reason()));
        }
        if let Some((at, last)) = device.last.get(&level) {
            if device.quiet(now).is_some() || now.saturating_duration_since(*at) < READ_GAP {
                return last.clone();
            }
        } else if device.quiet(now).is_some() {
            return Ok(Answer::None);
        }
        let (outcome, timed_out) = self.transfer(&found, &key, level, None);
        let now = self.clock.now();
        let outcome = device.record(outcome, timed_out, now);
        device.last.insert(level, (now, outcome.clone()));
        outcome
    }

    /// Writes a level, after the quiet time when there is one.
    pub(super) fn write(&self, sink: &Sink, to: f32) -> Outcome {
        let (found, key, level) = match self.level_of(sink) {
            Ok(driven) => driven,
            Err(answer) => return Ok(answer),
        };
        loop {
            let mut devices = self.lock();
            let now = self.clock.now();
            let device = Self::entry(&mut devices, &key, &found);
            device.note_rate(sink, now);
            if device.silent(now) {
                return Ok(Answer::Blocked(Blocked::NotAnswering.reason()));
            }
            if let Some(left) = device.quiet(now) {
                drop(devices);
                self.clock.sleep(left);
                continue;
            }
            let (outcome, timed_out) = self.transfer(&found, &key, level, Some(to));
            let now = self.clock.now();
            let outcome = device.record(outcome, timed_out, now);
            device.last.insert(level, (now, outcome.clone()));
            return outcome;
        }
    }

    /// Neutrafi starts to play on `sink`: the headphones of the iD14 get their
    /// own signal. What they had is remembered from before the first change.
    pub(super) fn output_starts(&self, sink: &Sink) -> Result<(), &'static str> {
        let Ok((found, key, Level::Headphones)) = self.level_of(sink) else {
            return Ok(());
        };
        let path = sink
            .properties
            .get("sysfs.path")
            .and_then(|path| path.as_str());
        let path = path.unwrap_or_default().to_string();
        let unit = &found;
        let result = self.change_route(unit, &key, Some(sink), |device, transport| {
            if device.chosen_source.is_some() {
                return Ok(());
            }
            let had = match &device.routed {
                Some(routed) => routed.had,
                None => id14::sources(unit, transport)?,
            };
            device.routed = Some(Routed { path, had });
            id14::route(transport)
        });
        if let Some(device) = self.lock().get_mut(&key) {
            device.route_failed = result.err();
        }
        result
    }

    /// Puts back every headphone route that Neutrafi changed.
    pub(super) fn release(&self) -> Result<(), &'static str> {
        let routed: Vec<(String, String)> = self
            .lock()
            .iter()
            .filter_map(|(key, device)| Some((key.clone(), device.routed.as_ref()?.path.clone())))
            .collect();
        let mut result = Ok(());
        for (key, path) in routed {
            // An unplugged unit has forgotten the route by itself, and so
            // has one that was plugged in again: its entry starts empty.
            let Some(found) = device::find(&self.sysfs_root, &path) else {
                continue;
            };
            result = result.and(self.change_route(&found, &key, None, |device, transport| {
                if let Some(routed) = &device.routed {
                    id14::restore(transport, routed.had)?;
                    device.routed = None;
                }
                Ok(())
            }));
        }
        result
    }

    /// One change of the route, after the quiet time when there is one.
    fn change_route(
        &self,
        found: &Found,
        key: &str,
        sink: Option<&Sink>,
        change: impl FnOnce(&mut Device, &mut Usbfs<'_>) -> Result<(), DeviceError>,
    ) -> Result<(), &'static str> {
        loop {
            let mut devices = self.lock();
            let now = self.clock.now();
            let device = Self::entry(&mut devices, key, found);
            if let Some(sink) = sink {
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
            let mut transport = self.transport(found);
            let outcome = match change(device, &mut transport) {
                Ok(()) => Answer::None,
                Err(_) => Answer::Blocked(
                    transport
                        .blocked
                        .map_or(id14::NO_ROUTE, |blocked| blocked.reason()),
                ),
            };
            return match device.record(Ok(outcome), transport.timed_out, self.clock.now()) {
                Ok(Answer::Blocked(reason)) => Err(reason),
                _ => Ok(()),
            };
        }
    }

    /// What Details says about the headphones' own signal on this output.
    pub(super) fn route_problem(&self, sink: &Sink) -> Option<String> {
        let Ok((_, key, Level::Headphones)) = self.level_of(sink) else {
            return None;
        };
        let devices = self.lock();
        let device = devices.get(&key)?;
        if let Some(elsewhere) = mixer::elsewhere(device.chosen_source) {
            return Some(elsewhere);
        }
        let cause = device.route_failed?;
        Some(if cause == id14::NO_ROUTE {
            cause.to_string()
        } else {
            format!("{} {cause}", id14::NO_ROUTE)
        })
    }

    /// The name Neutrafi gives the output instead of the sound server's.
    pub(super) fn shown_name(&self, sink: &Sink) -> Option<&'static str> {
        id14::shown_name(&self.attached(sink)?, sink)
    }

    /// Whether the level of the output `uid` is one the device holds.
    pub(super) fn knows_level(&self, uid: &str) -> bool {
        self.lock()
            .iter()
            .find(|(_, device)| device.rates.contains_key(uid))
            .is_none_or(|(key, _)| self.sessions.knows_level(key))
    }

    fn transport<'a>(&'a self, found: &'a Found) -> Usbfs<'a> {
        Usbfs::new(found, &self.dev_root, &*self.usb, &*self.clock)
    }

    /// Reads the level, or writes `level`, in one claim of the interface.
    /// The second value is set when a transfer failed, see [`Usbfs::timed_out`].
    fn transfer(
        &self,
        found: &Found,
        key: &str,
        which: Level,
        level: Option<f32>,
    ) -> (Outcome, Option<bool>) {
        let mut transport = self.transport(found);
        if which == Level::Headphones {
            let held = id14::headphones(found, &mut transport, level);
            let outcome = match (held, transport.blocked) {
                (_, Some(blocked)) => Ok(Answer::Blocked(blocked.reason())),
                (Ok(Some(volume)), None) => Ok(Answer::Level(volume)),
                (Ok(None), None) => Ok(Answer::Blocked(id14::NO_LEVEL)),
                (Err(error), None) => Err(error),
            };
            return (outcome, transport.timed_out);
        }
        let resolve = |transport: &mut Usbfs<'_>| resolve(found, transport);
        let identity = found.identity();
        let result = match level {
            None => self.sessions.volume(key, identity, &mut transport, resolve),
            Some(level) => self
                .sessions
                .set_volume(key, identity, level, &mut transport, resolve)
                .map(|held| {
                    held.map(|level| DeviceVolume {
                        level,
                        writable: true,
                        path: "usb".to_string(),
                    })
                }),
        };
        let outcome = match result {
            Ok(Some(volume)) => Ok(Answer::Level(volume)),
            Ok(None) => Ok(Answer::None),
            Err(error) => match (transport.blocked, error) {
                (Some(blocked), _) => Ok(Answer::Blocked(blocked.reason())),
                (None, DeviceError::Unsupported(text)) if text == uv::UNREADABLE => {
                    Ok(Answer::Blocked(uv::UNREADABLE))
                }
                (None, error) => Err(error),
            },
        };
        (outcome, transport.timed_out)
    }

    /// Diagnostic: what Neutrafi finds behind each USB output. Reads only.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) fn report(&self, sinks: &[Sink]) -> String {
        let mut out = String::new();
        let mut shown = BTreeSet::new();
        for sink in sinks
            .iter()
            .filter(|sink| sink.transport() == AudioTransport::Usb)
        {
            let uid = base_name(&sink.name);
            let _ = writeln!(out, "output uid={uid} name={}", sink.display_name());
            let Some(found) = self.attached(sink) else {
                let _ = writeln!(out, "  matched device: none");
                continue;
            };
            let _ = writeln!(
                out,
                "  matched vid=0x{:04x} pid=0x{:04x} bus={} device={}\n  spare interface={:?}",
                found.vendor_id,
                found.product_id,
                found.bus,
                found.number,
                found.spare_interface()
            );
            if !shown.insert(found.folder.clone()) {
                continue;
            }
            if self.driven(sink).is_err() {
                let _ = writeln!(out, "  control: none that Neutrafi drives over USB");
                continue;
            }
            let _devices = self.lock();
            let mut transport = self.transport(&found);
            let report = self.sessions.with(
                &found.folder.to_string_lossy(),
                found.identity(),
                &mut transport,
                |transport| resolve(&found, transport),
                |session, transport| {
                    let level = session.level(transport)?;
                    Ok(format!(
                        "  control {:?}\n  writable={} level={:.4}%",
                        session.control,
                        session.writable(),
                        level * 100.0
                    ))
                },
            );
            let _ = writeln!(
                out,
                "{}",
                match report {
                    Ok(Some(text)) => text,
                    Ok(None) => "  control: none".to_string(),
                    Err(error) => format!("  control error: {error}"),
                }
            );
            out.push_str(&id14::report(&found, &mut self.transport(&found)));
        }
        out
    }
}

fn resolve(
    found: &Found,
    transport: &mut Usbfs<'_>,
) -> Result<Option<UsbVolumeControl>, DeviceError> {
    let descriptor = found.configuration()?;
    if uv::is_maker_model(found.vendor_id, found.product_id, &found.product) {
        return Ok(uv::maker_control(
            found.vendor_id,
            found.product_id,
            &found.product,
            &descriptor,
        ));
    }
    let topology = uv::parse_topology(&descriptor);
    // No driven model is probed, so this sends nothing.
    Ok(uv::family_control(
        found.vendor_id,
        found.product_id,
        &topology,
        transport,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Write access to a USB device also allows a firmware update, so the udev
    /// rule names exactly the models that Linux drives over USB.
    #[test]
    fn the_udev_rule_lists_the_driven_models_and_nothing_else() {
        let rules = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../packaging/linux/70-neutrafi.rules"
        ))
        .expect("the udev rule");
        // A HID node is the child of the USB device, so its rule asks the
        // parents (`ATTRS`).
        let value = |line: &str, name: &str| {
            let kind = if line.starts_with("SUBSYSTEM==\"hidraw\"") {
                "ATTRS"
            } else {
                "ATTR"
            };
            let (_, rest) = line.split_once(&format!("{kind}{{{name}}}==\""))?;
            Some(rest.split('"').next()?.to_string())
        };
        let id = |line: &str, name: &str| {
            u16::from_str_radix(&value(line, name).expect("an id on every line"), 16)
                .expect("a hex id")
        };
        let mut listed: Vec<(u16, u16, bool, Option<String>)> = rules
            .lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .map(|line| {
                assert!(line.ends_with("TAG+=\"uaccess\""), "{line}");
                (
                    id(line, "idVendor"),
                    id(line, "idProduct"),
                    line.starts_with("SUBSYSTEM==\"hidraw\""),
                    value(line, "product"),
                )
            })
            .collect();
        let mut driven: Vec<(u16, u16, bool, Option<String>)> = DRIVEN
            .iter()
            .map(|&(vendor, product)| (vendor, product, false, None))
            .collect();
        for (vendor, product, hid, names) in uv::maker_ids() {
            if names.is_empty() {
                driven.push((vendor, product, hid, None));
            }
            let named = names.iter().map(|name| Some(name.to_string()));
            driven.extend(named.map(|name| (vendor, product, hid, name)));
        }
        driven.sort_unstable();
        listed.sort_unstable();
        assert_eq!(listed, driven);
    }
}
