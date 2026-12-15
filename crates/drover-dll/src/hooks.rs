use core::ffi::c_void;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use drover_common::discord::{
    find_discord_dirs_in_base, is_discord_executable, is_phoenix_dir,
};
use drover_common::install::propagate_to_dir;
use drover_common::options::{OPTIONS_FILENAME, PACKET_FILENAME, load_options};
use drover_common::protocol::{
    build_socks5_connect, inject_proxy_auth_header, is_internet_settings_path, is_proxy_value_name,
    parse_http_connect, strip_proxy_switch_wide,
};
use drover_common::proxy::{ProxyConfig, ProxyProtocol};
use minhook_sys::{
    MH_CreateHook, MH_ERROR_ALREADY_INITIALIZED, MH_EnableHook, MH_Initialize, MH_OK,
};
use windows_sys::Win32::Foundation::{
    BOOL, ERROR_MORE_DATA, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE, HANDLE, HMODULE,
};
use windows_sys::Win32::Networking::WinSock::{
    FD_SET, INVALID_SOCKET, SOCKADDR, SOCKET, TIMEVAL, WSABUF, WSAPROTOCOL_INFOW, select,
};
use windows_sys::Win32::System::Environment::GetCommandLineW;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LoadLibraryW,
};
use windows_sys::Win32::System::Memory::{GPTR, GlobalAlloc};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{PROCESS_INFORMATION, STARTUPINFOW, Sleep};

use crate::exports::load_original_system_dll;
use crate::socket_manager::SocketManager;

const FROM_PROTOCOL_INFO: i32 = -1;
const KEY_NAME_INFORMATION_CLASS: i32 = 3;
const ERROR_INVALID_FUNCTION: i32 = 1;
const REGISTRY_USER_CURRENT_USER: &str = "\\REGISTRY\\USER\\CurrentUser";

#[repr(C)]
struct WinHttpCurrentUserIEProxyConfig {
    f_auto_detect: BOOL,
    lpsz_auto_config_url: *mut u16,
    lpsz_proxy: *mut u16,
    lpsz_proxy_bypass: *mut u16,
}

struct DllState {
    current_module_path: PathBuf,
    current_process_dir: PathBuf,
    is_phoenix: bool,
    proxy: Option<ProxyConfig>,
    command_line_cache: Vec<u16>,
    sockets: SocketManager,
}

static STATE: OnceLock<DllState> = OnceLock::new();

static REAL_GET_ENVIRONMENT_VARIABLE_W: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_REG_QUERY_VALUE_EX_W: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_REG_GET_VALUE_W: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_NT_QUERY_KEY: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_WINHTTP_GET_IE_PROXY: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_GET_COMMAND_LINE_W: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_CREATE_PROCESS_W: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_EXIT_PROCESS: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_SOCKET: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_WSA_SOCKET_W: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_WSA_SEND: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_WSA_SEND_TO: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_SENDTO: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_SEND: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_RECV: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

type FnGetEnvironmentVariableW = unsafe extern "system" fn(*const u16, *mut u16, u32) -> u32;
type FnRegQueryValueExW =
    unsafe extern "system" fn(HKEY, *const u16, *const u32, *mut u32, *mut u8, *mut u32) -> i32;
type FnRegGetValueW = unsafe extern "system" fn(
    HKEY,
    *const u16,
    *const u16,
    u32,
    *mut u32,
    *mut c_void,
    *mut u32,
) -> i32;
type FnNtQueryKey = unsafe extern "system" fn(HANDLE, i32, *mut c_void, u32, *mut u32) -> i32;
type FnWinHttpGetIEProxyConfigForCurrentUser =
    unsafe extern "system" fn(*mut WinHttpCurrentUserIEProxyConfig) -> BOOL;
type FnGetCommandLineW = unsafe extern "system" fn() -> *mut u16;
type FnCreateProcessW = unsafe extern "system" fn(
    *const u16,
    *mut u16,
    *const c_void,
    *const c_void,
    BOOL,
    u32,
    *const c_void,
    *const u16,
    *const STARTUPINFOW,
    *mut PROCESS_INFORMATION,
) -> BOOL;
type FnExitProcess = unsafe extern "system" fn(u32) -> !;
type FnSocket = unsafe extern "system" fn(i32, i32, i32) -> SOCKET;
type FnWSASocketW = unsafe extern "system" fn(
    i32,
    i32,
    i32,
    *const WSAPROTOCOL_INFOW,
    u32,
    u32,
) -> SOCKET;
type FnLPWSAOverlappedCompletionRoutine =
    Option<unsafe extern "system" fn(u32, u32, *mut c_void, u32)>;
