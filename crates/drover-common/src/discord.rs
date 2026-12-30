use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::options::{DISCORD_ORIG_FILENAME, OPTIONS_FILENAME};

pub const DISCORD_EXES: [&str; 3] = ["Discord.exe", "DiscordCanary.exe", "DiscordPTB.exe"];

const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;
const IMAGE_FILE_MACHINE_I386: u16 = 0x014c;

pub fn is_discord_executable(filename: &str) -> bool {
    DISCORD_EXES
        .iter()
        .any(|exe| exe.eq_ignore_ascii_case(filename))
}

pub fn is_orig_launcher(filename: &str) -> bool {
    filename.eq_ignore_ascii_case(DISCORD_ORIG_FILENAME)
}

/// Helpers without a side-loaded DLL that talk to the network themselves.
pub fn is_injectable_helper(filename: &str) -> bool {
    ["discord_media.exe", "updater_bootstrap.exe"]
        .iter()
        .any(|exe| exe.eq_ignore_ascii_case(filename))
}

pub fn is_any_discord_process(filename: &str) -> bool {
    is_discord_executable(filename)
        || is_orig_launcher(filename)
        || is_injectable_helper(filename)
        || filename.eq_ignore_ascii_case("Discord Helper (Crash Handler).exe")
}

/// Last component of a path written with either separator.
pub fn file_name(path: &Path) -> Option<&str> {
    path.to_str()?
        .trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .filter(|name| !name.is_empty())
}

pub fn dir_has_discord_executable(dir: &Path) -> bool {
    DISCORD_EXES.iter().any(|exe| dir.join(exe).is_file())
}

fn has_prefix(dir: &Path, prefix: &str) -> bool {
    file_name(dir)
        .and_then(|name| name.get(..prefix.len()))
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

pub fn is_app_dir(dir: &Path) -> bool {
    has_prefix(dir, "app-")
}

pub fn is_phoenix_dir(dir: &Path) -> bool {
    has_prefix(dir, "phoenix-")
}

/// A versioned client folder below the Discord root.
pub fn is_client_dir(dir: &Path) -> bool {
    is_app_dir(dir) || is_phoenix_dir(dir)
}

/// The Discord root a folder belongs to: its parent for `app-*` and `phoenix-*`, else itself.
pub fn discord_root_of(dir: &Path) -> PathBuf {
    match dir.parent() {
        Some(parent) if is_client_dir(dir) => parent.to_path_buf(),
        _ => dir.to_path_buf(),
    }
}

/// Name of the root launcher, guessed from the folder's name when the file is missing.
pub fn root_launcher_name(root: &Path) -> &'static str {
    DISCORD_EXES
        .into_iter()
        .find(|exe| root.join(exe).is_file())
        .or_else(|| {
            DISCORD_EXES.into_iter().find(|exe| {
                file_name(root).is_some_and(|name| exe[..exe.len() - 4].eq_ignore_ascii_case(name))
            })
        })
        .unwrap_or(DISCORD_EXES[0])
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

/// Bitness of a PE file, `None` when it cannot be read or is not one.
pub fn file_is_win64(path: &Path) -> Option<bool> {
    let mut buf = Vec::with_capacity(4096);
    File::open(path).ok()?.take(4096).read_to_end(&mut buf).ok()?;
    pe_is_win64(&buf)
}

/// Bitness of the Discord executable in a client folder.
pub fn discord_exe_is_win64(dir: &Path) -> Option<bool> {
    DISCORD_EXES
        .iter()
        .map(|exe| dir.join(exe))
        .find(|exe| exe.is_file())
        .and_then(|exe| file_is_win64(&exe))
}

fn client_dirs(root: &Path, matches: fn(&Path) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && matches(path))
        .collect();
    out.sort();
    out
}

/// `app-*` folders of `root` that contain a Discord executable.
pub fn app_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = client_dirs(root, is_app_dir);
    dirs.retain(|dir| dir_has_discord_executable(dir));
    dirs
}

pub fn phoenix_dirs(root: &Path) -> Vec<PathBuf> {
    client_dirs(root, is_phoenix_dir)
}

pub fn has_root_launcher(root: &Path) -> bool {
    root.join(DISCORD_ORIG_FILENAME).is_file() || dir_has_discord_executable(root)
}

