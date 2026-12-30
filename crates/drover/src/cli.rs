use std::path::PathBuf;

use drover_common::proxy::{ProxyConfig, ProxyProtocol};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    Gui,
    Help,
    Version,
    Install {
        proxy: Option<ProxyConfig>,
        udp: bool,
        dirs: Vec<PathBuf>,
    },
    Uninstall {
        dirs: Vec<PathBuf>,
    },
}

pub fn usage_text() -> &'static str {
    concat!(
        "Discord Drover v",
        env!("CARGO_PKG_VERSION"),
        "\n\n",
        "Usage:\n",
        "  drover [OPTIONS]\n\n",
        "When invoked without arguments on Windows, launches the GUI.\n\n",
        "Options:\n",
        "  --install         Install Drover into Discord directories\n",
        "  --uninstall       Remove Drover from Discord directories\n",
        "  --proxy <url>     Proxy URL (e.g. http://127.0.0.1:8080 or socks5://127.0.0.1:10808)\n",
        "  --udp             Send voice, video and screen sharing through the proxy too\n",
        "                    (needs a SOCKS5 proxy without a login that supports UDP ASSOCIATE)\n",
        "  --direct          Install without proxy (direct connection)\n",
        "  --dir <path>      Discord root folder, e.g. %LOCALAPPDATA%\\Discord (repeatable; skips auto-discovery)\n",
        "  -V, --version     Print version information\n",
        "  -h, --help        Print this help message\n",
    )
}

pub fn version_text() -> String {
    format!("drover {}", env!("CARGO_PKG_VERSION"))
}

