# Hardware qualification

Detected devices are untested until the following checks have passed on the exact hardware and OS combination. No vendor model is pre-approved.

| Device category | Playback/pairs | DAW bypass | Format/buffer changes | Unplug/wake | Status |
|---|---|---|---|---|---|
| Built-in output | Pending | Pending | Pending | Pending | Untested |
| USB class-compliant DAC | Pending | Pending | Pending | Pending | Untested; no writable Core Audio master on observed original iD14 |
| Audient / Focusrite / MOTU / SSL / UA Volt | iD14 original MKI only; no family inference | Pending | Pending | Pending | Other models and revisions untested |
| HDMI / DisplayPort | Pending | Pending | Pending | Pending | Untested |
| Thunderbolt interface | Pending | Pending | Pending | Pending | Untested |
| Windows built-in output (Realtek) | Speakers and headphones, each with its own sound | Pending | Pending | Pending | Verified on one HP ProBook 445 G8, Windows 11. Other Windows outputs untested |
| Linux built-in output (PipeWire, ALSA) | Pending | Pending | 44.1 kHz and S16LE applied and confirmed on a running stream; Default removes the rule | Pending | Format writes verified on HDA Intel PCH, PipeWire 1.6.12, WirePlumber 0.5.21. Other Linux outputs untested |

Test 44.1, 48 and 96 kHz and buffers from 32 to 1024 frames where supported. Test each output, fades, bypass with system playback, input recording with a DAW, unplug/replug, sleep/wake, permissions and Core Audio restart in a controlled session. For room measurement, also test the chosen output and input pair, including a loopback channel where available. Do not run daemon restarts or disruptive format tests during real recording sessions.

## DACs with a maker's own volume

These DACs have no standard USB volume, or may lack one, so Neutrafi sets the maker's own volume. **None is tested on the real device.** The byte layouts and scales come from the projects below; Neutrafi's tests run against fake devices that answer as those projects describe. A DAC whose descriptor has a standard Feature Unit volume on the output path uses that one instead.