/// False for the empty folders an uninstalled Discord channel leaves behind.
pub fn is_install_target(root: &Path) -> bool {
    has_root_launcher(root) || !app_dirs(root).is_empty()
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

/// Existing `drover.ini` to show in the installer: from a Discord root, else from the newest
/// client folder (where versions before 1.1 kept it), else from the current folder.
pub fn find_most_suitable_options_path(roots: &[PathBuf], current_dir: &Path) -> Option<PathBuf> {
    let has_options = |dir: &PathBuf| dir.join(OPTIONS_FILENAME).is_file();
    let clients: Vec<PathBuf> = roots
        .iter()
        .flat_map(|root| app_dirs(root).into_iter().chain(phoenix_dirs(root)))
        .filter(has_options)
        .collect();
    roots
        .iter()
        .find(|root| has_options(root))
        .cloned()
        .or_else(|| newest_discord_dir(&clients))
        .or_else(|| Some(current_dir.to_path_buf()).filter(has_options))
        .map(|dir| dir.join(OPTIONS_FILENAME))
}

/// A minimal but complete executable header with the given bitness and image version.
#[cfg(test)]
pub(crate) fn make_test_exe(is_x64: bool, version: (u16, u16)) -> Vec<u8> {
    let mut buf = make_test_pe(is_x64);
    buf.resize(512, 0);
    let optional_size: u16 = if is_x64 { 240 } else { 224 };
    let magic: u16 = if is_x64 { 0x20b } else { 0x10b };
    buf[0x80 + 20..0x80 + 22].copy_from_slice(&optional_size.to_le_bytes());
    buf[0x80 + 22..0x80 + 24].copy_from_slice(&0x0002u16.to_le_bytes());
    buf[0x80 + 24..0x80 + 26].copy_from_slice(&magic.to_le_bytes());
    buf[0x80 + 68..0x80 + 70].copy_from_slice(&version.0.to_le_bytes());
    buf[0x80 + 70..0x80 + 72].copy_from_slice(&version.1.to_le_bytes());
    buf
}

#[cfg(test)]
pub(crate) fn temp_dir(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("drover_{name}_{}_{n}", std::process::id()));
    fs::create_dir_all(&p).unwrap();
    p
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

    #[test]
    fn recognizes_discord_exes_and_phoenix_dirs() {
        assert!(is_discord_executable("Discord.exe"));
        assert!(is_discord_executable("discordcanary.exe"));
        assert!(is_discord_executable("DiscordPTB.exe"));
        assert!(!is_discord_executable("Update.exe"));

        assert!(is_any_discord_process("discord_orig.exe"));
        assert!(is_any_discord_process("Discord_Media.exe"));
        assert!(is_any_discord_process("updater_bootstrap.exe"));
        assert!(!is_any_discord_process("drover.exe"));

        assert!(is_phoenix_dir(Path::new("C:\\Discord\\phoenix-1.0.10")));
        assert!(!is_phoenix_dir(Path::new("C:\\Discord\\app-1.0.9273")));
        assert!(is_app_dir(Path::new("C:\\Discord\\APP-1.0.9273\\")));
        assert!(!is_client_dir(Path::new("C:\\Discord")));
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
    fn finds_roots_clients_and_options() {
        let base = temp_dir("newest");
        let root = base.join("DiscordPTB");
        let app_old = root.join("app-1.0.9270");
        let app_new = root.join("app-1.0.9273");
        let phoenix = root.join("phoenix-1.0.5");
        for dir in [&app_old, &app_new, &phoenix] {
            fs::create_dir_all(dir).unwrap();
        }
        let roots = [root.clone()];
        assert!(!is_install_target(&root));
        assert_eq!(root_launcher_name(&root), "DiscordPTB.exe");
        for dir in [&app_old, &app_new] {
            fs::write(dir.join("Discord.exe"), make_test_pe(true)).unwrap();
        }
        assert!(is_install_target(&root));
        assert_eq!(app_dirs(&root), [app_old.clone(), app_new.clone()]);
        assert_eq!(phoenix_dirs(&root), vec![phoenix.clone()]);
        assert_eq!(newest_discord_dir(&app_dirs(&root)), Some(app_new));
        assert_eq!(discord_root_of(&phoenix), root);
        assert_eq!(discord_root_of(&root), root);
        assert_eq!(find_most_suitable_options_path(&roots, &base), None);

        let ini = "[drover]\r\nproxy = http://1.2.3.4:80\r\n";
        for dir in [&base, &app_old, &root] {
            fs::write(dir.join(OPTIONS_FILENAME), ini).unwrap();
            assert_eq!(
                find_most_suitable_options_path(&roots, &base),
                Some(dir.join(OPTIONS_FILENAME))
            );
        }
        let _ = fs::remove_dir_all(&base);
    }
}
