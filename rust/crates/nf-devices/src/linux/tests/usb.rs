//! USB volume on Linux against a made sysfs tree, a fake usbfs and a fake
//! clock. No device is opened.

use super::fake_pactl::{make_backend, sink, stereo, FakePactl, SINKS};
use super::usb::device::{Clock, HidHandle, Usb, UsbHandle, EBUSY};
use super::usb::UsbVolumes;
use super::LinuxBackend;
use crate::service::DeviceBackend;
use crate::types::{AudioDevice, DeviceVolume};
use crate::usb_volume::ControlRequest;
use serde_json::json;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The full descriptors of an Audient iD14 MkII.
const DESCRIPTORS: &[u8] = include_bytes!("fixtures/id14-mkii-descriptors.bin");

/// The sound server calls USB channels 1/2 "Headphones" and 3/4 "Line".
const SPEAKERS: &str = "alsa_output.usb-Audient_Audient_iD14-00.HiFi__Headphones__sink";
const PHONES: &str = "alsa_output.usb-Audient_Audient_iD14-00.HiFi__Line__sink";
const CARD: &str = "/devices/pci0/usb1/1-3.4/1-3.4:1.0/sound/card1";
const DEVICE: &str = "sys/devices/pci0/usb1/1-3.4";

#[derive(Debug, Default)]
struct Bus {
    opened: Vec<PathBuf>,
    claimed: Vec<u8>,
    closed: usize,
    requests: Vec<ControlRequest>,
    /// The monitor level the device holds, as its two bytes.
    held: [u8; 2],
    /// The headphones' channels 5 and 6.
    phones: [[u8; 2]; 2],
    /// The sources of the headphone outputs 4 and 5.
    sources: [u8; 2],
    /// Everything else of the mixer, by entity and wValue.
    units: std::collections::BTreeMap<(u8, u16), Vec<u8>>,
    /// Requests of this type for this entity fail.
    stalls: Option<(u8, u8)>,
    open_error: Option<i32>,
    /// Claims that answer EBUSY before one works.
    busy_claims: usize,
    /// Every transfer fails like this.
    fails: Option<io::ErrorKind>,
    /// How long the device takes to answer.
    takes: Duration,
    /// A Moondrop's volume register, and the answer it gives to a read.
    register: u8,
    reply: [u8; 3],
    /// The hidraw nodes opened, and the input reports waiting there.
    hid_opened: Vec<String>,
    hid_waiting: std::collections::VecDeque<Vec<u8>>,
    /// Reports sent without a report number.
    hid_sent: Vec<Vec<u8>>,
}

#[derive(Clone, Debug)]
struct FakeUsb(Arc<Mutex<Bus>>, FakeClock);

struct FakeHandle(Arc<Mutex<Bus>>, FakeClock);

impl Usb for FakeUsb {
    fn open(&self, node: &Path) -> io::Result<Box<dyn UsbHandle>> {
        let mut bus = self.0.lock().unwrap();
        bus.opened.push(node.to_path_buf());
        match bus.open_error {
            Some(code) => Err(io::Error::from_raw_os_error(code)),
            None => Ok(Box::new(FakeHandle(Arc::clone(&self.0), self.1.clone()))),
        }
    }

    fn open_hid(&self, name: &str) -> io::Result<Box<dyn HidHandle>> {
        let mut bus = self.0.lock().unwrap();
        bus.hid_opened.push(name.to_string());
        match bus.open_error {
            Some(code) => Err(io::Error::from_raw_os_error(code)),
            None => Ok(Box::new(dac::FakeHid(Arc::clone(&self.0)))),
        }
    }
}

impl UsbHandle for FakeHandle {
    fn claim(&mut self, interface: u8) -> io::Result<()> {
        let mut bus = self.0.lock().unwrap();
        bus.claimed.push(interface);
        if bus.busy_claims > 0 {
            bus.busy_claims -= 1;
            return Err(io::Error::from_raw_os_error(EBUSY));
        }
        Ok(())
    }

