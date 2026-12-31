//! The few ALSA control and raw MIDI calls Neutrafi needs, from the kernel
//! headers `sound/asound.h`, without libasound.
//!
//! What reaches the USB device: opening a control node and listing its
//! controls send nothing. Asking for the facts of a standard volume control
//! sends a range request if the driver could not read the range when the
//! device was plugged in. The first read of a control sends a request; the
//! driver caches the answer. A write sends one. MIDI sends what is written.

use std::fmt;
use std::io;
use std::time::Duration;

/// One control of a card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ElemId {
    pub(crate) numid: u32,
    pub(crate) name: String,
    pub(crate) index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ElemInfo {
    pub(crate) count: usize,
    pub(crate) writable: bool,
    /// The range of an integer control.
    pub(crate) min: i64,
    pub(crate) max: i64,
}

/// The mixer controls of one open card.
pub(crate) trait Card: Send {
    fn controls(&mut self) -> io::Result<Vec<ElemId>>;
    fn info(&mut self, id: &ElemId) -> io::Result<ElemInfo>;
    /// The `count` numbers of an integer control.
    fn read(&mut self, id: &ElemId, count: usize) -> io::Result<Vec<i64>>;
    /// The chosen item of an enumerated control.
    fn read_item(&mut self, id: &ElemId) -> io::Result<u32>;
    fn write(&mut self, id: &ElemId, values: &[i64]) -> io::Result<()>;
    /// The control's TLV, `None` when it has none.
    fn tlv(&mut self, id: &ElemId) -> io::Result<Option<Vec<u32>>>;
    /// The names of the items of an enumerated control.
    fn items(&mut self, _id: &ElemId) -> io::Result<Vec<String>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Waits up to `limit` for any control of the card to change. The first
    /// call starts listening, so a change from then on is not missed.
    fn changed(&mut self, _limit: Duration) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Opens sound device nodes. Tests replace it.
pub(crate) trait Sound: fmt::Debug + Send + Sync {
    fn card(&self, card: u32) -> io::Result<Box<dyn Card>>;
    /// Sends `messages` to the MIDI port `port` of the card and closes it.
    fn midi(&self, card: u32, port: u32, messages: &[Vec<u8>]) -> io::Result<()>;
    /// Sends `question` to that port and gives `heard` what comes back, until
    /// it returns true or `limit` is over.
    fn ask(
        &self,
        card: u32,
        port: u32,
        question: &[u8],
        limit: Duration,
        heard: &mut dyn FnMut(&[u8]) -> bool,
    ) -> io::Result<()>;
}

/// The real `/dev/snd`.
#[derive(Debug)]
pub(crate) struct SystemSound;

#[cfg(not(target_os = "linux"))]
impl Sound for SystemSound {
    fn card(&self, _card: u32) -> io::Result<Box<dyn Card>> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }

    fn midi(&self, _card: u32, _port: u32, _messages: &[Vec<u8>]) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }

    fn ask(
        &self,
        _card: u32,
        _port: u32,
        _question: &[u8],
        _limit: Duration,
        _heard: &mut dyn FnMut(&[u8]) -> bool,
    ) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

#[cfg(target_os = "linux")]
mod real {
    use super::{Card, ElemId, ElemInfo, Sound, SystemSound};
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::mem::size_of;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    /// `SNDRV_CTL_ELEM_IFACE_MIXER`.
    const MIXER: i32 = 2;
    const ACCESS_WRITE: u32 = 2;
    const LONGS: usize = 128 / size_of::<libc::c_long>();

