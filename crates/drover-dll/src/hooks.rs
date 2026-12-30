//! The hooks: what drover changes in a Discord process, and their installation.

use core::ffi::c_void;
use core::marker::PhantomData;
use core::sync::atomic::{AtomicPtr, Ordering};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use drover_common::discord::{
    discord_root_of, file_is_win64, file_name, is_any_discord_process, is_app_dir,
    is_discord_executable,
};
use drover_common::inject::inject_dll;
use drover_common::install::propagate_to_app_dirs;
use drover_common::launcher::{
    executable_from_command_line, redirect_root_launcher, restore_shim, should_inject,
};
use drover_common::options::{DLL_FILENAME, OPTIONS_FILENAME, PACKET_FILENAME, load_options};
use drover_common::protocol::{
    inject_proxy_auth_header, insert_switch, is_internet_settings_path, is_proxy_value_name,
    strip_proxy_switch_wide,
};
use drover_common::proxy::{ProxyConfig, ProxyProtocol};
use minhook_sys::{
    MH_CreateHook, MH_ERROR_ALREADY_INITIALIZED, MH_EnableHook, MH_Initialize, MH_OK,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_ENVVAR_NOT_FOUND,
    ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, ERROR_SHARING_VIOLATION, ERROR_SUCCESS,
    ERROR_UNSUPPORTED_TYPE, GetLastError, HANDLE, HMODULE, SetLastError,
};
use windows_sys::Win32::Networking::WinSock::{
    INVALID_SOCKET, SIO_GET_EXTENSION_FUNCTION_POINTER, SOCKADDR, SOCKET, SOCKET_ERROR, WSABUF,
    WSAID_WSARECVMSG, WSAID_WSASENDMSG, WSAMSG, WSAPROTOCOL_INFOW,
};
use windows_sys::Win32::Storage::FileSystem::{GetFullPathNameW, MOVEFILE_REPLACE_EXISTING};
use windows_sys::Win32::System::Environment::GetCommandLineW;
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32,
    LoadLibraryExW,
};
use windows_sys::Win32::System::Memory::{GMEM_FIXED, GlobalAlloc};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateMutexW, GetCurrentProcessId, PROCESS_INFORMATION, ResumeThread,
    STARTUPINFOW, Sleep,
};
use windows_sys::core::{BOOL, GUID};

use crate::exports::load_original_system_dll;
use crate::socket_manager::SocketManager;
use crate::tcp_proxy::{FirstSend, handle_first_send, needs_first_send, recv_proxy_reply};
use crate::udp_proxy::{RealFns, UdpProxy, trace};
use crate::ws::{
    Completion, FnCloseSocket, FnRecv, FnRecvFrom, FnSend, FnSendTo, FnSocket,
    FnWSADuplicateSocketW, FnWSAIoctl, FnWSARecv, FnWSARecvFrom, FnWSARecvMsg, FnWSASend,
    FnWSASendMsg, FnWSASendTo, FnWSASocketW, gather, total_len, wsabufs,
};

const FROM_PROTOCOL_INFO: i32 = -1;
const KEY_NAME_INFORMATION_CLASS: i32 = 3;
const ERROR_INVALID_FUNCTION: i32 = 1;
const REGISTRY_USER_CURRENT_USER: &str = "\\REGISTRY\\USER\\CurrentUser";
/// Size and start of the IP discovery request that opens a voice connection.
const DISCOVERY_LEN: u32 = 74;
const DISCOVERY_HEAD: [u8; 4] = [0x00, 0x01, 0x00, 0x46];

#[repr(C)]
struct WinHttpCurrentUserIEProxyConfig {
    f_auto_detect: BOOL,
    lpsz_auto_config_url: *mut u16,
    lpsz_proxy: *mut u16,
    lpsz_proxy_bypass: *mut u16,
}

struct DllState {
    dll_path: PathBuf,
    root_dir: PathBuf,
    proxy: Option<ProxyConfig>,
    command_line_cache: Vec<u16>,
    sockets: SocketManager,
    /// Present when voice and video must not be sent directly.
    udp: Option<&'static UdpProxy>,
}

static STATE: OnceLock<DllState> = OnceLock::new();

/// The original of a hooked function, once the hook exists.
struct Original<F> {
    ptr: AtomicPtr<c_void>,
    kind: PhantomData<F>,
}

impl<F: Copy> Original<F> {
    const fn new() -> Self {
        const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
        Self { ptr: AtomicPtr::new(core::ptr::null_mut()), kind: PhantomData }
    }

    fn get(&self) -> Option<F> {
        let ptr = self.ptr.load(Ordering::Acquire);
        (!ptr.is_null()).then(|| unsafe { core::mem::transmute_copy::<*mut c_void, F>(&ptr) })
    }
}

static REAL_GET_ENVIRONMENT_VARIABLE_W: Original<FnGetEnvironmentVariableW> = Original::new();
static REAL_REG_QUERY_VALUE_EX_W: Original<FnRegQueryValueExW> = Original::new();
static REAL_REG_GET_VALUE_W: Original<FnRegGetValueW> = Original::new();
static NT_QUERY_KEY: Original<FnNtQueryKey> = Original::new();
static REAL_WINHTTP_GET_IE_PROXY: Original<FnWinHttpGetIEProxyConfigForCurrentUser> =
    Original::new();
