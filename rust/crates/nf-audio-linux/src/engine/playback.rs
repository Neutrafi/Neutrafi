//! The playback streams: which output the sound plays on, and how it moves to
//! another one. There are two streams. One has the sound. The other connects to
//! the next output while the first still plays, so a change is as short as one of
//! PipeWire itself: the sound fades out, the other stream starts, and the sound
//! fades in. The other stream does not run before that. If it did, the next output
//! could become the clock of the graph, and the old one would lose some blocks.

use super::{on_stream_state, Listeners, Side, State, Watch};
use crate::graph::{base_name, check_target};
use crate::rt::{Fade, Render};
use crate::streams::{
    connect_with_format, playback_channels, playback_flags, playback_listener, playback_props,
    target_props,
};
use crate::{LinuxAudioError, OUTPUT_NODE_NAME};
use pipewire::main_loop::MainLoopRc;
use pipewire::spa::utils::Direction;
use pipewire::stream::{Stream, StreamFlags, StreamRc, StreamState};
use std::cell::RefCell;
use std::ptr;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often a lost playback stream connects again, and how long it waits for
/// that. Together they are longer than the 2 s after a Bluetooth output left,
/// in which the WirePlumber of Ubuntu 24.04 destroys every such stream.
const RELINKS: u32 = 6;
const RELINK_AFTER: Duration = Duration::from_millis(500);
/// How long the next output may take to connect while the old one still plays.
const CONNECT_TIME: Duration = Duration::from_secs(1);
/// How long the fade may take. The longest block lasts 170 ms at 48 kHz.
const FADE_TIME: Duration = Duration::from_millis(400);
/// How often the engine looks if the fade is done. Shorter than a block, so the
/// next block already goes to the new output.
const FADE_CHECK: Duration = Duration::from_millis(1);

/// A playback stream and the channels it has. They change only while the stream
/// is disconnected.
#[derive(Clone)]
pub(super) struct Output {
    stream: StreamRc,
    channels: Arc<AtomicU32>,
}

/// A move to another output that is under way.
pub(super) struct Switch {
    to: String,
    /// The new output is connected and the old one fades out.
    fading: bool,
    until: Instant,
}

impl State {
    /// Creates both playback streams, not connected yet.
    pub(super) fn create_outputs(
        &mut self,
        ml: &MainLoopRc,
        state: &Rc<RefCell<State>>,
        watch: &Rc<RefCell<Watch>>,
        render: Render,
        target: &str,
    ) -> Result<Listeners, LinuxAudioError> {
        let render = Arc::new(Mutex::new(render));
        let mut listeners = Vec::new();
        for _ in 0..2 {
            let stream = StreamRc::new(self.core.clone(), OUTPUT_NODE_NAME, playback_props(target))
                .map_err(|err| LinuxAudioError::PipeWire(err.to_string()))?;
            let channels = Arc::new(AtomicU32::new(2));
            let (watch, ml, running) = (watch.clone(), ml.clone(), self.running.clone());
            let state = state.clone();
            listeners.push(playback_listener(
                &stream,
                render.clone(),
                channels.clone(),
                self.shared.clone(),
                move |stream, new| {
                    on_stream_state(&watch, &ml, &running, Side::Playback, &new);
                    if let Ok(mut state) = state.try_borrow_mut() {
                        state.on_playback_state(stream, &new);
                    }
                },
            )?);
            self.outputs.push(Output { stream, channels });
        }
        Ok(Listeners {
            _capture: None,
            _playback: listeners,
        })
    }

    /// Moves the sound to `next`, or stops it for `None`. While the output
    /// before is there, it plays until the next one is ready.
    pub(super) fn retarget(&mut self, next: Option<String>) {
        self.cancel_switch();
        let Some(name) = next else {
            return self.disconnect_playback();
        };
        if self.plays_beside(&name) {
            match self.begin_switch(&name) {
                Ok(()) => return,
                Err(err) => tracing::warn!(%err, "could not connect the next output"),
            }
        }
        self.disconnect_playback();
        if let Err(err) = self.connect_playback(&name) {
            tracing::warn!(%err, "could not move the output");
        }
    }

