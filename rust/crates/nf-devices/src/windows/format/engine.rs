//! The formats the hardware audio engine of an output takes. Some drivers, so
//! far seen on built-in speakers, take fewer of them for shared sound than
//! `IsFormatSupported` in exclusive mode says, and name them in the documented
//! `KSPROPERTY_AUDIOENGINE_SUPPORTEDDEVICEFORMATS` of the engine node.

use super::super::{os, wide, with_enumerator};
use super::{copy_wave, pair_of, SUBTYPE_FLOAT, SUBTYPE_PCM};
use crate::shared_format::Pair;
use crate::types::DeviceError;
use windows::core::{Interface, GUID, PCWSTR};
use windows::Win32::Media::Audio::{IConnector, IDeviceTopology, IMMDevice, IPart};
use windows::Win32::Media::KernelStreaming::{
    IKsControl, KSPROPSETID_AudioEngine, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0,
    KSNODETYPE_AUDIO_ENGINE, KSPROPERTY_AUDIOENGINE_SUPPORTEDDEVICEFORMATS, KSPROPERTY_TYPE_GET,
    KSPROPERTY_TYPE_TOPOLOGY, KSP_NODE,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

/// The bytes of `KSDATAFORMAT`; the format itself follows.
const HEADER: usize = 64;

/// The list of the engine an output plays through, for this channel count.
/// `None` when it has no engine node or the driver gives no list.
pub(super) fn formats(device: &IMMDevice, channels: u16) -> Result<Option<Vec<Pair>>, DeviceError> {
    let Some((filter, node)) = engine_node(device).map_err(os)? else {
        return Ok(None);
    };
    let list = with_enumerator(|enumerator| {
        let id = wide(&filter)?;
        // SAFETY: `id` is NUL-terminated and alive for the call; the device and the control
        // are owned and released on drop.
        let control: IKsControl = unsafe {
            enumerator
                .GetDevice(PCWSTR(id.as_ptr()))
                .and_then(|filter| filter.Activate(CLSCTX_ALL, None))
        }
        .map_err(os)?;
        ask(&control, node).map_err(os)
    })?;
    let list = parse(&list, channels);
    Ok((!list.is_empty()).then_some(list))
}

/// The filter and node ID of the audio engine, found by walking from the
/// endpoint against the flow of the sound.
fn engine_node(device: &IMMDevice) -> windows::core::Result<Option<(String, u32)>> {
    // SAFETY: every object is a live, owned COM interface of this topology. The device ID
    // string is copied and then freed exactly once.
    unsafe {
        let topology: IDeviceTopology = device.Activate(CLSCTX_ALL, None)?;
        let first: IPart = topology.GetConnector(0)?.GetConnectedTo()?.cast()?;
        let mut todo = vec![first];
        let mut seen = Vec::new();
        while let Some(part) = todo.pop() {
            let raw = part.GetTopologyObject()?.GetDeviceId()?;
            let filter = String::from_utf16_lossy(raw.as_wide());
            CoTaskMemFree(Some(raw.0 as *const _));
            let id = part.GetLocalId()?;
            if seen.contains(&(filter.clone(), id)) {
                continue;
            }
            if part.GetSubType().ok() == Some(KSNODETYPE_AUDIO_ENGINE) {
                // The low half of a subunit's local ID is its node ID.
                return Ok(Some((filter, id & 0xFFFF)));
            }
            seen.push((filter, id));
            // A connector leads into the next filter, everything else back along this one.
            if let Ok(other) = part
                .cast::<IConnector>()
                .and_then(|connector| connector.GetConnectedTo())
            {
                todo.push(other.cast()?);
            }
            if let Ok(incoming) = part.EnumPartsIncoming() {
                for index in 0..incoming.GetCount()? {
                    todo.push(incoming.GetPart(index)?);
                }
            }
        }
        Ok(None)
    }
}

/// The driver's list, as it sends it.
fn ask(control: &IKsControl, node: u32) -> windows::core::Result<Vec<u8>> {
    let property = KSP_NODE {
        Property: KSIDENTIFIER {
            Anonymous: KSIDENTIFIER_0 {
                Anonymous: KSIDENTIFIER_0_0 {
                    Set: KSPROPSETID_AudioEngine,
                    Id: KSPROPERTY_AUDIOENGINE_SUPPORTEDDEVICEFORMATS.0 as u32,
                    Flags: KSPROPERTY_TYPE_GET | KSPROPERTY_TYPE_TOPOLOGY,
                },
            },
        },
        NodeId: node,
        Reserved: 0,
    };
    // Room for some 500 formats.
    let mut list = vec![0_u8; 0x1_0000];
    let mut returned = 0;
    // SAFETY: the property is a whole KSP_NODE of the size given, the driver writes at most
    // `list.len()` bytes into `list`, and both outlive the call.
    unsafe {
        control.KsProperty(
            std::ptr::from_ref(&property).cast(),
            size_of::<KSP_NODE>() as u32,
            list.as_mut_ptr().cast(),
            list.len() as u32,
            &mut returned,
        )?;
    }
    list.truncate(returned as usize);
    Ok(list)
}

/// The PCM and float formats in a `KSMULTIPLE_ITEM` list with this many
/// channels. Each entry is a `KSDATAFORMAT` and a `WAVEFORMATEX`, and starts on
/// 8 bytes. A list that is cut short ends where it is cut.
pub(super) fn parse(list: &[u8], channels: u16) -> Vec<Pair> {
    let number = |at: usize| {
        let bytes = list.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
    };
    let mut pairs = Vec::new();
    let mut at = 8;
    for _ in 0..number(4).unwrap_or(0) {
        let Some(size) = number(at).filter(|size| *size > HEADER) else {
            break;
        };
        let Some(entry) = list.get(at..at + size) else {
            break;
        };
        // SAFETY: `entry` is longer than HEADER, so the 16 bytes of SubFormat at 32 are in it.
        let subtype = unsafe { entry.as_ptr().add(32).cast::<GUID>().read_unaligned() };
        // SAFETY: the pointer and the length are those of the bytes after the header.
        let wave = unsafe { copy_wave(entry[HEADER..].as_ptr(), size - HEADER) };
        if let Ok(wave) = wave {
            if { wave.Format.nChannels } == channels
                && (subtype == SUBTYPE_PCM || subtype == SUBTYPE_FLOAT)
            {
                pairs.push(pair_of(&wave));
            }
        }
        at = (at + size).next_multiple_of(8);
    }
    pairs
}
