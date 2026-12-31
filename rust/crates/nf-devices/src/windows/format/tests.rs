use super::*;
use crate::service::DeviceBackend;
use crate::shared_format::{INT16, INT24_IN_32};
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
    assert!(
        !crate::windows::output_playing(&uid).expect("sessions"),
        "{uid} is playing"
    );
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

/// A `KSMULTIPLE_ITEM` list as the audio engine sends it.
fn engine_list(formats: &[WAVEFORMATEXTENSIBLE]) -> Vec<u8> {
    let mut list = vec![0_u8; 8];
    list[4..].copy_from_slice(&u32::try_from(formats.len()).unwrap().to_le_bytes());
    for format in formats {
        // KSDATAFORMAT: its size, then SubFormat at 32 of its 64 bytes.
        let mut entry = vec![0_u8; 64 + size_of::<WAVEFORMATEXTENSIBLE>()];
        let size = u32::try_from(entry.len()).unwrap();
        entry[..4].copy_from_slice(&size.to_le_bytes());
        // SAFETY: the entry has room for both, and the sources are whole values.
        unsafe {
            let subtype = format.SubFormat;
            ptr::copy_nonoverlapping(ptr::from_ref(&subtype).cast(), entry[32..].as_mut_ptr(), 16);
            ptr::copy_nonoverlapping(
                ptr::from_ref(format).cast(),
                entry[64..].as_mut_ptr(),
                size_of::<WAVEFORMATEXTENSIBLE>(),
            );
        }
        list.extend(entry);
        list.resize(list.len().next_multiple_of(8), 0);
    }
    list
}

#[test]
fn the_engine_list_is_read_for_this_channel_count() {
    let mut compressed = wave(48_000, 2, 3, INT16);
    compressed.SubFormat = GUID::from_u128(0x00000092_0000_0010_8000_00aa00389b71);
    let list = engine_list(&[
        wave(48_000, 2, 3, INT16),
        wave(96_000, 8, 0x63f, INT16),
        compressed,
        wave(96_000, 2, 3, INT24_IN_32),
    ]);
    let pair = |rate, sample| Pair { rate, sample };
    let stereo = [pair(48_000, INT16), pair(96_000, INT24_IN_32)];
    assert_eq!(engine::parse(&list, 2), stereo);
    // Cut short in the last entry: what is whole still counts.
    assert_eq!(engine::parse(&list[..list.len() - 16], 2), stereo[..1]);
    assert_eq!(engine::parse(&[], 2), []);
}
