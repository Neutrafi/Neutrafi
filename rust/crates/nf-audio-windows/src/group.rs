//! The further outputs of a group. Apps play to the default output, whose effect
//! corrects them. The engine records that sound before the effect, through a
//! process loopback that leaves our own process tree out, and plays it on each
//! further output, whose own effect corrects it there.
//!
//! This file holds what needs no device: how much each output buffers, how its
//! rate follows its clock, and its fades. The Windows calls are in `native`.

#[cfg(windows)]
mod native;
#[cfg(test)]
mod tests;

#[cfg(windows)]
pub use native::{windows_build, GroupEngine, GroupError};

/// The oldest Windows that is offered groups: 10, version 2004. Microsoft
/// documents the process loopback from build 20348, but it is reported to work
/// from here on. Where it does not, the start fails and says so.
pub const MIN_BUILD: u32 = 19041;

/// Audio held ready on a further output, in milliseconds. It covers a late
/// wake-up of the engine and is most of the delay of that output.
pub const CUSHION_MS: u32 = 30;
/// A fill above this many cushions is cut back at once, so the delay is bounded.
const MOST_CUSHIONS: u32 = 3;
/// The most the rate of an output is pulled: 1000 ppm, under two cents.
const MOST_PULL: f64 = 0.001;
/// The fill is read with a period of noise on it, so it is smoothed this long.
const SMOOTH_SECONDS: f64 = 2.0;
/// The controller, critically damped at 0.05 rad/s: a drift of 200 ppm moves
/// the fill by about 1.5 ms before the rate has caught up.
const GAIN: f64 = 0.1;
const INTEGRAL_GAIN: f64 = 0.0025;
/// Length of a fade and of a change of level.
const RAMP_MS: u32 = 30;

/// One further output of a group.
#[derive(Clone, Debug, PartialEq)]
pub struct Destination {
    /// The endpoint ID.
    pub id: String,
    /// The linear level of its trim; 0 while muted.
    pub gain: f32,
}

/// Why an output of the group does not play now. `None` while it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestinationStatus {
    pub id: String,
    pub problem: Option<String>,
}

/// What to write to an output for one piece of recorded sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    /// Frames of silence to write first.
    pub silence: u32,
    /// Frames of the piece to write after it, from its start.
    pub take: u32,
}

/// Keeps the buffer of one output near its cushion. The recording and the output
/// run from two clocks, so the output's rate follows: more while the buffer
/// fills, less while it empties.
#[derive(Debug)]
pub struct Pacer {
    rate: u32,
    target: u32,
    started: bool,
    smoothed: f64,
    integral: f64,
    pull: f64,
}

impl Pacer {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        let target = rate * CUSHION_MS / 1000;
        Self {
            rate,
            target,
            started: false,
            smoothed: f64::from(target),
            integral: 0.0,
            pull: 0.0,
        }
    }

    /// `queued` frames still wait in the output, and `recorded` more came in.
    pub fn feed(&mut self, queued: u32, recorded: u32) -> Feed {
        if recorded == 0 {
            // Ran dry: the next sound gets a new cushion.
            self.started &= queued > 0;
            return Feed::default();
        }
        if !self.started || queued == 0 {
            self.started = true;
            self.smoothed = f64::from(self.target);
            return Feed {
                silence: self.target.saturating_sub(queued + recorded),
                take: recorded.min(self.target.saturating_sub(queued)),
            };
        }
        let fill = queued + recorded;
        if fill > self.target * MOST_CUSHIONS {
            // More than the rate can take back, such as after a stall.
            self.smoothed = f64::from(self.target);
            return Feed {
                silence: 0,
                take: recorded.min(self.target.saturating_sub(queued)),
            };
        }
        self.follow(fill, recorded);
        Feed {
            silence: 0,
            take: recorded,
        }
    }

    fn follow(&mut self, fill: u32, recorded: u32) {
        let seconds = f64::from(recorded) / f64::from(self.rate);
        self.smoothed += (f64::from(fill) - self.smoothed) * seconds / (SMOOTH_SECONDS + seconds);
        let error = (self.smoothed - f64::from(self.target)) / f64::from(self.rate);
        let integral = self.integral + error * seconds;
        let pull = GAIN * error + INTEGRAL_GAIN * integral;
        // At the limit the integral stays, so it does not run away.
        if pull.abs() <= MOST_PULL {
            self.integral = integral;
        }
        self.pull = pull.clamp(-MOST_PULL, MOST_PULL);
    }

    /// The rate to give the output now, in frames of the recording per second.
    #[must_use]
    pub fn rate(&self) -> f64 {
        f64::from(self.rate) * (1.0 + self.pull)
    }
}

/// The level of one output. It moves to a new one in a straight line.
#[derive(Debug)]
pub struct Level {
    now: f32,
    step: f32,
    target: f32,
}

impl Level {
    /// Starts silent, so the first sound fades in.
    #[must_use]
    pub fn new() -> Self {
        Self {
            now: 0.0,
            step: 0.0,
            target: 0.0,
        }
    }

    pub fn aim(&mut self, target: f32, rate: u32) {
        let target = if target.is_finite() {
            target.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if (target - self.target).abs() > f32::EPSILON {
            self.target = target;
            self.step = (target - self.now) / (rate * RAMP_MS / 1000).max(1) as f32;
        }
    }

    /// Copies the stereo frames of `from` to `to` at this level.
    pub fn apply(&mut self, from: &[f32], to: &mut [f32]) {
        for (out, sound) in to
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(from.as_chunks::<2>().0)
        {
            self.now += self.step;
            if (self.step >= 0.0 && self.now >= self.target)
                || (self.step < 0.0 && self.now <= self.target)
            {
                self.now = self.target;
                self.step = 0.0;
            }
            for (out, sound) in out.iter_mut().zip(sound) {
                *out = sound * self.now;
            }
        }
    }

    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.now == 0.0 && self.target == 0.0
    }
}

impl Default for Level {
    fn default() -> Self {
        Self::new()
    }
}

/// What the output `id` plays of the recorded sound. Nothing as the default
/// output, where apps play directly and it would be heard twice, and nothing
/// while the default output is muted.
#[must_use]
pub fn level_of(destination: &Destination, default: Option<&str>, default_muted: bool) -> f32 {
    let taken = default.is_some_and(|id| id.eq_ignore_ascii_case(&destination.id));
    if taken || default_muted {
        0.0
    } else {
        destination.gain
    }
}
