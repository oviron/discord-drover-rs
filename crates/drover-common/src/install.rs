use std::fs;
use std::path::{Path, PathBuf};

use crate::discord::{
    app_dirs, discord_exe_is_win64, file_is_win64, has_root_launcher, is_install_target,
    phoenix_dirs, root_launcher_name,
};
use crate::launcher::{is_drover_shim, is_native_launcher};
use crate::options::{
    BACKUP_LAUNCHER_FILENAME, DISCORD_ORIG_FILENAME, DLL_FILENAME, DroverOptions, OPTIONS_FILENAME,
    PACKET_FILENAME, save_options,
};

/// Files that versions before 1.1 put into client folders besides the current ones.
const LEGACY_DLL_COPIES: [&str; 2] = ["version.x64.dll", "version.x86.dll"];
const LEGACY_PHOENIX_DLL: &str = "CoreMessaging.dll";

/// The binaries for one bitness.
#[derive(Clone, Copy)]
pub struct ArchAssets<'a> {
    pub dll: &'a [u8],
    pub launcher: &'a [u8],
}

pub struct EmbeddedAssets<'a> {
    pub x64: ArchAssets<'a>,
    pub x86: ArchAssets<'a>,
    pub packet_bin: &'a [u8],
}

impl<'a> EmbeddedAssets<'a> {
    fn for_bitness(&self, is_x64: bool) -> ArchAssets<'a> {
        if is_x64 { self.x64 } else { self.x86 }
    }
}

fn invalid_original(path: &Path) -> String {
    format!(
        "{} is missing, unreadable, or invalid. Try again; if the problem persists, reinstall \
         Discord and run Discord Drover again.",
        path.display()
    )
}

/// The shim and the DLL it injects must have the bitness of the original launcher.
fn root_is_win64(root: &Path) -> bool {
    let original = root.join(DISCORD_ORIG_FILENAME);
    let current = root.join(root_launcher_name(root));
    [current, original]
        .iter()
        .find(|path| is_native_launcher(path))
        .and_then(|path| file_is_win64(path))
        .or_else(|| app_dirs(root).iter().rev().find_map(|dir| discord_exe_is_win64(dir)))
        .unwrap_or(true)
}

fn write_file(path: PathBuf, bytes: &[u8], errors: &mut Vec<String>) {
    if let Err(e) = fs::write(&path, bytes) {
        errors.push(format!("{}: {e}", path.display()));
    }
}

fn remove_file(path: PathBuf, errors: &mut Vec<String>) {
    match fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            errors.push(format!("{}: {e}", path.display()));
        }
        _ => {}
    }
}

fn install_files(
    dir: &Path,
    dll: &[u8],
    packet: &[u8],
    options: &DroverOptions,
    errors: &mut Vec<String>,
) {
    let ini = dir.join(OPTIONS_FILENAME);
    if let Err(e) = save_options(&ini, options) {
        errors.push(format!("{}: {e}", ini.display()));
    }
    write_file(dir.join(DLL_FILENAME), dll, errors);
    write_file(dir.join(PACKET_FILENAME), packet, errors);
}

fn remove_legacy_files(root: &Path, errors: &mut Vec<String>) {
    for dir in app_dirs(root) {
        for name in LEGACY_DLL_COPIES {
            remove_file(dir.join(name), errors);
        }
    }
    for dir in phoenix_dirs(root) {
        // Only a folder with drover's own file is one an earlier version installed into
        if !dir.join(OPTIONS_FILENAME).is_file() {
            continue;
        }
        for name in LEGACY_DLL_COPIES
            .into_iter()
            .chain([LEGACY_PHOENIX_DLL, DLL_FILENAME, PACKET_FILENAME, OPTIONS_FILENAME])
        {
            remove_file(dir.join(name), errors);
        }
    }
}

/// Puts the shim in place of the root launcher, which is kept as `Discord_orig.exe`.
fn install_shim(root: &Path, shim: &[u8]) -> Result<(), String> {
    let app = root.join(root_launcher_name(root));
    let original = root.join(DISCORD_ORIG_FILENAME);
    let failed = |e: std::io::Error| format!("{}: {e}", app.display());

    if is_drover_shim(&app) || !app.exists() {
        if !is_native_launcher(&original) {
            return Err(invalid_original(&original));
        }
        return fs::write(&app, shim).map_err(failed);
    }
    if !is_native_launcher(&app) {
        return Err(invalid_original(&app));
    }
    fs::rename(&app, &original).map_err(failed)?;
    fs::write(&app, shim).map_err(|e| {
        let _ = fs::rename(&original, &app);
        failed(e)
    })
}