    fn control(
        &mut self,
        request: ControlRequest,
        data: &mut [u8],
        timeout: Duration,
    ) -> io::Result<usize> {
        let mut bus = self.0.lock().unwrap();
        bus.requests.push(request);
        self.1.advance(bus.takes.min(timeout));
        if bus.takes > timeout {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Some(kind) = bus.fails {
            return Err(kind.into());
        }
        // A maker's vendor request.
        if request.bm_request_type & 0x60 == 0x40 {
            if request.bm_request_type & 0x80 != 0 {
                data.fill(0);
                data[..3].copy_from_slice(&bus.reply);
                data[4] = bus.register;
            } else if data[2] == 0x04 {
                bus.register = data[3];
            }
            return Ok(data.len());
        }
        let entity = (request.w_index >> 8) as u8;
        if bus.stalls == Some((request.bm_request_type, entity)) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let channel = usize::from(request.w_value & 0xff);
        let selector = request.w_value >> 8;
        let held: &mut [u8] = match entity {
            0x0a | 0x0b | 0x0c | 0x36 | 0x3c
                if !matches!((entity, selector), (0x0a, 2) | (0x36, 0x12)) =>
            {
                let held = bus.units.entry((entity, request.w_value));
                held.or_insert_with(|| vec![0; data.len()])
            }
            // A channel above 5 hangs the real unit.
            0x33 => {
                assert!((4..=5).contains(&channel), "route channel {channel}");
                &mut bus.sources[channel - 4..=channel - 4]
            }
            0x0a => &mut bus.phones[channel - 5],
            0x36 => &mut bus.held,
            _ => panic!("entity {entity:#x}"),
        };
        if request.bm_request_type == 0xA1 {
            data.copy_from_slice(held);
        } else {
            held.copy_from_slice(data);
        }
        Ok(data.len())
    }
}

impl Drop for FakeHandle {
    fn drop(&mut self) {
        self.0.lock().unwrap().closed += 1;
    }
}

#[derive(Clone, Debug)]
struct FakeClock {
    start: Instant,
    passed: Arc<Mutex<(Duration, Vec<Duration>)>>,
}

impl FakeClock {
    fn advance(&self, by: Duration) {
        self.passed.lock().unwrap().0 += by;
    }

    fn sleeps(&self) -> Vec<Duration> {
        self.passed.lock().unwrap().1.clone()
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.start + self.passed.lock().unwrap().0
    }

    fn sleep(&self, duration: Duration) {
        let mut passed = self.passed.lock().unwrap();
        passed.0 += duration;
        passed.1.push(duration);
    }
}

struct Rig {
    root: PathBuf,
    usb: FakeUsb,
    clock: FakeClock,
    pactl: FakePactl,
    backend: LinuxBackend,
}

fn write(folder: &Path, name: &str, value: impl AsRef<[u8]>) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(name), value).unwrap();
}

fn interface(device: &Path, number: u8, class: &str, driver: bool) {
    let folder = device.join(format!("1-3.4:1.{number}"));
    write(&folder, "bInterfaceClass", format!("{class}\n"));
    write(&folder, "bAlternateSetting", " 0\n");
    if driver {
        std::fs::create_dir_all(folder.join("driver")).unwrap();
    }
}

impl Rig {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "nf-usb-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let device = root.join(DEVICE);
        for (name, value) in [
            ("idVendor", "2708\n"),
            ("idProduct", "0008\n"),
            ("busnum", "1\n"),
            ("devnum", "7\n"),
            ("bConfigurationValue", "1\n"),
        ] {
            write(&device, name, value);
        }
        write(&device, "descriptors", DESCRIPTORS);
        interface(&device, 0, "01", true);
        interface(&device, 1, "01", true);
        // A vendor interface that has a driver must be left alone.
        interface(&device, 2, "ff", true);
        interface(&device, 3, "03", true);
        interface(&device, 4, "fe", false);
        std::fs::create_dir_all(device.join("1-3.4:1.0/sound/card1")).unwrap();

