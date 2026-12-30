use std::fs;
use std::io;
use std::path::Path;

pub const DLL_FILENAME: &str = "version.dll";
pub const DISCORD_ORIG_FILENAME: &str = "Discord_orig.exe";
pub const BACKUP_LAUNCHER_FILENAME: &str = "drover-launcher.bin";
pub const OPTIONS_FILENAME: &str = "drover.ini";
pub const PACKET_FILENAME: &str = "drover-packet.bin";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DroverOptions {
    pub proxy: String,
    /// Relay voice, video and screen sharing through the SOCKS5 proxy as well.
    pub proxy_udp: bool,
}

/// Loads `drover.ini` from `path`. Missing or unreadable files yield default (empty) options.
pub fn load_options(path: &Path) -> DroverOptions {
    let Ok(content) = fs::read(path) else {
        return DroverOptions::default();
    };
    parse_options(&String::from_utf8_lossy(&content))
}

pub fn parse_options(content: &str) -> DroverOptions {
    let mut options = DroverOptions::default();
    let mut seen_proxy = false;
    let mut in_drover_section = false;
    for raw_line in content.trim_start_matches('\u{feff}').lines() {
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
            let value = line[eq_idx + 1..].trim();
            if key.eq_ignore_ascii_case("proxy") && !seen_proxy {
                seen_proxy = true;
                options.proxy = value.to_string();
            } else if key.eq_ignore_ascii_case("proxy-udp") {
                options.proxy_udp = ["1", "true", "yes", "on"]
                    .iter()
                    .any(|on| on.eq_ignore_ascii_case(value));
            }
        }
    }
    options
}

pub fn save_options(path: &Path, opt: &DroverOptions) -> io::Result<()> {
    let line = format!("proxy = {}", opt.proxy.trim());
    let udp = u8::from(opt.proxy_udp);
    fs::write(path, format!("[drover]\r\n{}\r\nproxy-udp = {udp}\r\n", line.trim()))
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
    fn reads_proxy_udp_in_any_order() {
        let udp = |ini: &str| parse_options(ini).proxy_udp;
        assert!(udp("[drover]\nproxy-udp = 1\nproxy = socks5://h:1\n"));
        assert!(udp("[drover]\nproxy = socks5://h:1\nPROXY-UDP = Yes"));
        assert!(udp("\u{feff}[drover]\r\nproxy-udp = 1\r\n"));
        assert!(!udp("[drover]\nproxy = socks5://h:1\nproxy-udp = 0"));
        assert!(!udp("[drover]\nproxy = socks5://h:1\nproxy-udp ="));
        assert!(!udp("[drover]\nproxy = socks5://h:1\n[other]\nproxy-udp = 1"));
        assert_eq!(parse_options("[drover]\nproxy-udp = 1\nproxy = socks5://h:1").proxy, "socks5://h:1");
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
            proxy: "socks5://127.0.0.1:1080".into(),
            proxy_udp: true,
        };
        save_options(&path, &opt).unwrap();
        let loaded = load_options(&path);
        assert_eq!(loaded, opt);
        let _ = fs::remove_file(&path);
    }
}
