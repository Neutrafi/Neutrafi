use super::*;
use std::cell::{Cell, RefCell};

fn pair(rate: u32, sample: Sample) -> Pair {
    Pair { rate, sample }
}

/// What a write does.
#[derive(Clone, Copy, PartialEq)]
enum Write {
    Takes,
    Fails,
    /// Succeeds, and the device then runs in something else.
    Lands(Pair),
}

struct Fake {
    driver: Vec<Pair>,
    current: Cell<Pair>,
    write: Write,
    restore_works: bool,
    busy: bool,
    shared: Option<Vec<Pair>>,
    refused: Cell<bool>,
    log: RefCell<Vec<String>>,
}

impl Fake {
    fn new(current: Pair, driver: &[Pair]) -> Self {
        Self {
            driver: driver.to_vec(),
            current: Cell::new(current),
            write: Write::Takes,
            restore_works: true,
            busy: false,
            shared: None,
            refused: Cell::new(false),
            log: RefCell::new(Vec::new()),
        }
    }
}

impl Endpoint for Fake {
    type Saved = Pair;

    fn read(&self) -> Result<(Pair, Pair), DeviceError> {
        Ok((self.current.get(), self.current.get()))
    }

    fn accepts(&self, pair: Pair) -> Result<bool, DeviceError> {
        if self.busy {
            return Err(DeviceError::Unsupported("busy".to_string()));
        }
        Ok(self.driver.contains(&pair))
    }

    fn write(&self, _old: &Pair, pair: Pair) -> Result<(), DeviceError> {
        self.log.borrow_mut().push(format!("write {pair}"));
        match self.write {
            Write::Takes => self.current.set(pair),
            Write::Fails => return Err(DeviceError::CoreAudio("no".to_string())),
            Write::Lands(other) => self.current.set(other),
        }
        Ok(())
    }

    fn restore(&self, old: &Pair) -> Result<(), DeviceError> {
        self.log.borrow_mut().push(format!("restore {old}"));
        if !self.restore_works {
            return Err(DeviceError::CoreAudio("no".to_string()));
        }
        self.current.set(*old);
        Ok(())
    }

    fn shared(&self) -> Option<Vec<Pair>> {
        self.shared.clone()
    }

    fn refused(&self) -> bool {
        self.refused.get()
    }

    fn refuse(&self) {
        self.refused.set(true);
    }
}

fn offered(fake: &Fake) -> Result<Vec<Pair>, String> {
    offer(fake, || probe(fake)).map_err(|error| error.to_string())
}

#[test]
fn what_shared_sound_does_not_take_is_not_offered() {
    let driver = [
        pair(48_000, INT16),
        pair(96_000, INT16),
        pair(192_000, INT16),
    ];
    let mut fake = Fake::new(pair(48_000, INT16), &driver);
    fake.shared = Some(vec![pair(48_000, INT16), pair(96_000, INT16)]);
    assert_eq!(offered(&fake), Ok(driver[..2].to_vec()));
    fake.shared = Some(vec![pair(48_000, INT16)]);
    assert_eq!(offered(&fake), Err(ONE_FORMAT.to_string()));
}

#[test]
fn an_output_that_refused_a_change_says_so() {
    let driver = [pair(48_000, INT16), pair(96_000, INT16)];
    for (restore_works, expected) in [
        (true, Err(REFUSED.to_string())),
        (false, Ok(driver.to_vec())),
    ] {
        let mut fake = Fake::new(pair(48_000, INT16), &driver);
        fake.write = Write::Lands(pair(44_100, INT16));
        fake.restore_works = restore_works;
        assert_eq!(offered(&fake), Ok(driver.to_vec()));
        change(&fake, &driver, Want::Rate(96_000)).unwrap_err();
        assert_eq!(offered(&fake), expected);
    }
}

#[test]
fn only_what_the_driver_takes_is_offered() {
    let fake = Fake::new(
        pair(48_000, INT16),
        &[
            pair(48_000, INT16),
            pair(96_000, INT24_IN_32),
            pair(96_000, INT24_PACKED),
            // Past the effect's limit, so never asked for.
            pair(768_000, INT32),
        ],
    );
    let offered = probe(&fake).expect("probe");
    assert_eq!(rates(&offered), [48_000.0, 96_000.0]);
    assert_eq!(depths(&offered), [16, 24]);
}

