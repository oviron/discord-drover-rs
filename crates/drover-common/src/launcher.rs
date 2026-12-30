//! The root launcher shim: how it is recognized, kept in place across Discord updates, and which
//! child processes get the hook DLL.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::discord::{
    file_name, is_app_dir, is_client_dir, is_discord_executable, is_injectable_helper,
    is_orig_launcher,
};
use crate::options::{BACKUP_LAUNCHER_FILENAME, DISCORD_ORIG_FILENAME, DLL_FILENAME};

/// Image version that marks a shim, the same one hdrover/discord-drover uses, so that either
/// program recognizes the other's launcher. Never change it.
pub const SHIM_IMAGE_VERSION: (u16, u16) = (17490, 20310);

/// `MajorImageVersion`/`MinorImageVersion` of an executable image, `None` for DLLs and anything
/// that is not a complete PE header.
fn exe_image_version(path: &Path) -> Option<(u16, u16)> {
    const OPTIONAL_PREFIX: usize = 48; // up to MinorImageVersion, identical in PE32 and PE32+
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();

    let mut dos = [0u8; 64];
    file.read_exact(&mut dos).ok()?;
    let pe_offset = u64::from(u32::from_le_bytes(dos[0x3c..0x40].try_into().ok()?));
    if &dos[..2] != b"MZ" || pe_offset < 64 {
        return None;
    }
    let mut nt = [0u8; 24 + OPTIONAL_PREFIX];
    file.seek(SeekFrom::Start(pe_offset)).ok()?;
    file.read_exact(&mut nt).ok()?;
    let word = |at: usize| u16::from_le_bytes([nt[at], nt[at + 1]]);

    let optional_size = word(20);
    let characteristics = word(22);
    let magic = word(24);
    let is_exe = characteristics & 0x0002 != 0 && characteristics & 0x2000 == 0;
    if &nt[..4] != b"PE\0\0"
        || !is_exe
        || usize::from(optional_size) < OPTIONAL_PREFIX
        || !matches!(magic, 0x10b | 0x20b)
        || pe_offset + 24 + u64::from(optional_size) > file_len
    {
        return None;
    }
    Some((word(24 + 44), word(24 + 46)))
}

pub fn is_drover_shim(path: &Path) -> bool {
    exe_image_version(path) == Some(SHIM_IMAGE_VERSION)
}

/// A launcher that is a sane executable and not ours.
pub fn is_native_launcher(path: &Path) -> bool {
    exe_image_version(path).is_some_and(|version| version != SHIM_IMAGE_VERSION)
}

fn same_path(a: &Path, b: &Path) -> bool {
    let normalize = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    };
    normalize(a) == normalize(b)
}

/// Discord's updater replaces the root launcher by renaming a new file over it. Returns where that
/// file has to go instead so that the shim survives: `Discord_orig.exe`.
///
/// Both paths must be absolute and normalized.
pub fn redirect_root_launcher(root: &Path, source: &Path, target: &Path) -> Option<PathBuf> {
    let dir = target.parent()?;
    if !is_discord_executable(file_name(target)?)
        || !same_path(dir, root)
        || !(is_drover_shim(&dir.join(BACKUP_LAUNCHER_FILENAME)) || is_drover_shim(target))
    {
        return None;
    }
    // Never put the shim itself in the original's place, as an updater's rollback would
    let is_ours = file_name(source).is_some_and(|n| n.eq_ignore_ascii_case(BACKUP_LAUNCHER_FILENAME))
        || is_drover_shim(source);
    (!is_ours).then(|| dir.join(DISCORD_ORIG_FILENAME))
}

/// Puts the shim back at `target` from its backup. With `overwrite` unset only a missing file is
/// restored.
pub fn restore_shim(target: &Path, overwrite: bool) {
    let Some(dir) = target.parent() else {
        return;
    };
    let backup = dir.join(BACKUP_LAUNCHER_FILENAME);
    if !is_drover_shim(&backup) {
        return;
    }
    let needed = if overwrite { !is_drover_shim(target) } else { !target.exists() };
    if needed {
        let _ = fs::copy(&backup, target);
    }
}

/// The program a `CreateProcessW` call starts.
pub fn executable_from_command_line(application: Option<&str>, command_line: Option<&str>) -> String {
    if let Some(app) = application.map(str::trim).filter(|a| !a.is_empty()) {
        return app.to_string();
    }
    let cmd = command_line.unwrap_or_default().trim_start();
    match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or_default().to_string(),
        None => cmd.split_whitespace().next().unwrap_or_default().to_string(),
    }
}

