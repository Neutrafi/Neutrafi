//! The two text files of `/proc/asound/cardN` that say which ALSA control
//! belongs to which part of the USB device. Reading them sends nothing.

/// One control of `usbmixer` that the kernel made for a descriptor unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProcControl {
    pub(super) interface: u8,
    pub(super) unit: u8,
    /// The UAC control selector; 2 is volume.
    pub(super) selector: u8,
    /// Bit n is channel n + 1; 0 is the master.
    pub(super) channels: u64,
    pub(super) name: String,
    pub(super) index: u32,
}

/// The value of `key=` in a line of comma separated values.
fn value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let at = line.find(&format!("{key}="))? + key.len() + 1;
    line[at..].split(',').next().map(str::trim)
}

/// The controls in `usbmixer`. A control without an `Info:` line, as the
/// vendor mixers of the kernel have, is left out.
pub(super) fn mixer_controls(text: &str) -> Vec<ProcControl> {
    let mut controls = Vec::new();
    let mut interface = None;
    let mut named: Option<(String, u32)> = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with("USB Mixer:") {
            interface = value(line, "ctrlif").and_then(|number| number.parse().ok());
        } else if line.starts_with("Unit:") {
            named = None;
        } else if let Some(rest) = line.strip_prefix("Control: name=\"") {
            // A name may hold quotes and commas; the last quote ends it.
            named = rest.rsplit_once('"').map(|(name, rest)| {
                let index = value(rest, "index").and_then(|index| index.parse().ok());
                (name.to_string(), index.unwrap_or(0))
            });
        } else if let Some(info) = line.strip_prefix("Info:") {
            let number = |key| value(info, key).and_then(|number| number.parse::<u8>().ok());
            let channels = value(info, "cmask")
                .and_then(|mask| u64::from_str_radix(mask.strip_prefix("0x")?, 16).ok());
            if let (Some(interface), Some((name, index)), Some(unit), Some(selector), Some(mask)) = (
                interface,
                named.take(),
                number("id"),
                number("control"),
                channels,
            ) {
                controls.push(ProcControl {
                    interface,
                    unit,
                    selector,
                    channels: mask,
                    name,
                    index,
                });
            }
        }
    }
    controls
}

/// The USB interfaces that play for a PCM device, from its `streamN` file.
pub(super) fn playback_interfaces(text: &str) -> Vec<u8> {
    let mut playback = false;
    let mut interfaces = Vec::new();
    for line in text.lines() {
        match line.trim() {
            "Playback:" => playback = true,
            "Capture:" => playback = false,
            line if playback => {
                if let Some(number) = line.strip_prefix("Interface ") {
                    interfaces.extend(number.parse::<u8>().ok());
                }
            }
            _ => {}
        }
    }
    interfaces.dedup();
    interfaces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_is_read_with_or_without_res_and_vendor_controls_are_left_out() {
        let text = "USB Mixer: usb_id=0x27080008, ctrlif=0, ctlerr=1\n\
            Card: Some card at usb-0000:00:14.0-3.4, high speed\n  \
            Unit: 12\n    \
            Control: name=\"Monitor Mix Playback Volume\", index=0\n    \
            Info: id=12, control=2, cmask=0xf, channels=4, type=\"S16\"\n    \
            Volume: min=-32512, max=0, dBmin=-12700, dBmax=0\n  \
            Unit: 0\n    \
            Control: name=\"Line 01 (Monitor L) Playback Volume\", index=0\n  \
            Unit: 2\n    \
            Control: name=\"PCM \"A\", Playback Volume\", index=1\n    \
            Info: id=2, control=2, cmask=0x0, channels=1, type=\"S16\"\n    \
            Volume: min=-16384, max=0, dBmin=-6400, dBmax=0, res=256\n";
        let controls = mixer_controls(text);
        assert_eq!(controls.len(), 2);
        assert_eq!((controls[0].unit, controls[0].channels), (12, 0xf));
        assert_eq!(controls[1].name, "PCM \"A\", Playback Volume");
        assert_eq!((controls[1].index, controls[1].interface), (1, 0));
    }

    #[test]
    fn only_the_playback_interfaces_count() {
        let text = "Card : x\n\nPlayback:\n  Status: Stop\n  Interface 1\n    Altset 1\n  \
            Interface 1\n    Altset 2\n\nCapture:\n  Status: Stop\n  Interface 2\n";
        assert_eq!(playback_interfaces(text), [1]);
    }
}
