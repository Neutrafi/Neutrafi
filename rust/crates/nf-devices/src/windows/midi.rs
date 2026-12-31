//! WinMM transport for MIDI-controlled hardware volume. The table and the
//! messages are in `crate::midi_volume`, the decisions in
//! `crate::windows_volume`. A port is opened for one change or one question
//! and closed again, so a DAW is kept from it as briefly as possible.
//!
//! Nothing is sent unless the output's own USB device is in the table.

use super::{property, wide};
use crate::midi_volume::levels::{self, ask_again, line_out, reported, store};
use crate::midi_volume::{self as mv, MidiDevice, Protocol, SysexAssembler, ANSWER_LIMIT};
use crate::mixer::ucx2;
use crate::types::{DeviceError, DeviceVolume};
use crate::windows_volume::{pick_ports, table_device, usb_ids, Midi, Port};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{mpsc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{w, GUID, PCWSTR, PSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW,
    CM_Get_Device_Interface_PropertyW, CM_Locate_DevNodeW, CM_GETIDLIST_FILTER_ENUMERATOR,
    CM_GETIDLIST_FILTER_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_ContainerId;
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_ContainerId, DEVPKEY_Device_InstanceId, DEVPKEY_Device_LastArrivalDate,
    DEVPROPTYPE,
};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Media::Audio::{
    midiInAddBuffer, midiInClose, midiInGetDevCapsW, midiInGetNumDevs, midiInMessage, midiInOpen,
    midiInPrepareHeader, midiInReset, midiInStart, midiInUnprepareHeader, midiOutClose,
    midiOutGetDevCapsW, midiOutGetNumDevs, midiOutLongMsg, midiOutMessage, midiOutOpen,
    midiOutPrepareHeader, midiOutReset, midiOutShortMsg, midiOutUnprepareHeader, IMMDevice,
    CALLBACK_FUNCTION, CALLBACK_NULL, HMIDIIN, HMIDIOUT, MIDIERR_STILLPLAYING, MIDIHDR,
    MIDIINCAPSW, MIDIOUTCAPSW,
};
use windows::Win32::Media::Multimedia::{DRV_QUERYDEVICEINTERFACE, DRV_QUERYDEVICEINTERFACESIZE};
use windows::Win32::Media::{MMSYSERR_ALLOCATED, MMSYSERR_NOERROR, MM_MIM_LONGDATA};
use windows::Win32::System::Com::StructuredStorage::PropVariantToGUID;

/// How long a driver has to take one message.
const SEND_LIMIT: Duration = Duration::from_millis(500);
const BUFFER: usize = 4096;

/// One exchange with MIDI ports at a time: the old Windows MIDI stack refuses
/// a second opener, also from the same program.
static PORTS: Mutex<()> = Mutex::new(());

/// When each device was last asked, by audio UID, and what went wrong.
static ASKED: LazyLock<Mutex<Asked>> = LazyLock::new(Default::default);

type Asked = HashMap<String, (Instant, Option<String>)>;

struct Route {
    model: &'static MidiDevice,
    output: u32,
    input: Option<u32>,
}

/// What the MIDI control of an output says. `fresh` is a read of this one
/// output, which may ask the device again; a listing passes `false`.
pub(super) fn volume(device: &IMMDevice, uid: &str, fresh: bool) -> Midi {
    match route(device) {
        None => Midi::Absent,
        Some(Err(reason)) => Midi::Blocked(reason),
        Some(Ok(route)) => match unusable(uid, &route, fresh) {
            Some(reason) => Midi::Blocked(reason),
            None => Midi::Level(reported(uid)),
        },
    }
}

/// Writes a level to a table device. `Ok(None)` when the output has no MIDI
/// control that can be used, so Windows' volume is the one to set.
pub(super) fn set_volume(
    device: &IMMDevice,
    uid: &str,
    level: f32,
) -> Result<Option<DeviceVolume>, DeviceError> {
    let Some(Ok(route)) = route(device) else {
        return Ok(None);
    };
    if unusable(uid, &route, false).is_some() {
        return Ok(None);
    }
    let messages = mv::messages(route.model.protocol, level)
        .ok_or_else(|| DeviceError::Invalid("volume level must be a finite number".to_string()))?;
    let _one = ports_lock();
    send(route.output, &messages).map_err(|code| DeviceError::Io(refused(route.model, code)))?;
    store(uid, level.clamp(0.0, 1.0));
    Ok(Some(reported(uid)))
}

/// Asks the device for its level when it is time, and says why this route
/// cannot be used. Only a UCX II blocks: outside class-compliant mode it takes
/// the register writes of no one, so it has to report its level first. An
/// ADI-2 that does not answer is set as before, with its level unknown.
fn unusable(uid: &str, route: &Route, fresh: bool) -> Option<String> {
    let question = mv::question(route.model.protocol)?;
    let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    let last = asked
        .get(uid)
        .map(|(at, problem)| (at.elapsed(), problem.is_none()));
    if ask_again(last, fresh) {
        let silent = || {
            format!(
                "{} did not answer over MIDI; {}.",
                route.model.name, route.model.hint
            )
        };
        let problem = match route.input {
            None => Some(silent()),
            Some(input) => match dump(route, &question, input) {
                Ok(Some(level)) => {
                    store(uid, level);
                    None
                }
                Ok(None) => {
                    levels::forget(uid);
                    Some(silent())
                }
                Err(code) => Some(refused(route.model, code)),
            },
        };
        asked.insert(uid.to_string(), (Instant::now(), problem));
    }
    asked
        .get(uid)
        .and_then(|(_, problem)| problem.clone())
        .filter(|_| route.model.protocol == Protocol::RmeUcxII)
}

fn refused(model: &MidiDevice, code: u32) -> String {
    if code == MMSYSERR_ALLOCATED {
        format!(
            "Another program holds the MIDI port of {}. Close it, for example a DAW, then try again.",
            model.name
        )
    } else {
        format!(
            "Windows cannot use the MIDI port of {} (MIDI error {code}); {}.",
            model.name, model.hint
        )
    }
}

/// Matches the output to its table entry and MIDI ports. No MIDI traffic.
/// `None` when the output is not a device of the table.
fn route(device: &IMMDevice) -> Option<Result<Route, String>> {
    let usb = table_devices();
    if usb.is_empty() {
        return None;
    }
    let container = endpoint_container(device)?;
    let model = match table_device(container, &usb)? {
        Ok(model) if model.protocol == Protocol::SteinbergUr824 => {
            return Some(Err(mv::LINUX_ONLY.to_string()))
        }
        Ok(model) => model,
        Err(reason) => return Some(Err(reason)),
    };
    Some(
        pick_ports(model, container, &ports())
            .map(|(output, input)| Route {
                model,
                output,
                input,
            })
            .ok_or_else(|| {
                format!(
                    "Windows shows no MIDI port of {} for this output; {}.",
                    model.name, model.hint
                )
            }),
    )
}

pub(super) fn endpoint_container(device: &IMMDevice) -> Option<u128> {
    property(device, &PKEY_Device_ContainerId, |value| {
        // SAFETY: `value` is a live PROPVARIANT that is only read; the GUID is returned by value.
        unsafe { PropVariantToGUID(value) }
    })
    .ok()
    .map(|guid| guid.to_u128())
}

/// The devices of the table that are plugged in, each with its container.
fn table_devices() -> Vec<(u128, &'static MidiDevice)> {
    usb_devices()
        .filter_map(|(vendor, product, id)| {
            let model = mv::lookup(vendor, product)?;
            Some((container_of(&id)?, model))
        })
        .collect()
}

/// The USB devices that are plugged in: vendor, product and instance ID.
pub(super) fn usb_devices() -> impl Iterator<Item = (u16, u16, String)> {
    usb_instance_ids().into_iter().filter_map(|id| {
        let (vendor, product) = usb_ids(&id)?;
        Some((vendor, product, id))
    })
}

fn usb_instance_ids() -> Vec<String> {
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut length = 0;
    // SAFETY: `length` is a local the call writes; the filter is a static string.
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut length, w!("USB"), flags) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut list = vec![0_u16; length as usize];
    // SAFETY: the call writes at most `list.len()` characters. A device plugged in since the
    // size was read makes it fail, and the next read sees it.
    if unsafe { CM_Get_Device_ID_ListW(w!("USB"), &mut list, flags) } != CR_SUCCESS {
        return Vec::new();
    }
    list.split(|&unit| unit == 0)
        .filter(|id| !id.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

fn node_of(instance_id: &str) -> Option<u32> {
    let id = wide(instance_id).ok()?;
    let mut node = 0;
    // SAFETY: `id` is NUL-terminated and alive for the call, `node` is a local.
    let found =
        unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) };
    (found == CR_SUCCESS).then_some(node)
}