type FnWSASend = unsafe extern "system" fn(
    SOCKET,
    *const WSABUF,
    u32,
    *mut u32,
    u32,
    *mut c_void,
    FnLPWSAOverlappedCompletionRoutine,
) -> i32;
type FnWSASendTo = unsafe extern "system" fn(
    SOCKET,
    *const WSABUF,
    u32,
    *mut u32,
    u32,
    *const SOCKADDR,
    i32,
    *mut c_void,
    FnLPWSAOverlappedCompletionRoutine,
) -> i32;
type FnSendTo =
    unsafe extern "system" fn(SOCKET, *const u8, i32, i32, *const SOCKADDR, i32) -> i32;
type FnSend = unsafe extern "system" fn(SOCKET, *const u8, i32, i32) -> i32;
type FnRecv = unsafe extern "system" fn(SOCKET, *mut u8, i32, i32) -> i32;

unsafe fn wide_ptr_to_string(ptr: *const u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = core::slice::from_raw_parts(ptr, len);
        Some(String::from_utf16_lossy(slice))
    }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn module_path(hmod: HMODULE) -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

fn proxy_switch(cfg: &ProxyConfig, is_phoenix: bool) -> String {
    if is_phoenix {
        format!(" --proxy-server={}", cfg.format_proxy_url())
    } else {
        format!(" --proxy-server={}", cfg.format_chrome_proxy())
    }
}

fn build_command_line_cache(proxy: Option<&ProxyConfig>, is_phoenix: bool) -> Vec<u16> {
    let raw = unsafe { GetCommandLineW() };
    let mut cmd = unsafe { wide_ptr_to_string(raw) }.unwrap_or_default();

    if let Some(cfg) = proxy
        && let Some(exe_path) = module_path(core::ptr::null_mut())
        && let Some(exe_name) = exe_path.file_name().and_then(|n| n.to_str())
        && is_discord_executable(exe_name)
        && !cmd.contains("--type=")
    {
        cmd.push_str(&proxy_switch(cfg, is_phoenix));
    }

    to_wide_nul(&cmd)
}

unsafe fn load_or_get_module(name: &str) -> HMODULE {
    let wide = to_wide_nul(name);
    let h = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if !h.is_null() {
        return h;
    }
    unsafe { LoadLibraryW(wide.as_ptr()) }
}

unsafe fn install_hook(
    module: HMODULE,
    proc_name: &core::ffi::CStr,
    detour_fn: *const (),
    trampoline_slot: &AtomicPtr<c_void>,
) {
    if module.is_null() {
        return;
    }
    let Some(target) = (unsafe { GetProcAddress(module, proc_name.as_ptr().cast::<u8>()) }) else {
        return;
    };
    let mut trampoline: *mut c_void = core::ptr::null_mut();
    let status = unsafe {
        MH_CreateHook(
            target as *mut c_void,
            detour_fn as *mut c_void,
            &mut trampoline,
        )
    };
    if status == MH_OK && !trampoline.is_null() {
        trampoline_slot.store(trampoline, Ordering::Release);
    }
}

