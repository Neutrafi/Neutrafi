//! The ALSA and MIDI volume against a made sysfs and proc tree and fake sound
//! devices. No device node is opened.

use super::alsa::{self, AlsaVolumes, BABYFACE, SCARLETT_LINES};
use super::alsa_sys::{Card, ElemId, ElemInfo, Sound};
use super::fake_pactl::{make_backend, sink, stereo, FakePactl, SINKS};
use super::midi::ON_KNOB;
use super::model::parse_sinks;
use super::usb::Answer;
use super::LinuxBackend;
use crate::midi_volume as mv;
use crate::mixer::support;
use crate::service::DeviceBackend;
use crate::types::{AudioDevice, DeviceVolume};
use serde_json::{json, Value};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NAME: &str = "alsa_output.usb-Some_Interface-00.analog-stereo";
const CARD: &str = "/devices/pci0/usb1/1-2/1-2:1.0/sound/card1";
const DEVICE: &str = "sys/devices/pci0/usb1/1-2";

#[derive(Debug)]
pub(super) struct Control {
    pub(super) name: &'static str,
    pub(super) index: u32,
    pub(super) values: Vec<i64>,
    pub(super) item: u32,
    /// The items of an enumerated control.
    pub(super) items: Vec<&'static str>,
    pub(super) max: i64,
    pub(super) writable: bool,
    pub(super) tlv: Option<Vec<u32>>,
}

/// A control with a dB range, in 0.01 dB.
pub(super) fn control(name: &'static str, values: &[i64], max: i64, db: (i32, i32)) -> Control {
    Control {
        name,
        index: 0,
        values: values.to_vec(),
        item: 0,
        items: Vec::new(),
        max,
        writable: true,
        tlv: Some(vec![4, 8, db.0 as u32, db.1 as u32]),
    }
}

#[derive(Debug, Default)]
pub(super) struct Bus {
    pub(super) controls: Vec<Control>,
    opened: usize,
    writes: Vec<(String, Vec<i64>)>,
    pub(super) midi: Vec<(u32, u32, Vec<Vec<u8>>)>,
    midi_error: Option<i32>,
    /// What was asked, and what the device says to it.
    pub(super) asked: Vec<(u32, u32, Vec<u8>)>,
    pub(super) says: Vec<u8>,
    pub(super) write_error: Option<i32>,
    /// How often the device was plugged in again. A card opened before the
    /// last time is dead.
    pub(super) plug: usize,
    /// A control changed on the device, and nobody has heard of it yet.
    pub(super) changed: bool,
    /// The card is gone: every call to it fails.
    pub(super) unplugged: bool,
    /// The control, by its place, that refuses every write.
    refuses: Option<usize>,
    /// How many more writes the card takes.
    accepts: Option<usize>,
    /// Every write in order: the control's place, or none for the sound server.
    log: Vec<(Option<usize>, Vec<i64>)>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Fake(pub(super) Arc<Mutex<Bus>>, usize);

impl Sound for Fake {
    fn card(&self, card: u32) -> io::Result<Box<dyn Card>> {
        assert_eq!(card, 1);
        let mut bus = self.0.lock().unwrap();
        bus.opened += 1;
        Ok(Box::new(Fake(self.0.clone(), bus.plug)))
    }

    fn midi(&self, card: u32, port: u32, messages: &[Vec<u8>]) -> io::Result<()> {
        let mut bus = self.0.lock().unwrap();
        if let Some(code) = bus.midi_error {
            return Err(io::Error::from_raw_os_error(code));
        }
        bus.midi.push((card, port, messages.to_vec()));
        Ok(())
    }