/// Whether a child process needs the DLL injected. An `app-*` client loads its own `version.dll`,
/// and the shim injects by itself.
pub fn should_inject(exe: &Path) -> bool {
    let (Some(name), Some(dir)) = (file_name(exe), exe.parent()) else {
        return false;
    };
    if !is_discord_executable(name) {
        return is_orig_launcher(name) || is_injectable_helper(name);
    }
    let loads_dll_itself = is_app_dir(dir) && dir.join(DLL_FILENAME).is_file();
    let is_shim = !is_client_dir(dir) && is_drover_shim(exe);
    !loads_dll_itself && !is_shim
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::{make_test_exe, temp_dir};

    #[test]
    fn tells_shims_from_native_launchers() {
        let dir = temp_dir("shim_kind");
        let path = dir.join("x.exe");
        let check = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            (is_drover_shim(&path), is_native_launcher(&path))
        };
        for x64 in [true, false] {
            assert_eq!(check(&make_test_exe(x64, SHIM_IMAGE_VERSION)), (true, false));
            assert_eq!(check(&make_test_exe(x64, (0, 0))), (false, true));
        }
        let mut dll = make_test_exe(true, (0, 0));
        dll[0x80 + 23] |= 0x20;
        assert_eq!(check(&dll), (false, false));
        let truncated = make_test_exe(true, (0, 0));
        assert_eq!(check(&truncated[..0x90]), (false, false));
        assert_eq!(check(b"MZ"), (false, false));
        assert_eq!(check(b""), (false, false));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn updater_replaces_the_original_and_keeps_the_shim() {
        let root = temp_dir("redirect");
        let shim = make_test_exe(true, SHIM_IMAGE_VERSION);
        let native = make_test_exe(true, (0, 0));
        let target = root.join("Discord.exe");
        let update = root.join("new.tmp");
        fs::write(root.join(BACKUP_LAUNCHER_FILENAME), &shim).unwrap();
        fs::write(&target, &shim).unwrap();
        fs::write(&update, &native).unwrap();

        assert_eq!(
            redirect_root_launcher(&root, &update, &target),
            Some(root.join(DISCORD_ORIG_FILENAME))
        );
        // Not a launcher, not in the root, or the shim itself
        assert_eq!(redirect_root_launcher(&root, &update, &root.join("Update.exe")), None);
        assert_eq!(
            redirect_root_launcher(&root, &update, &root.join("app-1.0").join("Discord.exe")),
            None
        );
        assert_eq!(
            redirect_root_launcher(&root, &root.join(BACKUP_LAUNCHER_FILENAME), &target),
            None
        );

        // Replaced behind our back: restored only when overwriting is asked for
        fs::write(&target, &native).unwrap();
        restore_shim(&target, false);
        assert!(is_native_launcher(&target));
        restore_shim(&target, true);
        assert!(is_drover_shim(&target));
        fs::remove_file(&target).unwrap();
        restore_shim(&target, false);
        assert!(is_drover_shim(&target));

        // Without drover in the root nothing is redirected
        fs::remove_file(root.join(BACKUP_LAUNCHER_FILENAME)).unwrap();
        fs::write(&target, &native).unwrap();
        assert_eq!(redirect_root_launcher(&root, &update, &target), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn finds_the_started_program() {
        let f = executable_from_command_line;
        assert_eq!(f(Some(r"C:\D\Discord.exe"), Some("ignored")), r"C:\D\Discord.exe");
        assert_eq!(f(None, Some(r#" "C:\My Apps\a.exe" --x "y""#)), r"C:\My Apps\a.exe");
        assert_eq!(f(Some(""), Some(r"C:\a.exe --x")), r"C:\a.exe");
        assert_eq!(f(None, None), "");
    }

    #[test]
    fn picks_child_processes_to_inject() {
        let root = temp_dir("inject");
        let app = root.join("app-1.0.1");
        let phoenix = root.join("phoenix-1.0.1");
        for d in [&app, &phoenix] {
            fs::create_dir_all(d).unwrap();
            fs::write(d.join("Discord.exe"), make_test_exe(true, (0, 0))).unwrap();
        }
        fs::write(root.join("Discord.exe"), make_test_exe(true, SHIM_IMAGE_VERSION)).unwrap();

        assert!(should_inject(&phoenix.join("Discord.exe")));
        assert!(should_inject(&phoenix.join("discord_media.exe")));
        assert!(should_inject(&root.join("Discord_orig.exe")));
        assert!(should_inject(&root.join("updater_bootstrap.exe")));
        assert!(should_inject(&app.join("Discord.exe")));
        fs::write(app.join(DLL_FILENAME), b"dll").unwrap();
        assert!(!should_inject(&app.join("Discord.exe")));
        assert!(!should_inject(&root.join("Discord.exe")));
        assert!(!should_inject(&root.join("reg.exe")));
        let _ = fs::remove_dir_all(&root);
    }
}