static REAL_GET_COMMAND_LINE_W: Original<FnGetCommandLineW> = Original::new();
static REAL_CREATE_PROCESS_W: Original<FnCreateProcessW> = Original::new();
static REAL_MOVE_FILE_EX_W: Original<FnMoveFileExW> = Original::new();
static REAL_SOCKET: Original<FnSocket> = Original::new();
static REAL_WSA_SOCKET_W: Original<FnWSASocketW> = Original::new();
static REAL_CLOSESOCKET: Original<FnCloseSocket> = Original::new();
static REAL_WSA_DUPLICATE_SOCKET_W: Original<FnWSADuplicateSocketW> = Original::new();
static REAL_WSA_IOCTL: Original<FnWSAIoctl> = Original::new();
static REAL_SEND: Original<FnSend> = Original::new();
static REAL_RECV: Original<FnRecv> = Original::new();
static REAL_SENDTO: Original<FnSendTo> = Original::new();
static REAL_RECVFROM: Original<FnRecvFrom> = Original::new();
static REAL_WSA_SEND: Original<FnWSASend> = Original::new();
static REAL_WSA_RECV: Original<FnWSARecv> = Original::new();
static REAL_WSA_SEND_TO: Original<FnWSASendTo> = Original::new();
static REAL_WSA_RECV_FROM: Original<FnWSARecvFrom> = Original::new();
static REAL_WSA_SEND_MSG: Original<FnWSASendMsg> = Original::new();
/// Belongs to the provider of the first socket it was asked for, unlike the others.
static REAL_WSA_RECV_MSG: Original<FnWSARecvMsg> = Original::new();

type FnGetEnvironmentVariableW = unsafe extern "system" fn(*const u16, *mut u16, u32) -> u32;
type FnMoveFileExW = unsafe extern "system" fn(*const u16, *const u16, u32) -> BOOL;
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