    fn ask(
        &self,
        card: u32,
        port: u32,
        question: &[u8],
        _limit: Duration,
        heard: &mut dyn FnMut(&[u8]) -> bool,
    ) -> io::Result<()> {
        let mut bus = self.0.lock().unwrap();
        if let Some(code) = bus.midi_error {
            return Err(io::Error::from_raw_os_error(code));
        }
        bus.asked.push((card, port, question.to_vec()));
        // In pieces, as a port gives it.
        for bytes in bus.says.chunks(5) {
            if heard(bytes) {
                break;
            }
        }
        Ok(())
    }
}

impl Fake {
    /// Fails when this card is of a unit that is not there any more.
    fn there(&self, bus: &Bus) -> io::Result<()> {
        if bus.unplugged || bus.plug != self.1 {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(())
    }

    fn with<R>(&self, id: &ElemId, read: impl FnOnce(&mut Control) -> R) -> R {
        let mut bus = self.0.lock().unwrap();
        read(&mut bus.controls[id.numid as usize - 1])
    }
}

impl Card for Fake {
    fn controls(&mut self) -> io::Result<Vec<ElemId>> {
        let bus = self.0.lock().unwrap();
        self.there(&bus)?;
        Ok((1..)
            .zip(&bus.controls)
            .map(|(numid, control)| ElemId {
                numid,
                name: control.name.to_string(),
                index: control.index,
            })
            .collect())
    }

    fn info(&mut self, id: &ElemId) -> io::Result<ElemInfo> {
        Ok(self.with(id, |control| ElemInfo {
            count: control.values.len(),
            writable: control.writable,
            min: 0,
            max: control.max,
        }))
    }

    fn read(&mut self, id: &ElemId, count: usize) -> io::Result<Vec<i64>> {
        Ok(self.with(id, |control| control.values[..count].to_vec()))
    }

    fn read_item(&mut self, id: &ElemId) -> io::Result<u32> {
        Ok(self.with(id, |control| control.item))
    }

    fn write(&mut self, id: &ElemId, values: &[i64]) -> io::Result<()> {
        let at = id.numid as usize - 1;
        let mut bus = self.0.lock().unwrap();
        let refused = bus.refuses == Some(at) || bus.accepts == Some(0);
        bus.accepts = bus.accepts.map(|left| left.saturating_sub(1));
        if let Some(code) = bus.write_error.or(refused.then_some(5)) {
            return Err(io::Error::from_raw_os_error(code));
        }
        drop(bus);
        let name = self.with(id, |control| {
            control.values = values.to_vec();
            if !control.items.is_empty() {
                control.item = values[0] as u32;
            }
            control.name.to_string()
        });
        let mut bus = self.0.lock().unwrap();
        bus.writes.push((name, values.to_vec()));
        bus.log.push((Some(at), values.to_vec()));
        Ok(())
    }

    fn tlv(&mut self, id: &ElemId) -> io::Result<Option<Vec<u32>>> {
        Ok(self.with(id, |control| control.tlv.clone()))
    }

    fn items(&mut self, id: &ElemId) -> io::Result<Vec<String>> {
        Ok(self.with(id, |control| {
            control.items.iter().map(|item| item.to_string()).collect()
        }))
    }

    fn changed(&mut self, _limit: Duration) -> io::Result<bool> {
        let mut bus = self.0.lock().unwrap();
        self.there(&bus)?;
        Ok(std::mem::take(&mut bus.changed))
    }
}

/// UAC1: the USB stream, then the Feature Units 2 and, if `two`, 4 in series,
/// then the speaker. Both channels have their own volume and no master.
fn descriptors(two: bool) -> Vec<u8> {
    let feature = |unit: u8, source: u8| vec![10, 0x24, 0x06, unit, source, 1, 0, 2, 2, 0];
    let mut records = vec![
        vec![9, 0x04, 0, 0, 0, 1, 1, 0, 0],
        vec![12, 0x24, 0x02, 1, 0x01, 0x01, 0, 2, 3, 0, 0, 0],
        feature(2, 1),
    ];
    if two {
        records.push(feature(4, 2));
    }
    let last = if two { 4 } else { 2 };
    records.push(vec![9, 0x24, 0x03, 3, 0x01, 0x03, 0, last, 0]);
    records.push(vec![9, 0x04, 1, 1, 1, 1, 2, 0, 0]);
    records.push(vec![7, 0x24, 0x01, 1, 1, 1, 0]);
    let body: Vec<u8> = records.concat();
    let total = (body.len() + 9) as u16;
    let mut all = vec![18, 1];
    all.resize(18, 0);
    all.extend([9, 0x02]);
    all.extend(total.to_le_bytes());
    all.extend([2, 1, 0, 0x80, 50]);
    all.extend(body);
    all
}

fn listing(units: &[(u8, &str)]) -> String {
    let mut text = "USB Mixer: usb_id=0x12340001, ctrlif=0, ctlerr=0\nCard: x\n".to_string();
    for (unit, name) in units {
        text += &format!(
            "  Unit: {unit}\n    Control: name=\"{name}\", index=0\n    \
             Info: id={unit}, control=2, cmask=0x3, channels=2, type=\"S16\"\n"
        );
    }
    text
}

pub(super) struct Rig {
    root: PathBuf,
    pub(super) fake: Fake,
    pub(super) pactl: FakePactl,
    pub(super) backend: LinuxBackend,
}

fn write(folder: &Path, name: &str, value: impl AsRef<[u8]>) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(name), value).unwrap();
}