    /// Whether another output than `name` plays now and can go on meanwhile.
    fn plays_beside(&self, name: &str) -> bool {
        let there = self
            .target
            .as_deref()
            .filter(|target| *target != base_name(name))
            .is_some_and(|target| self.graph.borrow().has_usable(target));
        let plays = |output: &Output| matches!(output.stream.state(), StreamState::Streaming);
        there && self.live && !self.recovering && self.outputs.first().is_some_and(plays)
    }

    fn begin_switch(&mut self, name: &str) -> Result<(), LinuxAudioError> {
        self.connect_output(1, name, StreamFlags::INACTIVE)?;
        self.switch = Some(Switch {
            to: base_name(name).to_owned(),
            fading: false,
            until: Instant::now() + CONNECT_TIME,
        });
        Ok(())
    }

    /// Gives up a move that is under way. The sound stays where it is.
    pub(super) fn cancel_switch(&mut self) {
        let Some(switch) = self.switch.take() else {
            return;
        };
        if let Some(next) = self.outputs.get(1) {
            let _ = next.stream.disconnect();
        }
        if switch.fading {
            self.shared.set_fade(Fade::In);
        }
    }

    /// The output the sound plays on, or moves to now.
    pub(super) fn wanted(&self) -> Option<String> {
        let next = self.switch.as_ref().map(|switch| switch.to.clone());
        next.or_else(|| self.target.clone())
    }

    /// When the move has to go on although nothing happens.
    pub(super) fn switch_deadline(&self) -> Option<Instant> {
        let switch = self.switch.as_ref()?;
        Some(if switch.fading {
            switch.until.min(Instant::now() + FADE_CHECK)
        } else {
            switch.until
        })
    }

    pub(super) fn go_on_with_switch(&mut self) {
        let Some(switch) = &self.switch else { return };
        let late = switch.until <= Instant::now();
        if switch.fading {
            if late || self.shared.fade() == Fade::Silent {
                self.finish_switch();
            }
        } else if late {
            // The next output did not connect beside the old one: without it, then.
            let to = switch.to.clone();
            self.disconnect_playback();
            self.retarget(Some(to));
        }
    }

    /// The old output is silent and the next one is ready: load its sound, and
    /// let the next block go there.
    fn finish_switch(&mut self) {
        let Some(switch) = self.switch.take() else {
            return;
        };
        self.shared
            .playback
            .store(ptr::null_mut(), Ordering::Release);
        if let Some(on_output) = &self.on_output {
            on_output(&switch.to);
        }
        self.outputs.swap(0, 1);
        if let [next, old] = &self.outputs[..] {
            let _ = old.stream.disconnect();
            if let Err(err) = next.stream.set_active(true) {
                tracing::warn!(%err, "could not start the next output");
            }
            self.shared.set_fade(Fade::In);
            self.shared
                .playback
                .store(next.stream.as_raw_ptr(), Ordering::Release);
        }
        self.relink_at = None;
        self.plays_on(switch.to);
    }

    /// The session manager destroys the playback stream when it cannot link it at
    /// that moment, for example because it does not know a new output yet. So the
    /// stream connects again a few times before the session counts as ended. Its
    /// own `disconnect` and `connect` do not get here: the state is borrowed then.
    fn on_playback_state(&mut self, stream: &Stream, new: &StreamState) {
        let next = self.outputs.get(1);
        if next.is_some_and(|next| next.stream.as_raw_ptr() == stream.as_raw_ptr()) {
            return self.on_next_state(new);
        }
        match new {
            StreamState::Streaming => self.relinks = 0,
            StreamState::Error(_) | StreamState::Unconnected if self.live => {
                if self.relinks < RELINKS {
                    self.relinks += 1;
                    self.relink_at = Some(Instant::now() + RELINK_AFTER);
                } else {
                    self.running.store(false, Ordering::Release);
                }
            }
            _ => {}
        }
    }

