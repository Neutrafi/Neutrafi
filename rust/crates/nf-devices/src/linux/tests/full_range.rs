//! A second volume in series, which the volume in charge does not move, and
//! the button that raises it. The sound server is faked too: it moves its
//! control on the card as PipeWire does.

use super::*;
use crate::linux::PactlRunner;
use crate::types::DeviceError;
use std::sync::Mutex;

/// -64..0 dB in steps of 1 dB.
fn at_db(db: i64) -> i64 {
    db + 64
}

fn volume_control(name: &'static str, index: u32, db: &[i64]) -> Control {
    let raw: Vec<i64> = db.iter().map(|db| at_db(*db)).collect();
    Control {
        index,
        ..control(name, &raw, 64, (-6400, 0))
    }
}

/// UAC1: the stream, then Feature Unit 2 with a master and two channels.
fn master_and_channels() -> Vec<u8> {
    let mut bytes = descriptors(false);
    let unit = [10, 0x24, 0x06, 2, 1, 1, 0, 2, 2, 0];
    let at = bytes.windows(10).position(|w| w == unit).unwrap();
    bytes[at + 6] = 2;
    bytes
}

/// Controls as the kernel lists them: unit, name, index, channel mask.
fn listed(controls: &[(u8, &str, u32, u8)]) -> String {
    let mut text = "USB Mixer: usb_id=0x12340001, ctrlif=0, ctlerr=0\nCard: x\n".to_string();
    for (unit, name, index, mask) in controls {
        text += &format!(
            "  Unit: {unit}\n    Control: name=\"{name}\", index={index}\n    \
             Info: id={unit}, control=2, cmask={mask:#x}, channels=1, type=\"S16\"\n"
        );
    }
    text
}

fn raw_of(db: f64) -> u32 {
    (65536.0 * 10f64.powf(db / 60.0)).round() as u32
}

/// A sound server that drives the controls at `moves` on the card: each to the
/// first step that is not below what it is asked for.
#[derive(Clone, Debug)]
struct Server {
    fake: Fake,
    volume: Arc<Mutex<u32>>,
    moves: Vec<usize>,
    hardware: bool,
}

impl Server {
    fn set(&self, value: u32) {
        *self.volume.lock().unwrap() = value;
        let db = 60.0 * (f64::from(value) / 65536.0).log10();
        let mut bus = self.fake.0.lock().unwrap();
        for &at in &self.moves {
            let step = at_db((db - 0.01).ceil().max(-64.0) as i64);
            bus.controls[at].values.fill(step);
        }
    }
}

impl PactlRunner for Server {
    fn run(&self, args: &[&str]) -> Result<String, DeviceError> {
        match args {
            ["-f", "json", "list", "sinks"] => {
                let value = *self.volume.lock().unwrap();
                let mut sink = a_sink(NAME);
                sink["volume"] = stereo(value, value);
                sink["base_volume"] = json!({"value": 65536});
                if self.hardware {
                    sink["flags"] = json!(["HW_VOLUME_CTRL", "DECIBEL_VOLUME"]);
                }
                Ok(json!([sink]).to_string())
            }
            ["get-default-sink"] => Ok(NAME.to_string()),
            ["set-sink-volume", _, left, right] => {
                assert_eq!(left, right);
                let value: u32 = left.parse().unwrap();
                let written = (None, vec![i64::from(value)]);
                self.fake.0.lock().unwrap().log.push(written);
                self.set(value);
                Ok(String::new())
            }
            _ => Err(DeviceError::Io(format!("unexpected pactl {args:?}"))),
        }
    }
}

struct Case {
    rig: Rig,
    server: Server,
    /// The controls and the server as they were, to work out how loud each
    /// write leaves it.
    start: Vec<Vec<i64>>,
    first: u32,
}

impl Case {
    fn of(rig: Rig, db: f64, moves: &[usize], hardware: bool) -> Self {
        let server = Server {
            fake: rig.fake.clone(),
            volume: Arc::new(Mutex::new(raw_of(db))),
            moves: moves.to_vec(),
            hardware,
        };
        let bus = rig.fake.0.lock().unwrap();
        let start = bus.controls.iter().map(|c| c.values.clone()).collect();
        drop(bus);
        let first = *server.volume.lock().unwrap();
        let mut case = Self {
            rig,
            server,
            start,
            first,
        };
        case.rig.backend.pactl = Arc::new(case.server.clone());
        case
    }

