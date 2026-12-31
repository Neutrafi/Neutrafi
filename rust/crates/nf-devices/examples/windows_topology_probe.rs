//! Read-only Windows volume probe. Prints each output with its volume, every
//! DeviceTopology subunit of its filters and the MIDI ports. Changes nothing.
//! Run: `cargo run -p nf-devices --example windows_topology_probe`

#[cfg(windows)]
fn main() {
    match nf_devices::topology_probe_report() {
        Ok(report) => print!("{report}"),
        Err(error) => eprintln!("probe failed: {error}"),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("windows_topology_probe runs on Windows only");
}