pub unsafe fn init(hinst_dll: HMODULE) {
    let current_module_path = module_path(hinst_dll).unwrap_or_default();
    let current_process_dir = current_module_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            module_path(core::ptr::null_mut())
                .and_then(|p| p.parent().map(Path::to_path_buf))
        })
        .unwrap_or_default();

    let is_phoenix = is_phoenix_dir(&current_process_dir);
    let options = load_options(&current_process_dir.join(OPTIONS_FILENAME));
    let proxy = ProxyConfig::parse(&options.proxy);

    unsafe { load_original_system_dll(&current_module_path) };

    let command_line_cache = build_command_line_cache(proxy.as_ref(), is_phoenix);

    let _ = STATE.set(DllState {
        current_module_path,
        current_process_dir,
        is_phoenix,
        proxy,
        command_line_cache,
        sockets: SocketManager::new(),
    });

    let has_proxy_non_phoenix = STATE
        .get()
        .is_some_and(|s| s.proxy.is_some() && !s.is_phoenix);

    unsafe {
        let mh_status = MH_Initialize();
        if mh_status != MH_OK && mh_status != MH_ERROR_ALREADY_INITIALIZED {
            return;
        }

        let h_kernel32 = load_or_get_module("kernel32.dll");
        let h_advapi32 = load_or_get_module("advapi32.dll");
        let h_ws2 = load_or_get_module("ws2_32.dll");
        let h_ntdll = load_or_get_module("ntdll.dll");
        let h_winhttp = GetModuleHandleW(to_wide_nul("winhttp.dll").as_ptr());

        if !h_ntdll.is_null()
            && let Some(p_nt_query_key) = GetProcAddress(h_ntdll, c"NtQueryKey".as_ptr().cast::<u8>())
        {
            REAL_NT_QUERY_KEY.store(p_nt_query_key as *mut c_void, Ordering::Release);
        }

        install_hook(
            h_kernel32,
            c"GetEnvironmentVariableW",
            my_get_environment_variable_w as *const (),
            &REAL_GET_ENVIRONMENT_VARIABLE_W,
        );

        if has_proxy_non_phoenix {
            install_hook(
                h_advapi32,
                c"RegQueryValueExW",
                my_reg_query_value_ex_w as *const (),
                &REAL_REG_QUERY_VALUE_EX_W,
            );
            install_hook(
                h_advapi32,
                c"RegGetValueW",
                my_reg_get_value_w as *const (),
                &REAL_REG_GET_VALUE_W,
            );
        }

        install_hook(
            h_kernel32,
            c"CreateProcessW",
            my_create_process_w as *const (),
            &REAL_CREATE_PROCESS_W,
        );
        install_hook(
            h_kernel32,
            c"ExitProcess",
            my_exit_process as *const (),
            &REAL_EXIT_PROCESS,
        );
        install_hook(
            h_kernel32,
            c"GetCommandLineW",
            my_get_command_line_w as *const (),
            &REAL_GET_COMMAND_LINE_W,
        );

        install_hook(h_ws2, c"socket", my_socket as *const (), &REAL_SOCKET);
        install_hook(
            h_ws2,
            c"WSASocketW",
            my_wsa_socket_w as *const (),
            &REAL_WSA_SOCKET_W,
        );
        install_hook(h_ws2, c"WSASend", my_wsa_send as *const (), &REAL_WSA_SEND);
        install_hook(
            h_ws2,
            c"WSASendTo",
            my_wsa_send_to as *const (),
            &REAL_WSA_SEND_TO,
        );
        install_hook(h_ws2, c"sendto", my_sendto as *const (), &REAL_SENDTO);
        install_hook(h_ws2, c"send", my_send as *const (), &REAL_SEND);
        install_hook(h_ws2, c"recv", my_recv as *const (), &REAL_RECV);

        if !h_winhttp.is_null() {
            install_hook(
                h_winhttp,
                c"WinHttpGetIEProxyConfigForCurrentUser",
                my_winhttp_get_ie_proxy_config_for_current_user as *const (),
                &REAL_WINHTTP_GET_IE_PROXY,
            );
        }

        let _ = MH_EnableHook(core::ptr::null_mut());
    }
}

fn copy_files_to_all_discord_dirs(state: &DllState) {
    let Some(base_dir) = state.current_process_dir.parent() else {
        return;
    };
    let dirs = find_discord_dirs_in_base(base_dir);
    for dir in dirs {
        let _ = propagate_to_dir(
            &state.current_process_dir,
            &dir,
            Some(&state.current_module_path),
        );
    }
}