        let clock = FakeClock {
            start: Instant::now(),
            passed: Arc::default(),
        };
        let usb = FakeUsb(Arc::default(), clock.clone());
        {
            let mut bus = usb.0.lock().unwrap();
            bus.held = 0xC000_u16.to_le_bytes();
            bus.phones = [(-20 * 256_i16).to_le_bytes(); 2];
            bus.sources = [31, 32];
        }
        let pactl = FakePactl::new();
        let volumes = UsbVolumes::new(
            root.join("sys"),
            root.join("dev"),
            Box::new(usb.clone()),
            Box::new(clock.clone()),
        );
        let backend = LinuxBackend {
            usb: Arc::new(volumes),
            ..make_backend(&pactl)
        };
        let rig = Self {
            root,
            usb,
            clock,
            pactl,
            backend,
        };
        rig.rates(48_000, 48_000);
        rig
    }

    fn device(&self) -> PathBuf {
        self.root.join(DEVICE)
    }

    /// Both sinks of the device, at these sample rates.
    fn rates(&self, speakers: u32, phones: u32) {
        let one = |index, name: &str, rate| {
            let mut sink = sink(
                index,
                name,
                "iD14",
                false,
                stereo(65536, 65536),
                json!({"device.bus": "usb", "sysfs.path": CARD}),
            );
            sink["sample_specification"] = json!(format!("float32le 2ch {rate}Hz"));
            sink
        };
        let sinks = json!([one(1, SPEAKERS, speakers), one(2, PHONES, phones)]);
        self.pactl.replace(SINKS, sinks.to_string());
    }

    fn volume(&self, uid: &str) -> DeviceVolume {
        self.backend.get_volume(uid).unwrap().unwrap()
    }

    fn reason(&self) -> Option<String> {
        self.pactl.replace("get-default-sink", SPEAKERS);
        self.backend.list_devices().unwrap()[0]
            .volume_reason
            .clone()
    }

    fn transfers(&self) -> usize {
        self.usb.0.lock().unwrap().requests.len()
    }

    fn opens(&self) -> usize {
        self.usb.0.lock().unwrap().opened.len()
    }

    /// Past the gap in which a read gets the last answer.
    fn later(&self) {
        self.clock.advance(Duration::from_millis(250));
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_read_claims_the_spare_interface_of_the_device_above_the_card() {
    let rig = Rig::new();
    let volume = rig.volume(SPEAKERS);
    assert_eq!(volume.path, "usb");
    assert!(volume.writable);
    assert!(volume.level > 0.0 && volume.level < 1.0, "{}", volume.level);
    assert!(rig.backend.volume_known(SPEAKERS, &volume));
    let bus = rig.usb.0.lock().unwrap();
    assert_eq!(bus.opened, [rig.root.join("dev/001/007")]);
    assert_eq!(bus.claimed, [4]);
    assert_eq!(bus.closed, 1, "the interface is free again");
    let request = bus.requests[0];
    assert_eq!(
        (
            request.bm_request_type,
            request.b_request,
            request.w_value,
            request.w_index
        ),
        (0xA1, 1, 0x1200, 0x3604)
    );
}

#[test]
fn a_write_goes_to_the_device_and_never_to_the_sink_volume() {
    let rig = Rig::new();
    let taken = rig.backend.set_volume(SPEAKERS, 0.25).unwrap();
    assert_eq!(taken.path, "usb");
    assert!((taken.level - 0.25).abs() < 0.01, "{}", taken.level);
    let bus = rig.usb.0.lock().unwrap();
    let sets: Vec<_> = bus
        .requests
        .iter()
        .filter(|request| request.bm_request_type == 0x21)
        .collect();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].w_index, 0x3604);
    assert_eq!((bus.opened.len(), bus.closed), (1, 1), "one claim for all");
    assert!(!rig
        .pactl
        .calls()
        .iter()
        .any(|call| call.starts_with("set-sink-volume")));
}

#[test]
fn a_write_tells_the_monitor_which_the_sound_server_would_not() {
    let rig = Rig::new();
    let (sender, events) = std::sync::mpsc::channel();
    rig.backend.own_changes.listen(sender);
    rig.volume(SPEAKERS);
    assert_eq!(events.try_iter().count(), 0, "a read changes nothing");
    rig.backend.set_volume(SPEAKERS, 0.25).unwrap();
    assert_eq!(
        events.try_iter().collect::<Vec<_>>(),
        [crate::types::DeviceEvent::Volume]
    );
}

