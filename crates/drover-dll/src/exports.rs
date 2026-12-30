use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, Ordering};

use drover_common::options::DLL_FILENAME;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

unsafe extern "system" fn default_stub() -> i32 {
    0x80004005u32 as i32 // E_FAIL
}

macro_rules! define_forwards {
    ($(($slot:ident, $name:ident, $c_name:literal)),* $(,)?) => {
        $(
            static $slot: AtomicPtr<c_void> = AtomicPtr::new(default_stub as *mut c_void);

            #[cfg(target_arch = "x86_64")]
            /// # Safety
            /// Forwarding stub to the original system DLL export.
            #[unsafe(no_mangle)]
            #[unsafe(naked)]
            pub unsafe extern "C" fn $name() {
                core::arch::naked_asm!(
                    "jmp qword ptr [rip + {ptr}]",
                    ptr = sym $slot,
                );
            }

            #[cfg(target_arch = "x86")]
            /// # Safety
            /// Forwarding stub to the original system DLL export.
            #[unsafe(no_mangle)]
            #[unsafe(naked)]
            pub unsafe extern "C" fn $name() {
                core::arch::naked_asm!(
                    "jmp dword ptr [{ptr}]",
                    ptr = sym $slot,
                );
            }
        )*
    };
}

macro_rules! resolve_forwards {
    ($module:expr, $(($slot:ident, $c_name:literal)),* $(,)?) => {
        $(
            if let Some(proc) = GetProcAddress($module, $c_name.as_ptr().cast::<u8>()) {
                $slot.store(proc as *mut c_void, Ordering::Release);
            }
        )*
    };
}

define_forwards!(
    (REAL_GET_FILE_VERSION_INFO_A, GetFileVersionInfoA, c"GetFileVersionInfoA"),
    (REAL_GET_FILE_VERSION_INFO_BY_HANDLE, GetFileVersionInfoByHandle, c"GetFileVersionInfoByHandle"),
    (REAL_GET_FILE_VERSION_INFO_EX_A, GetFileVersionInfoExA, c"GetFileVersionInfoExA"),
    (REAL_GET_FILE_VERSION_INFO_EX_W, GetFileVersionInfoExW, c"GetFileVersionInfoExW"),
    (REAL_GET_FILE_VERSION_INFO_SIZE_A, GetFileVersionInfoSizeA, c"GetFileVersionInfoSizeA"),
    (REAL_GET_FILE_VERSION_INFO_SIZE_EX_A, GetFileVersionInfoSizeExA, c"GetFileVersionInfoSizeExA"),
    (REAL_GET_FILE_VERSION_INFO_SIZE_EX_W, GetFileVersionInfoSizeExW, c"GetFileVersionInfoSizeExW"),
    (REAL_GET_FILE_VERSION_INFO_SIZE_W, GetFileVersionInfoSizeW, c"GetFileVersionInfoSizeW"),
    (REAL_GET_FILE_VERSION_INFO_W, GetFileVersionInfoW, c"GetFileVersionInfoW"),
    (REAL_VER_FIND_FILE_A, VerFindFileA, c"VerFindFileA"),
    (REAL_VER_FIND_FILE_W, VerFindFileW, c"VerFindFileW"),
    (REAL_VER_INSTALL_FILE_A, VerInstallFileA, c"VerInstallFileA"),
    (REAL_VER_INSTALL_FILE_W, VerInstallFileW, c"VerInstallFileW"),
    (REAL_VER_LANGUAGE_NAME_A, VerLanguageNameA, c"VerLanguageNameA"),
    (REAL_VER_LANGUAGE_NAME_W, VerLanguageNameW, c"VerLanguageNameW"),
    (REAL_VER_QUERY_VALUE_A, VerQueryValueA, c"VerQueryValueA"),
    (REAL_VER_QUERY_VALUE_W, VerQueryValueW, c"VerQueryValueW"),
);

fn system32_dir() -> Option<String> {
    let mut buf = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len]))
}

pub unsafe fn load_original_system_dll() {
    let Some(sys_dir) = system32_dir() else {
        return;
    };
    let full_path = format!("{}\\{DLL_FILENAME}", sys_dir.trim_end_matches('\\'));
    let wide: Vec<u16> = full_path.encode_utf16().chain(core::iter::once(0)).collect();
    let h_original = unsafe { LoadLibraryW(wide.as_ptr()) };
    if h_original.is_null() {
        return;
    }

    unsafe {
        resolve_forwards!(
            h_original,
            (REAL_GET_FILE_VERSION_INFO_A, c"GetFileVersionInfoA"),
            (REAL_GET_FILE_VERSION_INFO_BY_HANDLE, c"GetFileVersionInfoByHandle"),
            (REAL_GET_FILE_VERSION_INFO_EX_A, c"GetFileVersionInfoExA"),
            (REAL_GET_FILE_VERSION_INFO_EX_W, c"GetFileVersionInfoExW"),
            (REAL_GET_FILE_VERSION_INFO_SIZE_A, c"GetFileVersionInfoSizeA"),
            (REAL_GET_FILE_VERSION_INFO_SIZE_EX_A, c"GetFileVersionInfoSizeExA"),
            (REAL_GET_FILE_VERSION_INFO_SIZE_EX_W, c"GetFileVersionInfoSizeExW"),
            (REAL_GET_FILE_VERSION_INFO_SIZE_W, c"GetFileVersionInfoSizeW"),
            (REAL_GET_FILE_VERSION_INFO_W, c"GetFileVersionInfoW"),
            (REAL_VER_FIND_FILE_A, c"VerFindFileA"),
            (REAL_VER_FIND_FILE_W, c"VerFindFileW"),
            (REAL_VER_INSTALL_FILE_A, c"VerInstallFileA"),
            (REAL_VER_INSTALL_FILE_W, c"VerInstallFileW"),
            (REAL_VER_LANGUAGE_NAME_A, c"VerLanguageNameA"),
            (REAL_VER_LANGUAGE_NAME_W, c"VerLanguageNameW"),
            (REAL_VER_QUERY_VALUE_A, c"VerQueryValueA"),
            (REAL_VER_QUERY_VALUE_W, c"VerQueryValueW"),
        );
    }
}