/// Installs Drover into every Discord root, returning what went wrong.
pub fn install_to_roots(
    roots: &[PathBuf],
    options: &DroverOptions,
    assets: &EmbeddedAssets<'_>,
) -> Vec<String> {
    let mut errors = Vec::new();
    for root in roots {
        let arch = assets.for_bitness(root_is_win64(root));
        let errors_before = errors.len();
        // The root gets its files even without a launcher: an update may add one
        install_files(root, arch.dll, assets.packet_bin, options, &mut errors);
        write_file(root.join(BACKUP_LAUNCHER_FILENAME), arch.launcher, &mut errors);
        if errors.len() == errors_before
            && has_root_launcher(root)
            && let Err(e) = install_shim(root, arch.launcher)
        {
            errors.push(e);
        }
        for dir in app_dirs(root) {
            let dll = assets.for_bitness(discord_exe_is_win64(&dir).unwrap_or(true)).dll;
            install_files(&dir, dll, assets.packet_bin, options, &mut errors);
        }
        remove_legacy_files(root, &mut errors);
    }
    errors
}

/// Restores the original launchers and removes all Drover-managed files, returning what went wrong.
pub fn uninstall_from_roots(roots: &[PathBuf]) -> Vec<String> {
    let mut errors = Vec::new();
    for root in roots {
        let app = root.join(root_launcher_name(root));
        let original = root.join(DISCORD_ORIG_FILENAME);
        if is_native_launcher(&app) {
            remove_file(original, &mut errors);
        } else if original.exists() || is_drover_shim(&app) {
            if !is_native_launcher(&original) {
                errors.push(invalid_original(&original));
                continue;
            }
            if let Err(e) = fs::rename(&original, &app) {
                errors.push(format!("{}: {e}", app.display()));
                continue;
            }
        }
        remove_legacy_files(root, &mut errors);
        remove_file(root.join(BACKUP_LAUNCHER_FILENAME), &mut errors);
        for dir in std::iter::once(root.clone()).chain(app_dirs(root)) {
            for name in [OPTIONS_FILENAME, DLL_FILENAME, PACKET_FILENAME] {
                remove_file(dir.join(name), &mut errors);
            }
        }
    }
    errors
}

/// Copies Drover into `app-*` folders that Discord's updater has just created. `find` resolves the
/// installed `drover.ini` and `drover-packet.bin`, `dll` is the running hook DLL.
pub fn propagate_to_app_dirs(root: &Path, dll: &Path, find: impl Fn(&str) -> PathBuf) {
    let ini = find(OPTIONS_FILENAME);
    if !ini.is_file() {
        return;
    }
    let dll_bitness = file_is_win64(dll);
    for dir in app_dirs(root) {
        let dst_ini = dir.join(OPTIONS_FILENAME);
        let dst_dll = dir.join(DLL_FILENAME);
        if dst_ini.exists() || dst_dll.exists() || discord_exe_is_win64(&dir) != dll_bitness {
            continue;
        }
        let _ = fs::copy(&ini, &dst_ini);
        let _ = fs::copy(dll, &dst_dll);
        let packet = find(PACKET_FILENAME);
        if packet.is_file() {
            let _ = fs::copy(&packet, dir.join(PACKET_FILENAME));
        }
    }
}

