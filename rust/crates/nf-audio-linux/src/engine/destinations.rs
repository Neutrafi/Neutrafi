//! The further outputs of a group. Each has a pair of streams of its own: a
//! capture of the monitor of the `neutrafi` sink and a playback stream to its
//! output, with its own processor. The pair works as the one of the first output
//! does, so it uses the same callbacks and fades. PipeWire adapts the clocks.
//!
//! The capture is in a link group of its own and only ever goes to the Neutrafi
//! sink, and the playback never goes to it: no loop can form.

use super::playback::{FADE_CHECK, FADE_TIME, RELINKS, RELINK_AFTER};
use super::{OutputCallback, State};
use crate::graph::{base_name, check_target};
use crate::rt::{Fade, Render, Shared};
use crate::streams::{
    capture_flags, capture_listener, connect_with_format, destination_props, monitor_props,
    playback_channels, playback_flags, playback_listener, set_target,
};
use crate::{LinuxAudioError, StereoProcessor, GROUP_NODE_NAME, SINK_NODE_NAME};
use pipewire::spa::utils::Direction;
use pipewire::stream::{StreamListener, StreamRc, StreamState};
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A further output of a group.
pub struct Destination {
    /// The node name of the output.
    pub output: String,
    pub processor: Box<dyn StereoProcessor>,
}

/// The streams of one destination.
struct Pair {
    // Before the streams, which they must not outlive.
    _listeners: [StreamListener<()>; 2],
    capture: StreamRc,
    playback: StreamRc,
    channels: Arc<AtomicU32>,
    shared: Arc<Shared>,
    /// The node name, without a duplicate suffix.
    output: String,
    connected: bool,
    /// How often it was lost since it last streamed.
    tries: u32,
    retry_at: Option<Instant>,
}

impl Pair {
    fn disconnect(&mut self) {
        self.shared
            .playback
            .store(ptr::null_mut(), Ordering::Release);
        let _ = self.playback.disconnect();
        let _ = self.capture.disconnect();
        self.shared
            .capture
            .store(ptr::null_mut(), Ordering::Release);
        self.connected = false;
    }

    fn lost(&self) -> bool {
        let gone = |stream: &StreamRc| {
            matches!(
                stream.state(),
                StreamState::Error(_) | StreamState::Unconnected
            )
        };
        gone(&self.playback) || gone(&self.capture)
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        self.disconnect();
    }
}

pub(super) struct Destinations {
    /// The output the group plays on first.
    first: String,
    pairs: Vec<Pair>,
    /// Pairs that fade out and then go.
    leaving: Vec<(Pair, Instant)>,
    on_destination: Option<OutputCallback>,
    /// Those of the start, until it is complete and the rate is known.
    at_start: (String, Vec<Destination>),
    /// Numbers the link groups.
    made: usize,
}

impl Destinations {
    pub(super) fn new(
        on_destination: Option<OutputCallback>,
        at_start: (String, Vec<Destination>),
    ) -> Self {
        Self {
            first: String::new(),
            pairs: Vec::new(),
            leaving: Vec::new(),
            on_destination,
            at_start,
            made: 0,
        }
    }

    /// Ends all of them at once, for a stop.
    pub(super) fn stop(&mut self) {
        self.pairs.clear();
        self.leaving.clear();
    }

    /// When the engine has to act although nothing happens.
    pub(super) fn deadline(&self) -> Option<Instant> {
        let check = Instant::now() + FADE_CHECK;
        let leaving = self.leaving.iter().map(|(_, until)| (*until).min(check));
        let retries = self.pairs.iter().filter(|pair| !pair.connected);
        leaving
            .chain(retries.filter_map(|pair| pair.retry_at))
            .min()
    }
}

impl State {
    /// Connects the destinations of the start.
    pub(super) fn start_destinations(&mut self) {
        let (first, next) = std::mem::take(&mut self.destinations.at_start);
        self.set_destinations(first, next);
    }

    /// Replaces the destinations of the group. The ones before fade out.
    pub(super) fn set_destinations(&mut self, first: String, next: Vec<Destination>) {
        if self.stopping {
            return;
        }
        let until = Instant::now() + FADE_TIME;
        for pair in std::mem::take(&mut self.destinations.pairs) {
            // A silent one goes at once: a fade out would play it again.
            if pair.connected && pair.shared.fade() != Fade::Silent {
                pair.shared.set_fade(Fade::Out);
                self.destinations.leaving.push((pair, until));
            }
        }
        base_name(&first).clone_into(&mut self.destinations.first);
        for destination in next {
            match self.destination(destination) {
                Ok(pair) => self.destinations.pairs.push(pair),
                Err(err) => tracing::warn!(%err, "could not add an output to the group"),
            }
        }
    }

