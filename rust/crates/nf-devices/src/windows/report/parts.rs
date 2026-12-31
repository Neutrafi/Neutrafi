//! The DeviceTopology parts between each endpoint of the device and its
//! driver: the controls Windows made from the descriptor.

use super::{instance_id, usb_device_of};
use crate::report::Facts;
use crate::windows::names::take_wide;
use crate::windows::{property, text};
use std::collections::{HashSet, VecDeque};
use windows::core::{Interface, GUID};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eAll, eRender, Connector, IAudioVolumeLevel, IDeviceTopology, IMMDevice, IMMDeviceEnumerator,
    IMMEndpoint, IPart, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Media::KernelStreaming as ks;
use windows::Win32::System::Com::CLSCTX_ALL;

/// The parts of every active endpoint of the device whose instance id is `usb`.
pub(super) fn endpoints(facts: &mut Facts, enumerator: &IMMDeviceEnumerator, usb: &str) {
    let mut lines = Vec::new();
    // SAFETY: the enumerator is live, and the collection and devices returned are owned.
    let devices = unsafe {
        enumerator
            .EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE)
            .and_then(|all| (0..all.GetCount()?).map(|at| all.Item(at)).collect())
    };
    let devices: Vec<IMMDevice> = match devices {
        Ok(devices) => devices,
        Err(error) => {
            facts
                .missing
                .push(format!("The endpoints: {}.", error.message()));
            return;
        }
    };
    for device in devices {
        let same = usb_device_of(&device)
            .ok()
            .and_then(instance_id)
            .is_some_and(|id| id.eq_ignore_ascii_case(usb));
        if !same {
            continue;
        }
        if let Err(error) = endpoint(&mut lines, &device) {
            facts
                .missing
                .push(format!("The parts of an endpoint: {}.", error.message()));
        }
    }
    if lines.is_empty() {
        facts
            .missing
            .push("The endpoint parts: no active endpoint showed any.".to_string());
    }
    facts
        .sections
        .push(("Parts of its endpoints", lines.join("\n")));
}

fn endpoint(lines: &mut Vec<String>, device: &IMMDevice) -> windows::core::Result<()> {
    let name = property(device, &PKEY_Device_FriendlyName, text).unwrap_or_default();
    // SAFETY: every call takes a live interface and returns an owned one or a plain value.
    unsafe {
        let output = device.cast::<IMMEndpoint>()?.GetDataFlow()? == eRender;
        let direction = if output { "playback" } else { "capture" };
        lines.push(format!("{direction}: {name}"));
        let topology: IDeviceTopology = device.Activate(CLSCTX_ALL, None)?;
        let first: IPart = topology.GetConnector(0)?.GetConnectedTo()?.cast()?;
        let mut queue = VecDeque::from([first]);
        let mut seen = HashSet::new();
        while let Some(part) = queue.pop_front() {
            if !seen.insert(part.GetLocalId()?) {
                continue;
            }
            lines.push(describe(&part)?);
            // From the endpoint, playback is followed against the signal and
            // capture along it. The last part has nothing more, which is an error.
            let next = if output {
                part.EnumPartsIncoming()
            } else {
                part.EnumPartsOutgoing()
            };
            if let Ok(next) = next {
                for at in 0..next.GetCount()? {
                    queue.push_back(next.GetPart(at)?);
                }
            }
        }
    }
    Ok(())
}

fn describe(part: &IPart) -> windows::core::Result<String> {
    // SAFETY: `part` is live; the name is a string the caller frees, the rest plain values.
    unsafe {
        let kind = if part.GetPartType()? == Connector {
            "connector"
        } else {
            "subunit"
        };
        let name = take_wide(part.GetName()?);
        let subtype = part.GetSubType()?;
        let range = if subtype == ks::KSNODETYPE_VOLUME {
            volume_range(part)
                .unwrap_or_else(|error| format!(", range not read: {}", error.message()))
        } else {
            String::new()
        };
        Ok(format!(
            "  {kind} \"{name}\", type {}{range}",
            type_name(subtype)
        ))
    }
}

fn volume_range(part: &IPart) -> windows::core::Result<String> {
    let mut raw = std::ptr::null_mut();
    // SAFETY: on success Activate writes one owned IAudioVolumeLevel pointer, which
    // `from_raw` takes over. GetLevelRange writes three floats into locals.
    unsafe {
        part.Activate(CLSCTX_ALL.0, &IAudioVolumeLevel::IID, Some(&mut raw))?;
        let level = IAudioVolumeLevel::from_raw(raw);
        let channels = level.GetChannelCount()?;
        let (mut min, mut max, mut step) = (0.0_f32, 0.0_f32, 0.0_f32);
        level.GetLevelRange(0, &mut min, &mut max, &mut step)?;
        Ok(format!(
            ", {channels} channels, {min:.2} to {max:.2} dB in steps of {step:.2}"
        ))
    }
}

fn type_name(subtype: GUID) -> String {
    let named = [
        (ks::KSNODETYPE_VOLUME, "volume"),
        (ks::KSNODETYPE_MUTE, "mute"),
        (ks::KSNODETYPE_SUM, "mixer"),
        (ks::KSNODETYPE_SUPERMIX, "mixer matrix"),
        (ks::KSNODETYPE_MUX, "selector"),
        (ks::KSNODETYPE_AGC, "automatic gain"),
        (ks::KSNODETYPE_TONE, "tone"),
        (ks::KSNODETYPE_LOUDNESS, "loudness"),
        (ks::KSNODETYPE_PEAKMETER, "peak meter"),
        (ks::KSNODETYPE_SRC, "sample rate converter"),
        (ks::KSNODETYPE_DAC, "DAC"),
        (ks::KSNODETYPE_ADC, "ADC"),
        (ks::KSNODETYPE_SPEAKER, "speaker"),
        (ks::KSNODETYPE_DESKTOP_SPEAKER, "desktop speaker"),
        (ks::KSNODETYPE_HEADPHONES, "headphones"),
        (ks::KSNODETYPE_MICROPHONE, "microphone"),
        (ks::KSNODETYPE_LINE_CONNECTOR, "line connector"),
        (ks::KSNODETYPE_ANALOG_CONNECTOR, "analog connector"),
        (ks::KSNODETYPE_SPDIF_INTERFACE, "S/PDIF"),
    ];
    named
        .iter()
        .find(|(known, _)| *known == subtype)
        .map_or_else(|| format!("{subtype:?}"), |(_, name)| (*name).to_string())
}