| Model | USB id | Over | Systems | Source (project, file, licence) | Status |
|---|---|---|---|---|---|
| Moondrop Dawn Pro, Dawn 4.4, Dawn 3.5 | 2FC6:F06A, F067, F068 | Vendor control transfer | macOS, Linux | [Tommy-Geenexus/usb-dongle-control](https://github.com/Tommy-Geenexus/usb-dongle-control), `core/dongle/moondrop/dawn/` (MIT); reply header from [RetR0-hex/moondrop-dawn-pro-gui](https://github.com/RetR0-hex/moondrop-dawn-pro-gui), `moondrop/protocol.py` (MIT) | Untested |
| Moondrop Moonriver 2 Ti | 2FC6:F06B | Vendor control transfer | macOS, Linux | usb-dongle-control, `core/dongle/moondrop/moonriver2ti/` (MIT) | Untested |
| FiiO KA5 | 2972:0055 | Vendor control transfer | macOS, Linux | usb-dongle-control, `core/dongle/fiio/ka5/` (MIT); reply header from [suprcharg3d/dongleCTRL](https://github.com/suprcharg3d/dongleCTRL), `FiioUsbCodecs.kt` (GPL-3.0, facts only) | Untested |
| FiiO KA15 | 2972:0104, 0103 | HID report | macOS, Windows, Linux | [Chronosauros/contour](https://github.com/Chronosauros/contour), `devices/fiio-ka15.json` (Apache-2.0); [DivitMittal/fiioctl](https://github.com/DivitMittal/fiioctl), `fiioctl/proto.py` (MIT) | Untested |
| FiiO JA11 | 2972:0102, 0101 | HID report | macOS, Windows, Linux | contour, `devices/fiio-ja11.json` (Apache-2.0); fiioctl (MIT) | Untested |
| SnowSky Melody, SnowSky Tiny A, JadeAudio JIEZI | 2972:0126, 0127, 0147, 0146, 0151, 0150 | HID report | macOS, Windows, Linux | contour, `devices/snowsky-melody.json`, `snowsky-tiny-a.json`, `fiio-jiezi.json` (Apache-2.0) | Untested |
| Fosi Audio DS3 | 152A:889B, 20B1:80D5 with that product name | HID report | macOS, Windows, Linux | contour, `devices/fosi-audio-ds3.json`, `FosiCodec.kt` (Apache-2.0) | Untested |
| Fosi Audio C1 | 152A:27C1 with its product name | HID report | macOS, Windows, Linux | contour, `devices/fosi-audio-c1.json`, `FosiCodec.kt` (Apache-2.0) | Untested |
| miniDSP 2x4HD | 2752:0011 | HID report | macOS, Windows, Linux | [mrene/minidsp-rs](https://github.com/mrene/minidsp-rs), `protocol/src/commands.rs`, `packet.rs` (Apache-2.0) | Untested |

The Topping DX5 II is not here: its source, [tcreswick/topping-dx5ii-linux](https://github.com/tcreswick/topping-dx5ii-linux), shows that it has a standard USB volume, which Neutrafi uses as on any other output.

Before a first test on a real DAC, turn its volume down with its own buttons and take off the headphones.

## Windows measurements

- HP ProBook 445 G8, Realtek speakers and headphones, Windows 11 Home 25H2 (26200.8037), 2026-12-22. Secure Boot, test signing and Memory Integrity were off. PCs with one of them on are untested.
- The sound of an output was recorded with WASAPI loopback while a tone played. An EQ of -12 dB lowered the tone by 12 dB, and the original sound came back when Neutrafi was switched off or closed.
- Speakers and headphones played at the same time, each with its own EQ and route. A change on one left the other as it was.
- Install, update over the running app and uninstall worked. After the uninstall, the audio settings in the registry were the same as before the install, apart from counters that Windows keeps itself.

- The same PC, 2026-12-31, format changes on the idle Speakers output. The driver is Realtek High Definition Audio 6.0.10016.1 (`oem24.inf`). `IsFormatSupported` in exclusive mode accepted 44.1 to 192 kHz at 16 and 24 bits, and the output ran at 48 kHz, 16 bits. `IPolicyConfig::SetDeviceFormat` refused every change with `ERROR_NO_MATCH` (`0x80070491`), also from a separate C# test, and the old format stayed. The driver's audio engine node listed one device format in `KSPROPERTY_AUDIOENGINE_SUPPORTEDDEVICEFORMATS`, 48 kHz at 16 bits, and `IKsFormatSupport` on its host pin refused the other formats tried. Neutrafi reads that list, so it shows this output as read-only and says why. A change forced past the list was refused, the old format stayed, and Neutrafi showed the output as refusing changes.
- No other output of that PC was active that day: the headphone jack was unplugged, and no HDMI or DisplayPort output was present. Changing the rate or bit depth on Windows is not yet seen to work on any device.

## Linux measurements

- HDA Intel PCH, output "Built-in Audio Digital Stereo (IEC958)", PipeWire 1.6.12, WirePlumber 0.5.21, 2026-12-20. Two runs: the first before the fixes below, the second with them.
- A Neutrafi rule set 44.1 kHz and S16LE. The stream ran at S16LE 44100 Hz while playing (pw-dump Format), and the read-back matched.
- WirePlumber's duplicate-name suffix changed the node name across the restart: `alsa_output.pci-0000_00_1f.3.iec958-stereo.99` before the first write, `alsa_output.pci-0000_00_1f.3.iec958-stereo` after it. The first rule matched only the old name, so it never applied and the write reported the device as not found. Rules now match the base name with an optional `.N` suffix.
- With a rule in place the node offered only the forced values (one rate, one bit depth). Neutrafi now stores the values the node offered before its first rule and reports those.
- Second run, with the fixes: the rule matched the base name through WirePlumber's regex, 44.1 kHz and S16LE ran on a playing stream, the node still offered every rate (44.1 to 192 kHz) and both bit depths (16, 32) while the rule was in place, and Default for both values removed Neutrafi's file. After the last restart the output was back at 96 kHz S32LE, with the default output and volume unchanged.
- Checked on one PC on 2026-12-22: an Audient iD14 (USB) at 96 kHz with PipeWire 1.6.12 and WirePlumber 0.5.21. Routing, volume, EQ, quit and crash recovery worked.
- Audient iD14 MkII (2708:0008, bcdDevice 1.12), Linux 7.3.11 with PipeWire, 2026-12-31, checked by ear:
  - Entity 0x36 selector 0x12 sets the level of the speakers only.
  - Feature Unit 0x0a selector 0x02 channels 5 and 6 (int16, 1/256 dB) sets the level of the headphones only. A write works. A later read returned -40.00 dB, the value written before.
  - Entity 0x33 selector 0x06 channels 4 and 5, the sources of the headphone outputs, read 0x05 and 0x06 before any write.
  - The sink `…HiFi__Headphones__sink` (USB channels 1/2) plays on the speakers and the headphones. The sink `…HiFi__Line__sink` ("Monitor Output 1-2", USB channels 3/4) plays on neither.
  - The change queue (entity 0x3e selector 0x06, 4 bytes) reports every step of the knob: `12 00 00 36` for the speakers, `02 04 00 0a` and `02 05 00 0a` for the headphones. It does not report writes from the computer.
- The same iD14 MkII, 2026-12-31, driven by the Neutrafi app. The sound was measured on the unit's loopback channels 11/12, which carry its own speakers mix, with five tones at -44.4 dBFS each:
  - With no sound playing the mix is silent (-148 dBFS). A tone on USB channels 1/2 arrives at the level Neutrafi sends.
  - A fader at -12 dB lowers both sides by 12.0 dB, the mute silences both, and the balance at the left end silences the right side only. The fader and the mute off bring the old level back.
  - The level of the speakers mix (Feature Unit 0x0c selector 0x02 channels 1 and 2) lowers the right side only. Channel 1 takes the value and gives it back, but the left side stays at 0 dB, also when it is written alone. Channel 2 sets the right side as written, from -6 to -30 dB.
  - The speakers' level and the headphones' level move independently and read back as written. Neither changes the loopback, which is taken before them.
  - Mute, Dim, Mono, Polarity, Alt, the Dim level, the headphones' mute, the input boost and the input phase read back as written and return to the old value. Polarity also turns on Mono.
  - The headphone route (entity 0x33 selector 0x06, outputs 4 and 5) reads back 0x02 and 0x03 after Neutrafi wrote it. USB channels 3/4 do not reach the speakers mix.
  - A group of both outputs plays with a sound of its own on each, also while one runs at 48 kHz and the other at 96 kHz. With high tones lowered on the speakers only, the loopback carries them 20 dB lower and the headphones' output stays flat.
  - No gap in the loopback through Neutrafi: 23 s without a jump in the phase of the tones, 10 s of them as a group, on a PC under full load.
  - The volume keys of KDE Plasma, the system's volume and Neutrafi's own sliders move the level of the output in use and leave the other one alone, and the system shows the interface's real level: from the start, after a switch of the output, after off and on, and in a group.
- Not verified on this hardware yet, since the loopback does not carry it: what the headphones play, both sides of the headphones' level, solo, the cue mixes and Talkback.
