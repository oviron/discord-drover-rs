use std::fs;
use std::io;
use std::path::Path;

pub const DLL_FILENAME: &str = "version.dll";
pub const DLL_FILENAME_X64: &str = "version.x64.dll";
pub const DLL_FILENAME_X86: &str = "version.x86.dll";
pub const PHOENIX_DLL_FILENAME: &str = "CoreMessaging.dll";
pub const OPTIONS_FILENAME: &str = "drover.ini";
pub const PACKET_FILENAME: &str = "drover-packet.bin";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DroverOptions {
    pub proxy: String,
}

/// Loads `drover.ini` from `path`. Missing or unreadable files yield default (empty) options.
pub fn load_options(path: &Path) -> DroverOptions {
    let Ok(content) = fs::read_to_string(path) else {
        return DroverOptions::default();
    };
    parse_options(&content)
}

pub fn parse_options(content: &str) -> DroverOptions {
    let mut in_drover_section = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            in_drover_section = section.eq_ignore_ascii_case("drover");
            continue;
        }
        if in_drover_section
            && let Some(eq_idx) = line.find('=')
        {
            let key = line[..eq_idx].trim();
            if key.eq_ignore_ascii_case("proxy") {
                let val = line[eq_idx + 1..].trim();
                return DroverOptions {
                    proxy: val.to_string(),
                };
            }
        }
    }
    DroverOptions::default()
}

pub fn save_options(path: &Path, opt: &DroverOptions) -> io::Result<()> {
    let line = format!("proxy = {}", opt.proxy.trim());
    let body = format!("[drover]\r\n{}\r\n", line.trim());
    fs::write(path, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("drover_opt_{name}_{nanos}.ini"))
    }

    #[test]
    fn parses_ini_with_comments_and_sections() {
        let ini = "; comment\n[other]\nproxy = http://1.1.1.1:80\n[Drover]\n  proxy = socks5://127.0.0.1:10808  \n";
        let opt = parse_options(ini);
        assert_eq!(opt.proxy, "socks5://127.0.0.1:10808");
    }

    #[test]
    fn handles_empty_proxy_and_missing_file() {
        let opt = parse_options("[drover]\nproxy =\n");
        assert_eq!(opt.proxy, "");

        let missing = temp_file("missing");
        assert_eq!(load_options(&missing), DroverOptions::default());
    }

    #[test]
    fn roundtrips_options_file() {
        let path = temp_file("roundtrip");
        let opt = DroverOptions {
            proxy: "http://127.0.0.1:8080".into(),
        };
        save_options(&path, &opt).unwrap();
        let loaded = load_options(&path);
        assert_eq!(loaded, opt);
        let _ = fs::remove_file(&path);
    }
}