#[test]
fn a_busy_interface_is_tried_again_and_then_reported() {
    let rig = Rig::new();
    rig.usb.0.lock().unwrap().busy_claims = 3;
    assert_eq!(rig.volume(SPEAKERS).path, "usb");
    assert_eq!(rig.clock.sleeps(), [Duration::from_millis(20); 3]);

    rig.later();
    rig.usb.0.lock().unwrap().busy_claims = usize::MAX;
    let claims = rig.usb.0.lock().unwrap().claimed.len();
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    assert_eq!(rig.usb.0.lock().unwrap().claimed.len(), claims + 4);
    assert!(rig.reason().unwrap().starts_with("Another app holds"));
    // The sound server's volume keeps working.
    rig.pactl
        .ok(&format!("set-sink-volume {SPEAKERS} 32768 32768"), "");
    let taken = rig.backend.set_volume(SPEAKERS, 0.5).unwrap();
    assert_eq!(taken.path, "hardware");
    assert_eq!(rig.transfers(), 1, "only the first read reached the device");
}

#[test]
fn a_refused_device_node_gives_the_reason_and_the_sound_server_volume() {
    for code in [1, 13] {
        let rig = Rig::new();
        rig.usb.0.lock().unwrap().open_error = Some(code);
        assert_eq!(rig.volume(SPEAKERS).path, "hardware");
        assert!(rig.reason().unwrap().contains("Install the udev rule"));
    }
}

#[test]
fn a_sound_server_volume_below_full_is_named_beside_the_own_level() {
    let rig = Rig::new();
    assert_eq!(rig.reason(), None);
    let low = sink(
        2,
        SPEAKERS,
        "iD14",
        false,
        stereo(26214, 26214),
        json!({"device.bus": "usb", "sysfs.path": CARD}),
    );
    rig.pactl.replace(SINKS, json!([low]).to_string());
    assert_eq!(rig.volume(SPEAKERS).path, "usb");
    assert!(rig.reason().unwrap().contains("down, to 40 %."));
}

#[test]
fn another_id_model_is_never_touched_and_says_why() {
    for product in ["0001", "0002", "0003", "0005", "0009", "000b", "0012"] {
        let rig = Rig::new();
        write(&rig.device(), "idProduct", product);
        assert_eq!(rig.volume(SPEAKERS).path, "hardware");
        rig.pactl
            .ok(&format!("set-sink-volume {SPEAKERS} 32768 32768"), "");
        rig.backend.set_volume(SPEAKERS, 0.5).unwrap();
        let reason = rig.reason().unwrap();
        assert!(reason.contains("cannot be set on Linux yet"), "{reason}");
        let report = rig.backend.usb.report(&rig.backend.sinks().unwrap());
        assert!(report.contains("control: none"), "{report}");
        assert_eq!(rig.opens(), 0, "{product}");
    }
}

#[test]
fn the_id24_is_driven_like_the_id14_mkii() {
    let rig = Rig::new();
    write(&rig.device(), "idProduct", "000d");
    assert_eq!(rig.volume(SPEAKERS).path, "usb");
}

#[test]
fn without_a_spare_interface_nothing_is_opened() {
    let rig = Rig::new();
    std::fs::create_dir_all(rig.device().join("1-3.4:1.4/driver")).unwrap();
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    assert!(rig.reason().unwrap().contains("no free USB interface"));
    assert_eq!(rig.opens(), 0);
}

#[test]
fn an_interface_that_another_app_claimed_is_waited_for() {
    let rig = Rig::new();
    let driver = rig.device().join("1-3.4:1.4/driver");
    std::os::unix::fs::symlink("../../../../bus/usb/drivers/usbfs", driver).unwrap();
    rig.usb.0.lock().unwrap().busy_claims = 1;
    assert_eq!(rig.volume(SPEAKERS).path, "usb");

    let rig = Rig::new();
    let driver = rig.device().join("1-3.4:1.4/driver");
    std::os::unix::fs::symlink("../../../../bus/usb/drivers/usbfs", driver).unwrap();
    rig.usb.0.lock().unwrap().busy_claims = usize::MAX;
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    assert!(rig.reason().unwrap().contains("Another app holds"));
}

