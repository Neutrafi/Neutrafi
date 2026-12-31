//! The shared-mode format of an endpoint. It is read from the documented
//! `PKEY_AudioEngine_DeviceFormat`, the driver is asked with
//! `IsFormatSupported` in exclusive mode and, where it has one, for the list of
//! its audio engine, and the format is written with the undocumented
//! `IPolicyConfig` call that Sound settings uses.

use super::{os, property, wide, IPolicyConfig, POLICY_CONFIG_CLIENT};
use crate::shared_format::{self, Endpoint, Pair, Sample, Want, FLOAT32};
use crate::types::{DeviceError, OutputFormat};
use std::collections::{BTreeMap, BTreeSet};
use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows::core::{Error, GUID, PCWSTR};
use windows::Win32::Foundation::{E_UNEXPECTED, S_OK};
use windows::Win32::Media::Audio::{
    IAudioClient, IMMDevice, PKEY_AudioEngine_DeviceFormat, AUDCLNT_E_DEVICE_IN_USE,
    AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED, AUDCLNT_E_UNSUPPORTED_FORMAT,
    AUDCLNT_SHAREMODE_EXCLUSIVE, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Variant::VT_BLOB;

mod engine;

/// `WAVE_FORMAT_EXTENSIBLE` and `WAVE_FORMAT_IEEE_FLOAT`.
const EXTENSIBLE: u16 = 0xFFFE;
const IEEE_FLOAT: u16 = 3;
const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
/// The bytes `WAVEFORMATEXTENSIBLE` has after `WAVEFORMATEX`.
const EXTENSION: u16 = 22;

/// The driver's answers by endpoint, channel count and channel mask: they do not
/// depend on the rate in use, and the device list is read often.
static OFFERED: Mutex<BTreeMap<(String, u16, u32), Vec<Pair>>> = Mutex::new(BTreeMap::new());

/// The endpoints Windows refused a change on.
static REFUSED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn refusals() -> MutexGuard<'static, BTreeSet<String>> {
    REFUSED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A device came or went, or got another driver: ask again.
pub(super) fn forget() {
    OFFERED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
    refusals().clear();
}

/// A copy of the format at `data`, at most `len` bytes of it.
///
/// # Safety
/// `data` must be readable for `len` bytes.
unsafe fn copy_wave(data: *const u8, len: usize) -> windows::core::Result<WAVEFORMATEXTENSIBLE> {
    if data.is_null() || len < size_of::<WAVEFORMATEX>() {
        return Err(Error::from_hresult(E_UNEXPECTED));
    }
    let mut wave = WAVEFORMATEXTENSIBLE::default();
    let size = len.min(size_of::<WAVEFORMATEXTENSIBLE>());
    // SAFETY: the caller gives `len` readable bytes, `size` is no more than that and no more
    // than `wave` holds, and the two do not overlap.
    unsafe { ptr::copy_nonoverlapping(data, ptr::from_mut(&mut wave).cast::<u8>(), size) };
    // Never claim more bytes than were copied: the copy is written back on a failure.
    let extra = u16::try_from(size - size_of::<WAVEFORMATEX>()).unwrap_or(0);
    wave.Format.cbSize = { wave.Format.cbSize }.min(extra);
    Ok(wave)
}

fn device_format(device: &IMMDevice) -> windows::core::Result<WAVEFORMATEXTENSIBLE> {
    property(device, &PKEY_AudioEngine_DeviceFormat, |value| {
        // SAFETY: `value` is a live PROPVARIANT. The blob member is read only when `vt` says
        // it is a blob, and its bytes live until the variant is cleared, after this closure.
        unsafe {
            let inner = &value.Anonymous.Anonymous;
            if inner.vt != VT_BLOB {
                return Err(Error::from_hresult(E_UNEXPECTED));
            }
            let blob = inner.Anonymous.blob;
            copy_wave(blob.pBlobData, blob.cbSize as usize)
        }
    })
}

fn client(device: &IMMDevice) -> windows::core::Result<IAudioClient> {
    // SAFETY: `device` is a live IMMDevice; Activate returns an owned IAudioClient.
    unsafe { device.Activate(CLSCTX_ALL, None) }
}

fn mix_format(device: &IMMDevice) -> windows::core::Result<WAVEFORMATEXTENSIBLE> {
    let client = client(device)?;
    // SAFETY: GetMixFormat returns a CoTaskMemAlloc'd WAVEFORMATEX with `cbSize` more bytes
    // after it. It is copied and then freed exactly once.
    unsafe {
        let format = client.GetMixFormat()?;
        let extra = format.read_unaligned().cbSize;
        let wave = copy_wave(
            format.cast(),
            size_of::<WAVEFORMATEX>() + usize::from(extra),
        );
        CoTaskMemFree(Some(format as *const _));
        wave
    }
}

fn wave(rate: u32, channels: u16, mask: u32, sample: Sample) -> WAVEFORMATEXTENSIBLE {
    let align = channels * (sample.container / 8);
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: EXTENSIBLE,
            nChannels: channels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(align),
            nBlockAlign: align,
            wBitsPerSample: sample.container,
            cbSize: EXTENSION,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: sample.bits,
        },
        dwChannelMask: mask,
        SubFormat: if sample.float {
            SUBTYPE_FLOAT
        } else {
            SUBTYPE_PCM
        },
    }
}