    /// `struct snd_ctl_elem_id`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CtlId {
        numid: u32,
        iface: i32,
        device: u32,
        subdevice: u32,
        name: [u8; 44],
        index: u32,
    }

    /// `struct snd_ctl_elem_list`.
    #[repr(C)]
    struct CtlList {
        offset: u32,
        space: u32,
        used: u32,
        count: u32,
        pids: *mut CtlId,
        reserved: [u8; 50],
    }

    /// `struct snd_ctl_elem_info`.
    #[repr(C)]
    struct CtlInfo {
        id: CtlId,
        kind: i32,
        access: u32,
        count: u32,
        owner: i32,
        /// The union; an integer's min, max and step come first.
        value: [libc::c_long; LONGS],
        reserved: [u8; 64],
    }

    /// The union of `struct snd_ctl_elem_value`, which holds `long long`.
    #[repr(C, align(8))]
    struct Values([libc::c_long; 128]);

    /// `struct snd_ctl_elem_value`.
    #[repr(C)]
    struct CtlValue {
        id: CtlId,
        indirect: u32,
        value: Values,
        reserved: [u8; 128],
    }

    /// The kernel's `_IOC`.
    const fn ioc(direction: u32, kind: u8, number: u32, size: usize) -> u32 {
        (direction << 30) | ((size as u32) << 16) | ((kind as u32) << 8) | number
    }

    const ELEM_LIST: u32 = ioc(3, b'U', 0x10, size_of::<CtlList>());
    const ELEM_INFO: u32 = ioc(3, b'U', 0x11, size_of::<CtlInfo>());
    const ELEM_READ: u32 = ioc(3, b'U', 0x12, size_of::<CtlValue>());
    const ELEM_WRITE: u32 = ioc(3, b'U', 0x13, size_of::<CtlValue>());
    /// Its size is that of the two numbers before the data.
    const TLV_READ: u32 = ioc(3, b'U', 0x1a, 8);
    const SUBSCRIBE_EVENTS: u32 = ioc(3, b'U', 0x16, size_of::<i32>());
    /// `struct snd_ctl_event`.
    const EVENT_BYTES: usize = 72;
    const PREFER_SUBDEVICE: u32 = ioc(1, b'U', 0x42, size_of::<i32>());
    const RAWMIDI_DRAIN: u32 = ioc(1, b'W', 0x31, size_of::<i32>());

    /// # Safety
    /// `argument` must be what the kernel expects for `request`.
    unsafe fn ioctl<T>(file: &File, request: u32, argument: *mut T) -> io::Result<()> {
        // SAFETY: the descriptor is open; the caller vouches for the argument.
        let code = unsafe { libc::ioctl(file.as_raw_fd(), request as libc::Ioctl, argument) };
        if code < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn ctl_id(id: &ElemId) -> CtlId {
        let mut name = [0; 44];
        let length = id.name.len().min(43);
        name[..length].copy_from_slice(&id.name.as_bytes()[..length]);
        CtlId {
            numid: id.numid,
            iface: MIXER,
            device: 0,
            subdevice: 0,
            name,
            index: id.index,
        }
    }

    fn control_node(card: u32) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!("/dev/snd/controlC{card}"))
    }

    struct Node {
        file: File,
        subscribed: bool,
    }

    impl Node {
        fn value(&mut self, id: &ElemId) -> io::Result<Box<CtlValue>> {
            // SAFETY: every field is a number or an array of numbers.
            let mut value: Box<CtlValue> = Box::new(unsafe { std::mem::zeroed() });
            value.id = ctl_id(id);
            // SAFETY: `ELEM_READ` fills one `snd_ctl_elem_value`.
            unsafe { ioctl(&self.file, ELEM_READ, &mut *value)? };
            Ok(value)
        }
    }

    impl Card for Node {
        fn controls(&mut self) -> io::Result<Vec<ElemId>> {
            let mut list = CtlList {
                offset: 0,
                space: 0,
                used: 0,
                count: 0,
                pids: std::ptr::null_mut(),
                reserved: [0; 50],
            };
            // SAFETY: with no space the kernel only counts.
            unsafe { ioctl(&self.file, ELEM_LIST, &mut list)? };
            let empty = ctl_id(&ElemId::default());
            let mut ids = vec![empty; list.count as usize];
            list.space = list.count;
            list.pids = ids.as_mut_ptr();
            // SAFETY: `pids` has room for `space` entries and outlives the call.
            unsafe { ioctl(&self.file, ELEM_LIST, &mut list)? };
            ids.truncate(list.used as usize);
            Ok(ids
                .iter()
                .filter(|id| id.iface == MIXER)
                .map(|id| {
                    let end = id.name.iter().position(|byte| *byte == 0).unwrap_or(44);
                    ElemId {
                        numid: id.numid,
                        name: String::from_utf8_lossy(&id.name[..end]).into_owned(),
                        index: id.index,
                    }
                })
                .collect())
        }

        fn info(&mut self, id: &ElemId) -> io::Result<ElemInfo> {
            // SAFETY: every field is a number or an array of numbers.
            let mut info: CtlInfo = unsafe { std::mem::zeroed() };
            info.id = ctl_id(id);
            // SAFETY: `ELEM_INFO` fills one `snd_ctl_elem_info`.
            unsafe { ioctl(&self.file, ELEM_INFO, &mut info)? };
            Ok(ElemInfo {
                count: (info.count as usize).min(128),
                writable: info.access & ACCESS_WRITE != 0,
                // `c_long` is 32 bits on some targets.
                #[allow(clippy::useless_conversion)]
                min: i64::from(info.value[0]),
                #[allow(clippy::useless_conversion)]
                max: i64::from(info.value[1]),
            })
        }

        fn read(&mut self, id: &ElemId, count: usize) -> io::Result<Vec<i64>> {
            let value = self.value(id)?;
            #[allow(clippy::useless_conversion)]
            let numbers = value.value.0.iter().take(count).map(|n| i64::from(*n));
            Ok(numbers.collect())
        }

        fn read_item(&mut self, id: &ElemId) -> io::Result<u32> {
            // The items are 32-bit numbers at the start of the union.
            let value = self.value(id)?;
            // SAFETY: the union is at least one `u32` long and aligned for it.
            Ok(unsafe { *value.value.0.as_ptr().cast::<u32>() })
        }

        fn write(&mut self, id: &ElemId, values: &[i64]) -> io::Result<()> {
            // SAFETY: every field is a number or an array of numbers.
            let mut value: Box<CtlValue> = Box::new(unsafe { std::mem::zeroed() });
            value.id = ctl_id(id);
            // An enumerated item is read from the low half of the first
            // number: these processors are little-endian.
            for (slot, number) in value.value.0.iter_mut().zip(values) {
                *slot = *number as libc::c_long;
            }
            // SAFETY: `ELEM_WRITE` reads one `snd_ctl_elem_value`.
            unsafe { ioctl(&self.file, ELEM_WRITE, &mut *value) }
        }

        fn tlv(&mut self, id: &ElemId) -> io::Result<Option<Vec<u32>>> {
            // numid, the room for data in bytes, then the data.
            let mut buffer = [0_u32; 66];
            buffer[0] = id.numid;
            buffer[1] = 64 * 4;
            // SAFETY: the kernel writes at most `buffer[1]` bytes after the
            // two numbers, which the buffer has room for.
            match unsafe { ioctl(&self.file, TLV_READ, buffer.as_mut_ptr()) } {
                Ok(()) => {
                    let words = 2 + (buffer[3] as usize).div_ceil(4);
                    Ok(Some(buffer[2..2 + words.min(64)].to_vec()))
                }
                Err(error) if error.raw_os_error() == Some(libc::ENXIO) => Ok(None),
                Err(error) => Err(error),
            }
        }

        fn items(&mut self, id: &ElemId) -> io::Result<Vec<String>> {
            let mut names = Vec::new();
            loop {
                // SAFETY: every field is a number or an array of numbers.
                let mut info: CtlInfo = unsafe { std::mem::zeroed() };
                info.id = ctl_id(id);
                // The union of an enumerated control: the number of items, the
                // one asked for, its name, all 32-bit aligned.
                let union = info.value.as_mut_ptr().cast::<u8>();
                // SAFETY: the union is 128 bytes, and aligned for a `u32`.
                unsafe { union.cast::<u32>().add(1).write(names.len() as u32) };
                // SAFETY: `ELEM_INFO` fills one `snd_ctl_elem_info`.
                unsafe { ioctl(&self.file, ELEM_INFO, &mut info)? };
                let union = info.value.as_ptr().cast::<u8>();
                // SAFETY: the count is the first `u32` of the union.
                let count = unsafe { union.cast::<u32>().read() };
                // SAFETY: the name is the 64 bytes after the two numbers.
                let name = unsafe { std::slice::from_raw_parts(union.add(8), 64) };
                let end = name.iter().position(|byte| *byte == 0).unwrap_or(64);
                names.push(String::from_utf8_lossy(&name[..end]).into_owned());
                if names.len() >= count as usize {
                    return Ok(names);
                }
            }
        }

        fn changed(&mut self, limit: Duration) -> io::Result<bool> {
            if !self.subscribed {
                let mut on = 1_i32;
                // SAFETY: the call reads one `int`.
                unsafe { ioctl(&self.file, SUBSCRIBE_EVENTS, &mut on)? };
                self.subscribed = true;
            }
            let mut wait = libc::pollfd {
                fd: self.file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            let mut millis = limit.as_millis() as i32;
            let mut changed = false;
            loop {
                // SAFETY: one record, which outlives the call, and the count
                // says so.
                if unsafe { libc::poll(&mut wait, 1, millis) } < 0 {
                    let error = io::Error::last_os_error();
                    if error.kind() == io::ErrorKind::Interrupted {
                        return Ok(changed);
                    }
                    return Err(error);
                }
                if wait.revents == 0 {
                    return Ok(changed);
                }
                // An unplugged card answers the read with an error.
                let mut events = [0_u8; EVENT_BYTES * 16];
                if self.file.read(&mut events)? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                changed = true;
                // Take what else is queued, without waiting.
                millis = 0;
            }
        }
    }

    /// The raw MIDI device of the card with the subdevice `port`, for writing
    /// and, when `read`, for reading.
    fn midi_node(card: u32, port: u32, read: bool) -> io::Result<File> {
        // The preference holds for this thread while the node is open.
        let control = control_node(card)?;
        let mut port = port as i32;
        // SAFETY: the call reads one `int`.
        unsafe { ioctl(&control, PREFER_SUBDEVICE, &mut port)? };
        // Non-blocking: a port that another program holds answers EBUSY.
        // shortcut: the first MIDI device of the card, which is the only
        // one of every device in the table.
        OpenOptions::new()
            .read(read)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(format!("/dev/snd/midiC{card}D0"))
    }

    impl Sound for SystemSound {
        fn card(&self, card: u32) -> io::Result<Box<dyn Card>> {
            Ok(Box::new(Node {
                file: control_node(card)?,
                subscribed: false,
            }))
        }

        fn midi(&self, card: u32, port: u32, messages: &[Vec<u8>]) -> io::Result<()> {
            let mut device = midi_node(card, port, false)?;
            for message in messages {
                device.write_all(message)?;
            }
            // `SNDRV_RAWMIDI_STREAM_OUTPUT`.
            let mut output = 0_i32;
            // SAFETY: the call reads one `int`.
            unsafe { ioctl(&device, RAWMIDI_DRAIN, &mut output) }
        }

        fn ask(
            &self,
            card: u32,
            port: u32,
            question: &[u8],
            limit: Duration,
            heard: &mut dyn FnMut(&[u8]) -> bool,
        ) -> io::Result<()> {
            let mut device = midi_node(card, port, true)?;
            device.write_all(question)?;
            let deadline = Instant::now() + limit;
            let mut bytes = [0_u8; 512];
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Ok(());
                }
                let mut wait = libc::pollfd {
                    fd: device.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // Rounded up, so that the last millisecond does not spin.
                let millis = left.as_millis() as i32 + 1;
                // SAFETY: one record, which outlives the call, and the count
                // says so.
                if unsafe { libc::poll(&mut wait, 1, millis) } < 0 {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(error);
                    }
                    continue;
                }
                if wait.revents == 0 {
                    continue;
                }
                match device.read(&mut bytes) {
                    // The device is gone.
                    Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                    Ok(length) if heard(&bytes[..length]) => return Ok(()),
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Err(error) => return Err(error),
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The numbers in `sound/asound.h` on a 64-bit kernel.
        #[test]
        #[cfg(target_pointer_width = "64")]
        fn the_requests_and_layouts_are_the_kernels() {
            assert_eq!(size_of::<CtlId>(), 64);
            assert_eq!(std::mem::offset_of!(CtlValue, value), 72);
            assert_eq!(std::mem::offset_of!(CtlInfo, value), 80);
            assert_eq!(
                [ELEM_LIST, ELEM_INFO, ELEM_READ, ELEM_WRITE, TLV_READ],
                [
                    0xc050_5510,
                    0xc110_5511,
                    0xc4c8_5512,
                    0xc4c8_5513,
                    0xc008_551a
                ]
            );
            assert_eq!(SUBSCRIBE_EVENTS, 0xc004_5516);
            assert_eq!(
                [PREFER_SUBDEVICE, RAWMIDI_DRAIN],
                [0x4004_5542, 0x4004_5731]
            );
        }
    }
}
