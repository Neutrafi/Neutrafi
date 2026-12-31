//! The mixers inside audio interfaces on Linux: the iD14 over USB
//! (`usb/mixer.rs`) and Focusrite through ALSA controls (`focusrite.rs`).
//! Sound cards are found through the sound server's outputs, and only cards of
//! these devices are opened.

use super::alsa::number;
use super::focusrite::{self, Unit};
use super::model::Sink;
use super::pw_format::base_name;
use super::usb::device::{self, Found};
use super::LinuxBackend;
use crate::mixer::{self, support, Change, InterfaceMixers, MixerState, MixerUnit, MonitorOutput};
use crate::types::DeviceError;

/// The ALSA mixers' memory.
#[derive(Debug, Default)]
pub(super) struct Mixers {
    pub(super) focusrite: focusrite::Watchers,
}

/// A card of one of these mixers, with the outputs that are on it.
struct Card<'a> {
    found: Found,
    number: u32,
    sinks: Vec<&'a Sink>,
}

impl Card<'_> {
    /// The folder's name, which stays with the port it is plugged into.
    fn at(&self) -> String {
        let name = self.found.folder.file_name();
        name.unwrap_or_default().to_string_lossy().into_owned()
    }

    fn focusrite(&self) -> Option<Unit> {
        let id = (self.found.vendor_id, self.found.product_id);
        let known = id.0 == focusrite::VENDOR && focusrite::MODELS.contains(&id.1);
        known.then(|| Unit {
            id: format!("{:04x}:{:04x}@{}", id.0, id.1, self.at()),
            name: if self.found.product.is_empty() {
                "Focusrite interface".to_string()
            } else {
                format!("Focusrite {}", self.found.product)
            },
            product_id: id.1,
            card: self.number,
        })
    }

    fn outputs(&self) -> Vec<MonitorOutput> {
        let (vendor, product) = (self.found.vendor_id, self.found.product_id);
        self.sinks
            .iter()
            .map(|sink| MonitorOutput {
                id: base_name(&sink.name).to_string(),
                support: support::of(vendor, product, "linux", "Output volume"),
            })
            .collect()
    }
}

impl LinuxBackend {
    /// One entry for each sound card behind the USB outputs.
    fn mixer_cards<'a>(&self, sinks: &'a [Sink]) -> Vec<Card<'a>> {
        let mut cards: Vec<Card<'a>> = Vec::new();
        for sink in sinks {
            let path = sink.properties.get("sysfs.path").and_then(|p| p.as_str());
            let found = path.and_then(|path| device::find(&self.alsa.sysfs_root, path));
            let (Some(found), Some(card)) = (found, number(sink, "alsa.card")) else {
                continue;
            };
            match cards.iter_mut().find(|other| other.number == card) {
                Some(other) => other.sinks.push(sink),
                None => cards.push(Card {
                    found,
                    number: card,
                    sinks: vec![sink],
                }),
            }
        }
        cards
    }

    /// The Focusrite unit with this id, and its card.
    fn card_of<'a>(&self, sinks: &'a [Sink], id: &str) -> Result<(Card<'a>, Unit), DeviceError> {
        self.mixer_cards(sinks)
            .into_iter()
            .find_map(|card| {
                let unit = card.focusrite().filter(|unit| unit.id == id)?;
                Some((card, unit))
            })
            .ok_or_else(|| DeviceError::NotFound(id.to_string()))
    }

    /// Reads the Focusrite unit with this id, after `changes` when given.
    fn family(&self, id: &str, changes: Option<&[Change]>) -> Result<MixerState, DeviceError> {
        let sinks = self.sinks()?;
        let (card, unit) = self.card_of(&sinks, id)?;
        let sound = &*self.alsa.sound;
        let mut state = match changes {
            None => self.mixers.focusrite.state(sound, &unit)?,
            Some(changes) => self.mixers.focusrite.apply(sound, &unit, changes)?,
        };
        state.outputs = card.outputs();
        Ok(state)
    }
}

impl InterfaceMixers for LinuxBackend {
    fn list(&self) -> Result<Vec<MixerUnit>, DeviceError> {
        let sinks = self.sinks()?;
        let mut units = self.usb.mixer_list(&sinks);
        for card in self.mixer_cards(&sinks) {
            units.extend(card.focusrite().map(|unit| MixerUnit {
                id: unit.id,
                name: unit.name,
            }));
        }
        Ok(units)
    }

    fn state(&self, id: &str) -> Result<MixerState, DeviceError> {
        if mixer::is_id14(id) {
            self.usb.mixer_state(&self.sinks()?, id)
        } else {
            self.family(id, None)
        }
    }

    fn apply(&self, id: &str, changes: &[Change]) -> Result<MixerState, DeviceError> {
        if mixer::is_id14(id) {
            self.usb.mixer_apply(&self.sinks()?, id, changes)
        } else {
            self.family(id, Some(changes))
        }
    }

    fn wait(&self, id: &str) -> Result<bool, DeviceError> {
        if mixer::is_id14(id) {
            return Ok(false);
        }
        let sinks = self.sinks()?;
        let (_, unit) = self.card_of(&sinks, id)?;
        self.mixers.focusrite.wait(&*self.alsa.sound, &unit)
    }
}