    /// The streams of `destination`, not connected yet.
    fn destination(&mut self, destination: Destination) -> Result<Pair, LinuxAudioError> {
        let output = base_name(&destination.output).to_owned();
        check_target(&output)?;
        let failed = |err: pipewire::Error| LinuxAudioError::PipeWire(err.to_string());
        let made = self.destinations.made;
        self.destinations.made += 1;
        let capture = StreamRc::new(
            self.core.clone(),
            "neutrafi-group-monitor",
            monitor_props(made),
        )
        .map_err(failed)?;
        let playback = StreamRc::new(
            self.core.clone(),
            GROUP_NODE_NAME,
            destination_props(made, &output),
        )
        .map_err(failed)?;
        let shared = Arc::new(Shared::new());
        let channels = Arc::new(AtomicU32::new(2));
        let render = Render::new(destination.processor, f64::from(self.rate));
        let listeners = [
            capture_listener(&capture, shared.clone(), |_, _| {}, |_, _, _| {})?,
            playback_listener(
                &playback,
                Arc::new(Mutex::new(render)),
                channels.clone(),
                shared.clone(),
                |_, _| {},
            )?,
        ];
        Ok(Pair {
            _listeners: listeners,
            capture,
            playback,
            channels,
            shared,
            output,
            connected: false,
            tries: 0,
            retry_at: None,
        })
    }

    /// Whether the destination on `output` can play now.
    fn destination_may_play(&self, output: &str) -> bool {
        // The sound can move from the first output to this one by itself, such
        // as when that one is unplugged. It is heard there then, and not twice.
        let taken = output != self.destinations.first
            && [self.target.as_deref(), self.wanted().as_deref()].contains(&Some(output));
        let graph = self.graph.borrow();
        self.live
            && !self.recovering
            && !self.stopping
            && !taken
            && graph.has_usable(output)
            && graph.sink(SINK_NODE_NAME).is_some()
    }

    /// Connects what can play now and disconnects what cannot. Called after
    /// everything that happens, so it needs no events of its own.
    pub(super) fn sync_destinations(&mut self) {
        let now = Instant::now();
        // The monitor does not carry the mute of the sink.
        let muted = self.volume.borrow().muted();
        self.destinations
            .leaving
            .retain(|(pair, until)| *until > now && pair.shared.fade() != Fade::Silent);
        let mut pairs = std::mem::take(&mut self.destinations.pairs);
        for pair in &mut pairs {
            if pair.shared.faulted.load(Ordering::Relaxed) {
                self.shared.group_faulted.store(true, Ordering::Relaxed);
            }
            if !self.destination_may_play(&pair.output) {
                if pair.connected {
                    pair.disconnect();
                }
                (pair.tries, pair.retry_at) = (0, None);
                continue;
            }
            if pair.connected {
                if pair.lost() {
                    pair.disconnect();
                    pair.tries += 1;
                    pair.retry_at = (pair.tries <= RELINKS).then(|| now + RELINK_AFTER);
                    continue;
                }
                if matches!(pair.playback.state(), StreamState::Streaming) {
                    pair.tries = 0;
                }
                match (muted, pair.shared.fade()) {
                    (true, Fade::Play | Fade::In) => pair.shared.set_fade(Fade::Out),
                    (false, Fade::Out | Fade::Silent) => pair.shared.set_fade(Fade::In),
                    _ => {}
                }
                // The output said how many channels it has: connect again.
                if pair.channels.load(Ordering::Relaxed) == self.channels_of(&pair.output) {
                    continue;
                }
                pair.disconnect();
            }
            let waits = pair.retry_at.is_some_and(|at| at > now);
            if waits || pair.tries > RELINKS {
                continue;
            }
            pair.retry_at = None;
            if let Err(err) = self.connect_destination(pair) {
                tracing::warn!(%err, output = %pair.output, "could not play on an output of the group");
                pair.disconnect();
                pair.tries += 1;
                pair.retry_at = (pair.tries <= RELINKS).then(|| now + RELINK_AFTER);
            }
        }
        self.destinations.pairs = pairs;
    }

    fn channels_of(&self, output: &str) -> u32 {
        let graph = self.graph.borrow();
        playback_channels(graph.sink(output).map_or(0, |sink| sink.channels))
    }

    fn connect_destination(&self, pair: &mut Pair) -> Result<(), LinuxAudioError> {
        if let Some(on_destination) = &self.destinations.on_destination {
            on_destination(&pair.output);
        }
        let (output, sink) = {
            let graph = self.graph.borrow();
            (
                graph.full_name(&pair.output),
                graph.full_name(SINK_NODE_NAME),
            )
        };
        let channels = self.channels_of(&pair.output);
        set_target(&pair.playback, &output)?;
        set_target(&pair.capture, &sink)?;
        pair.channels.store(channels, Ordering::Release);
        connect_with_format(
            &pair.playback,
            Direction::Output,
            playback_flags(),
            self.rate,
            channels,
        )?;
        let muted = self.volume.borrow().muted();
        pair.shared
            .set_fade(if muted { Fade::Silent } else { Fade::In });
        pair.shared
            .capture
            .store(pair.capture.as_raw_ptr(), Ordering::Release);
        pair.shared
            .playback
            .store(pair.playback.as_raw_ptr(), Ordering::Release);
        connect_with_format(
            &pair.capture,
            Direction::Input,
            capture_flags(),
            self.rate,
            2,
        )?;
        pair.connected = true;
        Ok(())
    }
}
