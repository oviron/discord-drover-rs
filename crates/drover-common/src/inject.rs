//! Loads the hook DLL into a freshly created, still suspended process.

use core::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
};
use windows_sys::Win32::System::Threading::{CreateRemoteThread, WaitForSingleObject};

const LOAD_TIMEOUT_MS: u32 = 10_000;

/// Runs `LoadLibraryW(dll)` in `process`. The process must have the bitness of the caller:
/// `kernel32.dll` is mapped at the same address only in processes of one bitness.
///
/// # Safety
/// `process` must be a valid handle with the rights `CreateProcessW` grants to its caller.
pub unsafe fn inject_dll(process: HANDLE, dll: &Path) -> bool {
    let path: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
    let size = path.len() * size_of::<u16>();
    let kernel32: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();

    unsafe {
        let Some(load_library) = GetProcAddress(
            GetModuleHandleW(kernel32.as_ptr()),
            c"LoadLibraryW".as_ptr().cast(),
        ) else {
            return false;
        };
        let remote = VirtualAllocEx(
            process,
            core::ptr::null(),
            size,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if remote.is_null() {
            return false;
        }
        let mut written = 0usize;
        let mut thread: HANDLE = core::ptr::null_mut();
        if WriteProcessMemory(process, remote, path.as_ptr().cast(), size, &mut written) != 0 {
            let entry: unsafe extern "system" fn(*mut c_void) -> u32 =
                core::mem::transmute(load_library);
            thread = CreateRemoteThread(
                process,
                core::ptr::null(),
                0,
                Some(entry),
                remote,
                0,
                core::ptr::null_mut(),
            );
        }
        if thread.is_null() {
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
            return false;
        }
        let wait = WaitForSingleObject(thread, LOAD_TIMEOUT_MS);
        // After a timeout the remote thread may still be reading the path, so it is leaked.
        if wait == WAIT_OBJECT_0 {
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        }
        CloseHandle(thread);
        wait == WAIT_OBJECT_0 || wait == WAIT_TIMEOUT
    }
}
