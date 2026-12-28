//! Listens to the app sessions of every output: a new one, one that starts or
//! stops playing, and one whose level changes in the Windows mixer.

use super::notifier::Control;
use std::sync::mpsc::Sender;
use windows::core::{implement, Ref, BOOL, GUID, PCWSTR};
use windows::Win32::Media::Audio::{
    eRender, AudioSessionDisconnectReason, AudioSessionState, IAudioSessionControl,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::CLSCTX_ALL;

#[implement(IAudioSessionNotification)]
struct NewSession(Sender<Control>);

impl IAudioSessionNotification_Impl for NewSession_Impl {
    fn OnSessionCreated(
        &self,
        _session: Ref<'_, IAudioSessionControl>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(Control::Sessions);
        Ok(())
    }
}

#[implement(IAudioSessionEvents)]
struct SessionChange(Sender<Control>);

impl SessionChange_Impl {
    fn changed(&self) -> windows::core::Result<()> {
        let _ = self.0.send(Control::Apps);
        Ok(())
    }
}

impl IAudioSessionEvents_Impl for SessionChange_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        self.changed()
    }

    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> windows::core::Result<()> {
        self.changed()
    }

    fn OnChannelVolumeChanged(
        &self,
        _: u32,
        _: *const f32,
        _: u32,
        _: *const GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnStateChanged(&self, _: AudioSessionState) -> windows::core::Result<()> {
        self.changed()
    }

    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> windows::core::Result<()> {
        self.changed()
    }
}

/// The registrations on all outputs. Dropping it ends them. Windows forbids
/// both from a callback, so only the monitor's own thread holds one.
#[derive(Default)]
pub(super) struct SessionWatch {
    outputs: Vec<(IAudioSessionManager2, IAudioSessionNotification)>,
    sessions: Vec<(IAudioSessionControl, IAudioSessionEvents)>,
}

impl SessionWatch {
    /// What cannot be listened to is left out: the list still shows it when
    /// something else changes.
    pub(super) fn new(enumerator: &IMMDeviceEnumerator, sender: &Sender<Control>) -> Self {
        let mut watch = Self::default();
        // SAFETY: `enumerator` is live on this thread, and the call returns an owned collection.
        let Ok(outputs) = (unsafe { enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) })
        else {
            return watch;
        };
        // SAFETY: GetCount writes one count through an out-pointer on the live collection.
        for index in 0..unsafe { outputs.GetCount() }.unwrap_or(0) {
            // SAFETY: `index` is below the count of the same collection.
            if let Ok(output) = unsafe { outputs.Item(index) } {
                // SAFETY: `output` is live, and the call returns an owned manager.
                if let Ok(manager) = unsafe { output.Activate(CLSCTX_ALL, None) } {
                    watch.add_output(manager, sender);
                }
            }
        }
        watch
    }

    fn add_output(&mut self, manager: IAudioSessionManager2, sender: &Sender<Control>) {
        let created: IAudioSessionNotification = NewSession(sender.clone()).into();
        // SAFETY: both objects are live. The registration ends in `drop`, before they do.
        // Callbacks come on threads of Windows; they only use a `Sender`, which is Sync.
        if unsafe { manager.RegisterSessionNotification(&created) }.is_err() {
            return;
        }
        // Windows reports new sessions only after the present ones were listed.
        // SAFETY: `manager` is live, and the call returns an owned enumerator.
        let sessions = unsafe { manager.GetSessionEnumerator() };
        self.outputs.push((manager, created));
        let Ok(sessions) = sessions else {
            return;
        };
        // SAFETY: GetCount writes one count through an out-pointer.
        for index in 0..unsafe { sessions.GetCount() }.unwrap_or(0) {
            // SAFETY: `index` is below the count of the same enumerator.
            let Ok(session) = (unsafe { sessions.GetSession(index) }) else {
                continue;
            };
            let events: IAudioSessionEvents = SessionChange(sender.clone()).into();
            // SAFETY: as for the notification above.
            if unsafe { session.RegisterAudioSessionNotification(&events) }.is_ok() {
                self.sessions.push((session, events));
            }
        }
    }
}

impl Drop for SessionWatch {
    fn drop(&mut self) {
        for (session, events) in &self.sessions {
            // SAFETY: this undoes a registration that succeeded, on the same live objects.
            let _ = unsafe { session.UnregisterAudioSessionNotification(events) };
        }
        for (manager, created) in &self.outputs {
            // SAFETY: as above.
            let _ = unsafe { manager.UnregisterSessionNotification(created) };
        }
    }
}
