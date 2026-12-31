//! Read-only USB volume probe (macOS and Linux). Prints the matched USB
//! outputs and the selected control's GET_CUR value. Never sends SET_CUR.
//! Run: `cargo run -p nf-devices --example usb_volume_probe`

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() {
    match nf_devices::usb_probe_report() {
        Ok(report) => print!("{report}"),
        Err(error) => eprintln!("probe failed: {error}"),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    eprintln!("usb_volume_probe runs on macOS and Linux only");
}
