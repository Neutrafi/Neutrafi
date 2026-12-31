//! Diagnostic for `examples/windows_topology_probe.rs`: what each output
//! offers. It reads only. Reading a node can still make the driver ask the
//! device, and nothing here is sent to a MIDI port.

use super::midi::{container_of, endpoint_container, ports};
use super::topology::walk;
use super::{device_id, endpoint_volume, limits, os, property, read_volume, text, with_enumerator};
use crate::types::DeviceError;
use std::ffi::c_void;
use std::fmt::Write;
use windows::core::{Interface, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eRender, IAudioVolumeLevel, IDeviceTopology, IMMDevice, IPart, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

/// Every output with its volume and every subunit of the filters its sound
/// passes through, also those off the path, and the MIDI ports.
pub fn topology_probe_report() -> Result<String, DeviceError> {
    let mut report = String::new();
    with_enumerator(|enumerator| {
        // SAFETY: `enumerator` is live on this thread, and so is the collection it returns.
        let devices =
            unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) }.map_err(os)?;
        // SAFETY: as above.
        for index in 0..unsafe { devices.GetCount() }.map_err(os)? {
            // SAFETY: the index is below the count.
            let device = unsafe { devices.Item(index) }.map_err(os)?;
            describe(&mut report, &device);
        }
        Ok(())
    })?;
    let ports = ports();
    let _ = writeln!(report, "MIDI ports: {}", ports.len());
    for port in ports {
        let direction = if port.is_input { "input" } else { "output" };
        let _ = writeln!(
            report,
            "MIDI {direction} {}: {:?} container {}",
            port.id,
            port.name,
            guid(port.container)
        );
    }
    Ok(report)
}

fn guid(container: u128) -> String {
    format!("{:?}", windows::core::GUID::from_u128(container))
}

/// The string a topology getter returns, which the caller owns.
fn owned(raw: windows::core::Result<PWSTR>) -> String {
    let Ok(raw) = raw else {
        return "?".to_string();
    };
    // SAFETY: `raw` is a NUL-terminated string that is copied and then freed exactly once.
    unsafe {
        let copy = String::from_utf16_lossy(raw.as_wide());
        CoTaskMemFree(Some(raw.0 as *const _));
        copy
    }
}

fn describe(report: &mut String, device: &IMMDevice) {
    let name = property(device, &PKEY_Device_FriendlyName, text).unwrap_or_default();
    let uid = device_id(device).unwrap_or_default();
    let container = endpoint_container(device);
    let _ = writeln!(report, "output {name:?} {uid}");
    let _ = writeln!(
        report,
        "  container {}",
        container.map_or_else(|| "?".to_string(), guid)
    );
    // The same container, read from the device node of the endpoint.
    if let Some(node) = container_of(&format!("SWD\\MMDEVAPI\\{uid}")) {
        let _ = writeln!(report, "  container of its device node {}", guid(node));
    }
    match endpoint_volume(device) {
        Ok(endpoint) => volume(report, &endpoint),
        Err(error) => {
            let _ = writeln!(report, "  volume: {}", error.message());
        }
    }
    if let Err(error) = subunits(report, device) {
        let _ = writeln!(report, "  topology: {}", error.message());
    }
}

fn volume(report: &mut String, endpoint: &IAudioEndpointVolume) {
    let (mut min, mut max, mut step) = (0.0, 0.0, 0.0);
    let (mut at, mut count) = (0, 0);
    // SAFETY: the getters write through pointers to locals.
    let (support, range, steps) = unsafe {
        (
            endpoint.QueryHardwareSupport(),
            endpoint.GetVolumeRange(&mut min, &mut max, &mut step),
            endpoint.GetVolumeStepInfo(&mut at, &mut count),
        )
    };
    let shown = read_volume(endpoint).map(|volume| (volume.level, volume.path));
    let _ = writeln!(report, "  volume {shown:?}, hardware mask {support:?}");
    let _ = writeln!(
        report,
        "  range {min}..{max} dB by {step} ({range:?}), step {at} of {count} ({steps:?})"
    );
    if let Some(caveat) = limits(endpoint) {
        let _ = writeln!(report, "  said: {caveat}");
    }
}

fn subunits(report: &mut String, device: &IMMDevice) -> windows::core::Result<()> {
    let mut filters: Vec<(String, IDeviceTopology)> = Vec::new();
    let mut path = Vec::new();
    walk::<()>(device, |filter, id, part| {
        if !filters.iter().any(|(seen, _)| seen == filter) {
            // SAFETY: `part` is a live part of the topology being walked.
            if let Ok(topology) = unsafe { part.GetTopologyObject() } {
                filters.push((filter.to_string(), topology));
            }
        }
        path.push((filter.to_string(), id));
        None
    })?;
    for (filter, topology) in &filters {
        let _ = writeln!(report, "  filter {filter}");
        // SAFETY: `topology` is a live topology object of one filter.
        for index in 0..unsafe { topology.GetSubunitCount() }? {
            // SAFETY: the index is below the count.
            let part: IPart = unsafe { topology.GetSubunit(index) }?.cast()?;
            // SAFETY: `part` is live; the getters return a value or an owned string.
            let (name, id, kind) =
                unsafe { (owned(part.GetName()), part.GetLocalId()?, part.GetSubType()) };
            let on_path = if path.contains(&(filter.clone(), id)) {
                "on the path"
            } else {
                "off the path"
            };
            let _ = writeln!(
                report,
                "    node {} {name:?} {kind:?} {on_path}{}",
                id & 0xFFFF,
                ranges(&part)
            );
        }
    }
    Ok(())
}

/// The decibel range of each channel of a volume node; empty for other nodes.
fn ranges(part: &IPart) -> String {
    let mut pointer: *mut c_void = std::ptr::null_mut();
    // SAFETY: on success the call writes one owned IAudioVolumeLevel pointer, which
    // `from_raw` then owns and releases.
    let level = unsafe {
        part.Activate(CLSCTX_ALL.0, &IAudioVolumeLevel::IID, Some(&mut pointer))
            .ok()
            .filter(|()| !pointer.is_null())
            .map(|()| IAudioVolumeLevel::from_raw(pointer))
    };
    let Some(level) = level else {
        return String::new();
    };
    let mut said = String::new();
    // SAFETY: `level` is live; the getters write through pointers to locals.
    for channel in 0..unsafe { level.GetChannelCount() }.unwrap_or(0) {
        let (mut min, mut max, mut step) = (0.0, 0.0, 0.0);
        // SAFETY: as above.
        let read = unsafe { level.GetLevelRange(channel, &mut min, &mut max, &mut step) };
        if read.is_ok() {
            let _ = write!(said, ", ch {channel}: {min}..{max} dB by {step}");
        }
    }
    said
}
