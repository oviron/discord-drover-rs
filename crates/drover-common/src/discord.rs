use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::options::{
    DLL_FILENAME, DLL_FILENAME_X64, DLL_FILENAME_X86, OPTIONS_FILENAME, PHOENIX_DLL_FILENAME,
};

pub const DISCORD_EXES: [&str; 3] = ["Discord.exe", "DiscordCanary.exe", "DiscordPTB.exe"];
pub const DISCORD_DIR_PREFIXES: [&str; 2] = ["app-", "phoenix-"];

const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_FILE_MACHINE_I386: u16 = 0x014c;

pub fn is_discord_executable(filename: &str) -> bool {
    DISCORD_EXES
        .iter()
        .any(|exe| exe.eq_ignore_ascii_case(filename))
}

pub fn dir_has_discord_executable(dir: &Path) -> bool {
    DISCORD_EXES.iter().any(|exe| dir.join(exe).is_file())
}

pub fn is_phoenix_dir(dir: &Path) -> bool {
    let leaf_is_phoenix = dir
        .to_str()
        .and_then(|s| s.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next())
        .is_some_and(|leaf| {
            leaf.len() >= 8 && leaf[..8].eq_ignore_ascii_case("phoenix-")
        });

    leaf_is_phoenix || dir.join("discord_media_core.dll").is_file()
}

pub fn target_dll_filename(is_phoenix: bool) -> &'static str {
    if is_phoenix {
        PHOENIX_DLL_FILENAME
    } else {
        DLL_FILENAME
    }
}

/// Inspects a PE header slice (`>= 4096` bytes recommended) and returns `Some(true)` for AMD64,
/// `Some(false)` for x86 i386, or `None` if not a recognized PE image.
pub fn pe_is_win64(bytes: &[u8]) -> Option<bool> {
    if bytes.len() < 0x40 || bytes[0] != b'M' || bytes[1] != b'Z' {
        return None;
    }
    let pe_off = u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]]) as usize;
    if pe_off.checked_add(6)? > bytes.len() {
        return None;
    }
    if &bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes([bytes[pe_off + 4], bytes[pe_off + 5]]);
    match machine {
        IMAGE_FILE_MACHINE_AMD64 => Some(true),
        IMAGE_FILE_MACHINE_I386 => Some(false),
        _ => None,
    }
}

pub fn file_is_win64(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 4096];
    let Ok(n) = f.read(&mut buf) else {
        return false;
    };
    pe_is_win64(&buf[..n]).unwrap_or(false)
}

pub fn discord_exe_is_win64(dir: &Path) -> bool {
    for exe in DISCORD_EXES {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return file_is_win64(&candidate);
        }
    }
    false
}

/// Selects the source DLL from `src_dir` matching the bitness of the Discord executable in `discord_dir`.
pub fn dll_source_for_dir(
    src_dir: &Path,
    discord_dir: &Path,
    fallback_module_path: Option<&Path>,
) -> Option<PathBuf> {
    let is_x64 = discord_exe_is_win64(discord_dir);
    let arch_name = if is_x64 {
        DLL_FILENAME_X64
    } else {
        DLL_FILENAME_X86
    };

    let arch_path = src_dir.join(arch_name);
    if arch_path.is_file() {
        return Some(arch_path);
    }

    for generic in [DLL_FILENAME, PHOENIX_DLL_FILENAME] {
        let p = src_dir.join(generic);
        if p.is_file() && file_is_win64(&p) == is_x64 {
            return Some(p);
        }
    }

    if let Some(fb) = fallback_module_path
        && fb.is_file()
        && file_is_win64(fb) == is_x64
    {
        return Some(fb.to_path_buf());
    }

    None
}

/// Scans `base_dir` for immediate subdirectories starting with `app-` or `phoenix-` (case-insensitive)
/// that contain a Discord executable.
pub fn find_discord_dirs_in_base(base_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(base_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let has_prefix = DISCORD_DIR_PREFIXES
            .iter()
            .any(|p| name.len() >= p.len() && name[..p.len()].eq_ignore_ascii_case(p));
        if has_prefix && dir_has_discord_executable(&path) {
            out.push(path);
        }
    }
    out
}

