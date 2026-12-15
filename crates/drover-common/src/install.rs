use std::fs;
use std::path::{Path, PathBuf};

use crate::discord::{discord_exe_is_win64, is_phoenix_dir, target_dll_filename};
use crate::options::{
    DLL_FILENAME, DLL_FILENAME_X64, DLL_FILENAME_X86, DroverOptions, OPTIONS_FILENAME,
    PACKET_FILENAME, PHOENIX_DLL_FILENAME, save_options,
};

pub struct EmbeddedAssets<'a> {
    pub dll_x64: &'a [u8],
    pub dll_x86: &'a [u8],
    pub packet_bin: &'a [u8],
}

/// Installs Drover into every target Discord directory, returning paths that failed to write.
pub fn install_to_dirs(
    dirs: &[PathBuf],
    options: &DroverOptions,
    assets: &EmbeddedAssets<'_>,
) -> Vec<PathBuf> {
    let mut errors = Vec::new();
    for dir in dirs {
        let opt_path = dir.join(OPTIONS_FILENAME);
        if save_options(&opt_path, options).is_err() {
            errors.push(opt_path);
        }

        let is_x64 = discord_exe_is_win64(dir);
        let dll_bytes = if is_x64 { assets.dll_x64 } else { assets.dll_x86 };
        let target_dll = dir.join(target_dll_filename(is_phoenix_dir(dir)));
        if fs::write(&target_dll, dll_bytes).is_err() {
            errors.push(target_dll);
        }

        let extras: [(&str, &[u8]); 3] = [
            (PACKET_FILENAME, assets.packet_bin),
            (DLL_FILENAME_X64, assets.dll_x64),
            (DLL_FILENAME_X86, assets.dll_x86),
        ];
        for (name, bytes) in extras {
            let dst = dir.join(name);
            if fs::write(&dst, bytes).is_err() {
                errors.push(dst);
            }
        }
    }
    errors
}

/// Removes all Drover-managed files from `dirs`, returning paths that failed to delete.
pub fn uninstall_from_dirs(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut errors = Vec::new();
    let targets = [
        OPTIONS_FILENAME,
        DLL_FILENAME,
        PHOENIX_DLL_FILENAME,
        PACKET_FILENAME,
        DLL_FILENAME_X64,
        DLL_FILENAME_X86,
    ];
    for dir in dirs {
        for name in targets {
            let p = dir.join(name);
            if p.exists() && fs::remove_file(&p).is_err() {
                errors.push(p);
            }
        }
    }
    errors
}

/// Propagates Drover files from `src_dir` to sibling `app-*` / `phoenix-*` directories during
/// Discord self-updates.
pub fn propagate_to_dir(
    src_dir: &Path,
    dst_dir: &Path,
    fallback_module_path: Option<&Path>,
) -> bool {
    let src_opt = src_dir.join(OPTIONS_FILENAME);
    if !src_opt.is_file() {
        return false;
    }
    let dst_opt = dst_dir.join(OPTIONS_FILENAME);
    let dst_dll = dst_dir.join(target_dll_filename(is_phoenix_dir(dst_dir)));
    if dst_opt.exists() || dst_dll.exists() {
        return false;
    }
    let Some(src_dll) =
        crate::discord::dll_source_for_dir(src_dir, dst_dir, fallback_module_path)
    else {
        return false;
    };

    let _ = fs::copy(&src_opt, &dst_opt);
    let _ = fs::copy(&src_dll, &dst_dll);
    for extra in [PACKET_FILENAME, DLL_FILENAME_X64, DLL_FILENAME_X86] {
        let s = src_dir.join(extra);
        if s.is_file() {
            let _ = fs::copy(&s, dst_dir.join(extra));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discord::make_test_pe;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("drover_inst_{name}_{nanos}"));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn installs_bitness_and_phoenix_aware_and_uninstalls_cleanly() {
        let root = temp_dir("full");
        let app64 = root.join("app-1.0.9273");
        let app32 = root.join("app-1.0.9001");
        let phoenix64 = root.join("phoenix-1.0.100");
        for d in [&app64, &app32, &phoenix64] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(app64.join("Discord.exe"), make_test_pe(true)).unwrap();
        fs::write(app32.join("Discord.exe"), make_test_pe(false)).unwrap();
        fs::write(phoenix64.join("Discord.exe"), make_test_pe(true)).unwrap();

        let x64_stub = make_test_pe(true);
        let x86_stub = make_test_pe(false);
        let pkt_stub = b"PKT";
        let assets = EmbeddedAssets {
            dll_x64: &x64_stub,
            dll_x86: &x86_stub,
            packet_bin: pkt_stub,
        };
        let opts = DroverOptions {
            proxy: "socks5://127.0.0.1:10808".into(),
        };

        let dirs = vec![app64.clone(), app32.clone(), phoenix64.clone()];
        let errs = install_to_dirs(&dirs, &opts, &assets);
        assert!(errs.is_empty());

        assert_eq!(fs::read(app64.join(DLL_FILENAME)).unwrap(), x64_stub);
        assert_eq!(fs::read(app32.join(DLL_FILENAME)).unwrap(), x86_stub);
        assert_eq!(fs::read(phoenix64.join(PHOENIX_DLL_FILENAME)).unwrap(), x64_stub);
        assert!(phoenix64.join(OPTIONS_FILENAME).is_file());
        assert!(phoenix64.join(PACKET_FILENAME).is_file());

        let un_errs = uninstall_from_dirs(&dirs);
        assert!(un_errs.is_empty());
        assert!(!app64.join(DLL_FILENAME).exists());
        assert!(!app32.join(DLL_FILENAME).exists());
        assert!(!phoenix64.join(PHOENIX_DLL_FILENAME).exists());
        assert!(!phoenix64.join(OPTIONS_FILENAME).exists());
        // Original Discord.exe must remain untouched
        assert!(app64.join("Discord.exe").is_file());

        let _ = fs::remove_dir_all(&root);
    }
}