fn a_sink(name: &str) -> Value {
    let mut sink = sink(
        1,
        name,
        "Interface",
        false,
        stereo(65536, 65536),
        json!({"device.bus": "usb", "sysfs.path": CARD, "alsa.card": "1", "alsa.device": "0"}),
    );
    // Software volume: the sound server drives nothing in the device.
    sink["flags"] = json!([]);
    sink
}

impl Rig {
    /// A device with these ids whose card has `controls`.
    pub(super) fn new(vendor: u16, product: u16, controls: Vec<Control>) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("nf-alsa-{}-{number}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let device = root.join(DEVICE);
        write(&device, "idVendor", format!("{vendor:04x}\n"));
        write(&device, "idProduct", format!("{product:04x}\n"));
        write(&device, "busnum", "1\n");
        // The MIDI levels are kept for the whole process, by this number.
        write(&device, "devnum", format!("{}\n", number + 1));
        write(&device, "bConfigurationValue", "1\n");
        write(&device, "descriptors", descriptors(false));
        std::fs::create_dir_all(device.join("1-2:1.0/sound/card1")).unwrap();
        let card = root.join("proc/card1");
        write(&card, "usbmixer", listing(&[(2, "PCM Playback Volume")]));
        write(&card, "stream0", "Playback:\n  Interface 1\n    Altset 1\n");

        let fake = Fake::default();
        fake.0.lock().unwrap().controls = controls;
        let pactl = FakePactl::new();
        pactl.ok(SINKS, json!([a_sink(NAME)]).to_string());
        pactl.ok("get-default-sink", NAME);
        let backend = LinuxBackend {
            alsa: Arc::new(AlsaVolumes::new(
                root.join("sys"),
                root.join("proc"),
                Box::new(fake.clone()),
            )),
            ..make_backend(&pactl)
        };
        Self {
            root,
            fake,
            pactl,
            backend,
        }
    }

    /// An ordinary device with one volume of -64..0 dB in 64 steps.
    fn standard(left: i64, right: i64) -> Self {
        let volume = control("PCM Playback Volume", &[left, right], 64, (-6400, 0));
        Self::new(0x1234, 0x0001, vec![volume])
    }

    fn device(&self) -> AudioDevice {
        self.backend.list_devices().unwrap().remove(0)
    }

    fn volume(&self) -> DeviceVolume {
        self.backend.get_volume(NAME).unwrap().unwrap()
    }

    fn set(&self, level: f32) -> DeviceVolume {
        self.backend.set_volume(NAME, level).unwrap()
    }

    /// The sound server takes `percent` in the device's place.
    fn server_takes(&self, raw: u32) {
        self.pactl
            .ok(&format!("set-sink-volume {NAME} {raw} {raw}"), "");
    }

    /// The USB device's folder in the made sysfs tree.
    pub(super) fn device_folder(&self) -> PathBuf {
        self.root.join(DEVICE)
    }

