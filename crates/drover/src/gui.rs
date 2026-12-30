use std::env;
use std::path::PathBuf;
use std::ptr;

use drover_common::discord::find_most_suitable_options_path;
use drover_common::install::{install_to_roots, uninstall_from_roots};
use drover_common::options::{DroverOptions, load_options};
use drover_common::proxy::{ProxyConfig, ProxyProtocol};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE, CreateFontW, DEFAULT_CHARSET,
    DEFAULT_PITCH, DeleteObject, FF_DONTCARE, HBRUSH, HFONT, OUT_DEFAULT_PRECIS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    ICC_LINK_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, NM_CLICK,
    NM_RETURN, NMHDR, WC_LINK,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON,
    BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW,
    DefWindowProcW, DispatchMessageW, ES_AUTOHSCROLL, ES_NUMBER, ES_PASSWORD, GWLP_USERDATA,
    GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, IDC_ARROW,
    IsDialogMessageW, LoadCursorW, LoadIconW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MSG,
    MessageBoxW, PostQuitMessage, RegisterClassExW, SW_SHOW, SWP_NOMOVE, SWP_NOZORDER,
    SendMessageW, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TranslateMessage,
    WM_COMMAND, WM_DESTROY, WM_NOTIFY, WM_SETFONT, WNDCLASSEXW, WS_CAPTION, WS_CHILD,
    WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_GROUP, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE,
};

use crate::embedded::embedded_assets;
use crate::windows_env::{find_discord_roots, is_discord_running, open_github_url, to_wide};

const ID_RADIO_HTTP: i32 = 101;
const ID_RADIO_SOCKS5: i32 = 102;
const ID_RADIO_DIRECT: i32 = 103;
const ID_EDIT_HOST: i32 = 104;
const ID_EDIT_PORT: i32 = 105;
const ID_CHECK_AUTH: i32 = 106;
const ID_EDIT_LOGIN: i32 = 107;
const ID_EDIT_PASSWORD: i32 = 108;
const ID_BTN_INSTALL: i32 = 109;
const ID_BTN_UNINSTALL: i32 = 110;
const ID_LINK_GITHUB: i32 = 111;
const ID_CHECK_UDP: i32 = 112;

const BST_UNCHECKED: usize = 0;
const BST_CHECKED: usize = 1;

struct GuiState {
    hwnd: HWND,
    font: HFONT,
    radio_http: HWND,
    radio_socks5: HWND,
    radio_direct: HWND,
    edit_host: HWND,
    edit_port: HWND,
    check_auth: HWND,
    edit_login: HWND,
    edit_password: HWND,
    check_udp: HWND,
}

impl GuiState {
    fn is_checked(ctrl: HWND) -> bool {
        unsafe { SendMessageW(ctrl, BM_GETCHECK, 0, 0) as usize == BST_CHECKED }
    }

    fn set_checked(ctrl: HWND, checked: bool) {
        let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
        unsafe {
            SendMessageW(ctrl, BM_SETCHECK, state, 0);
        }
    }

    fn get_text(ctrl: HWND) -> String {
        let len = unsafe { GetWindowTextLengthW(ctrl) };
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = unsafe { GetWindowTextW(ctrl, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..copied.max(0) as usize])
    }

    fn set_text(ctrl: HWND, text: &str) {
        let wide = to_wide(text);
        unsafe {
            SetWindowTextW(ctrl, wide.as_ptr());
        }
    }

    fn update_enabled_states(&self) {
        let direct = Self::is_checked(self.radio_direct);
        let auth = !direct && Self::is_checked(self.check_auth);
        set_enabled(self.edit_host, !direct);
        set_enabled(self.edit_port, !direct);
        set_enabled(self.check_auth, !direct);
        set_enabled(self.edit_login, auth);
        set_enabled(self.edit_password, auth);
        set_enabled(self.check_udp, Self::is_checked(self.radio_socks5));
    }

    fn load_initial_options(&self) {
        let dirs = find_discord_roots();
        let current_dir = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let Some(opt_path) = find_most_suitable_options_path(&dirs, &current_dir) else {
            Self::set_checked(self.radio_http, true);
            self.update_enabled_states();
            return;
        };

        let opts = load_options(&opt_path);
        Self::set_checked(self.check_udp, opts.proxy_udp);
        if opts.proxy.trim().is_empty() {
            Self::set_checked(self.radio_direct, true);
            self.update_enabled_states();
            return;
        }

        if let Some(cfg) = ProxyConfig::parse(&opts.proxy) {
            match cfg.protocol {
                ProxyProtocol::Http => Self::set_checked(self.radio_http, true),
                ProxyProtocol::Socks5 => Self::set_checked(self.radio_socks5, true),
            }
            Self::set_text(self.edit_host, &cfg.host);
            Self::set_text(self.edit_port, &cfg.port.to_string());
            if let Some((login, password)) = cfg.auth {
                Self::set_checked(self.check_auth, true);
                Self::set_text(self.edit_login, &login);
                Self::set_text(self.edit_password, &password);
            }
        } else {
            Self::set_checked(self.radio_http, true);
        }
        self.update_enabled_states();
    }