fn pair_of(wave: &WAVEFORMATEXTENSIBLE) -> Pair {
    let format = wave.Format;
    let container = format.wBitsPerSample;
    let (bits, float) = if format.wFormatTag == EXTENSIBLE && format.cbSize >= EXTENSION {
        // SAFETY: every member of the union is a u16.
        let valid = unsafe { wave.Samples.wValidBitsPerSample };
        let subtype = wave.SubFormat;
        (valid, subtype == SUBTYPE_FLOAT)
    } else {
        (container, format.wFormatTag == IEEE_FLOAT)
    };
    Pair {
        rate: format.nSamplesPerSec,
        sample: Sample {
            bits: if bits == 0 { container } else { bits },
            container,
            float,
        },
    }
}

/// Channel count and mask. A plain `WAVEFORMATEX` has no mask of its own.
fn layout(wave: &WAVEFORMATEXTENSIBLE) -> (u16, u32) {
    let format = wave.Format;
    let mask = if format.wFormatTag == EXTENSIBLE && format.cbSize >= EXTENSION {
        wave.dwChannelMask
    } else if format.nChannels == 1 {
        0x4
    } else {
        0x3
    };
    (format.nChannels, mask)
}

struct Saved {
    device: WAVEFORMATEXTENSIBLE,
    mix: WAVEFORMATEXTENSIBLE,
}

struct DeviceEndpoint<'a> {
    device: &'a IMMDevice,
    uid: &'a str,
    /// The client the driver is asked through.
    client: IAudioClient,
    channels: u16,
    mask: u32,
}

impl<'a> DeviceEndpoint<'a> {
    fn open(device: &'a IMMDevice, uid: &'a str) -> Result<Self, DeviceError> {
        let (channels, mask) = layout(&device_format(device).map_err(os)?);
        Ok(Self {
            client: client(device).map_err(os)?,
            device,
            uid,
            channels,
            mask,
        })
    }

    /// The pairs this output can be changed between, or why it cannot be.
    fn offered(&self) -> Result<Vec<Pair>, DeviceError> {
        shared_format::offer(self, || self.asked())
    }

    /// Every pair the driver takes, asked once per endpoint and layout.
    fn asked(&self) -> Result<Vec<Pair>, DeviceError> {
        let key = (self.uid.to_string(), self.channels, self.mask);
        let cache = || OFFERED.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(offered) = cache().get(&key) {
            return Ok(offered.clone());
        }
        let offered = shared_format::probe(self)?;
        cache().insert(key, offered.clone());
        Ok(offered)
    }

    fn set_formats(
        &self,
        mut device: WAVEFORMATEXTENSIBLE,
        mut mix: WAVEFORMATEXTENSIBLE,
    ) -> Result<(), DeviceError> {
        let id = wide(self.uid)?;
        // SAFETY: the PolicyConfigClient CLSID with the IPolicyConfig IID named in the `let`
        // type, neither of them documented. The returned object is owned and released on drop.
        let policy: IPolicyConfig =
            unsafe { CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) }.map_err(os)?;
        // SAFETY: `id` is NUL-terminated and both formats are locals with `cbSize` bytes after
        // the base structure; all live past the call. SetDeviceFormat is vtable slot 6 and takes
        // the endpoint format, then the mix format, as SoundSwitch and AudioSwitcher declare it.
        unsafe {
            policy.SetDeviceFormat(
                PCWSTR(id.as_ptr()),
                ptr::from_mut(&mut device).cast(),
                ptr::from_mut(&mut mix).cast(),
            )
        }
        .ok()
        .map_err(os)
    }
}

