//! The frames of a crash on Windows. A release ships no symbol file, so a frame
//! is written as its module and the offset in it. The maintainer turns these
//! into names with the symbols kept for that build (RELEASING.md).

use std::ffi::c_void;
use std::fmt;
use std::ptr;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::{ImageNtHeader, RtlCaptureStackBackTrace};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// More than a panic on a Tauri command thread is deep.
const DEPTH: usize = 128;

/// The return addresses of one thread's stack.
pub struct Stack(Vec<usize>);

impl Stack {
    /// Takes the addresses only; names and offsets come when the report is written.
    pub fn capture() -> Self {
        let mut frames = [ptr::null_mut::<c_void>(); DEPTH];
        // SAFETY: the slice gives its own length, and no hash is asked for.
        let count = unsafe { RtlCaptureStackBackTrace(0, &mut frames, None) };
        Self(
            frames[..usize::from(count).min(DEPTH)]
                .iter()
                .map(|frame| frame.addr())
                .collect(),
        )
    }
}

/// The module that holds `address`: where it is loaded, and its file name
/// without the folder.
fn module_of(address: usize) -> Option<(HMODULE, String)> {
    let mut module = HMODULE::default();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let inside = PCWSTR(ptr::without_provenance(address));
    // SAFETY: with FROM_ADDRESS the "name" is only an address, which is not read.
    unsafe { GetModuleHandleExW(flags, inside, &raw mut module) }.ok()?;
    let mut path = [0_u16; 1024];
    // SAFETY: `module` is a loaded module and the slice gives its own length.
    let length = unsafe { GetModuleFileNameW(Some(module), &mut path) } as usize;
    let path = String::from_utf16_lossy(&path[..length.min(path.len())]);
    let name = path.rsplit('\\').next().filter(|name| !name.is_empty())?;
    Some((module, name.to_string()))
}

/// What tells one build of a module from another: its link time and size, as
/// symbol servers name it.
fn build_of(module: HMODULE) -> Option<String> {
    // SAFETY: `module` is the base of a loaded image; the call only reads its headers.
    let headers = unsafe { ImageNtHeader(module.0) };
    // SAFETY: a non-null result points into the loaded image's headers.
    let headers = unsafe { headers.as_ref() }?;
    let (time, size) = (
        headers.FileHeader.TimeDateStamp,
        headers.OptionalHeader.SizeOfImage,
    );
    Some(format!("{time:08X}{size:x}"))
}

impl fmt::Display for Stack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // This code is in the program, so its module is the program's.
        if let Some((module, name)) = module_of((module_of as *const ()).addr()) {
            if let Some(build) = build_of(module) {
                writeln!(f, "Build: {name} {build}")?;
            }
        }
        for (number, address) in self.0.iter().enumerate() {
            // A return address is the instruction after the call.
            let call = address.saturating_sub(1);
            match module_of(call) {
                Some((module, name)) => {
                    writeln!(f, "{number:4}: {name}+{:#x}", call - module.0.addr())?;
                }
                None => writeln!(f, "{number:4}: {call:#x}")?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_name_the_program_and_an_offset_inside_it() {
        let exe = std::env::current_exe().expect("exe");
        let exe = exe
            .file_name()
            .and_then(|name| name.to_str())
            .expect("name");
        let text = Stack::capture().to_string();
        assert!(text.starts_with(&format!("Build: {exe} ")), "{text}");
        let (module, _) = module_of((module_of as *const ()).addr()).expect("own module");
        // SAFETY: as in `build_of`.
        let headers = unsafe { ImageNtHeader(module.0).as_ref() }.expect("headers");
        let size = headers.OptionalHeader.SizeOfImage as usize;
        let ours = format!(": {exe}+0x");
        let offsets: Vec<usize> = text
            .lines()
            .filter_map(|line| line.split_once(&ours))
            .map(|(_, offset)| usize::from_str_radix(offset, 16).expect("hex"))
            .collect();
        assert!(!offsets.is_empty(), "{text}");
        assert!(offsets.iter().all(|offset| *offset < size), "{text}");
    }
}