    pub(super) fn writes(&self) -> Vec<(String, Vec<i64>)> {
        self.fake.0.lock().unwrap().writes.clone()
    }

    fn opened(&self) -> usize {
        self.fake.0.lock().unwrap().opened
    }

    /// The reason shown, and that the sound server's volume is in use.
    fn refusal(&self) -> String {
        let device = self.device();
        assert_eq!(device.volume.unwrap().path, "system");
        device.volume_reason.unwrap()
    }

    fn answer(&self) -> Answer {
        let sinks = parse_sinks(&json!([a_sink(NAME)]).to_string()).unwrap();
        self.backend.alsa.read(&sinks, &sinks[0])
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_feature_unit_control_takes_the_level_and_keeps_the_balance() {
    let rig = Rig::standard(64, 54);
    let volume = rig.volume();
    assert_eq!((volume.path.as_str(), volume.level), ("usb", 1.0));
    assert!(rig.backend.volume_known(NAME, &volume));
    assert_eq!(rig.writes(), [], "a read writes nothing");

    let taken = rig.set(0.25);
    // -32 dB on the taper is raw 32; the right side stays 10 dB under it.
    assert_eq!(rig.writes(), [("PCM Playback Volume".into(), vec![32, 22])]);
    assert!((taken.level - 0.25).abs() < 0.01);
    // At the bottom the balance cannot be kept, and it comes back after.
    rig.set(0.0);
    rig.set(0.25);
    assert_eq!(
        rig.writes()[1..],
        [
            ("PCM Playback Volume".into(), vec![0, 0]),
            ("PCM Playback Volume".into(), vec![32, 22]),
        ]
    );
    let sink_volume = |call: &String| call.starts_with("set-sink-volume");
    assert!(!rig.pactl.calls().iter().any(sink_volume));
}

#[test]
fn nothing_is_written_above_0_db() {
    // -64..+6 dB in 70 steps.
    let volume = control("PCM Playback Volume", &[70, 70], 70, (-6400, 600));
    let rig = Rig::new(0x1234, 0x0001, vec![volume]);
    assert_eq!(rig.volume().level, 1.0);
    rig.set(1.0);
    assert_eq!(rig.writes()[0].1, [64, 64]);
}

#[test]
fn what_the_sound_server_drives_is_never_opened() {
    let rig = Rig::standard(64, 64);
    let mut hardware = a_sink(NAME);
    hardware["flags"] = json!(["HW_VOLUME_CTRL"]);
    rig.pactl.replace(SINKS, json!([hardware]).to_string());
    rig.server_takes(32768);
    assert_eq!(rig.volume().path, "hardware");
    assert_eq!(rig.set(0.5).path, "hardware");
    assert_eq!(rig.opened(), 0);
}

#[test]
fn the_card_of_an_audient_id_is_never_opened() {
    for product in [1, 2, 3, 5, 8, 9, 0x0b, 0x0d, 0x12] {
        let volume = control("PCM Playback Volume", &[64, 64], 64, (-6400, 0));
        let rig = Rig::new(0x2708, product, vec![volume]);
        assert_eq!(rig.answer(), Answer::None, "{product:#x}");
        let sinks = parse_sinks(&json!([a_sink(NAME)]).to_string()).unwrap();
        rig.backend.alsa.write(&sinks, &sinks[0], 0.5);
        assert_eq!(rig.opened(), 0, "{product:#x}");
    }
}

#[test]
fn a_scale_that_cannot_be_read_leaves_the_sound_server_volume() {
    let mut volume = control("PCM Playback Volume", &[64, 64], 64, (0, 0));
    volume.tlv = Some(vec![3, 8, 0, 0]);
    let rig = Rig::new(0x1234, 0x0001, vec![volume]);
    assert_eq!(rig.refusal(), alsa::UNCLEAR);
    rig.server_takes(32768);
    assert_eq!(rig.set(0.5).path, "system");
    assert_eq!(rig.writes(), []);
}

#[test]
fn a_control_linux_keeps_read_only_is_not_written() {
    let mut volume = control("PCM Playback Volume", &[64, 64], 64, (-6400, 0));
    volume.writable = false;
    let rig = Rig::new(0x1234, 0x0001, vec![volume]);
    assert_eq!(rig.refusal(), alsa::READ_ONLY);

    // A refused write says why and goes to the sound server.
    let rig = Rig::standard(64, 64);
    rig.fake.0.lock().unwrap().write_error = Some(1);
    rig.server_takes(32768);
    assert_eq!(rig.set(0.5).path, "system");
    assert_eq!(rig.refusal(), alsa::READ_ONLY);
}

#[test]
fn outputs_that_share_the_card_device_get_no_own_volume() {
    let rig = Rig::standard(64, 64);
    let both = json!([a_sink(NAME), a_sink("alsa_output.usb-other")]);
    rig.pactl.replace(SINKS, both.to_string());
    assert_eq!(rig.refusal(), alsa::SHARED);
    assert_eq!(rig.opened(), 0);
}

#[test]
fn a_volume_in_series_that_is_turned_down_is_said() {
    let low = control("Line A Playback Volume", &[30, 30], 64, (-6400, 0));
    let near = control("PCM Playback Volume", &[64, 64], 64, (-6400, 0));
    let rig = Rig::new(0x1234, 0x0001, vec![near, low]);
    write(&rig.root.join(DEVICE), "descriptors", descriptors(true));
    // Unit 4 is nearest to the speaker, so it is the one that is set.
    let units = [(4, "PCM Playback Volume"), (2, "Line A Playback Volume")];
    write(&rig.root.join("proc/card1"), "usbmixer", listing(&units));
    let reason = rig.device().volume_reason.unwrap();
    assert!(reason.contains("holds the sound 34 dB down"), "{reason}");
    rig.set(0.5);
    assert_eq!(rig.writes().len(), 1, "the other one is not touched");
    assert_eq!(rig.writes()[0].0, "PCM Playback Volume");
}

#[test]
fn a_device_whose_volume_does_nothing_is_left_alone() {
    let rig = Rig::new(0x358a, 0x0303, Vec::new());
    assert_eq!(rig.refusal(), alsa::DEAD);
    assert_eq!(rig.opened(), 0);
}

fn scarlett(mode: u32) -> Rig {
    let line = |name| control(name, &[100], 127, (-12700, 0));
    let switch = |name| Control {
        item: mode,
        tlv: None,
        ..control(name, &[0], 1, (0, 0))
    };
    Rig::new(
        0x1235,
        0x8215,
        vec![
            line("Line 01 (Monitor L) Playback Volume"),
            line("Line 02 (Monitor R) Playback Volume"),
            line("Line 03 (Headphones L) Playback Volume"),
            switch("Line Out 01 Volume Control Playback Enum"),
            switch("Line Out 02 Volume Control Playback Enum"),
        ],
    )
}

#[test]
fn a_scarlett_sets_lines_1_and_2_while_software_has_them() {
    let rig = scarlett(0);
    assert_eq!(rig.volume().path, "usb");
    rig.set(1.0);
    let written: Vec<_> = rig.writes().into_iter().collect();
    assert_eq!(
        written,
        [
            ("Line 01 (Monitor L) Playback Volume".into(), vec![127]),
            ("Line 02 (Monitor R) Playback Volume".into(), vec![127]),
        ]
    );
}

#[test]
fn a_scarlett_whose_knob_rules_is_neither_switched_nor_set() {
    let rig = scarlett(1);
    assert_eq!(rig.refusal(), alsa::HARDWARE_MODE);
    rig.server_takes(32768);
    assert_eq!(rig.set(0.5).path, "system");
    assert_eq!(rig.writes(), []);
}

#[test]
fn a_babyface_level_is_unknown_until_it_is_written() {
    let main = |name| Control {
        tlv: None,
        ..control(name, &[0], 65536, (0, 0))
    };
    let controls = vec![main("Main-Out AN1"), main("Main-Out AN2")];
    let rig = Rig::new(BABYFACE.0, BABYFACE.1, controls);
    let volume = rig.volume();
    assert_eq!(volume.level, 0.0);
    assert!(!rig.backend.volume_known(NAME, &volume));
    let taken = rig.set(1.0);
    assert_eq!(rig.writes()[0].1, [32768]);
    assert_eq!(rig.writes()[1].1, [32768]);
    assert!(rig.backend.volume_known(NAME, &taken));
    assert_eq!(rig.volume().level, 1.0);
}

/// What an ADI-2 Pro answers when its line out is at `tenths` of a dB.
fn adi2_answer(tenths: i16) -> Vec<u8> {
    let mut frame = mv::adi2_sysex(0x72, 3, 12, tenths);
    frame[5] = 0x01;
    frame.to_vec()
}

#[test]
fn an_adi2_tells_its_level_before_the_first_write_and_follows_its_knob() {
    let rig = Rig::new(0x2a39, 0x3fd2, Vec::new());
    rig.fake.0.lock().unwrap().says = adi2_answer(-300);
    let volume = rig.volume();
    let at = |db| mv::db_to_level(db, mv::ADI2_MIN_DB);
    assert_eq!((volume.path.as_str(), volume.level), ("midi", at(-30.0)));
    assert!(rig.backend.volume_known(NAME, &volume));
    let question = mv::adi2_request(0x72).to_vec();
    assert_eq!(rig.fake.0.lock().unwrap().asked, [(1, 0, question)]);
    assert!(rig.fake.0.lock().unwrap().midi.is_empty(), "only asked");

    rig.fake.0.lock().unwrap().says = adi2_answer(-60);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(rig.volume().level, at(-6.0));
}

#[test]
fn a_silent_adi2_is_unknown_and_not_asked_again_at_once() {
    let rig = Rig::new(0x2a39, 0x3fd3, Vec::new());
    let volume = rig.volume();
    assert_eq!(volume.level, 0.0);
    assert!(!rig.backend.volume_known(NAME, &volume));
    let asked = rig.fake.0.lock().unwrap().asked.len();
    assert_eq!(asked, 1);
    rig.volume();
    assert_eq!(rig.fake.0.lock().unwrap().asked.len(), asked);
    // It is still set, as before there was a way to ask.
    let taken = rig.set(0.5);
    assert!(rig.backend.volume_known(NAME, &taken));
    assert_eq!(rig.fake.0.lock().unwrap().midi.len(), 1);
}

#[test]
fn a_first_write_to_an_adi2_reads_it_first() {
    let rig = Rig::new(0x2a39, 0x3fd2, Vec::new());
    rig.fake.0.lock().unwrap().says = adi2_answer(-300);
    rig.set(0.5);
    let bus = rig.fake.0.lock().unwrap();
    assert_eq!((bus.asked.len(), bus.midi.len()), (1, 1));
}

#[test]
fn a_midi_device_is_unknown_until_it_is_written_and_says_why_it_fails() {
    // The UCX II, on its second port.
    let rig = Rig::new(0x2a39, 0x3fd9, Vec::new());
    let volume = rig.volume();
    assert_eq!((volume.path.as_str(), volume.level), ("midi", 0.0));
    assert!(!rig.backend.volume_known(NAME, &volume));
    assert!(
        rig.fake.0.lock().unwrap().midi.is_empty() && rig.fake.0.lock().unwrap().asked.is_empty(),
        "a read sends nothing"
    );

    let taken = rig.set(0.5);
    assert!(rig.backend.volume_known(NAME, &taken));
    let sent = mv::messages(mv::Protocol::RmeUcxII, 0.5).unwrap();
    assert_eq!(rig.fake.0.lock().unwrap().midi, [(1, 1, sent)]);
    assert_eq!(rig.opened(), 0, "no control is opened for MIDI");

    rig.fake.0.lock().unwrap().midi_error = Some(16);
    rig.server_takes(19661);
    assert_eq!(rig.set(0.3).path, "system");
    assert!(rig.refusal().starts_with("Another program holds"));
    rig.fake.0.lock().unwrap().midi_error = None;
    assert_eq!(rig.set(0.3).path, "midi");
    assert_eq!(rig.device().volume_reason, None);
}

#[test]
fn every_device_driven_by_its_id_is_in_the_support_matrix() {
    let scarlett = SCARLETT_LINES.iter().map(|product| (0x1235, *product));
    let midi = mv::DEVICES.iter().map(|d| (d.vendor_id, d.product_id));
    for (vendor, product) in scarlett.chain(midi).chain([BABYFACE]) {
        assert!(
            support::lists(vendor, product, "linux", "Output volume"),
            "{vendor:04x}:{product:04x}"
        );
    }
}

/// A Topping E2x2 with `hid-topping` on its HID interface.
pub(super) fn topping_driver(device: &Path) {
    let driver = device.join("drivers/topping");
    std::fs::create_dir_all(&driver).unwrap();
    let interface = format!("{}:1.4", device.file_name().unwrap().to_string_lossy());
    let hid = device.join(interface).join("0003:152A:8756.0001");
    std::fs::create_dir_all(&hid).unwrap();
    std::os::unix::fs::symlink(driver, hid.join("driver")).unwrap();
}

#[test]
fn a_topping_e2x2_is_set_through_the_fader_of_its_driver() {
    // -81..0 dB, the lowest step silent, as `mixer_topping.c` says.
    let mut fader = control("Master Playback Volume", &[0], 81, (0, 0));
    fader.tlv = Some(vec![1, 8, -8100_i32 as u32, 0x1_0064]);
    let rig = Rig::new(0x152a, 0x8756, vec![fader]);
    topping_driver(&rig.root.join(DEVICE));
    let volume = rig.volume();
    assert_eq!(volume.path, "usb");
    assert!(
        !rig.backend.volume_known(NAME, &volume),
        "the driver only repeats what it was told"
    );
    assert_eq!(rig.writes(), []);
    let taken = rig.set(1.0);
    assert_eq!(rig.writes(), [("Master Playback Volume".into(), vec![81])]);
    assert!(rig.backend.volume_known(NAME, &taken));
}

/// What a UR824 answers: the pairs its knob holds, then the level of line 1/2.
fn ur824_says(pairs: u8, level: u8) -> Vec<u8> {
    let knob = mv::ur824_change(mv::UR824_KNOB, pairs);
    [knob, mv::ur824_change(mv::UR824_LINE_OUT, level)].concat()
}

#[test]
fn a_ur824_is_set_only_while_its_knob_does_not_hold_the_outputs() {
    let rig = Rig::new(0x0499, 0x1505, Vec::new());
    // The factory setting: the knob holds every pair.
    rig.fake.0.lock().unwrap().says = ur824_says(15, 87);
    assert_eq!(rig.refusal(), ON_KNOB);
    rig.server_takes(32768);
    assert_eq!(rig.set(0.5).path, "system");
    assert_eq!(rig.fake.0.lock().unwrap().midi, []);

    let rig = Rig::new(0x0499, 0x1505, Vec::new());
    rig.fake.0.lock().unwrap().says = ur824_says(14, 87);
    let volume = rig.volume();
    assert_eq!(volume.path, "midi");
    assert_eq!(volume.level, mv::ur824_level(87).unwrap());
    assert!(rig.backend.volume_known(NAME, &volume));
    rig.set(1.0);
    let set = mv::ur824_change(mv::UR824_LINE_OUT, 127).to_vec();
    assert_eq!(rig.fake.0.lock().unwrap().midi, [(1, 0, vec![set])]);
}

#[test]
fn a_silent_ur824_is_not_written() {
    let rig = Rig::new(0x0499, 0x1505, Vec::new());
    rig.server_takes(32768);
    assert_eq!(rig.set(0.5).path, "system");
    assert_eq!(rig.fake.0.lock().unwrap().midi, []);
    assert!(rig.refusal().starts_with("This device does not answer"));
}

#[path = "full_range.rs"]
mod full_range;