pub fn parse_args<I, S>(args: I) -> Result<CliAction, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter().peekable();
    if iter.peek().is_none() {
        return Ok(CliAction::Gui);
    }

    let mut install = false;
    let mut uninstall = false;
    let mut proxy_raw: Option<String> = None;
    let mut direct = false;
    let mut udp = false;
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut help = false;
    let mut version = false;

    while let Some(arg) = iter.next() {
        let s = arg.as_ref();
        match s {
            "-h" | "--help" => help = true,
            "-V" | "--version" => version = true,
            "--install" => install = true,
            "--uninstall" => uninstall = true,
            "--direct" => direct = true,
            "--udp" => udp = true,
            "--proxy" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "missing value for --proxy".to_string())?;
                if proxy_raw.is_some() {
                    return Err("--proxy specified multiple times".to_string());
                }
                proxy_raw = Some(val.as_ref().to_string());
            }
            "--dir" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "missing value for --dir".to_string())?;
                let path = val.as_ref().trim();
                if path.is_empty() {
                    return Err("--dir path cannot be empty".to_string());
                }
                dirs.push(PathBuf::from(path));
            }
            _ if s.starts_with("--proxy=") => {
                let val = &s["--proxy=".len()..];
                if proxy_raw.is_some() {
                    return Err("--proxy specified multiple times".to_string());
                }
                proxy_raw = Some(val.to_string());
            }
            _ if s.starts_with("--dir=") => {
                let val = s["--dir=".len()..].trim();
                if val.is_empty() {
                    return Err("--dir path cannot be empty".to_string());
                }
                dirs.push(PathBuf::from(val));
            }
            _ => return Err(format!("unknown argument: {s}")),
        }
    }

    if help {
        return Ok(CliAction::Help);
    }
    if version {
        return Ok(CliAction::Version);
    }

    if install && uninstall {
        return Err("--install and --uninstall cannot be used together".to_string());
    }
    if proxy_raw.is_some() && direct {
        return Err("--proxy and --direct cannot be used together".to_string());
    }

    if install {
        let proxy = match proxy_raw {
            Some(raw) => {
                let parsed = ProxyConfig::parse(&raw)
                    .ok_or_else(|| format!("invalid proxy URL: {raw}"))?;
                if parsed.protocol == ProxyProtocol::Socks5 && parsed.auth.is_some() {
                    return Err("a SOCKS5 proxy with a login is not supported; use one without a \
                                login or an HTTP proxy"
                        .to_string());
                }
                if udp && let Some(problem) = parsed.udp_problem() {
                    return Err(format!("--udp: {problem}"));
                }
                Some(parsed)
            }
            None if direct && udp => {
                return Err("--udp needs --proxy".to_string());
            }
            None if direct => None,
            None => {
                return Err(
                    "missing proxy mode for --install: specify --proxy <url> or --direct"
                        .to_string(),
                );
            }
        };
        return Ok(CliAction::Install { proxy, udp, dirs });
    }

    if uninstall {
        if proxy_raw.is_some() || direct || udp {
            return Err("--proxy, --direct and --udp cannot be used with --uninstall".to_string());
        }
        return Ok(CliAction::Uninstall { dirs });
    }

    Err("no action specified: use --install, --uninstall, or --help".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_args_launches_gui() {
        let res = parse_args(Vec::<&str>::new()).unwrap();
        assert_eq!(res, CliAction::Gui);
    }

    #[test]
    fn parses_help_and_version() {
        assert_eq!(parse_args(["--help"]).unwrap(), CliAction::Help);
        assert_eq!(parse_args(["-h"]).unwrap(), CliAction::Help);
        assert_eq!(parse_args(["--version"]).unwrap(), CliAction::Version);
        assert_eq!(parse_args(["-V"]).unwrap(), CliAction::Version);
    }

    #[test]
    fn parses_install_with_proxy_and_repeatable_dirs() {
        let res = parse_args([
            "--install",
            "--proxy",
            "http://alice:secret@127.0.0.1:10808",
            "--dir",
            "/tmp/app-1.0.1",
            "--dir=/tmp/phoenix-1.0.2",
        ])
        .unwrap();

        match res {
            CliAction::Install { proxy, udp, dirs } => {
                assert!(!udp);
                let p = proxy.expect("proxy expected");
                assert_eq!(p.protocol, ProxyProtocol::Http);
                assert_eq!(p.host, "127.0.0.1");
                assert_eq!(p.port, 10808);
                assert_eq!(p.auth, Some(("alice".into(), "secret".into())));
                assert_eq!(
                    dirs,
                    vec![
                        PathBuf::from("/tmp/app-1.0.1"),
                        PathBuf::from("/tmp/phoenix-1.0.2"),
                    ]
                );
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn parses_install_direct_and_equals_proxy() {
        let direct = parse_args(["--install", "--direct"]).unwrap();
        assert_eq!(
            direct,
            CliAction::Install {
                proxy: None,
                udp: false,
                dirs: Vec::new(),
            }
        );

        let eq = parse_args(["--install", "--proxy=http://127.0.0.1:8080"]).unwrap();
        match eq {
            CliAction::Install { proxy, .. } => {
                let p = proxy.unwrap();
                assert_eq!(p.protocol, ProxyProtocol::Http);
                assert_eq!(p.port, 8080);
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn udp_needs_a_usable_socks5_proxy() {
        let parse = |proxy: &str| parse_args(["--install", "--udp", "--proxy", proxy]);
        assert!(matches!(
            parse("socks5://127.0.0.1:1080"),
            Ok(CliAction::Install { udp: true, .. })
        ));
        assert!(parse("http://127.0.0.1:1080").is_err());
        assert!(parse("socks5://[::1]:1080").is_err());
        assert!(parse_args(["--install", "--udp", "--direct"]).is_err());
        assert!(parse_args(["--uninstall", "--udp"]).is_err());
        assert!(parse_args(["--install", "--proxy", "socks5://u:p@127.0.0.1:1080"]).is_err());
    }

    #[test]
    fn parses_uninstall() {
        let res = parse_args(["--uninstall", "--dir", "C:\\Discord\\app-1.0.9"]).unwrap();
        assert_eq!(
            res,
            CliAction::Uninstall {
                dirs: vec![PathBuf::from("C:\\Discord\\app-1.0.9")],
            }
        );
    }

    #[test]
    fn rejects_invalid_combinations_and_values() {
        assert!(parse_args(["--install", "--uninstall"]).is_err());
        assert!(parse_args(["--install", "--proxy", "http://127.0.0.1:8080", "--direct"]).is_err());
        assert!(parse_args(["--install"]).is_err());
        assert!(parse_args(["--install", "--proxy", "not-a-proxy"]).is_err());
        assert!(parse_args(["--install", "--proxy"]).is_err());
        assert!(parse_args(["--uninstall", "--direct"]).is_err());
        assert!(parse_args(["--uninstall", "--proxy", "http://127.0.0.1:8080"]).is_err());
        assert!(parse_args(["--dir"]).is_err());
        assert!(parse_args(["--dir="]).is_err());
        assert!(parse_args(["--proxy", "http://127.0.0.1:8080"]).is_err());
        assert!(parse_args(["--unknown"]).is_err());
    }
}
