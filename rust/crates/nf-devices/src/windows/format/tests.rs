use super::*;
use crate::service::DeviceBackend;
use crate::types::DeviceEvent;
use crate::windows::{render_device, with_enumerator, WindowsBackend};
use std::time::{Duration, Instant};

/// By hand, on an output that nobody listens to. Without `NF_FORMAT_OUTPUT`
/// it only lists the outputs:
/// `cargo test -p nf-devices real_output -- --ignored --nocapture`
#[test]
#[ignore = "changes the format of a real output"]
fn a_real_output_changes_and_comes_back() {
    let backend = WindowsBackend::new();
    let listing = Instant::now();
    let devices = backend.list_devices().expect("list");
    println!("first listing: {:?}", listing.elapsed());
    let listing = Instant::now();
    backend.list_devices().expect("list");
    println!("cached listing: {:?}", listing.elapsed());
    for device in &devices {
        println!(
            "{} {:?} default={} {} Hz {} ch rates={:?} reason={:?}\n  {:?}",
            device.uid,
            device.name,
            device.is_default_output,
            device.nominal_sample_rate,
            device.output_channels,
            device.available_sample_rates,
            device.sample_rate_reason,
            backend.output_format(&device.uid),
        );
    }
    let Ok(uid) = std::env::var("NF_FORMAT_OUTPUT") else {
        return;
    };
    with_enumerator(|enumerator| {
        let device = render_device(enumerator, &uid)?;
        let endpoint = DeviceEndpoint::open(&device, &uid)?;
        let started = Instant::now();
        let offered = shared_format::probe(&endpoint)?;
        println!("probe: {:?}, {offered:?}", started.elapsed());
        let (before, saved) = endpoint.read()?;
        println!("before: {before:?}");

        let monitor = backend.monitor()?;
        let other_rate = offered.iter().find(|pair| pair.rate != before.rate);
        let other_depth = offered
            .iter()
            .find(|pair| pair.rate == before.rate && pair.sample.bits != before.sample.bits);
        let mut failed = Vec::new();
        for pair in [other_rate, other_depth].into_iter().flatten() {
            let changed = if pair.rate == before.rate {
                let bits = u32::from(pair.sample.bits);
                backend.set_bit_depth(&uid, bits).map(drop)
            } else {
                backend
                    .set_sample_rate(&uid, f64::from(pair.rate))
                    .map(drop)
            };
            let during = endpoint.read().map(|(now, _)| now);
            println!("change to {pair}: {changed:?}\nduring: {during:?}");
            if changed.is_err() {
                // What Windows itself says, which the backend only logs.
                println!("Windows: {:?}", endpoint.write(&saved, *pair));
                failed.push(pair.to_string());
            }
            let restored = endpoint.restore(&saved);
            let (after, _) = endpoint.read()?;
            println!("restore: {restored:?}\nafter: {after:?}");
            assert_eq!(after, before, "the original format must be back");
        }
        let noticed =
            std::iter::from_fn(|| monitor.receiver.recv_timeout(Duration::from_secs(2)).ok())
                .any(|event| event == DeviceEvent::Devices);
        println!("the monitor noticed: {noticed}");
        assert!(failed.is_empty(), "Windows did not take {failed:?}");
        Ok(())
    })
    .expect("format");
}