unsafe extern "system" fn my_get_environment_variable_w(
    lp_name: *const u16,
    lp_buffer: *mut u16,
    n_size: u32,
) -> u32 {
    if let Some(state) = STATE.get()
        && let Some(cfg) = &state.proxy
        && let Some(name) = unsafe { wide_ptr_to_string(lp_name) }
    {
        let matched = if state.is_phoenix {
            name.eq_ignore_ascii_case("http_proxy")
                || name.eq_ignore_ascii_case("https_proxy")
                || name.eq_ignore_ascii_case("all_proxy")
        } else {
            name.eq_ignore_ascii_case("http_proxy") || name.eq_ignore_ascii_case("https_proxy")
        };

        if matched {
            let val = if state.is_phoenix {
                cfg.format_proxy_url()
            } else {
                cfg.format_http_env()
            };
            let wide: Vec<u16> = val.encode_utf16().collect();
            let required_size = (wide.len() + 1) as u32;
            if lp_buffer.is_null() || n_size < required_size {
                return required_size;
            }
            unsafe {
                core::ptr::copy_nonoverlapping(wide.as_ptr(), lp_buffer, wide.len());
                *lp_buffer.add(wide.len()) = 0;
            }
            return wide.len() as u32;
        }
    }

    let real = REAL_GET_ENVIRONMENT_VARIABLE_W.load(Ordering::Acquire);
    if real.is_null() {
        return 0;
    }
    let f: FnGetEnvironmentVariableW = unsafe { core::mem::transmute(real) };
    unsafe { f(lp_name, lp_buffer, n_size) }
}

unsafe extern "system" fn my_winhttp_get_ie_proxy_config_for_current_user(
    p_proxy_config: *mut WinHttpCurrentUserIEProxyConfig,
) -> BOOL {
    if let Some(state) = STATE.get()
        && state.is_phoenix
        && let Some(cfg) = &state.proxy
        && !p_proxy_config.is_null()
    {
        let wide = to_wide_nul(&cfg.format_proxy_url());
        let byte_len = wide.len() * core::mem::size_of::<u16>();
        let buf = unsafe { GlobalAlloc(GPTR, byte_len) } as *mut u16;
        if !buf.is_null() {
            unsafe {
                core::ptr::write_bytes(p_proxy_config, 0, 1);
                core::ptr::copy_nonoverlapping(wide.as_ptr(), buf, wide.len());
                (*p_proxy_config).f_auto_detect = 0;
                (*p_proxy_config).lpsz_proxy = buf;
            }
            return 1;
        }
    }

    let real = REAL_WINHTTP_GET_IE_PROXY.load(Ordering::Acquire);
    if real.is_null() {
        return 0;
    }
    let f: FnWinHttpGetIEProxyConfigForCurrentUser = unsafe { core::mem::transmute(real) };
    unsafe { f(p_proxy_config) }
}

fn get_registry_key_path(hkey: HKEY) -> Option<String> {
    if hkey == HKEY_CURRENT_USER {
        return Some(REGISTRY_USER_CURRENT_USER.to_string());
    }
    let nt_query_key_ptr = REAL_NT_QUERY_KEY.load(Ordering::Acquire);
    if nt_query_key_ptr.is_null() {
        return None;
    }
    let nt_query_key: FnNtQueryKey = unsafe { core::mem::transmute(nt_query_key_ptr) };
    let mut buf = [0u32; 256];
    let byte_cap = core::mem::size_of_val(&buf);
    let mut result_len: u32 = 0;
    let status = unsafe {
        nt_query_key(
            hkey as HANDLE,
            KEY_NAME_INFORMATION_CLASS,
            buf.as_mut_ptr() as *mut c_void,
            byte_cap as u32,
            &mut result_len,
        )
    };
    if status != 0 {
        return None;
    }
    let name_len = buf[0] as usize;
    if name_len > byte_cap.saturating_sub(4) {
        return None;
    }
    let bytes = unsafe { core::slice::from_raw_parts(buf[1..].as_ptr() as *const u8, name_len) };
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_ne_bytes(*c))
        .collect();
    Some(String::from_utf16_lossy(&wide))
}

unsafe fn is_internet_settings_key(hkey: HKEY, lp_sub_key: *const u16) -> bool {
    let Some(key_path) = get_registry_key_path(hkey) else {
        return false;
    };
    let subkey = unsafe { wide_ptr_to_string(lp_sub_key) };
    is_internet_settings_path(&key_path, subkey.as_deref())
}