pub fn parse_dir_version(dir: &Path) -> Option<[u32; 4]> {
    let s = dir.to_string_lossy();
    let lower = s.to_ascii_lowercase();
    let ver_start = lower
        .rfind("app-")
        .map(|i| i + 4)
        .into_iter()
        .chain(lower.rfind("phoenix-").map(|i| i + 8))
        .max()?;

    let tail = &s[ver_start..];
    let ver_str: String = tail
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if ver_str.is_empty() {
        return None;
    }

    let mut out = [0u32; 4];
    for (idx, part) in ver_str.split('.').take(4).enumerate() {
        out[idx] = part.parse::<u32>().unwrap_or(0);
    }
    Some(out)
}

pub fn newest_discord_dir(dirs: &[PathBuf]) -> Option<PathBuf> {
    if dirs.is_empty() {
        return None;
    }
    let mut best = &dirs[0];
    let mut best_ver = parse_dir_version(best).unwrap_or([0; 4]);
    for d in &dirs[1..] {
        let v = parse_dir_version(d).unwrap_or([0; 4]);
        if v > best_ver {
            best_ver = v;
            best = d;
        }
    }
    Some(best.clone())
}

pub fn find_most_suitable_options_path(dirs: &[PathBuf], current_dir: &Path) -> Option<PathBuf> {
    let dirs_with_opts: Vec<PathBuf> = dirs
        .iter()
        .filter(|d| d.join(OPTIONS_FILENAME).is_file())
        .cloned()
        .collect();
    if let Some(newest) = newest_discord_dir(&dirs_with_opts) {
        let candidate = newest.join(OPTIONS_FILENAME);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let local = current_dir.join(OPTIONS_FILENAME);
    if local.is_file() {
        return Some(local);
    }
    None
}

#[cfg(test)]
pub(crate) fn make_test_pe(is_x64: bool) -> Vec<u8> {
    let mut buf = vec![0u8; 256];
    buf[0] = b'M';
    buf[1] = b'Z';
    buf[0x3c] = 0x80;
    buf[0x80..0x84].copy_from_slice(b"PE\0\0");
    let machine = if is_x64 {
        IMAGE_FILE_MACHINE_AMD64
    } else {
        IMAGE_FILE_MACHINE_I386
    };
    buf[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("drover_disc_{name}_{nanos}"));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn recognizes_discord_exes_and_phoenix_dirs() {
        assert!(is_discord_executable("Discord.exe"));
        assert!(is_discord_executable("discordcanary.exe"));
        assert!(is_discord_executable("DiscordPTB.exe"));
        assert!(!is_discord_executable("Update.exe"));

        assert!(is_phoenix_dir(Path::new("C:\\Discord\\phoenix-1.0.10")));
        assert!(!is_phoenix_dir(Path::new("C:\\Discord\\app-1.0.9273")));
        assert_eq!(target_dll_filename(true), "CoreMessaging.dll");
        assert_eq!(target_dll_filename(false), "version.dll");
    }

    #[test]
    fn validates_pe_bitness_safely() {
        assert_eq!(pe_is_win64(&make_test_pe(true)), Some(true));
        assert_eq!(pe_is_win64(&make_test_pe(false)), Some(false));
        assert_eq!(pe_is_win64(&[]), None);

        // Corrupt e_lfanew pointing past buffer or overflowing
        let mut corrupt = vec![0u8; 128];
        corrupt[0] = b'M';
        corrupt[1] = b'Z';
        corrupt[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(pe_is_win64(&corrupt), None);
    }

    #[test]
    fn finds_newest_dir_and_options_path() {
        let root = temp_dir("newest");
        let app_old = root.join("app-1.0.9270");
        let app_new = root.join("app-1.0.9273");
        let phoenix = root.join("phoenix-1.0.5");
        fs::create_dir_all(&app_old).unwrap();
        fs::create_dir_all(&app_new).unwrap();
        fs::create_dir_all(&phoenix).unwrap();
        fs::write(app_old.join("Discord.exe"), make_test_pe(true)).unwrap();
        fs::write(app_new.join("Discord.exe"), make_test_pe(true)).unwrap();
        fs::write(phoenix.join("Discord.exe"), make_test_pe(true)).unwrap();
        fs::write(app_old.join(OPTIONS_FILENAME), "[drover]\r\nproxy = http://1.2.3.4:80\r\n").unwrap();

        let found = find_discord_dirs_in_base(&root);
        assert_eq!(found.len(), 3);
        assert_eq!(newest_discord_dir(&found).unwrap(), app_new);

        // Should pick app_old because app_new and phoenix don't have drover.ini yet
        let opt_path = find_most_suitable_options_path(&found, &root).unwrap();
        assert_eq!(opt_path, app_old.join(OPTIONS_FILENAME));

        let _ = fs::remove_dir_all(&root);
    }
}
