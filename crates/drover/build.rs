use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn resolve_and_compress_dll(
    env_var: &str,
    rustc_env_var: &str,
    compressed_name: &str,
    out_dir: &Path,
    is_windows_release: bool,
) {
    println!("cargo:rerun-if-env-changed={env_var}");

    let raw = if let Some(path) = env::var_os(env_var)
        .map(|v| v.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
    {
        let p = PathBuf::from(&path);
        let bytes = fs::read(&p).unwrap_or_else(|e| {
            panic!("{env_var} points to unreadable file `{}`: {e}", p.display());
        });
        assert!(
            !bytes.is_empty(),
            "{env_var} must point to a non-empty file: `{}`",
            p.display()
        );
        println!("cargo:rerun-if-changed={}", p.display());
        bytes
    } else {
        if is_windows_release {
            panic!("{env_var} must be set to a valid DLL path for Windows release builds");
        }
        b"DROVER_PLACEHOLDER_DLL".to_vec()
    };

    let compressed = miniz_oxide::deflate::compress_to_vec(&raw, 10);
    let out_path = out_dir.join(compressed_name);
    fs::write(&out_path, &compressed).unwrap_or_else(|e| {
        panic!("failed to write compressed DLL `{}`: {e}", out_path.display());
    });
    println!("cargo:rustc-env={rustc_env_var}={}", out_path.display());
}

fn main() {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR not set"));
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let profile = env::var("PROFILE").unwrap_or_default();
    let is_windows_release = target_os == "windows" && profile == "release";

    resolve_and_compress_dll(
        "DROVER_DLL_X64",
        "DROVER_DLL_X64_DEFLATE_PATH",
        "drover-x64.dll.deflate",
        &out_dir,
        is_windows_release,
    );
    resolve_and_compress_dll(
        "DROVER_DLL_X86",
        "DROVER_DLL_X86_DEFLATE_PATH",
        "drover-x86.dll.deflate",
        &out_dir,
        is_windows_release,
    );

    println!("cargo:rerun-if-changed=../../assets/drover-packet.bin");
    println!("cargo:rerun-if-changed=../../assets/AppIcon.ico");

    #[cfg(windows)]
    if target_os == "windows" {
        let manifest = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>"#;

        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/AppIcon.ico");
        res.set_manifest(manifest);
        res.compile().expect("failed to compile Windows resources");
    }
}