unsafe fn wide_ptr_to_string(ptr: *const u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let len = (0..).take_while(|&i| unsafe { *ptr.add(i) } != 0).count();
    Some(String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(ptr, len) }))
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn path_to_wide_nul(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn module_path(hmod: HMODULE) -> Option<PathBuf> {
    let mut buf = vec![0u16; 4096];
    let len = unsafe { GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
}

/// Absolute path without the `\\\\?\\` prefix that Rust programs such as the updater use.
fn normalize_path(path: &str) -> PathBuf {
    let path = path.trim();
    let plain = match path.get(..4) {
        Some(r"\\?\" | r"\??\") => match path.get(4..8) {
            Some(unc) if unc.eq_ignore_ascii_case(r"UNC\") => format!(r"\\{}", &path[8..]),
            _ => path[4..].to_string(),
        },
        _ => path.to_string(),
    };
    let wide = to_wide_nul(&plain);
    let mut buf = vec![0u16; 4096];
    let len = unsafe {
        GetFullPathNameW(wide.as_ptr(), buf.len() as u32, buf.as_mut_ptr(), core::ptr::null_mut())
    } as usize;
    if len == 0 || len >= buf.len() {
        return PathBuf::from(plain);
    }
    PathBuf::from(std::ffi::OsString::from_wide(&buf[..len]))
}

fn proxy_switch(cfg: &ProxyConfig) -> String {
    format!(" --proxy-server={}", cfg.format_chrome_proxy())
}

/// `--proxy-server` is for the main process of the Electron client only: other programs refuse it.
fn build_command_line_cache(proxy: Option<&ProxyConfig>, exe: &Path) -> Vec<u16> {
    let cmd = unsafe { wide_ptr_to_string(GetCommandLineW()) }.unwrap_or_default();
    let is_electron = file_name(exe).is_some_and(is_discord_executable)
        && exe.parent().is_some_and(is_app_dir);
    match proxy {
        Some(cfg) if is_electron && !cmd.contains("--type=") => {
            to_wide_nul(&insert_switch(&cmd, &proxy_switch(cfg)))
        }
        _ => to_wide_nul(&cmd),
    }
}

impl DllState {
    fn dll_dir(&self) -> &Path {
        self.dll_path.parent().unwrap_or(Path::new(""))
    }

    /// The file in the Discord root or, failing that, beside the DLL.
    fn find(&self, name: &str) -> PathBuf {
        find_file(&self.root_dir, self.dll_dir(), name)
    }

    fn propagate(&self) {
        propagate_to_app_dirs(&self.root_dir, &self.dll_path, |name| self.find(name));
    }
}

fn find_file(root: &Path, dll_dir: &Path, name: &str) -> PathBuf {
    let in_root = root.join(name);
    if in_root.is_file() { in_root } else { dll_dir.join(name) }
}

unsafe fn load_system_module(name: &str) -> HMODULE {
    let wide = to_wide_nul(name);
    let loaded = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if !loaded.is_null() {
        return loaded;
    }
    unsafe { LoadLibraryExW(wide.as_ptr(), core::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) }
}

/// Prepares a hook, which works only after `MH_EnableHook`.
unsafe fn create_hook<F: Copy>(
    module: HMODULE,
    name: &core::ffi::CStr,
    detour: F,
    original: &Original<F>,
) {
    if module.is_null() {
        return;
    }
    unsafe {
        let Some(target) = GetProcAddress(module, name.as_ptr().cast()) else {
            return;
        };
        let mut trampoline: *mut c_void = core::ptr::null_mut();
        let detour = core::mem::transmute_copy::<F, *mut c_void>(&detour);
        if MH_CreateHook(target as *mut c_void, detour, &mut trampoline) == MH_OK {
            original.ptr.store(trampoline, Ordering::Release);
        }
    }
}

/// False if drover already works in this process: the DLL may be both injected from the root and
/// loaded from an `app-*` folder. The name is shared with hdrover/discord-drover.
fn claim_process() -> bool {
    let name = format!("Local\\DroverHooksActive_PID_{}", unsafe { GetCurrentProcessId() });
    unsafe {
        let mutex = CreateMutexW(core::ptr::null(), 0, to_wide_nul(&name).as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            return false;
        }
    }
    true
}

pub unsafe fn init(hinst_dll: HMODULE) {
    unsafe { load_original_system_dll() };

    let exe = module_path(core::ptr::null_mut()).unwrap_or_default();
    let dll_path = module_path(hinst_dll).unwrap_or_default();
    let Some(dll_dir) = dll_path.parent() else {
        return;
    };
    if !file_name(&exe).is_some_and(is_any_discord_process) || !claim_process() {
        return;
    }
    let root_dir = discord_root_of(dll_dir);
    let options = load_options(&find_file(&root_dir, dll_dir, OPTIONS_FILENAME));
    let proxy = ProxyConfig::from_setting(&options.proxy);
    let proxy_udp = options.proxy_udp && proxy.is_some();
    let command_line_cache = build_command_line_cache(proxy.as_ref(), &exe);

    unsafe {
        let status = MH_Initialize();
        if status != MH_OK && status != MH_ERROR_ALREADY_INITIALIZED {
            return;
        }
        create_system_hooks(proxy.is_some());
        create_socket_hooks(proxy.as_ref(), proxy_udp);
    }
    let udp = proxy.as_ref().filter(|_| proxy_udp).map(start_udp_proxy);

    let _ = STATE.set(DllState {
        dll_path,
        root_dir,
        proxy,
        command_line_cache,
        sockets: SocketManager::new(),
        udp,
    });
    unsafe { MH_EnableHook(core::ptr::null_mut()) };
}

unsafe fn create_system_hooks(has_proxy: bool) {
    unsafe {
        let kernel32 = load_system_module("kernel32.dll");
        create_hook(
            kernel32,
            c"GetEnvironmentVariableW",
            my_get_environment_variable_w as FnGetEnvironmentVariableW,
            &REAL_GET_ENVIRONMENT_VARIABLE_W,
        );
        create_hook(
            kernel32,
            c"CreateProcessW",
            my_create_process_w as FnCreateProcessW,
            &REAL_CREATE_PROCESS_W,
        );
        create_hook(
            kernel32,
            c"MoveFileExW",
            my_move_file_ex_w as FnMoveFileExW,
            &REAL_MOVE_FILE_EX_W,
        );
        create_hook(
            kernel32,
            c"GetCommandLineW",
            my_get_command_line_w as FnGetCommandLineW,
            &REAL_GET_COMMAND_LINE_W,
        );
        if !has_proxy {
            return;
        }

        let ntdll = load_system_module("ntdll.dll");
        if let Some(f) = GetProcAddress(ntdll, c"NtQueryKey".as_ptr().cast()) {
            NT_QUERY_KEY.ptr.store(f as *mut c_void, Ordering::Release);
        }
        let advapi32 = load_system_module("advapi32.dll");
        create_hook(
            advapi32,
            c"RegQueryValueExW",
            my_reg_query_value_ex_w as FnRegQueryValueExW,
            &REAL_REG_QUERY_VALUE_EX_W,
        );
        create_hook(
            advapi32,
            c"RegGetValueW",
            my_reg_get_value_w as FnRegGetValueW,
            &REAL_REG_GET_VALUE_W,
        );
        create_hook(
            load_system_module("winhttp.dll"),
            c"WinHttpGetIEProxyConfigForCurrentUser",
            my_winhttp_get_ie_proxy_config as FnWinHttpGetIEProxyConfigForCurrentUser,
            &REAL_WINHTTP_GET_IE_PROXY,
        );
    }
}

unsafe fn create_socket_hooks(proxy: Option<&ProxyConfig>, proxy_udp: bool) {
    unsafe {
        let ws2 = load_system_module("ws2_32.dll");
        create_hook(ws2, c"socket", my_socket as FnSocket, &REAL_SOCKET);
        create_hook(ws2, c"WSASocketW", my_wsa_socket_w as FnWSASocketW, &REAL_WSA_SOCKET_W);
        create_hook(ws2, c"closesocket", my_closesocket as FnCloseSocket, &REAL_CLOSESOCKET);
        create_hook(ws2, c"sendto", my_sendto as FnSendTo, &REAL_SENDTO);
        create_hook(ws2, c"WSASendTo", my_wsa_send_to as FnWSASendTo, &REAL_WSA_SEND_TO);
        create_hook(ws2, c"WSASendMsg", my_wsa_send_msg as FnWSASendMsg, &REAL_WSA_SEND_MSG);
        create_hook(ws2, c"send", my_send as FnSend, &REAL_SEND);
        create_hook(ws2, c"recv", my_recv as FnRecv, &REAL_RECV);
        if proxy.is_some_and(needs_first_send) {
            create_hook(ws2, c"WSASend", my_wsa_send as FnWSASend, &REAL_WSA_SEND);
            create_hook(ws2, c"WSARecv", my_wsa_recv as FnWSARecv, &REAL_WSA_RECV);
        }
        if proxy_udp {
            create_hook(ws2, c"WSAIoctl", my_wsa_ioctl as FnWSAIoctl, &REAL_WSA_IOCTL);
            create_hook(ws2, c"recvfrom", my_recvfrom as FnRecvFrom, &REAL_RECVFROM);
            create_hook(
                ws2,
                c"WSARecvFrom",
                my_wsa_recv_from as FnWSARecvFrom,
                &REAL_WSA_RECV_FROM,
            );
            create_hook(
                ws2,
                c"WSADuplicateSocketW",
                my_wsa_duplicate_socket_w as FnWSADuplicateSocketW,
                &REAL_WSA_DUPLICATE_SOCKET_W,
            );
        }
    }
}

/// Whatever goes wrong here, the returned proxy refuses UDP rather than letting it out directly.
fn start_udp_proxy(cfg: &ProxyConfig) -> &'static UdpProxy {
    let udp = UdpProxy::new();
    if let Some(problem) = cfg.udp_problem() {
        trace(&format!("Not started, UDP is refused: {problem}."));
        return udp;
    }
    let real = (|| {
        REAL_RECVFROM.get()?;
        REAL_WSA_DUPLICATE_SOCKET_W.get()?;
        REAL_WSA_IOCTL.get()?;
        Some(RealFns {
            socket: REAL_SOCKET.get()?,
            closesocket: REAL_CLOSESOCKET.get()?,
            send: REAL_SEND.get()?,
            recv: REAL_RECV.get()?,
            wsa_send_to: REAL_WSA_SEND_TO.get()?,
            wsa_recv_from: REAL_WSA_RECV_FROM.get()?,
        })
    })();
    match real {
        Some(real) => {
            udp.start(real, &cfg.host, cfg.port);
            trace("Enabled.");
        }
        None => trace("Not started, UDP is refused: a Winsock function could not be hooked."),
    }
    udp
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
        if name.eq_ignore_ascii_case("http_proxy") || name.eq_ignore_ascii_case("https_proxy") {
            let value = to_wide_nul(&cfg.format_http_env());
            if lp_buffer.is_null() || (n_size as usize) < value.len() {
                return value.len() as u32;
            }
            unsafe { core::ptr::copy_nonoverlapping(value.as_ptr(), lp_buffer, value.len()) };
            return value.len() as u32 - 1;
        }
        if name.eq_ignore_ascii_case("no_proxy") {
            unsafe { SetLastError(ERROR_ENVVAR_NOT_FOUND) };
            return 0;
        }
    }
    match REAL_GET_ENVIRONMENT_VARIABLE_W.get() {
        Some(f) => unsafe { f(lp_name, lp_buffer, n_size) },
        None => 0,
    }
}

unsafe extern "system" fn my_winhttp_get_ie_proxy_config(
    config: *mut WinHttpCurrentUserIEProxyConfig,
) -> BOOL {
    if let Some(cfg) = STATE.get().and_then(|s| s.proxy.as_ref())
        && !config.is_null()
    {
        let server = to_wide_nul(&cfg.host_port());
        // The caller frees it with GlobalFree
        let copy = unsafe { GlobalAlloc(GMEM_FIXED, size_of_val(server.as_slice())) } as *mut u16;
        if copy.is_null() {
            return 0;
        }
        unsafe {
            core::ptr::copy_nonoverlapping(server.as_ptr(), copy, server.len());
            config.write(WinHttpCurrentUserIEProxyConfig {
                f_auto_detect: 0,
                lpsz_auto_config_url: core::ptr::null_mut(),
                lpsz_proxy: copy,
                lpsz_proxy_bypass: core::ptr::null_mut(),
            });
        }
        return 1;
    }
    match REAL_WINHTTP_GET_IE_PROXY.get() {
        Some(f) => unsafe { f(config) },
        None => 0,
    }
}

fn get_registry_key_path(hkey: HKEY) -> Option<String> {
    if hkey == HKEY_CURRENT_USER {
        return Some(REGISTRY_USER_CURRENT_USER.to_string());
    }
    let nt_query_key = NT_QUERY_KEY.get()?;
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
    } else if value_name.eq_ignore_ascii_case("ProxyOverride") {
        &[0, 0] // an empty string: no exceptions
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

    if lpcb_data.is_null() {
        return ERROR_INVALID_PARAMETER as i32;
    }
    if unsafe { *lpcb_data } < required_size {
        unsafe { *lpcb_data = required_size };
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

    let Some(f) = REAL_REG_QUERY_VALUE_EX_W.get() else {
        return ERROR_INVALID_FUNCTION;
    };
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

    let Some(f) = REAL_REG_GET_VALUE_W.get() else {
        return ERROR_INVALID_FUNCTION;
    };
    unsafe { f(h_key, lp_sub_key, lp_value, dw_flags, pdw_type, pv_data, pcb_data) }
}

unsafe extern "system" fn my_get_command_line_w() -> *mut u16 {
    if let Some(state) = STATE.get() {
        return state.command_line_cache.as_ptr().cast_mut();
    }
    match REAL_GET_COMMAND_LINE_W.get() {
        Some(f) => unsafe { f() },
        None => core::ptr::null_mut(),
    }
}

unsafe extern "system" fn my_move_file_ex_w(
    existing: *const u16,
    new: *const u16,
    flags: u32,
) -> BOOL {
    let Some(real) = REAL_MOVE_FILE_EX_W.get() else {
        return 0;
    };
    let (Some(state), Some(target)) = (STATE.get(), unsafe { wide_ptr_to_string(new) }) else {
        return unsafe { real(existing, new, flags) };
    };
    let target = normalize_path(&target);
    let source = normalize_path(&unsafe { wide_ptr_to_string(existing) }.unwrap_or_default());

    if let Some(redirected) = redirect_root_launcher(&state.root_dir, &source, &target) {
        let wide = path_to_wide_nul(&redirected);
        unsafe {
            let moved = real(existing, wide.as_ptr(), flags | MOVEFILE_REPLACE_EXISTING);
            let mut error = GetLastError();
            // After a failure the shim is only put back if no launcher is there at all
            restore_shim(&target, moved != 0);
            // On "access denied" Rust's fs::rename repeats the move past this hook
            if moved == 0 && error == ERROR_ACCESS_DENIED {
                error = ERROR_SHARING_VIOLATION;
            }
            SetLastError(error);
            return moved;
        }
    }

    unsafe {
        let moved = real(existing, new, flags);
        if moved != 0 && is_app_dir(&target) {
            let error = GetLastError();
            state.propagate();
            SetLastError(error);
        }
        moved
    }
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
    let Some(real) = REAL_CREATE_PROCESS_W.get() else {
        return 0;
    };
    let mut dll_to_inject = None;
    if let Some(state) = STATE.get() {
        let exe = normalize_path(&unsafe {
            executable_from_command_line(
                wide_ptr_to_string(lp_application_name).as_deref(),
                wide_ptr_to_string(lp_command_line).as_deref(),
            )
        });
        let name = file_name(&exe).unwrap_or_default();
        if is_discord_executable(name)
            || name.eq_ignore_ascii_case("reg.exe")
            || name.eq_ignore_ascii_case("updater_bootstrap.exe")
        {
            state.propagate();
        }
        if should_inject(&exe) {
            // LoadLibraryW can only be started in a process of our own bitness
            let dll = state.find(DLL_FILENAME);
            let ours = Some(cfg!(target_pointer_width = "64"));
            if file_is_win64(&exe) == ours && file_is_win64(&dll) == ours {
                dll_to_inject = Some(dll);
            }
        }
        if let Some(cfg) = &state.proxy
            && !lp_command_line.is_null()
        {
            let len = (0..).take_while(|&i| unsafe { *lp_command_line.add(i) } != 0).count();
            let line = unsafe { core::slice::from_raw_parts_mut(lp_command_line, len + 1) };
            strip_proxy_switch_wide(line, &proxy_switch(cfg));
        }
    }

    let suspend = if dll_to_inject.is_some() { CREATE_SUSPENDED } else { 0 };
    let created = unsafe {
        real(
            lp_application_name,
            lp_command_line,
            lp_process_attributes,
            lp_thread_attributes,
            b_inherit_handles,
            dw_creation_flags | suspend,
            lp_environment,
            lp_current_directory,
            lp_startup_info,
            lp_process_information,
        )
    };
    if created != 0
        && let Some(dll) = dll_to_inject
    {
        unsafe {
            let error = GetLastError();
            let process = &*lp_process_information;
            inject_dll(process.hProcess, &dll);
            if dw_creation_flags & CREATE_SUSPENDED == 0 {
                ResumeThread(process.hThread);
            }
            SetLastError(error);
        }
    }
    created
}

unsafe extern "system" fn my_socket(af: i32, kind: i32, protocol: i32) -> SOCKET {
    let Some(f) = REAL_SOCKET.get() else {
        return INVALID_SOCKET;
    };
    let sock = unsafe { f(af, kind, protocol) };
    if sock != INVALID_SOCKET
        && let Some(state) = STATE.get()
    {
        state.sockets.add(sock, kind, protocol);
        if let Some(udp) = state.udp {
            udp.on_socket_created(sock, None);
        }
    }
    sock
}

unsafe extern "system" fn my_wsa_socket_w(
    af: i32,
    kind: i32,
    protocol: i32,
    info: *const WSAPROTOCOL_INFOW,
    group: u32,
    flags: u32,
) -> SOCKET {
    let Some(f) = REAL_WSA_SOCKET_W.get() else {
        return INVALID_SOCKET;
    };
    let sock = unsafe { f(af, kind, protocol, info, group, flags) };
    if sock != INVALID_SOCKET
        && let Some(state) = STATE.get()
    {
        let info = unsafe { info.as_ref() };
        let pick = |given: i32, from_info: fn(&WSAPROTOCOL_INFOW) -> i32| match info {
            Some(info) if given == FROM_PROTOCOL_INFO => from_info(info),
            _ => given,
        };
        state.sockets.add(sock, pick(kind, |i| i.iSocketType), pick(protocol, |i| i.iProtocol));
        if let Some(udp) = state.udp {
            udp.on_socket_created(sock, info);
        }
    }
    sock
}

unsafe extern "system" fn my_wsa_duplicate_socket_w(
    sock: SOCKET,
    process: u32,
    info: *mut WSAPROTOCOL_INFOW,
) -> i32 {
    let Some(f) = REAL_WSA_DUPLICATE_SOCKET_W.get() else {
        return SOCKET_ERROR;
    };
    let result = unsafe { f(sock, process, info) };
    if result == 0
        && let Some(udp) = STATE.get().and_then(|s| s.udp)
        && let Some(info) = unsafe { info.as_ref() }
    {
        udp.on_socket_duplicated(sock, process, info);
    }
    result
}

unsafe extern "system" fn my_closesocket(sock: SOCKET) -> i32 {
    // Before the handle can be reused
    if let Some(state) = STATE.get() {
        state.sockets.remove(sock);
        if let Some(udp) = state.udp {
            udp.on_socket_closed(sock);
        }
    }
    match REAL_CLOSESOCKET.get() {
        Some(f) => unsafe { f(sock) },
        None => SOCKET_ERROR,
    }
}

/// Handles the first data of a TCP connection to the proxy, `None` when it is to be sent as it is.
fn first_tcp_send(sock: SOCKET, flags: i32, data: impl FnOnce() -> Vec<u8>) -> Option<i32> {
    let state = STATE.get()?;
    let cfg = state.proxy.as_ref().filter(|cfg| needs_first_send(cfg))?;
    let (send, recv) = (REAL_SEND.get()?, REAL_RECV.get()?);
    if !state.sockets.take_first_tcp_send(sock) {
        return None;
    }
    let data = data();
    match handle_first_send(cfg, &state.sockets, sock, send, recv, &data, flags) {
        FirstSend::PassThrough => None,
        FirstSend::Handled => Some(data.len() as i32),
        FirstSend::Failed => Some(SOCKET_ERROR),
    }
}

unsafe extern "system" fn my_send(sock: SOCKET, buf: *const u8, len: i32, flags: i32) -> i32 {
    if !buf.is_null() && len > 0 {
        let data = || unsafe { core::slice::from_raw_parts(buf, len as usize) }.to_vec();
        if let Some(result) = first_tcp_send(sock, flags, data) {
            return result;
        }
    }
    match REAL_SEND.get() {
        Some(f) => unsafe { f(sock, buf, len, flags) },
        None => SOCKET_ERROR,
    }
}

unsafe extern "system" fn my_wsa_send(
    sock: SOCKET,
    buffers: *const WSABUF,
    count: u32,
    sent: *mut u32,
    flags: u32,
    overlapped: *mut c_void,
    completion: Completion,
) -> i32 {
    let list = unsafe { wsabufs(buffers, count) };
    if total_len(list) > 0 {
        if overlapped.is_null() {
            match first_tcp_send(sock, flags as i32, || unsafe { gather(list) }) {
                Some(SOCKET_ERROR) => return SOCKET_ERROR,
                Some(len) => {
                    if !sent.is_null() {
                        unsafe { *sent = len as u32 };
                    }
                    return 0;
                }
                None => {}
            }
        } else if let Some(state) = STATE.get()
            && let Some(cfg) = &state.proxy
            && cfg.protocol == ProxyProtocol::Http
            && let Some((login, password)) = &cfg.auth
            && let [only] = list
            && state.sockets.take_first_tcp_send(sock)
        {
            // An overlapped buffer cannot grow, so the header replaces User-Agent
            let data = unsafe { core::slice::from_raw_parts_mut(only.buf, only.len as usize) };
            inject_proxy_auth_header(data, login, password);
        }
    }
    match REAL_WSA_SEND.get() {
        Some(f) => unsafe { f(sock, buffers, count, sent, flags, overlapped, completion) },
        None => SOCKET_ERROR,
    }
}

unsafe extern "system" fn my_recv(sock: SOCKET, buf: *mut u8, len: i32, flags: i32) -> i32 {
    let Some(f) = REAL_RECV.get() else {
        return SOCKET_ERROR;
    };
    if let Some(state) = STATE.get()
        && let Some(n) = unsafe {
            recv_proxy_reply(&state.sockets, sock, f, buf, len.max(0) as usize, flags)
        }
    {
        return n;
    }
    unsafe { f(sock, buf, len, flags) }
}

unsafe extern "system" fn my_wsa_recv(
    sock: SOCKET,
    buffers: *const WSABUF,
    count: u32,
    received: *mut u32,
    flags: *mut u32,
    overlapped: *mut c_void,
    completion: Completion,
) -> i32 {
    // Only synchronous reads (libuv): Chromium speaks SOCKS5 itself and tokio uses recv
    if overlapped.is_null()
        && !received.is_null()
        && !flags.is_null()
        && let Some(state) = STATE.get()
        && let Some(recv) = REAL_RECV.get()
        && let Some(first) = unsafe { wsabufs(buffers, count) }.iter().find(|b| b.len > 0)
        && let Some(n) = unsafe {
            recv_proxy_reply(
                &state.sockets,
                sock,
                recv,
                first.buf,
                first.len as usize,
                *flags as i32,
            )
        }
    {
        if n == SOCKET_ERROR {
            return SOCKET_ERROR;
        }
        unsafe {
            *received = n as u32;
            *flags = 0;
        }
        return 0;
    }
    match REAL_WSA_RECV.get() {
        Some(f) => unsafe { f(sock, buffers, count, received, flags, overlapped, completion) },
        None => SOCKET_ERROR,
    }
}

/// Sends the bypass packets before the first IP discovery on a socket that goes out directly.
unsafe fn before_direct_send(
    sock: SOCKET,
    buffers: &[WSABUF],
    to: *const SOCKADDR,
    to_len: i32,
) {
    let Some(state) = STATE.get() else {
        return;
    };
    if state.udp.is_some()
        || to.is_null()
        || to_len <= 0
        || total_len(buffers) != DISCOVERY_LEN
        || !unsafe { gather(buffers) }.starts_with(&DISCOVERY_HEAD)
        || !state.sockets.take_udp_discovery(sock)
    {
        return;
    }
    let Some(send) = REAL_SENDTO.get() else {
        return;
    };
    let extra = std::fs::read(state.find(PACKET_FILENAME)).unwrap_or_default();
    for packet in [extra.as_slice(), &[0], &[1]] {
        if !packet.is_empty() {
            unsafe { send(sock, packet.as_ptr(), packet.len() as i32, 0, to, to_len) };
        }
    }
    unsafe { Sleep(50) };
}

fn udp_message(buffers: *const WSABUF, count: u32, name: *const SOCKADDR, len: i32) -> WSAMSG {
    WSAMSG {
        name: name.cast_mut(),
        namelen: len,
        lpBuffers: buffers.cast_mut(),
        dwBufferCount: count,
        Control: WSABUF { len: 0, buf: core::ptr::null_mut() },
        dwFlags: 0,
    }
}

unsafe extern "system" fn my_sendto(
    sock: SOCKET,
    buf: *const u8,
    len: i32,
    flags: i32,
    to: *const SOCKADDR,
    to_len: i32,
) -> i32 {
    if len == 0 || (len > 0 && !buf.is_null()) {
        let buffer = WSABUF { len: len as u32, buf: buf.cast_mut() };
        if let Some(udp) = STATE.get().and_then(|s| s.udp) {
            let msg = udp_message(&buffer, 1, to, to_len);
            let (sent, overlapped) = (core::ptr::null_mut(), core::ptr::null_mut());
            match unsafe { udp.send_msg(sock, &msg, flags as u32, sent, overlapped, None) } {
                Some(0) => return len,
                Some(error) => return error,
                None => {}
            }
        }
        unsafe { before_direct_send(sock, &[buffer], to, to_len) };
    }
    match REAL_SENDTO.get() {
        Some(f) => unsafe { f(sock, buf, len, flags, to, to_len) },
        None => SOCKET_ERROR,
    }
}

unsafe extern "system" fn my_wsa_send_to(
    sock: SOCKET,
    buffers: *const WSABUF,
    count: u32,
    sent: *mut u32,
    flags: u32,
    to: *const SOCKADDR,
    to_len: i32,
    overlapped: *mut c_void,
    completion: Completion,
) -> i32 {
    if let Some(udp) = STATE.get().and_then(|s| s.udp) {
        let msg = udp_message(buffers, count, to, to_len);
        if let Some(result) = unsafe { udp.send_msg(sock, &msg, flags, sent, overlapped, completion) }
        {
            return result;
        }
    }
    unsafe { before_direct_send(sock, wsabufs(buffers, count), to, to_len) };
    match REAL_WSA_SEND_TO.get() {
        Some(f) => unsafe {
            f(sock, buffers, count, sent, flags, to, to_len, overlapped, completion)
        },
        None => SOCKET_ERROR,
    }
}

unsafe extern "system" fn my_wsa_send_msg(
    sock: SOCKET,
    msg: *const WSAMSG,
    flags: u32,
    sent: *mut u32,
    overlapped: *mut c_void,
    completion: Completion,
) -> i32 {
    if let Some(message) = unsafe { msg.as_ref() } {
        if let Some(udp) = STATE.get().and_then(|s| s.udp)
            && let Some(result) =
                unsafe { udp.send_msg(sock, message, flags, sent, overlapped, completion) }
        {
            return result;
        }
        unsafe {
            let buffers = wsabufs(message.lpBuffers, message.dwBufferCount);
            before_direct_send(sock, buffers, message.name, message.namelen);
        }
    }
    match REAL_WSA_SEND_MSG.get() {
        Some(f) => unsafe { f(sock, msg, flags, sent, overlapped, completion) },
        None => SOCKET_ERROR,
    }
}

unsafe extern "system" fn my_recvfrom(
    sock: SOCKET,
    buf: *mut u8,
    len: i32,
    flags: i32,
    from: *mut SOCKADDR,
    from_len: *mut i32,
) -> i32 {
    if len > 0 && !buf.is_null() {
        let buffer = WSABUF { len: len as u32, buf };
        let mut flags = flags as u32;
        let mut received = 0u32;
        let result =
            unsafe { udp_recv(sock, &buffer, 1, &mut received, &mut flags, from, from_len) };
        match result {
            Some(0) => return received as i32,
            Some(error) => return error,
            None => {}
        }
    }
    match REAL_RECVFROM.get() {
        Some(f) => unsafe { f(sock, buf, len, flags, from, from_len) },
        None => SOCKET_ERROR,
    }
}

unsafe fn udp_recv(
    sock: SOCKET,
    buffers: *const WSABUF,
    count: u32,
    received: *mut u32,
    flags: *mut u32,
    from: *mut SOCKADDR,
    from_len: *mut i32,
) -> Option<i32> {
    let udp = STATE.get()?.udp?;
    let in_flags = unsafe { flags.as_ref() }?;
    let has_from = !from.is_null() && !from_len.is_null();
    let (name, name_len) =
        if has_from { (from, unsafe { *from_len }) } else { (core::ptr::null_mut(), 0) };
    let mut msg = udp_message(buffers, count, name, name_len);
    msg.dwFlags = *in_flags;
    let result = unsafe { udp.recv_msg(sock, &mut msg, received, None) }?;
    unsafe {
        *flags = msg.dwFlags;
        if has_from {
            *from_len = msg.namelen;
        }
    }
    Some(result)
}

unsafe extern "system" fn my_wsa_recv_from(
    sock: SOCKET,
    buffers: *const WSABUF,
    count: u32,
    received: *mut u32,
    flags: *mut u32,
    from: *mut SOCKADDR,
    from_len: *mut i32,
    overlapped: *mut c_void,
    completion: Completion,
) -> i32 {
    if overlapped.is_null()
        && let Some(result) =
            unsafe { udp_recv(sock, buffers, count, received, flags, from, from_len) }
    {
        return result;
    }
    match REAL_WSA_RECV_FROM.get() {
        Some(f) => unsafe {
            f(sock, buffers, count, received, flags, from, from_len, overlapped, completion)
        },
        None => SOCKET_ERROR,
    }
}

unsafe extern "system" fn my_wsa_recv_msg(
    sock: SOCKET,
    msg: *mut WSAMSG,
    received: *mut u32,
    overlapped: *mut c_void,
    completion: Completion,
) -> i32 {
    let Some(real) = REAL_WSA_RECV_MSG.get() else {
        return SOCKET_ERROR;
    };
    if overlapped.is_null()
        && let Some(udp) = STATE.get().and_then(|s| s.udp)
        && let Some(message) = unsafe { msg.as_mut() }
        && let Some(result) = unsafe { udp.recv_msg(sock, message, received, Some(real)) }
    {
        return result;
    }
    unsafe { real(sock, msg, received, overlapped, completion) }
}

fn guid_key(guid: GUID) -> (u32, u16, u16, [u8; 8]) {
    (guid.data1, guid.data2, guid.data3, guid.data4)
}

/// `WSASendMsg` and `WSARecvMsg` are usually looked up with `WSAIoctl`, past the hooks of the
/// exports. `WSARecvMsg` has no export, so only the first provider's one can be replaced.
unsafe extern "system" fn my_wsa_ioctl(
    sock: SOCKET,
    code: u32,
    input: *const c_void,
    input_len: u32,
    output: *mut c_void,
    output_len: u32,
    returned: *mut u32,
    overlapped: *mut c_void,
    completion: Completion,
) -> i32 {
    let Some(real) = REAL_WSA_IOCTL.get() else {
        return SOCKET_ERROR;
    };
    // Read before the call: input and output may be the same buffer
    let wanted = (code == SIO_GET_EXTENSION_FUNCTION_POINTER
        && !input.is_null()
        && input_len as usize >= size_of::<GUID>())
    .then(|| guid_key(unsafe { input.cast::<GUID>().read_unaligned() }));
    let result = unsafe {
        real(sock, code, input, input_len, output, output_len, returned, overlapped, completion)
    };
    let Some(wanted) = wanted.filter(|_| result == 0 && !output.is_null()) else {
        return result;
    };
    let slot = output.cast::<*mut c_void>();
    if wanted == guid_key(WSAID_WSASENDMSG) {
        let hook: FnWSASendMsg = my_wsa_send_msg;
        unsafe { slot.write_unaligned(hook as *mut c_void) };
    } else if wanted == guid_key(WSAID_WSARECVMSG) {
        let found = unsafe { slot.read_unaligned() };
        let kept = REAL_WSA_RECV_MSG
            .ptr
            .compare_exchange(core::ptr::null_mut(), found, Ordering::AcqRel, Ordering::Acquire)
            .unwrap_or_else(|kept| kept);
        if !found.is_null() && (kept.is_null() || kept == found) {
            let hook: FnWSARecvMsg = my_wsa_recv_msg;
            unsafe { slot.write_unaligned(hook as *mut c_void) };
        }
    }
    result
}