unsafe fn write_fake_internet_settings_value(
    cfg: &ProxyConfig,
    value_name: &str,
    allowed_types: u32,
    lp_type: *mut u32,
    lp_data: *mut u8,
    lpcb_data: *mut u32,
) -> i32 {
    let is_enable = value_name.eq_ignore_ascii_case("ProxyEnable");
    let value_type = if is_enable { REG_DWORD } else { REG_SZ };

    if allowed_types != 0 {
        let allowed = if value_type == REG_DWORD {
            (allowed_types & RRF_RT_REG_DWORD) != 0
        } else {
            (allowed_types & RRF_RT_REG_SZ) != 0
        };
        if !allowed {
            return ERROR_UNSUPPORTED_TYPE as i32;
        }
    }

    let dword_bytes = 1u32.to_ne_bytes();
    let server_wide = to_wide_nul(&cfg.host_port());
    let server_bytes: Vec<u8> = server_wide
        .iter()
        .flat_map(|c| c.to_ne_bytes())
        .collect();

    let src: &[u8] = if is_enable {
        &dword_bytes
    } else {
        &server_bytes
    };
    let required_size = src.len() as u32;

    if !lp_type.is_null() {
        unsafe { *lp_type = value_type };
    }

    if lp_data.is_null() {
        if !lpcb_data.is_null() {
            unsafe { *lpcb_data = required_size };
        }
        return ERROR_SUCCESS as i32;
    }

    if lpcb_data.is_null() || unsafe { *lpcb_data } < required_size {
        if !lpcb_data.is_null() {
            unsafe { *lpcb_data = required_size };
        }
        return ERROR_MORE_DATA as i32;
    }

    unsafe {
        core::ptr::copy_nonoverlapping(src.as_ptr(), lp_data, src.len());
        *lpcb_data = required_size;
    }
    ERROR_SUCCESS as i32
}

unsafe extern "system" fn my_reg_query_value_ex_w(
    h_key: HKEY,
    lp_value_name: *const u16,
    lp_reserved: *const u32,
    lp_type: *mut u32,
    lp_data: *mut u8,
    lpcb_data: *mut u32,
) -> i32 {
    if let Some(state) = STATE.get()
        && let Some(cfg) = &state.proxy
        && let Some(name) = unsafe { wide_ptr_to_string(lp_value_name) }
        && is_proxy_value_name(&name)
        && unsafe { is_internet_settings_key(h_key, core::ptr::null()) }
    {
        return unsafe {
            write_fake_internet_settings_value(cfg, &name, 0, lp_type, lp_data, lpcb_data)
        };
    }

    let real = REAL_REG_QUERY_VALUE_EX_W.load(Ordering::Acquire);
    if real.is_null() {
        return ERROR_INVALID_FUNCTION;
    }
    let f: FnRegQueryValueExW = unsafe { core::mem::transmute(real) };
    unsafe { f(h_key, lp_value_name, lp_reserved, lp_type, lp_data, lpcb_data) }
}

unsafe extern "system" fn my_reg_get_value_w(
    h_key: HKEY,
    lp_sub_key: *const u16,
    lp_value: *const u16,
    dw_flags: u32,
    pdw_type: *mut u32,
    pv_data: *mut c_void,
    pcb_data: *mut u32,
) -> i32 {
    if let Some(state) = STATE.get()
        && let Some(cfg) = &state.proxy
        && let Some(name) = unsafe { wide_ptr_to_string(lp_value) }
        && is_proxy_value_name(&name)
        && unsafe { is_internet_settings_key(h_key, lp_sub_key) }
    {
        return unsafe {
            write_fake_internet_settings_value(
                cfg,
                &name,
                dw_flags & 0xFFFF,
                pdw_type,
                pv_data as *mut u8,
                pcb_data,
            )
        };
    }

    let real = REAL_REG_GET_VALUE_W.load(Ordering::Acquire);
    if real.is_null() {
        return ERROR_INVALID_FUNCTION;
    }
    let f: FnRegGetValueW = unsafe { core::mem::transmute(real) };
    unsafe { f(h_key, lp_sub_key, lp_value, dw_flags, pdw_type, pv_data, pcb_data) }
}

unsafe extern "system" fn my_get_command_line_w() -> *mut u16 {
    if let Some(state) = STATE.get() {
        return state.command_line_cache.as_ptr() as *mut u16;
    }
    let real = REAL_GET_COMMAND_LINE_W.load(Ordering::Acquire);
    if real.is_null() {
        return core::ptr::null_mut();
    }
    let f: FnGetCommandLineW = unsafe { core::mem::transmute(real) };
    unsafe { f() }
}