    /// The left and right channel of one unit: the sound server moves the
    /// channels (`db`), and the master stays at `master`.
    fn hidizs(db: i64, master: i64, server_db: f64) -> Self {
        let rig = Rig::new(
            0x1234,
            0x0001,
            vec![
                volume_control("PCM Playback Volume", 0, &[db, db]),
                volume_control("PCM Playback Volume", 1, &[master]),
            ],
        );
        write(&rig.root.join(DEVICE), "descriptors", master_and_channels());
        let controls = [
            (2, "PCM Playback Volume", 0, 3),
            (2, "PCM Playback Volume", 1, 0),
        ];
        write(&rig.root.join("proc/card1"), "usbmixer", listed(&controls));
        Self::of(rig, server_db, &[0], true)
    }

    fn values(&self) -> Vec<Vec<i64>> {
        let bus = self.rig.fake.0.lock().unwrap();
        bus.controls.iter().map(|c| c.values.clone()).collect()
    }

    fn server_value(&self) -> u32 {
        *self.server.volume.lock().unwrap()
    }

    fn held(&self) -> Option<u32> {
        self.rig.device().volume_held_db
    }

    fn press(&self) -> Result<u32, String> {
        let used = self.rig.backend.use_full_range(NAME);
        used.map(|used| used.gained_db)
            .map_err(|error| error.to_string())
    }

    /// How loud the loudest channel is after each write: the sound server
    /// makes up in software what its own control rounds, so it gives what it
    /// is asked for, and every other control adds its own.
    fn loudness(&self) -> Vec<f64> {
        let bus = self.rig.fake.0.lock().unwrap();
        let mut now = self.start.clone();
        let mut server = self.first;
        let loud = |now: &[Vec<i64>], server: u32| {
            let others = now.iter().enumerate();
            let others = others.filter(|(at, _)| !self.server.moves.contains(at));
            let cards: i64 = others.map(|(_, v)| v.iter().max().unwrap() - 64).sum();
            let asked = match self.server.hardware {
                true => 60.0 * (f64::from(server) / 65536.0).log10(),
                false => 0.0,
            };
            asked + cards as f64
        };
        let mut all = vec![loud(&now, server)];
        for (at, values) in &bus.log {
            match at {
                None => server = values[0] as u32,
                Some(at) => now[*at] = values.clone(),
            }
            all.push(loud(&now, server));
        }
        all
    }

    fn never_louder(&self) {
        let all = self.loudness();
        for (at, loud) in all.iter().enumerate() {
            assert!(*loud <= all[0] + 0.01, "write {at} of {all:?}");
        }
    }

    fn log(&self) -> Vec<(Option<usize>, Vec<i64>)> {
        self.rig.fake.0.lock().unwrap().log.clone()
    }
}

#[test]
fn a_master_left_at_20_db_down_is_found_and_said() {
    let case = Case::hidizs(0, -20, 0.0);
    let device = case.rig.device();
    assert_eq!(device.volume_held_db, Some(20));
    assert_eq!(
        device.volume_reason.as_deref(),
        Some(
            "A second volume inside this device holds the sound 20 dB down. The volume slider \
             does not move it."
        )
    );
    assert_eq!(device.volume.unwrap().path, "hardware");
    assert_eq!(case.log(), [], "listing the outputs writes nothing");
}

#[test]
fn a_device_that_does_what_the_server_asks_says_nothing() {
    // 40 % is -23.9 dB, which the step of -23 dB plus software gives.
    let case = Case::hidizs(-23, 0, -23.88);
    assert_eq!(case.held(), None);
    assert_eq!(case.rig.device().volume_reason, None);
    assert!(case.press().unwrap_err().contains("No second volume"));
    // With the master down the whole 20 dB are said, not what rounding leaves.
    assert_eq!(Case::hidizs(-23, -20, -23.88).held(), Some(20));
}

#[test]
fn the_button_lowers_first_and_the_sound_stays_as_loud() {
    let case = Case::hidizs(0, -20, 0.0);
    assert_eq!(case.press(), Ok(20));
    assert_eq!(case.values(), [vec![at_db(-20); 2], vec![at_db(0)]]);
    // The volume in charge goes down before the other goes up.
    let lowered = (None, vec![i64::from(case.server_value())]);
    assert_eq!(case.log(), [lowered, (Some(1), vec![at_db(0)])]);
    assert!((i64::from(case.server_value()) - i64::from(raw_of(-20.0))).abs() <= 1);
    case.never_louder();
    assert_eq!(case.held(), None);
}