    /// The stream to the next output was lost: go on without it.
    fn on_next_state(&mut self, new: &StreamState) {
        if let (Some(switch), StreamState::Error(_) | StreamState::Unconnected) =
            (&mut self.switch, new)
        {
            switch.fading = false;
            switch.until = Instant::now();
        }
    }

    /// The node `id` has a link. When it is the stream to the next output, that
    /// one is ready and the old one fades out.
    pub(super) fn output_linked(&mut self, id: u32) {
        let next = self.outputs.get(1).map(|next| next.stream.node_id());
        if let (true, Some(switch)) = (next == Some(id), &mut self.switch) {
            if !switch.fading {
                switch.fading = true;
                switch.until = Instant::now() + FADE_TIME;
                self.shared.set_fade(Fade::Out);
            }
        }
    }

    /// An output said how many channels it has: connect again when it is the
    /// one in use, or the next one, and its stream has another number.
    pub(super) fn match_channels(&mut self, name: String) {
        if self.recovering || self.wanted().as_deref() != Some(name.as_str()) {
            return;
        }
        let known = self.graph.borrow().sink(&name).map_or(0, |s| s.channels);
        let output = self.outputs.get(usize::from(self.switch.is_some()));
        let has = output.map(|output| output.channels.load(Ordering::Acquire));
        if has != Some(playback_channels(known)) {
            self.retarget(Some(name));
        }
    }

    /// Points the playback stream at `name` and connects it. The stream is
    /// disconnected here, so nothing plays until the owner has loaded this
    /// output's sound.
    pub(super) fn connect_playback(&mut self, name: &str) -> Result<(), LinuxAudioError> {
        check_target(name)?;
        let target = base_name(&self.graph.borrow().full_name(name)).to_owned();
        if let Some(on_output) = &self.on_output {
            on_output(&target);
        }
        let raw = self.connect_output(0, name, StreamFlags::empty())?;
        self.shared.set_fade(Fade::In);
        self.shared.playback.store(raw, Ordering::Release);
        self.plays_on(target);
        Ok(())
    }

    /// Connects one of the streams to the output `name`. The guard refuses
    /// Neutrafi's own sink.
    fn connect_output(
        &self,
        index: usize,
        name: &str,
        flags: StreamFlags,
    ) -> Result<*mut pipewire::sys::pw_stream, LinuxAudioError> {
        check_target(name)?;
        let (full, channels) = {
            let graph = self.graph.borrow();
            let channels = graph.sink(name).map_or(0, |sink| sink.channels);
            (graph.full_name(name), playback_channels(channels))
        };
        let output = self
            .outputs
            .get(index)
            .ok_or_else(|| LinuxAudioError::PipeWire("no playback stream".into()))?;
        let props = target_props(&full);
        let raw = output.stream.as_raw_ptr();
        // SAFETY: the stream is alive and owned by this thread, and the
        // dictionary is valid for the duration of the call.
        let updated =
            unsafe { pipewire::sys::pw_stream_update_properties(raw, props.dict().as_raw()) };
        if updated < 0 {
            return Err(LinuxAudioError::PipeWire(format!(
                "target update failed: {updated}"
            )));
        }
        // The stream is not connected here, so no callback reads the old count.
        output.channels.store(channels, Ordering::Release);
        connect_with_format(
            &output.stream,
            Direction::Output,
            playback_flags() | flags,
            self.rate,
            channels,
        )?;
        Ok(raw)
    }

    fn plays_on(&mut self, target: String) {
        let description = self
            .graph
            .borrow()
            .sink(&target)
            .map_or_else(|| target.clone(), |sink| sink.description.clone());
        self.publish(Some(&target), &description);
        self.target = Some(target);
        self.follow_excluded();
    }

    pub(super) fn disconnect_playback(&mut self) {
        self.cancel_switch();
        self.shared
            .playback
            .store(ptr::null_mut(), Ordering::Release);
        if let Some(playback) = self.outputs.first() {
            let _ = playback.stream.disconnect();
        }
        self.relink_at = None;
        self.target = None;
        self.publish(None, "");
    }
}