/// Splits candidate folders into Discord roots worth installing to.
pub fn install_targets(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for dir in candidates {
        let root = crate::discord::discord_root_of(&dir);
        if is_install_target(&root) && !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::{make_test_exe, temp_dir};
    use crate::launcher::SHIM_IMAGE_VERSION;

    struct Binaries {
        x64_dll: Vec<u8>,
        x86_dll: Vec<u8>,
        x64_shim: Vec<u8>,
        x86_shim: Vec<u8>,
    }

    impl Binaries {
        fn new() -> Self {
            Self {
                x64_dll: make_test_exe(true, (1, 1)),
                x86_dll: make_test_exe(false, (1, 1)),
                x64_shim: make_test_exe(true, SHIM_IMAGE_VERSION),
                x86_shim: make_test_exe(false, SHIM_IMAGE_VERSION),
            }
        }

        fn assets(&self) -> EmbeddedAssets<'_> {
            EmbeddedAssets {
                x64: ArchAssets { dll: &self.x64_dll, launcher: &self.x64_shim },
                x86: ArchAssets { dll: &self.x86_dll, launcher: &self.x86_shim },
                packet_bin: b"PKT",
            }
        }
    }

    fn options() -> DroverOptions {
        DroverOptions { proxy: "socks5://127.0.0.1:10808".into(), proxy_udp: true }
    }

    fn native(is_x64: bool) -> Vec<u8> {
        make_test_exe(is_x64, (0, 0))
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        out.sort();
        out
    }

    #[test]
    fn installs_updates_and_uninstalls() {
        let root = temp_dir("install");
        let app64 = root.join("app-1.0.9273");
        let app32 = root.join("app-1.0.9001");
        let phoenix = root.join("phoenix-1.0.100");
        for (dir, x64) in [(&root, true), (&app64, true), (&app32, false), (&phoenix, true)] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("Discord.exe"), native(x64)).unwrap();
        }
        // Left by 1.0.x
        for name in ["CoreMessaging.dll", "drover.ini", "drover-packet.bin", "version.x64.dll"] {
            fs::write(phoenix.join(name), b"old").unwrap();
        }
        fs::write(app64.join("version.x86.dll"), b"old").unwrap();

        let bin = Binaries::new();
        let roots = [root.clone()];
        // The second round is an update over an existing installation
        for _ in 0..2 {
            assert!(install_to_roots(&roots, &options(), &bin.assets()).is_empty());
            assert_eq!(fs::read(root.join("Discord.exe")).unwrap(), bin.x64_shim);
            assert_eq!(fs::read(root.join(BACKUP_LAUNCHER_FILENAME)).unwrap(), bin.x64_shim);
            assert_eq!(fs::read(root.join(DISCORD_ORIG_FILENAME)).unwrap(), native(true));
            assert_eq!(fs::read(root.join(DLL_FILENAME)).unwrap(), bin.x64_dll);
            assert_eq!(fs::read(app64.join(DLL_FILENAME)).unwrap(), bin.x64_dll);
            assert_eq!(fs::read(app32.join(DLL_FILENAME)).unwrap(), bin.x86_dll);
            for dir in [&root, &app64, &app32] {
                assert_eq!(crate::options::load_options(&dir.join(OPTIONS_FILENAME)), options());
            }
            assert_eq!(names(&phoenix), ["Discord.exe"]);
            assert!(!app64.join("version.x86.dll").exists());
        }

        assert!(uninstall_from_roots(&roots).is_empty());
        assert_eq!(
            names(&root),
            ["Discord.exe", "app-1.0.9001", "app-1.0.9273", "phoenix-1.0.100"]
        );
        assert_eq!(fs::read(root.join("Discord.exe")).unwrap(), native(true));
        for dir in [&app64, &app32, &phoenix] {
            assert_eq!(names(dir), ["Discord.exe"]);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn x86_root_gets_x86_launcher() {
        let root = temp_dir("install_x86");
        fs::write(root.join("DiscordCanary.exe"), native(false)).unwrap();
        let bin = Binaries::new();
        assert!(install_to_roots(std::slice::from_ref(&root), &options(), &bin.assets()).is_empty());
        assert_eq!(fs::read(root.join("DiscordCanary.exe")).unwrap(), bin.x86_shim);
        assert_eq!(fs::read(root.join(DLL_FILENAME)).unwrap(), bin.x86_dll);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn never_loses_the_original_launcher() {
        let root = temp_dir("install_broken");
        let bin = Binaries::new();
        fs::write(root.join("Discord.exe"), &bin.x64_shim).unwrap();
        fs::write(root.join(DISCORD_ORIG_FILENAME), b"garbage").unwrap();
        let roots = [root.clone()];

        assert_eq!(install_to_roots(&roots, &options(), &bin.assets()).len(), 1);
        assert_eq!(uninstall_from_roots(&roots).len(), 1);
        assert!(root.join("Discord.exe").exists());
        assert!(root.join(BACKUP_LAUNCHER_FILENAME).exists());

        // Discord was reinstalled over drover: the new launcher wins
        fs::write(root.join("Discord.exe"), native(true)).unwrap();
        assert!(install_to_roots(&roots, &options(), &bin.assets()).is_empty());
        assert_eq!(fs::read(root.join(DISCORD_ORIG_FILENAME)).unwrap(), native(true));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn propagates_only_to_new_folders_of_the_same_bitness() {
        let root = temp_dir("propagate");
        let bin = Binaries::new();
        let new64 = root.join("app-2");
        let new32 = root.join("app-3");
        let ready = root.join("app-1");
        for (dir, x64) in [(&new64, true), (&new32, false), (&ready, true)] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("Discord.exe"), native(x64)).unwrap();
        }
        fs::write(ready.join(OPTIONS_FILENAME), b"mine").unwrap();
        fs::write(root.join(OPTIONS_FILENAME), b"ini").unwrap();
        let dll = root.join(DLL_FILENAME);
        fs::write(&dll, &bin.x64_dll).unwrap();

        propagate_to_app_dirs(&root, &dll, |name| root.join(name));
        assert_eq!(names(&new64), ["Discord.exe", "drover.ini", "version.dll"]);
        assert_eq!(names(&new32), ["Discord.exe"]);
        assert_eq!(fs::read(ready.join(OPTIONS_FILENAME)).unwrap(), b"mine");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolves_client_folders_to_their_root() {
        let root = temp_dir("targets");
        let app = root.join("app-1");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("Discord.exe"), native(true)).unwrap();
        let empty = temp_dir("targets_empty");
        assert_eq!(install_targets(vec![app, root.clone(), empty.clone()]), vec![root.clone()]);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&empty);
    }
}