#[test]
fn a_replugged_device_is_resolved_again_also_when_it_had_no_control() {
    let rig = Rig::new();
    // The same unit without its monitor node and its headphones' Feature Unit.
    let mut without = DESCRIPTORS.to_vec();
    let mut patched = 0;
    for at in 0..without.len() - 4 {
        if without[at..at + 4] == [0x10, 0x24, 0x09, 0x36]
            || without[at..at + 4] == [0x22, 0x24, 0x06, 0x0a]
        {
            without[at + 3] ^= 0x70;
            patched += 1;
        }
    }
    assert_eq!(patched, 4, "both units in each configuration");
    write(&rig.device(), "descriptors", without);
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    assert_eq!(rig.reason(), None);
    assert_eq!(rig.opens(), 0, "a unit that is absent is never asked");

    write(&rig.device(), "descriptors", DESCRIPTORS);
    rig.later();
    assert_eq!(
        rig.volume(SPEAKERS).path,
        "hardware",
        "same device, no new look"
    );
    write(&rig.device(), "devnum", "9\n");
    rig.later();
    assert_eq!(rig.volume(SPEAKERS).path, "usb");
    assert_eq!(
        rig.usb.0.lock().unwrap().opened,
        [rig.root.join("dev/001/009")]
    );
}

#[test]
fn both_sinks_of_an_id24_share_its_level() {
    let rig = Rig::new();
    write(&rig.device(), "idProduct", "000d");
    rig.rates(48_000, 96_000);
    let first = rig.volume(SPEAKERS);
    assert_eq!(rig.volume(PHONES), first);
    assert_eq!(rig.transfers(), 1);
    let taken = rig.backend.set_volume(SPEAKERS, 0.1).unwrap();
    let written = rig.transfers();
    assert_eq!(rig.volume(PHONES), taken);
    assert_eq!(rig.transfers(), written);
    // Two sinks at two rates are not a change of rate.
    rig.later();
    rig.volume(SPEAKERS);
    assert_eq!(rig.transfers(), written + 1);
}

#[test]
fn reads_close_together_send_nothing_and_a_write_always_sends() {
    let rig = Rig::new();
    let first = rig.volume(SPEAKERS);
    rig.usb.0.lock().unwrap().held = 0xA000_u16.to_le_bytes();
    rig.clock.advance(Duration::from_millis(199));
    assert_eq!(rig.volume(SPEAKERS), first);
    assert_eq!(rig.transfers(), 1);
    rig.clock.advance(Duration::from_millis(1));
    assert_ne!(rig.volume(SPEAKERS).level, first.level);
    assert_eq!(rig.transfers(), 2);
    rig.backend.set_volume(SPEAKERS, 0.3).unwrap();
    assert!(rig.transfers() > 2, "no wait for a write");
}

#[test]
fn a_change_of_sample_rate_keeps_the_device_quiet_for_two_seconds() {
    let rig = Rig::new();
    let first = rig.volume(SPEAKERS);
    rig.rates(96_000, 48_000);
    rig.later();
    assert_eq!(rig.volume(SPEAKERS), first);
    rig.clock.advance(Duration::from_millis(1999));
    assert_eq!(rig.volume(SPEAKERS), first);
    assert_eq!(rig.transfers(), 1);
    rig.clock.advance(Duration::from_millis(1));
    rig.volume(SPEAKERS);
    assert_eq!(rig.transfers(), 2);

    rig.rates(44_100, 48_000);
    rig.backend.set_volume(SPEAKERS, 0.3).unwrap();
    assert_eq!(rig.clock.sleeps(), [Duration::from_secs(2)]);
    assert!(rig.transfers() > 2);
}

#[test]
fn a_device_that_is_not_driven_over_usb_is_never_opened() {
    // An EVO 4 and a Scarlett have USB controls, and Linux leaves them alone.
    for (vendor, product) in [("2708", "0006"), ("1235", "8210"), ("0d8c", "0014")] {
        let rig = Rig::new();
        write(&rig.device(), "idVendor", vendor);
        write(&rig.device(), "idProduct", product);
        assert_eq!(rig.volume(SPEAKERS).path, "hardware");
        rig.pactl
            .ok(&format!("set-sink-volume {SPEAKERS} 32768 32768"), "");
        rig.backend.set_volume(SPEAKERS, 0.5).unwrap();
        assert_eq!(rig.reason(), None);
        assert_eq!(rig.opens(), 0, "{vendor}:{product}");
    }
}