/// When the device was last plugged in, which differs after a replug.
pub(super) fn arrived(instance_id: &str) -> Option<u64> {
    let node = node_of(instance_id)?;
    let mut time = FILETIME::default();
    let mut kind = DEVPROPTYPE::default();
    let mut size = size_of::<FILETIME>() as u32;
    // SAFETY: the property is a FILETIME, and the buffer is one, of the size given.
    let read = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_LastArrivalDate,
            &mut kind,
            Some(std::ptr::from_mut(&mut time).cast()),
            &mut size,
            0,
        )
    };
    (read == CR_SUCCESS)
        .then(|| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime))
}

/// The container of the device node with this instance ID.
pub(super) fn container_of(instance_id: &str) -> Option<u128> {
    let node = node_of(instance_id)?;
    let mut container = GUID::zeroed();
    let mut kind = DEVPROPTYPE::default();
    let mut size = size_of::<GUID>() as u32;
    // SAFETY: the property is a GUID, and the buffer is one, of the size given.
    let read = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_ContainerId,
            &mut kind,
            Some(std::ptr::from_mut(&mut container).cast()),
            &mut size,
            0,
        )
    };
    (read == CR_SUCCESS).then(|| container.to_u128())
}

/// Every WinMM MIDI port. One whose container Windows does not tell has 0,
/// which matches no output.
pub(super) fn ports() -> Vec<Port> {
    // SAFETY: the calls read counts and capabilities into locals of the size given.
    let outputs = (0..unsafe { midiOutGetNumDevs() }).filter_map(|id| {
        let mut caps = MIDIOUTCAPSW::default();
        let size = size_of::<MIDIOUTCAPSW>() as u32;
        // SAFETY: as above.
        let read = unsafe { midiOutGetDevCapsW(id as usize, &mut caps, size) };
        let name = caps.szPname;
        let path = interface(|message, first, second| {
            // SAFETY: both query messages take a device ID in place of an open handle and
            // write only what `first` points to, within the size in `second`.
            unsafe {
                midiOutMessage(
                    Some(HMIDIOUT(id as usize as *mut c_void)),
                    message,
                    Some(first),
                    Some(second),
                )
            }
        });
        (read == MMSYSERR_NOERROR).then(|| port(id, &name, path, false))
    });
    // SAFETY: as above.
    let inputs = (0..unsafe { midiInGetNumDevs() }).filter_map(|id| {
        let mut caps = MIDIINCAPSW::default();
        let size = size_of::<MIDIINCAPSW>() as u32;
        // SAFETY: as above.
        let read = unsafe { midiInGetDevCapsW(id as usize, &mut caps, size) };
        let name = caps.szPname;
        let path = interface(|message, first, second| {
            // SAFETY: as for the output ports.
            unsafe {
                midiInMessage(
                    Some(HMIDIIN(id as usize as *mut c_void)),
                    message,
                    Some(first),
                    Some(second),
                )
            }
        });
        (read == MMSYSERR_NOERROR).then(|| port(id, &name, path, true))
    });
    outputs.chain(inputs).collect()
}

