use super::MAX_RECORDS;
// ---------------------------------------------------------------------------
// Descriptor parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Input,
    Output,
    Feature,
    Mixer,
    Extension,
    /// Selector, processing, effect, clock and other units.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub id: u8,
    pub kind: UnitKind,
    pub sources: Vec<u8>,
    /// Terminals only: `wTerminalType`.
    pub terminal_type: Option<u16>,
    /// Feature units only: channel 0 advertises a volume control.
    pub master_volume: bool,
    /// Feature units only: logical channels (1..n) that advertise volume.
    pub channel_volumes: Vec<u8>,
    /// Feature units only: how many logical channels the unit has.
    pub channel_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Topology {
    pub audio_control_interface: u8,
    pub is_uac2: bool,
    /// First interface with bInterfaceClass 0xFF, alternate setting 0.
    pub vendor_interface: Option<u8>,
    pub units: Vec<Unit>,
    /// (streaming interface, terminal it links to), one per alternate setting.
    pub stream_links: Vec<(u8, u8)>,
}

/// GET RANGE result for a volume control, raw signed 1/256 dB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeRange {
    pub min: i16,
    pub max: i16,
    pub res: i16,
}

/// The first audio function of [`parse_functions`].
pub fn parse_topology(bytes: &[u8]) -> Topology {
    parse_functions(bytes).swap_remove(0)
}

/// Parses a raw configuration descriptor into its audio functions, one per
/// AudioControl interface: unit IDs and requests belong to their function.
/// Always at least one. Corrupt or truncated records stop the walk; they never
/// panic or loop.
pub fn parse_functions(bytes: &[u8]) -> Vec<Topology> {
    let empty = || Topology {
        audio_control_interface: 0,
        is_uac2: false,
        vendor_interface: None,
        units: Vec::new(),
        stream_links: Vec::new(),
    };
    let mut functions = Vec::new();
    let mut topology = empty();
    let mut vendor_interface = None;
    let mut streaming_interface = None;
    let mut saw_audio_control = false;
    let mut in_audio_control = false;
    let mut offset = 0;
    let mut records = 0;
    while offset < bytes.len() && records < MAX_RECORDS {
        let length = usize::from(bytes[offset]);
        if length < 2 || length > bytes.len() - offset {
            break;
        }
        let record = &bytes[offset..offset + length];
        records += 1;
        match record[1] {
            0x04 if length >= 9 => {
                in_audio_control = record[5] == 0x01 && record[6] == 0x01;
                streaming_interface = (record[5] == 0x01 && record[6] == 0x02).then_some(record[2]);
                if in_audio_control
                    && (!saw_audio_control || record[2] != topology.audio_control_interface)
                {
                    if saw_audio_control {
                        functions.push(std::mem::replace(&mut topology, empty()));
                    }
                    saw_audio_control = true;
                    topology.audio_control_interface = record[2];
                    topology.is_uac2 = record[7] == 0x20;
                }
                if record[5] == 0xFF && record[3] == 0 && vendor_interface.is_none() {
                    vendor_interface = Some(record[2]);
                }
            }
            0x04 => {
                in_audio_control = false;
                streaming_interface = None;
            }
            // AS_GENERAL: bTerminalLink@3 (UAC1 and UAC2).
            0x24 if length >= 4 && record[2] == 0x01 && streaming_interface.is_some() => {
                topology
                    .stream_links
                    .extend(streaming_interface.map(|interface| (interface, record[3])));
            }
            0x24 if in_audio_control && length >= 3 => {
                if let Some(unit) = parse_unit(record, topology.is_uac2) {
                    topology.units.push(unit);
                }
            }
            _ => {}
        }
        offset += length;
    }
    functions.push(topology);
    for function in &mut functions {
        function.vendor_interface = vendor_interface;
    }
    functions
}

