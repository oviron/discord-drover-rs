//! Takes the place of Discord's root launcher, which Discord Drover keeps as `Discord_orig.exe`:
//! starts it with the hook DLL loaded and passes its exit code on.
//!
//! Phoenix loads libraries from System32 only, so a DLL beside its executable is not enough; it is
//! injected here and then into every child process by the DLL itself.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod windows_main;

fn main() {
    #[cfg(windows)]
    windows_main::run();
}