/// The device interface path of a port, asked for with the two documented
/// messages that `send` passes to the driver.
fn interface(send: impl Fn(u32, usize, usize) -> u32) -> Option<String> {
    let mut size = 0_u32;
    let asked = send(
        DRV_QUERYDEVICEINTERFACESIZE,
        std::ptr::from_mut(&mut size) as usize,
        0,
    );
    if asked != MMSYSERR_NOERROR || size < 2 {
        return None;
    }
    let mut path = vec![0_u16; size.div_ceil(2) as usize];
    let asked = send(
        DRV_QUERYDEVICEINTERFACE,
        path.as_mut_ptr() as usize,
        size as usize,
    );
    let end = path.iter().position(|&unit| unit == 0)?;
    (asked == MMSYSERR_NOERROR).then(|| String::from_utf16_lossy(&path[..end]))
}

fn port(id: u32, name: &[u16], path: Option<String>, is_input: bool) -> Port {
    let end = name
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(name.len());
    Port {
        container: path
            .and_then(|path| interface_container(&path))
            .unwrap_or(0),
        id,
        name: String::from_utf16_lossy(&name[..end]),
        is_input,
    }
}

fn interface_container(path: &str) -> Option<u128> {
    let path = wide(path).ok()?;
    let mut instance = [0_u16; 512];
    let mut kind = DEVPROPTYPE::default();
    let mut size = size_of_val(&instance) as u32;
    // SAFETY: `path` is NUL-terminated, and the call writes at most `size` bytes into
    // `instance`, which has that many.
    let read = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(instance.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    };
    let last = instance.iter().position(|&unit| unit == 0)?;
    if read != CR_SUCCESS {
        return None;
    }
    container_of(&String::from_utf16_lossy(&instance[..last]))
}

