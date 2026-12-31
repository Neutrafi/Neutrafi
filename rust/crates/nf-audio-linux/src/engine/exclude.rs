//! Excluded apps keep their original sound. While Neutrafi runs, their streams
//! are pinned past its sink, to the output that it plays to, and follow it to
//! the next one. A pin that the user made to another output stays. The session
//! manager saves no output for such a pin, and on stop it goes away.

use super::apps::{Moved, SERIAL_TYPE};
use super::State;
use crate::graph::{base_name, points_to_neutrafi, Graph, Target};
use std::collections::BTreeSet;

/// `target.node` for "no output of its own": then the session manager saves none
/// for the app.
const NO_SINK: i64 = -1;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Pass {
    /// Pin the stream to the output the sound plays on.
    Pin,
    /// The user pinned it somewhere: leave it there.
    Leave,
    Keep,
}

/// What to do with the stream of an excluded app. `current` is its
/// `target.object`, `ours` the one the engine wrote, `wanted` the serial of the
/// output the sound plays on.
pub(super) fn pass(
    current: Option<&str>,
    ours: Option<&str>,
    pinned_elsewhere: bool,
    wanted: &str,
) -> Pass {
    let mine = ours.is_some() && current == ours;
    match (mine, pinned_elsewhere) {
        (false, true) => Pass::Leave,
        _ if mine && current == Some(wanted) => Pass::Keep,
        _ => Pass::Pin,
    }
}

/// Identifiers compare without their case, as everywhere in the Apps list.
pub(super) fn keys(apps: Vec<String>) -> BTreeSet<String> {
    apps.iter().map(|app| app.to_lowercase()).collect()
}

impl State {
    pub(super) fn set_excluded(&mut self, apps: Vec<String>) {
        self.excluded = keys(apps);
        self.reconcile_all();
        self.publish_streams();
    }

    pub(super) fn is_excluded(&self, id: u32) -> bool {
        self.is_excluded_in(&self.graph.borrow(), id)
    }

    pub(super) fn is_excluded_in(&self, graph: &Graph, id: u32) -> bool {
        graph
            .app(id)
            .is_some_and(|app| self.excluded.contains(&app.to_lowercase()))
    }

    /// Brings the streams of excluded apps to the output the sound plays on.
    pub(super) fn follow_excluded(&mut self) {
        let ids: Vec<u32> = {
            let graph = self.graph.borrow();
            graph
                .streams()
                .filter(|&id| self.is_excluded_in(&graph, id))
                .collect()
        };
        for id in ids {
            self.reconcile(id);
        }
    }

    /// Keeps the stream of an excluded app past Neutrafi.
    pub(super) fn pass_by(&mut self, id: u32) {
        // Moved into Neutrafi before: back to the output it had.
        if self.moves.contains_key(&id) && !self.passes_by(id) {
            self.restore_stream(id);
        }
        let (serial, sink, current, elsewhere, name, own_sink) = {
            let graph = self.graph.borrow();
            let Some(sink) = self.target.as_deref().and_then(|name| graph.sink(name)) else {
                return;
            };
            let Some(serial) = sink.serial else { return };
            (
                serial.to_string(),
                base_name(&sink.name).to_owned(),
                graph.target(id).cloned(),
                graph.pinned_elsewhere(id),
                graph.stream_name(id).unwrap_or_default().to_owned(),
                graph.neutrafi_serial(),
            )
        };
        let value = current.as_ref().map(|(_, value)| value.as_str());
        let ours = self.moves.get(&id).and_then(|moved| moved.past.clone());
        match pass(value, ours.as_deref(), elsewhere, &serial) {
            Pass::Keep => {}
            Pass::Leave => self.forget(id),
            Pass::Pin => {
                let previous: Option<Target> =
                    current.filter(|(_, value)| !points_to_neutrafi(value, own_sink));
                let moved = self.moves.entry(id).or_insert_with(|| Moved {
                    previous,
                    sink: sink.clone(),
                    name,
                    released: false,
                    past: None,
                });
                moved.sink = sink;
                moved.past = Some(serial.clone());
                if let Err(err) = self.save_restore() {
                    self.moves.remove(&id);
                    tracing::warn!(%err, id, "could not save the restore file; stream stays put");
                    return;
                }
                let target = (SERIAL_TYPE.to_owned(), serial);
                if let Err(err) = self.write_target(id, Some(target), Some(NO_SINK)) {
                    self.forget(id);
                    tracing::warn!(%err, id, "could not keep a stream past neutrafi");
                }
            }
        }
    }

    /// Takes the engine's pin off the stream of an excluded app, unless the user
    /// has moved it since.
    pub(super) fn let_go(&mut self, id: u32) {
        let Some(moved) = self.moves.get(&id) else {
            return;
        };
        let current = self
            .graph
            .borrow()
            .target(id)
            .map(|(_, value)| value.clone());
        if current == moved.past {
            let previous = moved.previous.clone();
            if let Err(err) = self.write_target(id, previous, None) {
                tracing::warn!(%err, id, "could not let a stream go");
                return;
            }
        }
        self.forget(id);
    }
}

#[cfg(test)]
mod tests {
    use super::{pass, Pass};

    #[test]
    fn an_excluded_stream_is_pinned_to_the_output_in_use() {
        assert_eq!(pass(None, None, false, "7"), Pass::Pin);
        // It follows the default, or was pinned to Neutrafi or a sink that is gone.
        assert_eq!(pass(Some("-1"), None, false, "7"), Pass::Pin);
        // The sound moved to another output.
        assert_eq!(pass(Some("5"), Some("5"), true, "7"), Pass::Pin);
        // The new metadata of a restarted session manager is empty.
        assert_eq!(pass(None, Some("7"), false, "7"), Pass::Pin);
        assert_eq!(pass(Some("7"), Some("7"), true, "7"), Pass::Keep);
    }

    #[test]
    fn a_pin_of_the_user_stays() {
        assert_eq!(pass(Some("9"), None, true, "7"), Pass::Leave);
        assert_eq!(pass(Some("9"), Some("7"), true, "7"), Pass::Leave);
        // Pinned by hand by the old key only.
        assert_eq!(pass(None, Some("7"), true, "7"), Pass::Leave);
    }
}
