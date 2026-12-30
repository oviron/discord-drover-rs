//! End-to-end test of a built `drover.exe`:
//!
//! `drover-testhost <drover.exe> <drover-testhost.exe to play Discord>`
//!
//! Lays out a Discord installation whose programs are all copies of this one, installs drover into
//! it and starts the root launcher. The copies check what drover does to them and start each other
//! the way Discord's programs do; their failures come back as the launcher's exit code.

#[cfg(windows)]
mod checks;
#[cfg(windows)]
mod socks5_server;

fn main() {
    #[cfg(windows)]
    checks::main();
    #[cfg(not(windows))]
    eprintln!("this test runs on Windows only");
}