fn ports_lock() -> MutexGuard<'static, ()> {
    PORTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn check(code: u32) -> Result<(), u32> {
    if code == MMSYSERR_NOERROR {
        Ok(())
    } else {
        Err(code)
    }
}

/// Opens the output port, sends and closes it. The caller holds [`PORTS`].
fn send(port: u32, messages: &[impl AsRef<[u8]>]) -> Result<(), u32> {
    let mut output = HMIDIOUT::default();
    // SAFETY: `output` is a local; no callback is asked for.
    check(unsafe { midiOutOpen(&mut output, port, None, None, CALLBACK_NULL) })?;
    let sent = messages
        .iter()
        .try_for_each(|message| send_one(output, message.as_ref()));
    // SAFETY: `output` is open and no buffer of ours is with the driver any more.
    unsafe { midiOutClose(output) };
    sent
}

fn send_one(output: HMIDIOUT, message: &[u8]) -> Result<(), u32> {
    if message.first() != Some(&0xF0) {
        let mut packed = [0_u8; 4];
        packed
            .iter_mut()
            .zip(message)
            .for_each(|(to, &from)| *to = from);
        // SAFETY: `output` is open; the message is passed by value.
        return check(unsafe { midiOutShortMsg(output, u32::from_le_bytes(packed)) });
    }
    let mut bytes = message.to_vec();
    let mut header = MIDIHDR {
        lpData: PSTR(bytes.as_mut_ptr()),
        dwBufferLength: bytes.len() as u32,
        ..MIDIHDR::default()
    };
    let size = size_of::<MIDIHDR>() as u32;
    // SAFETY: `header` points at `bytes`, and both live until the header is unprepared below.
    check(unsafe { midiOutPrepareHeader(output, &mut header, size) })?;
    // SAFETY: the header is prepared.
    let sent = check(unsafe { midiOutLongMsg(output, &header, size) });
    // The driver owns the buffer until it is done with it, and says so here.
    let deadline = Instant::now() + SEND_LIMIT;
    // SAFETY: the header is prepared and alive.
    while unsafe { midiOutUnprepareHeader(output, &mut header, size) } == MIDIERR_STILLPLAYING {
        if Instant::now() >= deadline {
            // SAFETY: a reset hands every buffer back, so it can be unprepared and dropped.
            unsafe {
                midiOutReset(output);
                midiOutUnprepareHeader(output, &mut header, size);
            }
            return Err(MIDIERR_STILLPLAYING);
        }
        thread::sleep(Duration::from_millis(1));
    }
    sent
}

/// Runs on a WinMM thread, where no multimedia function may be called: it only
/// says which buffer is filled, and how far.
extern "system" fn on_input(_: HMIDIIN, message: u32, instance: usize, header: usize, _: usize) {
    if message != MM_MIM_LONGDATA {
        return;
    }
    // SAFETY: `instance` is the sender that `dump` keeps alive until the port is closed, and for
    // this message `header` points at one of its prepared headers.
    let (sender, header) = unsafe {
        (
            &*(instance as *const mpsc::Sender<(usize, usize)>),
            std::ptr::read_unaligned(header as *const MIDIHDR),
        )
    };
    let _ = sender.send((header.dwUser, header.dwBytesRecorded as usize));
}

