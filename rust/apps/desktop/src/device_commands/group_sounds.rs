//! The sound of each output of a running group, for macOS and Linux. The first
//! destination plays as the output that plays does. Each further one has a chain
//! of its own, which gets what its output sounds like and follows its changes.

use super::GroupTarget;
use crate::app_state::LiveEqProcessor;
use crate::correction_commands::CorrectionControl;
#[cfg(target_os = "linux")]
use nf_audio_linux::StereoProcessor;
#[cfg(target_os = "macos")]
use nf_audio_macos::StereoProcessor;
use nf_live::{build_live_chain, LiveChainPublisher, LiveParams, SoftwareVolume};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

/// Several changes in a row become one.
const SETTLE: Duration = Duration::from_millis(30);

/// A processor with a level of its own behind it: the trim and mute of its
/// destination on Linux, the software volume of the group on macOS.
pub(crate) struct Leveled<P> {
    inner: P,
    gain: SoftwareVolume,
}

impl<P: StereoProcessor> Leveled<P> {
    pub(super) fn new(inner: P, gain: SoftwareVolume) -> Self {
        Self { inner, gain }
    }
}

impl<P: StereoProcessor> StereoProcessor for Leveled<P> {
    fn prepare(&mut self, sample_rate: f64, max_frames: usize) {
        self.inner.prepare(sample_rate, max_frames);
        self.gain.prepare(sample_rate);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.inner.process(input, output, frames);
        self.gain.apply(&mut output[..frames * 2]);
    }

    fn channels(&self) -> [u16; 2] {
        self.inner.channels()
    }

    fn latency(&self) -> usize {
        self.inner.latency()
    }

    fn volume(&self) -> f32 {
        self.inner.volume() * self.gain.target()
    }
}

/// The chain of one destination as the engine has it.
struct Chain {
    route_id: String,
    publisher: LiveChainPublisher,
    plays: LiveParams,
}

pub(super) struct GroupSounds {
    control: Arc<Mutex<CorrectionControl>>,
    /// Every destination, the one the group plays on first at the front.
    pub(super) targets: Vec<GroupTarget>,
    chains: Vec<Chain>,
}

fn sound_of(control: &Mutex<CorrectionControl>, target: &GroupTarget) -> LiveParams {
    control
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .destination_params(&target.device_uid, target.route)
}

impl GroupSounds {
    pub(super) fn new(targets: Vec<GroupTarget>, control: Arc<Mutex<CorrectionControl>>) -> Self {
        Self {
            control,
            targets,
            chains: Vec::new(),
        }
    }

    /// New chains at `rate` for every destination but the first, each with what
    /// it plays now or why it cannot.
    pub(super) fn chains(
        &mut self,
        rate: u32,
    ) -> Vec<(GroupTarget, Result<LiveEqProcessor, String>)> {
        self.chains.clear();
        let mut built = Vec::new();
        for target in self.targets.iter().skip(1) {
            let plays = sound_of(&self.control, target);
            let chain = build_live_chain(&plays, rate).map(|(chain, publisher)| {
                self.chains.push(Chain {
                    route_id: target.route_id.clone(),
                    publisher,
                    plays,
                });
                LiveEqProcessor::from_chain(chain)
            });
            built.push((target.clone(), chain));
        }
        built
    }

    /// Gives each chain what its output sounds like now, when that changed.
    pub(super) fn publish(&mut self) {
        for chain in &mut self.chains {
            let target = self.targets.iter().find(|t| t.route_id == chain.route_id);
            let Some(target) = target else {
                continue;
            };
            let plays = sound_of(&self.control, target);
            if plays == chain.plays {
                continue;
            }
            match chain.publisher.publish(&plays) {
                Ok(()) => chain.plays = plays,
                Err(error) => tracing::error!(
                    "group playback: {} keeps its old sound: {error}",
                    target.device_uid
                ),
            }
        }
    }
}

/// The sound of some output changed. It can be called while the correction is
/// locked, so another thread takes it from there.
pub(crate) fn sound_changed() {
    static CHANGES: OnceLock<Sender<()>> = OnceLock::new();
    let changes = CHANGES.get_or_init(|| {
        let (sender, changes) = mpsc::channel();
        std::thread::spawn(move || {
            while changes.recv().is_ok() {
                std::thread::sleep(SETTLE);
                while changes.try_recv().is_ok() {}
                super::group_engine::publish_sounds();
            }
        });
        sender
    });
    let _ = changes.send(());
}

#[cfg(test)]
mod tests;