pub(crate) fn parse_unit(record: &[u8], is_uac2: bool) -> Option<Unit> {
    let length = record.len();
    let unit = |id: u8, kind: UnitKind, sources: Vec<u8>| Unit {
        id,
        kind,
        sources,
        terminal_type: None,
        master_volume: false,
        channel_volumes: Vec::new(),
        channel_count: 0,
    };
    let pinned_at =
        |at: usize, kind: UnitKind| pinned(record, at).map(|(id, sources)| unit(id, kind, sources));
    match record[2] {
        // INPUT_TERMINAL: bTerminalID@3, wTerminalType@4-5.
        0x02 if length >= 4 => Some(Unit {
            terminal_type: terminal_type(record),
            ..unit(record[3], UnitKind::Input, Vec::new())
        }),
        // OUTPUT_TERMINAL: bTerminalID@3, wTerminalType@4-5, bSourceID@7.
        0x03 if length >= 4 => Some(Unit {
            terminal_type: terminal_type(record),
            ..unit(
                record[3],
                UnitKind::Output,
                record.get(7).map(|id| vec![*id]).unwrap_or_default(),
            )
        }),
        // MIXER, SELECTOR and CLOCK_SELECTOR: the pin count is at 4.
        0x04 => pinned_at(4, UnitKind::Mixer),
        0x05 | 0x0B => pinned_at(4, UnitKind::Other),
        // UAC2 EFFECT: a type code at 4-5, then one bSourceID@6.
        0x07 if is_uac2 && length >= 7 => Some(unit(record[3], UnitKind::Other, vec![record[6]])),
        // Processing and extension units have a type code at 4-5, so their pin
        // count is at 6. UAC1: 7, 8. UAC2: 8 (processing), 9 (extension).
        0x07 => pinned_at(6, UnitKind::Other),
        0x08 if is_uac2 => pinned_at(6, UnitKind::Other),
        0x08 => pinned_at(6, UnitKind::Extension),
        0x09 => pinned_at(6, UnitKind::Extension),
        // CLOCK_SOURCE: no pins.
        0x0A if length >= 4 => Some(unit(record[3], UnitKind::Other, Vec::new())),
        // CLOCK_MULTIPLIER / SAMPLE_RATE_CONVERTER: bUnitID@3, bSourceID@4.
        0x0C | 0x0D if length >= 4 => Some(unit(
            record[3],
            UnitKind::Other,
            record.get(4).map(|id| vec![*id]).unwrap_or_default(),
        )),
        0x06 if length >= 4 => Some(feature_unit(record, is_uac2)),
        _ => None,
    }
}

pub(super) fn terminal_type(record: &[u8]) -> Option<u16> {
    (record.len() >= 6).then(|| u16::from_le_bytes([record[4], record[5]]))
}

/// bUnitID@3, bNrInPins@`at`, then baSourceID (sources that do not fit are
/// dropped).
pub(super) fn pinned(record: &[u8], at: usize) -> Option<(u8, Vec<u8>)> {
    if record.len() < 4 {
        return None;
    }
    let pins = record.get(at).map_or(0, |count| usize::from(*count));
    let sources = if pins > 0 && record.len() > at + pins {
        record[at + 1..=at + pins].to_vec()
    } else {
        Vec::new()
    };
    Some((record[3], sources))
}

pub(super) fn feature_unit(record: &[u8], is_uac2: bool) -> Unit {
    let length = record.len();
    // Whether each entry has a volume that can be set; entry 0 is the master.
    let entries: Vec<bool> = if is_uac2 {
        // UAC2: bmaControls(i) is 4 bytes at 5 + 4*i, no bControlSize.
        let count = length.saturating_sub(6) / 4;
        (0..count)
            .map(|i| {
                let at = 5 + 4 * i;
                let bits = u32::from_le_bytes([
                    record[at],
                    record[at + 1],
                    record[at + 2],
                    record[at + 3],
                ]);
                // 0b11 is host programmable; 0b01 is read-only.
                (bits >> 2) & 0b11 == 0b11
            })
            .collect()
    } else if length >= 7 && record[5] >= 1 {
        // UAC1: bControlSize n@5, then (ch+1) entries of n bytes at 6 + i*n.
        // Only the first byte of each entry is read: bit 0 mute, bit 1 volume.
        let size = usize::from(record[5]);
        (0..(length - 7) / size)
            .map(|i| record[6 + i * size] & 0b10 != 0)
            .collect()
    } else {
        Vec::new()
    };
    let master_volume = entries.first() == Some(&true);
    let channel_volumes = entries
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, settable)| **settable)
        .filter_map(|(index, _)| u8::try_from(index).ok())
        .collect();
    Unit {
        id: record[3],
        kind: UnitKind::Feature,
        sources: record.get(4).map(|id| vec![*id]).unwrap_or_default(),
        terminal_type: None,
        master_volume,
        channel_volumes,
        channel_count: entries.len().saturating_sub(1),
    }
}

impl Topology {
    pub(super) fn unit(&self, id: u8) -> Option<&Unit> {
        self.units.iter().find(|unit| unit.id == id)
    }
}

/// Parses a GET RANGE response (`wNumSubRanges`, then MIN/MAX/RES triples,
/// all little-endian). Returns the envelope of all sub-ranges.
pub fn parse_range(bytes: &[u8]) -> Option<VolumeRange> {
    let count = usize::from(u16::from_le_bytes([*bytes.first()?, *bytes.get(1)?]));
    let field = |at: usize| Some(i16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    let mut range: Option<VolumeRange> = None;
    for index in 0..count {
        let at = 2 + index * 6;
        let (min, max, res) = (field(at)?, field(at + 2)?, field(at + 4)?);
        range = Some(match range {
            None => VolumeRange { min, max, res },
            Some(seen) => VolumeRange {
                min: seen.min.min(min),
                max: seen.max.max(max),
                res: seen.res,
            },
        });
    }
    range.filter(|range| range.min < range.max)
}