#[test]
fn a_server_at_the_level_of_the_other_control_still_raises_the_right_one() {
    let case = Case::hidizs(-20, -20, -20.0);
    assert_eq!(case.held(), Some(20));
    assert_eq!(case.press(), Ok(20));
    assert_eq!(case.values(), [vec![at_db(-40); 2], vec![at_db(0)]]);
    case.never_louder();
}

#[test]
fn a_silent_server_volume_stays_as_it_is_and_the_output_silent() {
    let case = Case::hidizs(-64, -20, -200.0);
    *case.server.volume.lock().unwrap() = 0;
    assert_eq!(case.held(), Some(20));
    assert_eq!(case.press(), Ok(20));
    assert_eq!(case.server_value(), 0);
    assert_eq!(case.log(), [(Some(1), vec![at_db(0)])]);
}

/// Unit 2 and then unit 4, each with one control of both channels.
fn two_units(first: i64, second: i64) -> Case {
    let rig = Rig::new(
        0x1234,
        0x0001,
        vec![
            volume_control("PCM Playback Volume", 0, &[first, first]),
            volume_control("Line A Playback Volume", 0, &[second, second - 6]),
        ],
    );
    write(&rig.root.join(DEVICE), "descriptors", descriptors(true));
    let units = [(4, "PCM Playback Volume"), (2, "Line A Playback Volume")];
    write(&rig.root.join("proc/card1"), "usbmixer", listing(&units));
    Case::of(rig, 0.0, &[0], true)
}

#[test]
fn a_second_feature_unit_is_raised_and_its_balance_stays() {
    let case = two_units(0, -20);
    assert_eq!(case.press(), Ok(20));
    assert_eq!(case.values()[1], [at_db(0), at_db(-6)]);
    case.never_louder();
}

#[test]
fn no_control_is_raised_above_0_db() {
    let case = two_units(0, -20);
    // -58..+6 dB: the step of 0 dB is 58.
    case.rig.fake.0.lock().unwrap().controls[1] =
        control("Line A Playback Volume", &[38, 38], 64, (-5800, 600));
    assert_eq!(case.press(), Ok(20));
    assert_eq!(case.values()[1], [58, 58]);
}

/// Unit 4 with channels and master, and unit 2 behind it: two volumes to
/// raise.
fn three() -> Case {
    let case = two_units(0, -10);
    case.rig
        .fake
        .0
        .lock()
        .unwrap()
        .controls
        .push(volume_control("PCM Playback Volume", 1, &[-10]));
    let mut bytes = descriptors(true);
    let unit = [10, 0x24, 0x06, 4, 2, 1, 0, 2, 2, 0];
    let at = bytes.windows(10).position(|w| w == unit).unwrap();
    bytes[at + 6] = 2;
    write(&case.rig.root.join(DEVICE), "descriptors", bytes);
    let controls = [
        (4, "PCM Playback Volume", 0, 3),
        (2, "Line A Playback Volume", 0, 3),
        (4, "PCM Playback Volume", 1, 0),
    ];
    let card = case.rig.root.join("proc/card1");
    write(&card, "usbmixer", listed(&controls));
    Case::of(case.rig, 0.0, &[0], true)
}

#[test]
fn a_refused_write_puts_everything_back_in_reverse() {
    let case = three();
    case.rig.fake.0.lock().unwrap().refuses = Some(2);
    let before = case.values();

    let said = case.press().unwrap_err();
    assert!(said.contains("everything is as it was"), "{said}");
    assert_eq!(case.values(), before);
    assert_eq!(case.server_value(), 65536);
    // Down, one raised, that one down again, and only then up again.
    let order: Vec<Option<usize>> = case.log().iter().map(|(at, _)| *at).collect();
    assert_eq!(order, [None, Some(1), Some(1), None]);
    case.never_louder();
}

#[test]
fn a_volume_that_cannot_go_down_again_keeps_the_one_in_charge_low() {
    let case = three();
    case.rig.fake.0.lock().unwrap().accepts = Some(1);

    let said = case.press().unwrap_err();
    assert!(said.contains("can now play lower"), "{said}");
    assert!(case.server_value() < 65536);
    case.never_louder();
}

#[test]
fn when_no_control_follows_the_volume_is_put_back() {
    let mut case = Case::hidizs(0, -20, 0.0);
    case.server.moves.clear();
    case.rig.backend.pactl = Arc::new(case.server.clone());
    let before = case.values();
    let said = case.press().unwrap_err();
    assert!(said.contains("followed the change"), "{said}");
    assert_eq!(case.values(), before);
    assert_eq!(case.server_value(), 65536);
    let order: Vec<Option<usize>> = case.log().iter().map(|(at, _)| *at).collect();
    assert_eq!(order, [None, None]);
}