    fn handle_install(&self) {
        let options = if Self::is_checked(self.radio_direct) {
            DroverOptions::default()
        } else {
            let protocol = if Self::is_checked(self.radio_socks5) {
                ProxyProtocol::Socks5
            } else {
                ProxyProtocol::Http
            };
            let host = Self::get_text(self.edit_host).trim().to_string();
            if host.is_empty() {
                show_message(self.hwnd, "Discord Drover", "Please enter a host name.", true);
                return;
            }
            let port_str = Self::get_text(self.edit_port);
            let Ok(port) = port_str.trim().parse::<u16>() else {
                show_message(
                    self.hwnd,
                    "Discord Drover",
                    "Please enter a valid port number (1-65535).",
                    true,
                );
                return;
            };
            if port == 0 {
                show_message(
                    self.hwnd,
                    "Discord Drover",
                    "Port number must be between 1 and 65535.",
                    true,
                );
                return;
            }
            let auth = if Self::is_checked(self.check_auth) {
                let login = Self::get_text(self.edit_login).trim().to_string();
                let password = Self::get_text(self.edit_password).trim().to_string();
                if login.is_empty() || password.is_empty() {
                    show_message(
                        self.hwnd,
                        "Discord Drover",
                        "Please enter both login and password when authentication is enabled.",
                        true,
                    );
                    return;
                }
                Some((login, password))
            } else {
                None
            };

            let cfg = ProxyConfig {
                protocol,
                host,
                port,
                auth,
            };
            let proxy_udp =
                protocol == ProxyProtocol::Socks5 && Self::is_checked(self.check_udp);
            let problem = if protocol == ProxyProtocol::Socks5 && cfg.auth.is_some() {
                Some(
                    "Authentication for SOCKS5 is not supported. Please use a proxy without it, or \
                     an HTTP proxy.",
                )
            } else if ProxyConfig::parse(&cfg.format_proxy_url()).as_ref() != Some(&cfg) {
                Some("Please enter a valid host name; the login cannot contain a colon.")
            } else if proxy_udp && cfg.udp_problem().is_some() {
                Some(
                    "Voice and video can only go through a proxy with an IPv4 address or a host \
                     name.",
                )
            } else {
                None
            };
            if let Some(problem) = problem {
                show_message(self.hwnd, "Discord Drover", problem, true);
                return;
            }
            DroverOptions {
                proxy: cfg.format_proxy_url(),
                proxy_udp,
            }
        };

        let dirs = find_discord_roots();
        if dirs.is_empty() {
            show_message(
                self.hwnd,
                "Discord Drover",
                "No Discord installations were found.",
                true,
            );
            return;
        }

        if is_discord_running() {
            show_message(
                self.hwnd,
                "Discord Drover",
                "Discord is currently running. Please close Discord completely and try again.",
                true,
            );
            return;
        }

        let errors = install_to_roots(&dirs, &options, &embedded_assets());
        if errors.is_empty() {
            let list: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
            let msg = format!(
                "Successfully installed Drover into {} directory(ies):\n\n{}",
                dirs.len(),
                list.join("\n")
            );
            show_message(self.hwnd, "Discord Drover", &msg, false);
        } else {
            let msg = format!(
                "Some files could not be installed:\n\n{}",
                errors.join("\n")
            );
            show_message(self.hwnd, "Discord Drover", &msg, true);
        }
    }

    fn handle_uninstall(&self) {
        let dirs = find_discord_roots();
        if dirs.is_empty() {
            show_message(
                self.hwnd,
                "Discord Drover",
                "No Discord installations were found.",
                true,
            );
            return;
        }

        if is_discord_running() {
            show_message(
                self.hwnd,
                "Discord Drover",
                "Discord is currently running. Please close Discord completely and try again.",
                true,
            );
            return;
        }

        let errors = uninstall_from_roots(&dirs);
        if errors.is_empty() {
            let list: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
            let msg = format!(
                "Successfully uninstalled Drover from {} directory(ies):\n\n{}",
                dirs.len(),
                list.join("\n")
            );
            show_message(self.hwnd, "Discord Drover", &msg, false);
        } else {
            let msg = format!(
                "Some files could not be restored or removed:\n\n{}",
                errors.join("\n")
            );
            show_message(self.hwnd, "Discord Drover", &msg, true);
        }
    }
}

