//! The walk through the DeviceTopology of an endpoint, from the endpoint
//! against the flow of the sound.

use windows::core::Interface;
use windows::Win32::Media::Audio::{IConnector, IDeviceTopology, IMMDevice, IPart};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};

/// Calls `visit` with each part the sound passes through, once: the ID of its
/// filter, its local ID and the part. The walk ends at the first `Some`.
pub(super) fn walk<T>(
    device: &IMMDevice,
    mut visit: impl FnMut(&str, u32, &IPart) -> Option<T>,
) -> windows::core::Result<Option<T>> {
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
            if let Some(found) = visit(&filter, id, &part) {
                return Ok(Some(found));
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