#[test]
fn a_busy_or_silent_driver_gives_no_list() {
    let mut busy = Fake::new(pair(48_000, INT16), &[pair(48_000, INT16)]);
    busy.busy = true;
    assert_eq!(probe(&busy).unwrap_err().to_string(), "busy");
    let silent = Fake::new(pair(48_000, INT16), &[]);
    assert!(probe(&silent).unwrap_err().is_unsupported());
}

#[test]
fn a_new_rate_keeps_the_depth_or_takes_the_nearest() {
    let offered = [
        pair(96_000, INT16),
        pair(96_000, INT24_IN_32),
        pair(96_000, INT24_PACKED),
        pair(192_000, INT16),
        pair(192_000, INT32),
    ];
    let at = |sample, rate| choose(&offered, pair(48_000, sample), Want::Rate(rate));
    assert_eq!(at(INT24_PACKED, 96_000), Some(pair(96_000, INT24_PACKED)));
    // Same depth in another container.
    assert_eq!(at(INT32, 96_000), Some(pair(96_000, INT24_IN_32)));
    // 16 and 32 are equally far from 24: the higher one loses nothing.
    assert_eq!(at(INT24_IN_32, 192_000), Some(pair(192_000, INT32)));
    assert_eq!(at(INT16, 88_200), None);
}

#[test]
fn a_new_depth_keeps_the_rate_or_takes_the_nearest() {
    let offered = [
        pair(44_100, INT24_IN_32),
        pair(96_000, INT24_IN_32),
        pair(96_000, INT32),
        pair(96_000, FLOAT32),
        pair(192_000, INT16),
        pair(48_000, INT16),
    ];
    let at = |rate, sample, bits| choose(&offered, pair(rate, sample), Want::Bits(bits));
    assert_eq!(at(96_000, INT16, 24), Some(pair(96_000, INT24_IN_32)));
    assert_eq!(at(96_000, FLOAT32, 32), Some(pair(96_000, FLOAT32)));
    assert_eq!(at(96_000, INT24_IN_32, 32), Some(pair(96_000, INT32)));
    assert_eq!(at(96_000, INT24_IN_32, 16), Some(pair(48_000, INT16)));
    assert_eq!(at(176_400, INT24_IN_32, 16), Some(pair(192_000, INT16)));
}

#[test]
fn a_change_writes_once() {
    let fake = Fake::new(pair(48_000, INT16), &[]);
    let offered = [pair(48_000, INT16), pair(96_000, INT16)];
    change(&fake, &offered, Want::Rate(96_000)).expect("change");
    change(&fake, &offered, Want::Rate(96_000)).expect("no change");
    assert_eq!(*fake.log.borrow(), ["write 96000 Hz, 16-bit"]);
    let refused = change(&fake, &offered, Want::Bits(24)).unwrap_err();
    assert!(matches!(refused, DeviceError::Invalid(_)));
    assert_eq!(fake.log.borrow().len(), 1);
}

#[test]
fn a_failed_or_wrong_write_puts_the_old_format_back() {
    let old = pair(48_000, INT16);
    for write in [Write::Fails, Write::Lands(pair(44_100, INT16))] {
        let mut fake = Fake::new(old, &[]);
        fake.write = write;
        let error = change(&fake, &[pair(96_000, INT16)], Want::Rate(96_000)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Windows did not take 96000 Hz, 16-bit. The old format is back."
        );
        assert_eq!(fake.current.get(), old);
        assert_eq!(
            fake.log.borrow().last().unwrap(),
            "restore 48000 Hz, 16-bit"
        );
    }
}

#[test]
fn a_lost_old_format_is_said() {
    let mut fake = Fake::new(pair(48_000, INT16), &[]);
    fake.write = Write::Lands(pair(44_100, INT16));
    fake.restore_works = false;
    let error = change(&fake, &[pair(96_000, INT16)], Want::Rate(96_000)).unwrap_err();
    assert!(error
        .to_string()
        .contains("could not put the old format back"));
}
