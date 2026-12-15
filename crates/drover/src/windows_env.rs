use std::collections::HashSet;
use std::env;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;

use drover_common::discord::{find_discord_dirs_in_base, is_discord_executable};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub const GITHUB_URL: &str = "https://github.com/oviron/discord-drover-rs";

pub(crate) fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn read_hkcu_reg_string(subkey: &str, value_name: Option<&str>) -> Option<String> {
    let subkey_w = to_wide(subkey);
    let value_w = value_name.map(to_wide);
    let value_ptr = value_w.as_ref().map_or(ptr::null(), |v| v.as_ptr());

    let mut hkey = ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) };
    if status != ERROR_SUCCESS {
        return None;
    }

    let mut reg_type = 0u32;
    let mut byte_len = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            value_ptr,
            ptr::null_mut(),
            &mut reg_type,
            ptr::null_mut(),
            &mut byte_len,
        )
    };
    if status != ERROR_SUCCESS || byte_len == 0 || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ) {
        unsafe { RegCloseKey(hkey) };
        return None;
    }

    let word_len = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0u16; word_len];
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            value_ptr,
            ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr().cast::<u8>(),
            &mut byte_len,
        )
    };
    unsafe { RegCloseKey(hkey) };

    if status != ERROR_SUCCESS {
        return None;
    }

    let actual_words = (byte_len as usize / 2).min(buf.len());
    let end = buf[..actual_words]
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(actual_words);
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn extract_exe_from_command(cmd: &str) -> Option<PathBuf> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    let exe_str = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        trimmed.split_whitespace().next()?
    };
    let exe_path = PathBuf::from(exe_str);
    let parent = exe_path.parent()?;
    if let Some(name) = parent.file_name().and_then(|n| n.to_str()) {
        let lower = name.to_ascii_lowercase();
        if (lower.starts_with("app-") || lower.starts_with("phoenix-"))
            && let Some(grandparent) = parent.parent()
        {
            return Some(grandparent.to_path_buf());
        }
    }
    Some(parent.to_path_buf())
}

fn push_unique_dir(out: &mut Vec<PathBuf>, seen: &mut HashSet<String>, path: PathBuf) {
    if !path.is_dir() {
        return;
    }
    let key = path
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    if seen.insert(key) {
        out.push(path);
    }
}

pub fn find_discord_base_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for name in [
        "Discord",
        "DiscordCanary",
        "DiscordPTB",
        "DiscordPhoenix",
    ] {
        let subkey = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{name}");
        if let Some(loc) = read_hkcu_reg_string(&subkey, Some("InstallLocation")) {
            push_unique_dir(&mut out, &mut seen, PathBuf::from(loc));
        }
    }

    if let Some(cmd) = read_hkcu_reg_string(r"Software\Classes\Discord\shell\open\command", None)
        && let Some(base) = extract_exe_from_command(&cmd)
    {
        push_unique_dir(&mut out, &mut seen, base);
    }

    if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
        let base_root = PathBuf::from(local_app_data);
        for name in ["Discord", "DiscordCanary", "DiscordPTB"] {
            push_unique_dir(&mut out, &mut seen, base_root.join(name));
        }
    }

    out
}

pub fn find_discord_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for base in find_discord_base_dirs() {
        for dir in find_discord_dirs_in_base(&base) {
            push_unique_dir(&mut out, &mut seen, dir);
        }
    }
    out
}

pub fn is_discord_running() -> bool {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return false;
    }

    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

    let mut found = false;
    if unsafe { Process32FirstW(snapshot, &mut entry) } != 0 {
        loop {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if is_discord_executable(&name) {
                found = true;
                break;
            }
            if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
                break;
            }
        }
    }

    unsafe { CloseHandle(snapshot) };
    found
}

pub fn open_github_url() {
    let verb = to_wide("open");
    let url = to_wide(GITHUB_URL);
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}


