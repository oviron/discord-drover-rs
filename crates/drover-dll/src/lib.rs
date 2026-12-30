#[cfg_attr(not(windows), allow(dead_code))]
mod socket_manager;

#[cfg(windows)]
mod exports;
#[cfg(windows)]
mod hooks;
#[cfg(windows)]
mod tcp_proxy;
#[cfg(windows)]
mod udp_proxy;
#[cfg(windows)]
mod ws;
#[cfg(all(windows, test))]
mod proxy_tests;

/// DLL entry point invoked by the Windows loader.
///
/// # Safety
/// Must only be called by the Windows OS loader with a valid `hinst_dll` module handle.
#[cfg(windows)]
#[unsafe(no_mangle)]
unsafe extern "system" fn DllMain(
    hinst_dll: windows_sys::Win32::Foundation::HMODULE,
    fdw_reason: u32,
    _lpv_reserved: *mut core::ffi::c_void,
) -> windows_sys::Win32::Foundation::BOOL {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if fdw_reason == DLL_PROCESS_ATTACH {
        unsafe {
            windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls(hinst_dll);
        }
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                hooks::init(hinst_dll);
            }));
        });
    }
    1
}