unsafe extern "system" fn my_create_process_w(
    lp_application_name: *const u16,
    lp_command_line: *mut u16,
    lp_process_attributes: *const c_void,
    lp_thread_attributes: *const c_void,
    b_inherit_handles: BOOL,
    dw_creation_flags: u32,
    lp_environment: *const c_void,
    lp_current_directory: *const u16,
    lp_startup_info: *const STARTUPINFOW,
    lp_process_information: *mut PROCESS_INFORMATION,
) -> BOOL {
    if let Some(state) = STATE.get() {
        let target_path = unsafe { wide_ptr_to_string(lp_application_name) }.or_else(|| {
            unsafe { wide_ptr_to_string(lp_command_line) }.map(|cmd| {
                let trimmed = cmd.trim_start();
                if let Some(rest) = trimmed.strip_prefix('"') {
                    rest.split('"').next().unwrap_or("").to_string()
                } else {
                    trimmed.split_whitespace().next().unwrap_or("").to_string()
                }
            })
        });
        if let Some(app_path) = target_path
            && let Some(app_name) = Path::new(&app_path).file_name().and_then(|n| n.to_str())
            && (is_discord_executable(app_name)
                || app_name.eq_ignore_ascii_case("reg.exe")
                || app_name.eq_ignore_ascii_case("updater_bootstrap.exe"))
        {
            copy_files_to_all_discord_dirs(state);
        }

        if !lp_command_line.is_null()
            && let Some(cfg) = &state.proxy
        {
            let mut len = 0usize;
            unsafe {
                while *lp_command_line.add(len) != 0 {
                    len += 1;
                }
                let slice = core::slice::from_raw_parts_mut(lp_command_line, len + 1);
                strip_proxy_switch_wide(slice, &proxy_switch(cfg, state.is_phoenix));
            }
        }
    }

    let real = REAL_CREATE_PROCESS_W.load(Ordering::Acquire);
    if real.is_null() {
        return 0;
    }
    let f: FnCreateProcessW = unsafe { core::mem::transmute(real) };
    unsafe {
        f(
            lp_application_name,
            lp_command_line,
            lp_process_attributes,
            lp_thread_attributes,
            b_inherit_handles,
            dw_creation_flags,
            lp_environment,
            lp_current_directory,
            lp_startup_info,
            lp_process_information,
        )
    }
}

unsafe extern "system" fn my_exit_process(u_exit_code: u32) -> ! {
    if let Some(state) = STATE.get() {
        copy_files_to_all_discord_dirs(state);
    }

    let real = REAL_EXIT_PROCESS.load(Ordering::Acquire);
    if real.is_null() {
        std::process::exit(u_exit_code as i32);
    }
    let f: FnExitProcess = unsafe { core::mem::transmute(real) };
    unsafe { f(u_exit_code) }
}

