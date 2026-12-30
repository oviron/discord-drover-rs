#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyProtocol {
    Http,
    Socks5,
}

impl ProxyProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub protocol: ProxyProtocol,
    pub host: String,
    pub port: u16,
    pub auth: Option<(String, String)>,
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl ProxyConfig {
    /// The proxy a `drover.ini` asks for. A value that is there but cannot be used becomes a dead
    /// local address, so that a typo stops the traffic instead of silently sending it directly.
    pub fn from_setting(setting: &str) -> Option<Self> {
        if setting.trim().is_empty() {
            return None;
        }
        Some(Self::parse(setting).unwrap_or_else(|| Self {
            protocol: ProxyProtocol::Http,
            host: "127.0.0.1".to_string(),
            port: 9,
            auth: None,
        }))
    }

    /// Why voice and video (UDP) cannot go through this proxy.
    pub fn udp_problem(&self) -> Option<&'static str> {
        if self.protocol != ProxyProtocol::Socks5 {
            Some("voice and video can only go through a SOCKS5 proxy")
        } else if self.auth.is_some() {
            Some("voice and video cannot go through a SOCKS5 proxy with a login")
        } else if self.host.contains(':') {
            Some("voice and video can only go through a proxy with an IPv4 address or a host name")
        } else {
            None
        }
    }

    /// Parses proxy URL strings such as `http://user:pass@127.0.0.1:8080`,
    /// `socks5://127.0.0.1:10808`, or `127.0.0.1:8080` (defaulting to HTTP).
    pub fn parse(input: &str) -> Option<Self> {
        let s = input.trim();
        let s = s.strip_suffix('/').unwrap_or(s);
        if s.is_empty() {
            return None;
        }

        let (protocol, rest) = if let Some(idx) = s.find("://") {
            let scheme = s[..idx].trim().to_ascii_lowercase();
            let proto = match scheme.as_str() {
                "" | "http" | "https" => ProxyProtocol::Http,
                "socks5" => ProxyProtocol::Socks5,
                _ => return None,
            };
            (proto, &s[idx + 3..])
        } else {
            (ProxyProtocol::Http, s)
        };

        let (auth, host_port) = if let Some(at_idx) = rest.rfind('@') {
            let creds = &rest[..at_idx];
            let colon_idx = creds.find(':')?;
            let login = creds[..colon_idx].trim();
            let password = creds[colon_idx + 1..].trim();
            if login.is_empty() || password.is_empty() {
                return None;
            }
            (Some((login.to_string(), password.to_string())), &rest[at_idx + 1..])
        } else {
            (None, rest)
        };

        let colon_idx = host_port.rfind(':')?;
        let host = host_port[..colon_idx].trim();
        let port_str = host_port[colon_idx + 1..].trim();
        if host.is_empty() || port_str.is_empty() {
            return None;
        }
        let port: u16 = port_str.parse().ok()?;
        if port == 0 {
            return None;
        }

        Some(Self {
            protocol,
            host: host.to_string(),
            port,
            auth,
        })
    }

    pub fn host_port(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// Formats for `http_proxy`/`https_proxy` (`http://[user:pass@]host:port`, always HTTP: CONNECT
    /// is translated for a SOCKS5 proxy by the DLL).
    pub fn format_http_env(&self) -> String {
        match &self.auth {
            Some((login, password)) => format!(
                "http://{}:{}@{}:{}",
                percent_encode(login),
                percent_encode(password),
                self.host,
                self.port
            ),
            None => format!("http://{}:{}", self.host, self.port),
        }
    }

    /// Formats for Chromium `--proxy-server=` (`<proto>://host:port`, no credentials).
    pub fn format_chrome_proxy(&self) -> String {
        format!("{}://{}:{}", self.protocol.as_str(), self.host, self.port)
    }

    /// Formats the full proxy URL (`<proto>://[user:pass@]host:port`) as `drover.ini` stores it.
    pub fn format_proxy_url(&self) -> String {
        match &self.auth {
            Some((login, password)) => {
                format!("{}://{login}:{password}@{}:{}", self.protocol.as_str(), self.host, self.port)
            }
            None => self.format_chrome_proxy(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_without_auth() {
        let p = ProxyConfig::parse("http://127.0.0.1:8080").unwrap();
        assert_eq!(p.protocol, ProxyProtocol::Http);
        assert_eq!(p.host, "127.0.0.1");
        assert_eq!(p.port, 8080);
        assert_eq!(p.auth, None);
        assert_eq!(p.format_http_env(), "http://127.0.0.1:8080");
        assert_eq!(p.format_chrome_proxy(), "http://127.0.0.1:8080");
        assert_eq!(p.format_proxy_url(), "http://127.0.0.1:8080");
    }

    #[test]
    fn parses_https_as_http_and_omitted_scheme_as_http() {
        let p1 = ProxyConfig::parse("https://proxy.example.com:3128").unwrap();
        assert_eq!(p1.protocol, ProxyProtocol::Http);
        assert_eq!(p1.host_port(), "proxy.example.com:3128");

        let p2 = ProxyConfig::parse("  127.0.0.1:1080  ").unwrap();
        assert_eq!(p2.protocol, ProxyProtocol::Http);
        assert_eq!(p2.port, 1080);
    }

    #[test]
    fn parses_http_with_auth() {
        let p = ProxyConfig::parse("http://alice:s3cr3t@10.0.0.2:8888").unwrap();
        assert_eq!(p.protocol, ProxyProtocol::Http);
        assert_eq!(p.auth, Some(("alice".into(), "s3cr3t".into())));
        assert_eq!(p.format_http_env(), "http://alice:s3cr3t@10.0.0.2:8888");
        assert_eq!(p.format_chrome_proxy(), "http://10.0.0.2:8888");
        assert_eq!(p.format_proxy_url(), "http://alice:s3cr3t@10.0.0.2:8888");
    }

    #[test]
    fn parses_socks5() {
        let p = ProxyConfig::parse("SOCKS5://127.0.0.1:10808").unwrap();
        assert_eq!(p.protocol, ProxyProtocol::Socks5);
        assert_eq!(p.host, "127.0.0.1");
        assert_eq!(p.port, 10808);
        assert_eq!(p.format_chrome_proxy(), "socks5://127.0.0.1:10808");
        assert_eq!(p.format_proxy_url(), "socks5://127.0.0.1:10808");
        assert_eq!(p.format_http_env(), "http://127.0.0.1:10808");
    }

    #[test]
    fn encodes_credentials_only_for_the_environment() {
        let p = ProxyConfig::parse("http://us/er:p@s:s%@h:1/").unwrap();
        assert_eq!(p.auth, Some(("us/er".into(), "p@s:s%".into())));
        assert_eq!(p.format_http_env(), "http://us%2Fer:p%40s%3As%25@h:1");
        assert_eq!(ProxyConfig::parse(&p.format_proxy_url()), Some(p));
    }

    #[test]
    fn unusable_setting_never_means_direct() {
        assert_eq!(ProxyConfig::from_setting("  "), None);
        let ok = ProxyConfig::from_setting("socks5://127.0.0.1:1080").unwrap();
        assert_eq!(ok.udp_problem(), None);
        for typo in ["socks5://127.0.0.1", "sock5://127.0.0.1:1080", "socks5://user@h:1"] {
            let blocked = ProxyConfig::from_setting(typo).unwrap();
            assert_eq!(blocked.format_http_env(), "http://127.0.0.1:9");
            assert!(blocked.udp_problem().is_some());
        }
        for url in ["http://h:1", "socks5://u:p@h:1", "socks5://[::1]:1"] {
            assert!(ProxyConfig::parse(url).unwrap().udp_problem().is_some(), "{url}");
        }
    }

    #[test]
    fn rejects_invalid_inputs() {
        assert_eq!(ProxyConfig::parse(""), None);
        assert_eq!(ProxyConfig::parse("   "), None);
        assert_eq!(ProxyConfig::parse("socks4://127.0.0.1:1080"), None);
        assert_eq!(ProxyConfig::parse("http://127.0.0.1:0"), None);
        assert_eq!(ProxyConfig::parse("http://127.0.0.1:70000"), None);
        assert_eq!(ProxyConfig::parse("http://:8080"), None);
        assert_eq!(ProxyConfig::parse("http://user:@127.0.0.1:8080"), None);
        assert_eq!(ProxyConfig::parse("http://127.0.0.1"), None);
    }
}