/// Sends `question` out and gives `heard` what comes in, until it returns true
/// or `limit` is over. The caller holds [`PORTS`].
fn exchange(
    input: u32,
    output: u32,
    question: &[u8],
    limit: Duration,
    heard: &mut dyn FnMut(&[u8]) -> bool,
) -> Result<(), u32> {
    let (sender, filled) = mpsc::channel::<(usize, usize)>();
    let mut port = HMIDIIN::default();
    // SAFETY: `on_input` has the MidiInProc signature, and `sender` outlives the port, which is
    // closed below on every path.
    check(unsafe {
        midiInOpen(
            &mut port,
            input,
            Some(on_input as *const () as usize),
            Some(std::ptr::from_ref(&sender) as usize),
            CALLBACK_FUNCTION,
        )
    })?;
    let mut data = vec![[0_u8; BUFFER]; 8];
    let mut headers: Vec<MIDIHDR> = data
        .iter_mut()
        .enumerate()
        .map(|(index, buffer)| MIDIHDR {
            lpData: PSTR(buffer.as_mut_ptr()),
            dwBufferLength: BUFFER as u32,
            dwUser: index,
            ..MIDIHDR::default()
        })
        .collect();
    let size = size_of::<MIDIHDR>() as u32;
    let mut answer = || {
        for header in &mut headers {
            // SAFETY: the header and its buffer stay where they are until unprepared below.
            check(unsafe { midiInPrepareHeader(port, header, size) })?;
            // SAFETY: the header is prepared.
            check(unsafe { midiInAddBuffer(port, header, size) })?;
        }
        // SAFETY: `port` is open.
        check(unsafe { midiInStart(port) })?;
        send(output, &[question])?;
        let deadline = Instant::now() + limit;
        while let Ok((index, length)) =
            filled.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if heard(&data[index][..length.min(BUFFER)]) {
                break;
            }
            // SAFETY: the driver handed this prepared buffer back, and it was read.
            check(unsafe { midiInAddBuffer(port, &mut headers[index], size) })?;
        }
        Ok(())
    };
    let answer = answer();
    // SAFETY: a reset hands every buffer back; after that each is unprepared, and after the
    // close no callback runs, so `headers`, `data` and `sender` can be dropped.
    unsafe {
        midiInReset(port);
        for header in &mut headers {
            midiInUnprepareHeader(port, header, size);
        }
        midiInClose(port);
    }
    answer
}

/// Sends `question` and returns the level of the main output in the answer, or
/// `None` when none comes. Nothing is changed on the device.
fn dump(route: &Route, question: &[u8], input: u32) -> Result<Option<f32>, u32> {
    let _one = ports_lock();
    let mut assembler = SysexAssembler::default();
    let mut level = None;
    let mut heard = |bytes: &[u8]| {
        level = line_out(route.model.protocol, &mut assembler, bytes);
        level.is_some()
    };
    exchange(input, route.output, question, ANSWER_LIMIT, &mut heard)?;
    Ok(level)
}

/// The register ports of the UCX II in one container, for its mixer.
pub(super) struct Link(Option<(&'static MidiDevice, u32, Option<u32>)>);

/// No MIDI traffic.
pub(super) fn link(container: u128) -> Link {
    let (vendor, product) = ucx2::ID;
    Link(mv::lookup(vendor, product).and_then(|model| {
        let (output, input) = pick_ports(model, container, &ports())?;
        Some((model, output, input))
    }))
}

impl ucx2::Link for Link {
    fn ask(&mut self, question: &[u8]) -> Result<Vec<u8>, String> {
        let Some((model, output, Some(input))) = self.0 else {
            return Err(ucx2::NO_PORT.to_string());
        };
        let _one = ports_lock();
        let mut answer = Vec::new();
        let mut heard = |bytes: &[u8]| {
            answer.extend_from_slice(bytes);
            false
        };
        exchange(input, output, question, ucx2::DUMP_LIMIT, &mut heard)
            .map_err(|code| refused(model, code))?;
        Ok(answer)
    }

    fn send(&mut self, messages: &[Vec<u8>]) -> Result<(), String> {
        let Some((model, output, _)) = self.0 else {
            return Err(ucx2::NO_PORT.to_string());
        };
        let _one = ports_lock();
        send(output, messages).map_err(|code| refused(model, code))
    }
}