fn set_enabled(ctrl: HWND, enabled: bool) {
    unsafe extern "system" {
        fn EnableWindow(hwnd: HWND, b_enable: i32) -> i32;
    }
    unsafe {
        EnableWindow(ctrl, if enabled { 1 } else { 0 });
    }
}

fn show_message(hwnd: HWND, title: &str, body: &str, is_error: bool) {
    let title_w = to_wide(title);
    let body_w = to_wide(body);
    let flags = MB_OK | if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };
    unsafe {
        MessageBoxW(hwnd, body_w.as_ptr(), title_w.as_ptr(), flags);
    }
}

fn scale(px: i32, dpi: u32) -> i32 {
    ((px as i64 * dpi as i64 + 48) / 96) as i32
}

#[allow(clippy::too_many_arguments)]
fn create_control(
    parent: HWND,
    hinstance: HINSTANCE,
    font: HFONT,
    class_name: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    dpi: u32,
) -> HWND {
    let class_w = to_wide(class_name);
    let text_w = to_wide(text);
    let ctrl = unsafe {
        CreateWindowExW(
            ex_style,
            class_w.as_ptr(),
            text_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            scale(x, dpi),
            scale(y, dpi),
            scale(w, dpi),
            scale(h, dpi),
            parent,
            id as isize as _,
            hinstance,
            ptr::null(),
        )
    };
    if !ctrl.is_null() && !font.is_null() {
        unsafe {
            SendMessageW(ctrl, WM_SETFONT, font as usize, 1);
        }
    }
    ctrl
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut GuiState;
            if !ptr.is_null() {
                let state = unsafe { &*ptr };
                let id = (wparam & 0xffff) as i32;
                let code = ((wparam >> 16) & 0xffff) as u32;
                if code == BN_CLICKED {
                    match id {
                        ID_RADIO_HTTP | ID_RADIO_SOCKS5 | ID_RADIO_DIRECT | ID_CHECK_AUTH => {
                            state.update_enabled_states();
                        }
                        ID_BTN_INSTALL => state.handle_install(),
                        ID_BTN_UNINSTALL => state.handle_uninstall(),
                        _ => {}
                    }
                }
            }
            0
        }
        WM_NOTIFY => {
            let nmhdr = lparam as *const NMHDR;
            if !nmhdr.is_null() {
                let hdr = unsafe { &*nmhdr };
                if hdr.idFrom == ID_LINK_GITHUB as usize
                    && (hdr.code == NM_CLICK || hdr.code == NM_RETURN)
                {
                    open_github_url();
                }
            }
            0
        }
        WM_DESTROY => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut GuiState;
            if !ptr.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let state = Box::from_raw(ptr);
                    if !state.font.is_null() {
                        DeleteObject(state.font);
                    }
                }
            }
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run() -> i32 {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_STANDARD_CLASSES | ICC_LINK_CLASS,
    };
    unsafe {
        InitCommonControlsEx(&icc);
    }

    let hinstance = unsafe { GetModuleHandleW(ptr::null()) };
    let class_name = to_wide("DiscordDroverWindowClass");
    let title = to_wide(concat!("Discord Drover v", env!("CARGO_PKG_VERSION")));

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: unsafe { LoadIconW(hinstance, ptr::without_provenance::<u16>(1)) },
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
        hbrBackground: (COLOR_BTNFACE + 1) as isize as HBRUSH,
        lpszMenuName: ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: unsafe { LoadIconW(hinstance, ptr::without_provenance::<u16>(1)) },
    };

    if unsafe { RegisterClassExW(&wc) } == 0 {
        return 1;
    }

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex_style = WS_EX_CONTROLPARENT;
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            380,
            300,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        return 1;
    }

    let dpi = unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 { 96 } else { d }
    };

    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(360, dpi),
        bottom: scale(290, dpi),
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut rect, style, 0, ex_style, dpi);
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            0,
            0,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOMOVE | SWP_NOZORDER,
        );
    }

    let font_height = -((9 * dpi as i32 + 36) / 72);
    let font_name = to_wide("Segoe UI");
    let font = unsafe {
        CreateFontW(
            font_height,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            font_name.as_ptr(),
        )
    };

    let radio_http = create_control(
        hwnd,
        hinstance,
        font,
        "BUTTON",
        "HTTP",
        WS_GROUP | WS_TABSTOP | BS_AUTORADIOBUTTON as u32,
        0,
        16,
        14,
        70,
        22,
        ID_RADIO_HTTP,
        dpi,
    );
    let radio_socks5 = create_control(
        hwnd,
        hinstance,
        font,
        "BUTTON",
        "SOCKS5",
        WS_TABSTOP | BS_AUTORADIOBUTTON as u32,
        0,
        96,
        14,
        80,
        22,
        ID_RADIO_SOCKS5,
        dpi,
    );
    let radio_direct = create_control(
        hwnd,
        hinstance,
        font,
        "BUTTON",
        "Direct",
        WS_TABSTOP | BS_AUTORADIOBUTTON as u32,
        0,
        186,
        14,
        70,
        22,
        ID_RADIO_DIRECT,
        dpi,
    );

    create_control(
        hwnd,
        hinstance,
        font,
        "STATIC",
        "Host name:",
        WS_GROUP,
        0,
        16,
        48,
        95,
        20,
        0,
        dpi,
    );
    let edit_host = create_control(
        hwnd,
        hinstance,
        font,
        "EDIT",
        "",
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        WS_EX_CLIENTEDGE,
        118,
        45,
        226,
        24,
        ID_EDIT_HOST,
        dpi,
    );

    create_control(
        hwnd,
        hinstance,
        font,
        "STATIC",
        "Port number:",
        0,
        0,
        16,
        80,
        95,
        20,
        0,
        dpi,
    );
    let edit_port = create_control(
        hwnd,
        hinstance,
        font,
        "EDIT",
        "",
        WS_TABSTOP | ES_AUTOHSCROLL as u32 | ES_NUMBER as u32,
        WS_EX_CLIENTEDGE,
        118,
        77,
        100,
        24,
        ID_EDIT_PORT,
        dpi,
    );

    let check_auth = create_control(
        hwnd,
        hinstance,
        font,
        "BUTTON",
        "Authentication",
        WS_GROUP | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        0,
        16,
        112,
        150,
        22,
        ID_CHECK_AUTH,
        dpi,
    );

    create_control(
        hwnd,
        hinstance,
        font,
        "STATIC",
        "Login:",
        0,
        0,
        16,
        144,
        95,
        20,
        0,
        dpi,
    );
    let edit_login = create_control(
        hwnd,
        hinstance,
        font,
        "EDIT",
        "",
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        WS_EX_CLIENTEDGE,
        118,
        141,
        226,
        24,
        ID_EDIT_LOGIN,
        dpi,
    );

    create_control(
        hwnd,
        hinstance,
        font,
        "STATIC",
        "Password:",
        0,
        0,
        16,
        176,
        95,
        20,
        0,
        dpi,
    );
    let edit_password = create_control(
        hwnd,
        hinstance,
        font,
        "EDIT",
        "",
        WS_TABSTOP | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32,
        WS_EX_CLIENTEDGE,
        118,
        173,
        226,
        24,
        ID_EDIT_PASSWORD,
        dpi,
    );

    let check_udp = create_control(
        hwnd,
        hinstance,
        font,
        "BUTTON",
        "Voice and video through the proxy (UDP)",
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        0,
        16,
        208,
        328,
        22,
        ID_CHECK_UDP,
        dpi,
    );

    let link_name = String::from_utf16_lossy(unsafe {
        let mut len = 0;
        while *WC_LINK.add(len) != 0 {
            len += 1;
        }
        std::slice::from_raw_parts(WC_LINK, len)
    });
    create_control(
        hwnd,
        hinstance,
        font,
        &link_name,
        "<a href=\"https://github.com/oviron/discord-drover-rs\">View on GitHub</a>",
        WS_TABSTOP,
        0,
        16,
        251,
        120,
        20,
        ID_LINK_GITHUB,
        dpi,
    );

    create_control(
        hwnd,
        hinstance,
        font,
        "BUTTON",
        "Install",
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        0,
        174,
        244,
        82,
        28,
        ID_BTN_INSTALL,
        dpi,
    );
    create_control(
        hwnd,
        hinstance,
        font,
        "BUTTON",
        "Uninstall",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        0,
        262,
        244,
        82,
        28,
        ID_BTN_UNINSTALL,
        dpi,
    );

    let state = Box::new(GuiState {
        hwnd,
        font,
        radio_http,
        radio_socks5,
        radio_direct,
        edit_host,
        edit_port,
        check_auth,
        edit_login,
        edit_password,
        check_udp,
    });
    state.load_initial_options();
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        ShowWindow(hwnd, SW_SHOW);
    }

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) } > 0 {
        if unsafe { IsDialogMessageW(hwnd, &msg) } == 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    msg.wParam as i32
}