unsafe extern "system" fn my_socket(af: i32, r#type: i32, protocol: i32) -> SOCKET {
    let real = REAL_SOCKET.load(Ordering::Acquire);
    if real.is_null() {
        return INVALID_SOCKET;
    }
    let f: FnSocket = unsafe { core::mem::transmute(real) };
    let res = unsafe { f(af, r#type, protocol) };
    if res != INVALID_SOCKET
        && let Some(state) = STATE.get()
    {
        state.sockets.add(res, r#type, protocol);
    }
    res
}

unsafe extern "system" fn my_wsa_socket_w(
    af: i32,
    r#type: i32,
    protocol: i32,
    lp_protocol_info: *const WSAPROTOCOL_INFOW,
    g: u32,
    dw_flags: u32,
) -> SOCKET {
    let real = REAL_WSA_SOCKET_W.load(Ordering::Acquire);
    if real.is_null() {
        return INVALID_SOCKET;
    }
    let f: FnWSASocketW = unsafe { core::mem::transmute(real) };
    let res = unsafe { f(af, r#type, protocol, lp_protocol_info, g, dw_flags) };
    if res != INVALID_SOCKET
        && let Some(state) = STATE.get()
    {
        let (sock_type, sock_proto) = if r#type == FROM_PROTOCOL_INFO && !lp_protocol_info.is_null()
        {
            unsafe { ((*lp_protocol_info).iSocketType, (*lp_protocol_info).iProtocol) }
        } else {
            (r#type, protocol)
        };
        state.sockets.add(res, sock_type, sock_proto);
    }
    res
}

unsafe extern "system" fn my_wsa_send(
    s: SOCKET,
    lp_buffers: *const WSABUF,
    dw_buffer_count: u32,
    lp_number_of_bytes_sent: *mut u32,
    dw_flags: u32,
    lp_overlapped: *mut c_void,
    lp_completion_routine: FnLPWSAOverlappedCompletionRoutine,
) -> i32 {
    if let Some(state) = STATE.get()
        && let Some(cfg) = &state.proxy
        && cfg.protocol == ProxyProtocol::Http
        && let Some((login, password)) = &cfg.auth
        && !lp_buffers.is_null()
        && dw_buffer_count == 1
        && state.sockets.consume_first_send_if(s, |e| e.is_tcp).is_some()
    {
        let wsabuf = unsafe { &*lp_buffers };
        if !wsabuf.buf.is_null() && wsabuf.len > 0 {
            let slice = unsafe { core::slice::from_raw_parts_mut(wsabuf.buf, wsabuf.len as usize) };
            inject_proxy_auth_header(slice, login, password);
        }
    }

    let real = REAL_WSA_SEND.load(Ordering::Acquire);
    if real.is_null() {
        return -1;
    }
    let f: FnWSASend = unsafe { core::mem::transmute(real) };
    unsafe {
        f(
            s,
            lp_buffers,
            dw_buffer_count,
            lp_number_of_bytes_sent,
            dw_flags,
            lp_overlapped,
            lp_completion_routine,
        )
    }
}

unsafe fn send_udp_bypass(sock: SOCKET, payload_len: i32, to_addr: *const SOCKADDR, to_len: i32) {
    let Some(state) = STATE.get() else {
        return;
    };
    if to_addr.is_null() || to_len <= 0 || payload_len != 74 {
        return;
    }
    if state.sockets.consume_first_send_if(sock, |e| e.is_udp).is_none() {
        return;
    }
    let real_sendto_ptr = REAL_SENDTO.load(Ordering::Acquire);
    if real_sendto_ptr.is_null() {
        return;
    }
    let real_sendto: FnSendTo = unsafe { core::mem::transmute(real_sendto_ptr) };

    let packet_path = state.current_process_dir.join(PACKET_FILENAME);
    if let Ok(data) = std::fs::read(&packet_path)
        && !data.is_empty()
    {
        unsafe { real_sendto(sock, data.as_ptr(), data.len() as i32, 0, to_addr, to_len) };
    }

    let zero = [0u8; 1];
    let one = [1u8; 1];
    unsafe {
        real_sendto(sock, zero.as_ptr(), 1, 0, to_addr, to_len);
        real_sendto(sock, one.as_ptr(), 1, 0, to_addr, to_len);
        Sleep(50);
    }
}

unsafe extern "system" fn my_wsa_send_to(
    s: SOCKET,
    lp_buffers: *const WSABUF,
    dw_buffer_count: u32,
    lp_number_of_bytes_sent: *mut u32,
    dw_flags: u32,
    lp_to: *const SOCKADDR,
    i_tolen: i32,
    lp_overlapped: *mut c_void,
    lp_completion_routine: FnLPWSAOverlappedCompletionRoutine,
) -> i32 {
    if !lp_buffers.is_null() && dw_buffer_count > 0 {
        let len = unsafe { (*lp_buffers).len } as i32;
        unsafe { send_udp_bypass(s, len, lp_to, i_tolen) };
    }

    let real = REAL_WSA_SEND_TO.load(Ordering::Acquire);
    if real.is_null() {
        return -1;
    }
    let f: FnWSASendTo = unsafe { core::mem::transmute(real) };
    unsafe {
        f(
            s,
            lp_buffers,
            dw_buffer_count,
            lp_number_of_bytes_sent,
            dw_flags,
            lp_to,
            i_tolen,
            lp_overlapped,
            lp_completion_routine,
        )
    }
}

unsafe extern "system" fn my_sendto(
    s: SOCKET,
    buf: *const u8,
    len: i32,
    flags: i32,
    to: *const SOCKADDR,
    tolen: i32,
) -> i32 {
    unsafe { send_udp_bypass(s, len, to, tolen) };

    let real = REAL_SENDTO.load(Ordering::Acquire);
    if real.is_null() {
        return -1;
    }
    let f: FnSendTo = unsafe { core::mem::transmute(real) };
    unsafe { f(s, buf, len, flags, to, tolen) }
}

unsafe fn convert_http_to_socks5(
    state: &DllState,
    sock: SOCKET,
    buf: *const u8,
    len: i32,
    flags: i32,
) -> bool {
    let Some(cfg) = &state.proxy else {
        return false;
    };
    if cfg.protocol != ProxyProtocol::Socks5 || buf.is_null() || len < 8 {
        return false;
    }

    let data = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    let Some((host, port)) = parse_http_connect(data) else {
        return false;
    };
    let Some(socks5_req) = build_socks5_connect(&host, port) else {
        return false;
    };

    let real_send_ptr = REAL_SEND.load(Ordering::Acquire);
    let real_recv_ptr = REAL_RECV.load(Ordering::Acquire);
    if real_send_ptr.is_null() || real_recv_ptr.is_null() {
        return false;
    }
    let real_send: FnSend = unsafe { core::mem::transmute(real_send_ptr) };
    let real_recv: FnRecv = unsafe { core::mem::transmute(real_recv_ptr) };

    let greeting = [0x05u8, 0x01, 0x00];
    if unsafe { real_send(sock, greeting.as_ptr(), greeting.len() as i32, flags) }
        != greeting.len() as i32
    {
        return false;
    }

    let mut fd_set = FD_SET {
        fd_count: 1,
        fd_array: [0; 64],
    };
    fd_set.fd_array[0] = sock;
    let tv = TIMEVAL {
        tv_sec: 10,
        tv_usec: 0,
    };
    let sel = unsafe { select(0, &mut fd_set, core::ptr::null_mut(), core::ptr::null_mut(), &tv) };
    if sel < 1 || !fd_set.fd_array[..fd_set.fd_count as usize].contains(&sock) {
        return false;
    }

    let mut reply = [0u8; 2];
    if unsafe { real_recv(sock, reply.as_mut_ptr(), 2, 0) } != 2 {
        return false;
    }
    if reply != [0x05, 0x00] {
        return false;
    }

    if unsafe { real_send(sock, socks5_req.as_ptr(), socks5_req.len() as i32, flags) }
        != socks5_req.len() as i32
    {
        return false;
    }

    state.sockets.set_fake_http_proxy_flag(sock);
    true
}

unsafe extern "system" fn my_send(s: SOCKET, buf: *const u8, len: i32, flags: i32) -> i32 {
    if let Some(state) = STATE.get()
        && !state.is_phoenix
        && !buf.is_null()
        && len >= 8
        && state.sockets.consume_first_send_if(s, |e| e.is_tcp).is_some()
        && unsafe { convert_http_to_socks5(state, s, buf, len, flags) }
    {
        return len;
    }

    let real = REAL_SEND.load(Ordering::Acquire);
    if real.is_null() {
        return -1;
    }
    let f: FnSend = unsafe { core::mem::transmute(real) };
    unsafe { f(s, buf, len, flags) }
}

unsafe extern "system" fn my_recv(s: SOCKET, buf: *mut u8, len: i32, flags: i32) -> i32 {
    let real = REAL_RECV.load(Ordering::Acquire);
    if real.is_null() {
        return -1;
    }
    let f: FnRecv = unsafe { core::mem::transmute(real) };
    let res = unsafe { f(s, buf, len, flags) };

    if let Some(state) = STATE.get()
        && !state.is_phoenix
        && res >= 4
        && !buf.is_null()
        && state.sockets.reset_fake_http_proxy_flag(s)
    {
        let slice = unsafe { core::slice::from_raw_parts(buf, res as usize) };
        if slice.starts_with(&[0x05, 0x00, 0x00]) {
            let expected_len = match slice[3] {
                0x01 => Some(10usize),
                0x04 => Some(22usize),
                0x03 if res >= 5 => Some(7usize + slice[4] as usize),
                _ => None,
            };
            if let Some(exp) = expected_len {
                let mut total = res as usize;
                while total < exp {
                    let mut drain = [0u8; 256];
                    let need = (exp - total).min(drain.len());
                    let extra = unsafe { f(s, drain.as_mut_ptr(), need as i32, 0) };
                    if extra <= 0 {
                        break;
                    }
                    total += extra as usize;
                }
                const HTTP_200: &[u8] = b"HTTP/1.1 200 Connection Established\r\n\r\n";
                if HTTP_200.len() <= len as usize {
                    unsafe {
                        core::ptr::copy_nonoverlapping(HTTP_200.as_ptr(), buf, HTTP_200.len());
                    }
                    return HTTP_200.len() as i32;
                }
            }
        }
    }

    res
}