#[test]
fn a_volume_above_0_db_is_left_where_it_is() {
    let case = three();
    {
        let mut bus = case.rig.fake.0.lock().unwrap();
        bus.controls[1] = control("Line A Playback Volume", &[64, 64], 64, (-5800, 600));
        bus.controls[2] = volume_control("PCM Playback Volume", 1, &[-20]);
    }
    let case = Case::of(case.rig, 0.0, &[0], true);
    assert_eq!(case.press(), Ok(14));
    assert_eq!(case.values()[1], [64, 64]);
    case.never_louder();
}

#[test]
fn a_silent_second_volume_is_no_level_to_raise_from() {
    let case = Case::hidizs(0, -64, 0.0);
    // Its lowest step mutes.
    case.rig.fake.0.lock().unwrap().controls[1].tlv = Some(vec![5, 8, -6400_i32 as u32, 0]);
    assert_eq!(case.held(), None);
}

/// The same device where Neutrafi sets the master itself.
fn driven(master: i64, channels: [i64; 2]) -> Case {
    let case = Case::hidizs(0, master, 0.0);
    case.rig.fake.0.lock().unwrap().controls[0] =
        volume_control("PCM Playback Volume", 0, &channels);
    Case::of(case.rig, 0.0, &[], false)
}

#[test]
fn neutrafi_lowers_its_own_control_by_what_it_raises_the_other() {
    let case = driven(0, [-20, -26]);
    assert_eq!(case.held(), Some(20));
    assert_eq!(case.rig.volume().level, 1.0);
    let used = case.rig.backend.use_full_range(NAME).unwrap();
    assert_eq!((used.gained_db, used.volume.path.as_str()), (20, "usb"));
    assert!(used.volume.level < 1.0);
    assert_eq!(used.volume.level, case.rig.volume().level);
    assert_eq!(
        case.log(),
        [
            (Some(1), vec![at_db(-20)]),
            (Some(0), vec![at_db(0), at_db(-6)]),
        ]
    );
    case.never_louder();
}

#[test]
fn neutrafi_near_the_bottom_raises_only_as_far_as_it_could_lower() {
    let case = driven(-54, [-20, -20]);
    assert_eq!(case.press(), Ok(10));
    assert_eq!(case.values(), [vec![at_db(-10); 2], vec![at_db(-64)]]);
    case.never_louder();
}

#[test]
fn neutrafi_at_0_raises_only_where_0_is_silent() {
    let case = driven(-64, [-20, -20]);
    let said = case.press().unwrap_err();
    assert!(said.contains("Turn the volume up a little"), "{said}");
    assert_eq!(case.log(), []);

    case.rig.fake.0.lock().unwrap().controls[1].tlv = Some(vec![5, 8, -6400_i32 as u32, 0]);
    assert_eq!(case.press(), Ok(20));
    assert_eq!(case.log(), [(Some(0), vec![at_db(0); 2])]);
}

#[test]
fn the_card_of_an_audient_id_is_not_opened_for_it() {
    for product in [1, 2, 3, 5, 8, 9, 0x0b, 0x0d, 0x12] {
        let case = Case::hidizs(0, -20, 0.0);
        write(
            &case.rig.root.join(DEVICE),
            "idProduct",
            format!("{product:04x}\n"),
        );
        write(&case.rig.root.join(DEVICE), "idVendor", "2708\n");
        assert_eq!(case.held(), None, "{product:#x}");
        assert!(case.press().is_err());
        assert_eq!(case.rig.backend.series_levels(NAME), None);
        assert_eq!(case.rig.opened(), 0, "{product:#x}");
    }
}

#[test]
fn one_volume_alone_is_not_opened_for_it() {
    let case = Case::of(Rig::standard(64, 64), 0.0, &[0], true);
    assert_eq!(case.held(), None);
    assert_eq!(case.rig.opened(), 0);
}

#[test]
fn the_device_report_has_the_levels() {
    let case = Case::hidizs(0, -20, 0.0);
    assert_eq!(
        case.rig.backend.series_levels(NAME).unwrap(),
        "\"PCM Playback Volume\",0: 0.00 dB of 0.00 dB\n\
         \"PCM Playback Volume\",1: -20.00 dB of 0.00 dB\n"
    );
}
