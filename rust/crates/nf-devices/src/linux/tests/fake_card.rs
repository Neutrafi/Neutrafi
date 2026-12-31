//! A made sound card: its controls, its MIDI port, and what was written to
//! them. No device node is opened.

use super::alsa_sys::{Card, ElemId, ElemInfo, Sound};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
    pub(super) opened: usize,
    pub(super) writes: Vec<(String, Vec<i64>)>,
    pub(super) midi: Vec<(u32, u32, Vec<Vec<u8>>)>,
    pub(super) midi_error: Option<i32>,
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
    pub(super) refuses: Option<usize>,
    /// How many more writes the card takes.
    pub(super) accepts: Option<usize>,
    /// Every write in order: the control's place, or none for the sound server.
    pub(super) log: Vec<(Option<usize>, Vec<i64>)>,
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
