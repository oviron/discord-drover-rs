use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use drover_common::inject::inject_dll;
use drover_common::launcher::is_native_launcher;
use drover_common::options::{DISCORD_ORIG_FILENAME, DLL_FILENAME};
use windows_sys::Win32::Foundation::{GetLastError, WAIT_OBJECT_0};
use windows_sys::Win32::System::Environment::GetCommandLineW;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, ExitProcess, GetExitCodeProcess, GetStartupInfoW, INFINITE,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

/// Discord's updater looks for this text in the root launcher.
#[used]
static CAPABILITY_MARKER: [u8; 38] = *b"discord-launcher-capability-version=2;";

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn exit(code: u32) -> ! {
    unsafe { ExitProcess(code) }
}

fn fail(text: &str, code: u32) -> ! {
    unsafe {
        MessageBoxW(
            core::ptr::null_mut(),
            wide(text).as_ptr(),
            wide("Discord Drover").as_ptr(),
            MB_ICONERROR | MB_OK,
        );
    }
    exit(code.max(1))
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}

pub fn run() -> ! {
    // Referenced so that the linker keeps it
    if unsafe { core::ptr::read_volatile(&raw const CAPABILITY_MARKER[0]) } == 0 {
        exit(1);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let root = exe.parent().unwrap_or(Path::new(""));
    let original = root.join(DISCORD_ORIG_FILENAME);
    let dll = root.join(DLL_FILENAME);
    if !is_native_launcher(&original) {
        fail(
            &format!(
                "{} is missing, unreadable, or invalid. Try again; if the problem persists, \
                 reinstall Discord and run Discord Drover again.",
                original.display()
            ),
            1,
        );
    }
    if !dll.is_file() {
        fail(&format!("{} is missing. Please run Discord Drover again.", dll.display()), 1);
    }

    unsafe {
        let mut startup: STARTUPINFOW = core::mem::zeroed();
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        GetStartupInfoW(&mut startup);
        // Handles are not inherited, so the ones named here would be invalid in the child
        startup.dwFlags &= !STARTF_USESTDHANDLES;
        startup.cbReserved2 = 0;
        startup.lpReserved2 = core::ptr::null_mut();

        let mut process: PROCESS_INFORMATION = core::mem::zeroed();
        let line = GetCommandLineW();
        let len = (0..).take_while(|&i| *line.add(i) != 0).count();
        let mut line = core::slice::from_raw_parts(line, len + 1).to_vec();
        let created = CreateProcessW(
            wide(&original).as_ptr(),
            line.as_mut_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            0,
            CREATE_SUSPENDED,
            core::ptr::null(),
            core::ptr::null(),
            &startup,
            &mut process,
        );
        if created == 0 {
            let error = last_error();
            fail(&format!("{} could not be started (error {error}).", original.display()), error);
        }
        if !inject_dll(process.hProcess, &dll) {
            TerminateProcess(process.hProcess, 1);
            fail(&format!("Could not load {} into Discord.", dll.display()), 1);
        }
        if ResumeThread(process.hThread) == u32::MAX {
            let error = last_error();
            TerminateProcess(process.hProcess, 1);
            fail(&format!("Discord could not be started (error {error})."), error);
        }
        let mut code = 0;
        if WaitForSingleObject(process.hProcess, INFINITE) != WAIT_OBJECT_0
            || GetExitCodeProcess(process.hProcess, &mut code) == 0
        {
            code = last_error().max(1);
        }
        exit(code)
    }
}
