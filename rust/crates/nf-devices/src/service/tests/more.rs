//! The monitor's stop hook runs exactly once.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

#[test]
fn passive_monitor_delivers_events_and_drops_quietly() {
    let (sender, receiver) = mpsc::channel();
    let monitor = DeviceMonitor::passive(receiver);
    sender.send(DeviceEvent::DefaultInput).unwrap();
    assert_eq!(monitor.receiver.try_recv(), Ok(DeviceEvent::DefaultInput));
    drop(monitor);
    assert!(sender.send(DeviceEvent::Devices).is_err());
}

#[test]
fn monitor_runs_its_stop_hook_exactly_once_on_drop() {
    let stops = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&stops);
    let (_sender, receiver) = mpsc::channel();
    let monitor = DeviceMonitor::new(receiver, move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(stops.load(Ordering::SeqCst), 0);
    drop(monitor);
    assert_eq!(stops.load(Ordering::SeqCst), 1);
}
