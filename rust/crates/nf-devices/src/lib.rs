//! Platform-neutral audio device and per-app audio plumbing.
//!
//! The desktop shell talks to [`service::DeviceService`], never to a platform
//! audio API directly. macOS uses Core Audio, Windows the MMDevice and
//! endpoint-volume APIs, and Linux PipeWire or PulseAudio through `pactl`.
//! Anything a platform cannot do returns an actionable Unsupported error so
//! the UI can state the limitation instead of pretending the control worked.

mod coalesce;
mod duck;
mod fake;
// macOS and Windows send MIDI, each using its own part; elsewhere the logic is test-only.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod midi_volume;
mod mixer;
mod report;
mod resolve;
mod service;
// Only the Windows backend uses it; elsewhere the pure logic is test-only.
#[cfg_attr(not(windows), allow(dead_code))]
mod shared_format;
mod types;
// macOS drives every family, Linux only some; the rest is test-only there.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod usb_volume;
// Only the Windows backend uses it; elsewhere the pure logic is test-only.
#[cfg_attr(not(windows), allow(dead_code))]
mod windows_volume;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::usb_probe_report;
// `pactl` plumbing and the usbfs transport: built everywhere so the parsers and
// the logic are tested on any host.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::usb_probe_report;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{output_playing, topology_probe_report};

pub use coalesce::{CoalesceSink, Coalescer};
pub use duck::{
    DuckMixer, DuckSettings, DuckStream, Ducker, DUCK_ATTACK_SECONDS, DUCK_HOLD_SECONDS,
    DUCK_RELEASE_SECONDS, TALK_THRESHOLD,
};
pub use fake::{sample_output, sample_process, sample_process_with_object, FakeBackend};
pub use linux::app_identifier as linux_app_identifier;
pub use mixer::{
    remember, Cell, Change, Control, ControlKind, InterfaceMixers, MixBus, MixSource, MixerState,
    MixerUnit, MonitorOutput, Support, OFF_DB,
};
pub use report::{device_report, DeviceReport, ReportHeader};
pub use resolve::{
    resolve_exclusion_objects, resolve_exclusions, ExclusionResolution, ExclusionState,
};
pub use service::{AppMixer, DeviceBackend, DeviceMonitor, DeviceService};
pub use shared_format::SHARED_FORMAT_RATES;
pub use types::{
    AudioDevice, AudioProcess, DeviceError, DeviceEvent, DeviceKind, DeviceMute, DeviceVolume,
    FrameRange, FullRange, Heard, OutputFormat, Platform, ProcessAudioCapability, Transport,
};

/// PipeWire node name of the Linux engine's sink. The desktop crate tests
/// that this copied name matches `nf_audio_linux::SINK_NODE_NAME`.
pub const LINUX_SINK_NODE_NAME: &str = "neutrafi";
/// PipeWire node name of the Linux engine's output stream, matching
/// `nf_audio_linux::OUTPUT_NODE_NAME`.
pub const LINUX_OUTPUT_NODE_NAME: &str = "neutrafi-output";

/// UID prefix of the private aggregate devices the macOS engine makes for live
/// audio, output groups and measurements.
pub const OWN_DEVICE_UID_PREFIX: &str = "com.neutrafi.";

/// Whether a device is one of Neutrafi's own, which no list may offer.
pub fn is_own_device(uid: &str) -> bool {
    uid.starts_with(OWN_DEVICE_UID_PREFIX)
}

pub fn platform_backend() -> Box<dyn DeviceBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacOsBackend::new())
    }
    #[cfg(windows)]
    {
        Box::new(windows::WindowsBackend::new())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Box::new(linux::LinuxBackend::default())
    }
}

/// What per-app control offers on this system when it has everything it needs.
/// Linux answers without a sound server, so a build machine answers like a desktop.
pub fn offered_process_capability() -> ProcessAudioCapability {
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        linux::full_process_capability()
    }
    #[cfg(any(target_os = "macos", windows))]
    {
        platform_backend().process_capability()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_service_reports_the_current_platform() {
        let service = DeviceService::default();
        assert_eq!(service.platform(), Platform::current());
    }

    #[test]
    fn process_capability_is_never_optimistic() {
        let service = DeviceService::default();
        let capability = service.backend().process_capability();
        if cfg!(target_os = "macos") {
            // Per-app gain, mute and ducking ride on private process taps, which
            // share the exclusion floor (macOS 14.4).
            assert_eq!(capability.per_app_volume, capability.exclusions);
            assert_eq!(capability.per_app_mute, capability.exclusions);
            assert_eq!(capability.ducking, capability.exclusions);
            assert!(!capability.system_mixer);
        } else {
            // Linux and Windows only set levels and mute through the system's
            // own mixer, which claims nothing Neutrafi cannot do.
            assert_eq!(capability.system_mixer, capability.list_processes);
            assert_eq!(capability.system_mixer, capability.per_app_volume);
            assert_eq!(capability.system_mixer, capability.per_app_mute);
            // Linux pins an excluded app past Neutrafi; Windows cannot.
            assert_eq!(
                capability.exclusions,
                cfg!(target_os = "linux") && capability.system_mixer
            );
            // Both lower the other apps through that mixer.
            assert_eq!(capability.ducking, capability.system_mixer);
            if capability.system_mixer && cfg!(target_os = "linux") {
                assert_eq!(capability.max_level, 150);
            }
            if cfg!(target_os = "windows") {
                assert!(capability.system_mixer);
                assert_eq!(capability.max_level, 100);
            }
        }
        assert!(capability.detail.is_some(), "the UI always gets a reason");
    }

    #[test]
    fn app_mixer_exists_exactly_when_the_system_mixer_does() {
        let service = DeviceService::default();
        assert_eq!(
            service.backend().app_mixer().is_some(),
            service.backend().process_capability().system_mixer
        );
    }

    #[test]
    fn per_app_capability_claims_every_per_app_control() {
        let capability = ProcessAudioCapability::per_app("taps");
        assert!(capability.per_app_volume && capability.per_app_mute && capability.ducking);
        assert!(capability.exclusions && capability.list_processes);
        let listing = ProcessAudioCapability::listing_with_exclusions("tap");
        assert!(!listing.per_app_volume && !listing.ducking);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_integration_lists_output_devices_or_skips_cleanly() {
        let service = DeviceService::default();
        match service.backend().list_devices() {
            Ok(devices) => {
                eprintln!(
                    "CoreAudio integration: {} devices, {} outputs",
                    devices.len(),
                    devices.iter().filter(|device| device.is_output()).count()
                );
                for device in devices.iter().filter(|device| device.is_output()) {
                    assert!(!device.uid.is_empty());
                    assert!(device.nominal_sample_rate >= 0.0);
                }
            }
            Err(error) => eprintln!("CoreAudio integration skipped: {error}"),
        }
    }
}
