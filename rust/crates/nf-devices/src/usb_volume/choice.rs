//! Which Feature Units can carry the volume of a device's output: the graph
//! walk over a parsed [`Topology`].

use super::{Topology, Unit, UnitKind, USB_STREAMING_TERMINAL};
use std::cmp::Reverse;

/// Units reachable from `start` with their distance in hops. Breadth first and
/// each unit once, so cycles and fan-out end.
fn reach(start: Vec<u8>, next: impl Fn(u8) -> Vec<u8>) -> Vec<(u8, usize)> {
    let mut seen: Vec<(u8, usize)> = Vec::new();
    for id in start {
        if !seen.iter().any(|(known, _)| *known == id) {
            seen.push((id, 0));
        }
    }
    let mut at = 0;
    while let Some(&(id, depth)) = seen.get(at) {
        for found in next(id) {
            if !seen.iter().any(|(known, _)| *known == found) {
                seen.push((found, depth + 1));
            }
        }
        at += 1;
    }
    seen
}

fn contains(reached: &[(u8, usize)], id: u8) -> bool {
    reached.iter().any(|(known, _)| *known == id)
}

impl Topology {
    fn terminals(&self, kind: UnitKind, wanted: impl Fn(u16) -> bool) -> Vec<u8> {
        self.units
            .iter()
            .filter(|unit| unit.kind == kind && unit.terminal_type.is_some_and(&wanted))
            .map(|unit| unit.id)
            .collect()
    }

    /// Every output terminal that is not a USB one (high byte 0x01): speakers,
    /// headphones, headsets, line, S/PDIF and embedded outputs.
    fn outputs(&self) -> Vec<u8> {
        self.terminals(UnitKind::Output, |t| t >> 8 != 0x01)
    }

    /// The USB-streaming input terminals of the interfaces in `streams`, or all
    /// of them when none of those interfaces plays.
    fn inputs(&self, streams: &[u8]) -> Vec<u8> {
        let all = self.terminals(UnitKind::Input, |t| t == USB_STREAMING_TERMINAL);
        let linked: Vec<u8> = all
            .iter()
            .copied()
            .filter(|terminal| {
                self.stream_links
                    .iter()
                    .any(|(interface, link)| link == terminal && streams.contains(interface))
            })
            .collect();
        if linked.is_empty() {
            all
        } else {
            linked
        }
    }

    fn upstream(&self, id: u8) -> Vec<(u8, usize)> {
        reach(vec![id], |id| {
            self.unit(id)
                .map(|unit| unit.sources.clone())
                .unwrap_or_default()
        })
    }

    fn downstream(&self, start: Vec<u8>, pass: impl Fn(&Unit) -> bool) -> Vec<(u8, usize)> {
        reach(start, |id| {
            self.units
                .iter()
                .filter(|unit| unit.sources.contains(&id) && pass(unit))
                .map(|unit| unit.id)
                .collect()
        })
    }

    /// Unit IDs on the playback path: downstream of a USB-Streaming input
    /// terminal and upstream of an output. Capture paths and input-monitoring
    /// branches (microphone to speaker) are excluded.
    pub fn playback_path(&self) -> Vec<u8> {
        let played = self.downstream(self.inputs(&[]), |_| true);
        let mut path: Vec<u8> = self
            .outputs()
            .into_iter()
            .flat_map(|output| self.upstream(output))
            .map(|(id, _)| id)
            .filter(|id| contains(&played, *id))
            .collect();
        path.sort_unstable();
        path.dedup();
        path
    }

    /// A unit on the monitor mixer's bus: every way from it to an output goes
    /// through an extension unit, and a Feature Unit without a volume sits
    /// nearer to the output. It sets a part of the mix, not the output.
    fn is_mix_bus(&self, id: u8) -> bool {
        let path = self.playback_path();
        let after: Vec<&Unit> = self
            .downstream(vec![id], |_| true)
            .into_iter()
            .skip(1)
            .filter_map(|(found, _)| self.unit(found))
            .filter(|unit| path.contains(&unit.id))
            .collect();
        let mixes = |unit: &Unit| unit.kind == UnitKind::Mixer;
        let mixed = after.iter().any(|unit| mixes(unit))
            || self
                .upstream(id)
                .iter()
                .any(|(found, _)| self.unit(*found).is_some_and(mixes));
        let around = self.downstream(vec![id], |unit| unit.kind != UnitKind::Extension);
        mixed
            && !self
                .outputs()
                .iter()
                .any(|output| contains(&around, *output))
            && after.iter().any(|unit| {
                unit.kind == UnitKind::Feature
                    && !unit.master_volume
                    && unit.channel_volumes.is_empty()
            })
    }

    /// The Feature Units that can set the volume of what the interfaces in
    /// `streams` play, best first, each with the channels to write. Best: the
    /// most outputs covered, then the nearest to an output, then a master.
    pub fn volume_units(&self, streams: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let played = self.downstream(self.inputs(streams), |_| true);
        let outputs: Vec<Vec<(u8, usize)>> = self
            .outputs()
            .into_iter()
            .map(|output| self.upstream(output))
            .collect();
        let mut found: Vec<_> = self
            .units
            .iter()
            .filter(|unit| unit.kind == UnitKind::Feature && contains(&played, unit.id))
            .filter_map(|unit| {
                let has = |channel| unit.channel_volumes.contains(&channel);
                // Without a master, a stereo unit needs both sides.
                let channels = if unit.master_volume {
                    vec![0]
                } else if has(1) && (has(2) || unit.channel_count == 1) {
                    unit.channel_volumes.clone()
                } else {
                    return None;
                };
                let depths: Vec<usize> = outputs
                    .iter()
                    .filter_map(|up| up.iter().find(|(id, _)| *id == unit.id))
                    .map(|(_, depth)| *depth)
                    .collect();
                let nearest = *depths.iter().min()?;
                if self.is_mix_bus(unit.id) {
                    return None;
                }
                let order = (Reverse(depths.len()), nearest, !unit.master_volume, unit.id);
                Some((order, (unit.id, channels)))
            })
            .collect();
        found.sort_by_key(|(order, _)| *order);
        found.into_iter().map(|(_, unit)| unit).collect()
    }
}