impl Endpoint for DeviceEndpoint<'_> {
    type Saved = Saved;

    fn read(&self) -> Result<(Pair, Saved), DeviceError> {
        let device = device_format(self.device).map_err(os)?;
        let mix = mix_format(self.device).map_err(os)?;
        Ok((pair_of(&device), Saved { device, mix }))
    }

    fn accepts(&self, pair: Pair) -> Result<bool, DeviceError> {
        let format = wave(pair.rate, self.channels, self.mask, pair.sample);
        // SAFETY: `format` is a whole WAVEFORMATEXTENSIBLE that lives past the call, and
        // exclusive mode takes no pointer for a closest match.
        let answer = unsafe {
            self.client.IsFormatSupported(
                AUDCLNT_SHAREMODE_EXCLUSIVE,
                ptr::from_ref(&format).cast(),
                None,
            )
        };
        let cannot = "Windows cannot say which formats this output takes";
        match answer {
            S_OK => Ok(true),
            AUDCLNT_E_UNSUPPORTED_FORMAT => Ok(false),
            AUDCLNT_E_DEVICE_IN_USE => Err(DeviceError::Unsupported(format!(
                "Another app has this output to itself, so {cannot}. Close that app."
            ))),
            AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED => Err(DeviceError::Unsupported(format!(
                "Exclusive control is off for this output, so {cannot}. Turn it on in the device's Sound settings (Advanced)."
            ))),
            other => Err(DeviceError::Unsupported(format!(
                "{cannot}: {}",
                Error::from_hresult(other).message()
            ))),
        }
    }

    fn write(&self, old: &Saved, pair: Pair) -> Result<(), DeviceError> {
        let (channels, mask) = layout(&old.mix);
        self.set_formats(
            wave(pair.rate, self.channels, self.mask, pair.sample),
            wave(pair.rate, channels, mask, FLOAT32),
        )
    }

    fn restore(&self, old: &Saved) -> Result<(), DeviceError> {
        self.set_formats(old.device, old.mix)
    }

    fn shared(&self) -> Option<Vec<Pair>> {
        engine::formats(self.device, self.channels).unwrap_or_else(|error| {
            tracing::debug!("the audio engine of an output names no formats: {error}");
            None
        })
    }

    fn refused(&self) -> bool {
        refusals().contains(self.uid)
    }

    fn refuse(&self) {
        refusals().insert(self.uid.to_string());
    }
}

/// The rates for the device list, or why there are none.
pub(super) fn rates(device: &IMMDevice, uid: &str) -> (Vec<f64>, Option<String>) {
    match DeviceEndpoint::open(device, uid).and_then(|endpoint| endpoint.offered()) {
        Ok(offered) => (shared_format::rates(&offered), None),
        Err(error) => (Vec::new(), Some(error.to_string())),
    }
}

pub(super) fn read(device: &IMMDevice, uid: &str) -> Result<OutputFormat, DeviceError> {
    let current = pair_of(&device_format(device).map_err(os)?);
    let channels = u32::from(mix_format(device).map_err(os)?.Format.nChannels);
    let mut format = OutputFormat::unreported(channels);
    format.bit_depth = Some(u32::from(current.sample.bits));
    match DeviceEndpoint::open(device, uid).and_then(|endpoint| endpoint.offered()) {
        Ok(offered) => {
            format.available_bit_depths = shared_format::depths(&offered);
            format.bit_depth_writable = true;
        }
        Err(error) => format.read_only_reason = Some(error.to_string()),
    }
    Ok(format)
}

pub(super) fn set(device: &IMMDevice, uid: &str, want: Want) -> Result<(), DeviceError> {
    let endpoint = DeviceEndpoint::open(device, uid)?;
    shared_format::change(&endpoint, &endpoint.offered()?, want)
}

#[cfg(test)]
mod tests;