#[test]
fn the_probe_report_reads_and_never_writes() {
    let rig = Rig::new();
    let report = rig.backend.usb.report(&rig.backend.sinks().unwrap());
    assert!(report.contains("vid=0x2708 pid=0x0008"), "{report}");
    assert!(report.contains("spare interface=Some(4)"), "{report}");
    assert!(report.contains("control Uac"), "{report}");
    let bus = rig.usb.0.lock().unwrap();
    assert!(!bus.requests.is_empty());
    assert!(bus
        .requests
        .iter()
        .all(|request| request.bm_request_type == 0xA1));
}

/// Whether a read a moment before `seconds` have passed sends nothing, and the
/// one after that sends.
fn silent_for(rig: &Rig, seconds: u64) {
    let sent = rig.transfers();
    rig.clock.advance(Duration::from_millis(seconds * 1000 - 1));
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    assert_eq!(rig.transfers(), sent, "quiet for {seconds} s");
    rig.clock.advance(Duration::from_millis(1));
    rig.volume(SPEAKERS);
    assert_eq!(rig.transfers(), sent + 1, "asked again after {seconds} s");
}

#[test]
fn a_device_that_times_out_is_left_alone_for_longer_each_time() {
    let rig = Rig::new();
    rig.usb.0.lock().unwrap().takes = Duration::from_secs(60);
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    assert!(rig.reason().unwrap().contains("does not answer"));
    assert_eq!(rig.transfers(), 1);
    // A write meanwhile goes to the sound server.
    rig.pactl
        .ok(&format!("set-sink-volume {SPEAKERS} 32768 32768"), "");
    assert_eq!(
        rig.backend.set_volume(SPEAKERS, 0.5).unwrap().path,
        "hardware"
    );
    assert_eq!(rig.transfers(), 1);
    for seconds in [30, 60, 120, 240, 300, 300] {
        silent_for(&rig, seconds);
    }
    // It answers again: the next silence starts short.
    rig.usb.0.lock().unwrap().takes = Duration::ZERO;
    rig.clock.advance(Duration::from_secs(300));
    assert_eq!(rig.volume(SPEAKERS).path, "usb");
    rig.later();
    rig.usb.0.lock().unwrap().takes = Duration::from_secs(60);
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    silent_for(&rig, 30);
}

#[test]
fn two_failed_transfers_in_a_row_silence_the_device_until_a_replug() {
    let rig = Rig::new();
    rig.usb.0.lock().unwrap().fails = Some(io::ErrorKind::BrokenPipe);
    assert!(
        rig.backend.get_volume(SPEAKERS).is_err(),
        "one failure is an error"
    );
    rig.later();
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    rig.later();
    assert_eq!(rig.volume(SPEAKERS).path, "hardware");
    assert_eq!(rig.transfers(), 2);

    rig.usb.0.lock().unwrap().fails = None;
    write(&rig.device(), "devnum", "9\n");
    assert_eq!(
        rig.volume(SPEAKERS).path,
        "usb",
        "a replug ends the silence"
    );
}

#[test]
fn one_operation_never_holds_the_caller_much_over_300_ms() {
    let rig = Rig::new();
    rig.usb.0.lock().unwrap().takes = Duration::from_millis(200);
    let start = rig.clock.now();
    rig.pactl
        .ok(&format!("set-sink-volume {SPEAKERS} 32768 32768"), "");
    rig.backend.set_volume(SPEAKERS, 0.5).unwrap();
    assert_eq!(rig.clock.now() - start, Duration::from_millis(300));
}

#[test]
fn a_busy_or_refused_device_is_not_silenced() {
    let rig = Rig::new();
    rig.usb.0.lock().unwrap().open_error = Some(13);
    for _ in 0..3 {
        assert_eq!(rig.volume(SPEAKERS).path, "hardware");
        rig.later();
    }
    rig.usb.0.lock().unwrap().open_error = None;
    assert_eq!(rig.volume(SPEAKERS).path, "usb");
}

#[path = "usb_id14.rs"]
mod id14;
#[path = "usb_mixer.rs"]
mod mixer;

#[path = "usb_dac.rs"]
mod dac;
