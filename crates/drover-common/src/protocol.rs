const BASE64_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(BASE64_TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(BASE64_TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64_TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || haystack.len() < from + needle.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|pos| from + pos)
}

fn has_proxy_auth_header(request: &[u8]) -> bool {
    const NAME: &[u8] = b"\r\nProxy-Authorization:";
    request.windows(NAME.len()).any(|w| w.eq_ignore_ascii_case(NAME))
}

/// Returns a CONNECT request with a `Proxy-Authorization` header added after the request line, for
/// senders whose buffer does not have to keep its length.
pub fn add_proxy_auth_header(request: &[u8], login: &str, password: &str) -> Option<Vec<u8>> {
    if !request.starts_with(b"CONNECT ") || has_proxy_auth_header(request) {
        return None;
    }
    let line_end = find_subslice(request, b"\r\n", 0)? + 2;
    let creds = base64_encode(format!("{login}:{password}").as_bytes());
    let mut out = request[..line_end].to_vec();
    out.extend_from_slice(format!("Proxy-Authorization: Basic {creds}\r\n").as_bytes());
    out.extend_from_slice(&request[line_end..]);
    Some(out)
}

/// Replaces the `User-Agent: ...` line inside an HTTP request buffer in-place with
/// `Proxy-Authorization: Basic <b64>\r\nX: XXXX...` while keeping the exact byte length unchanged.
pub fn inject_proxy_auth_header(buf: &mut [u8], login: &str, password: &str) -> bool {
    if !buf.starts_with(b"CONNECT ") || has_proxy_auth_header(buf) {
        return false;
    }
    let Some(ua_start) = find_subslice(buf, b"User-Agent:", 0) else {
        return false;
    };
    let Some(ua_end) = find_subslice(buf, b"\r\n", ua_start) else {
        return false;
    };
    let ua_len = ua_end - ua_start;

    let creds = format!("{login}:{password}");
    let mut injected = format!("Proxy-Authorization: Basic {}", base64_encode(creds.as_bytes()));
    if ua_len < injected.len() + 6 {
        return false;
    }
    let x_count = ua_len - injected.len() - 5; // "\r\nX: " is 5 bytes
    injected.push_str("\r\nX: ");
    for _ in 0..x_count {
        injected.push('X');
    }
    if injected.len() != ua_len {
        return false;
    }
    buf[ua_start..ua_end].copy_from_slice(injected.as_bytes());
    true
}

/// Parses `CONNECT host:port ...` from the start of an HTTP proxy request. The space after the
/// port has to be there, or the port may be cut off.
pub fn parse_http_connect(buf: &[u8]) -> Option<(String, u16)> {
    let rest = buf.strip_prefix(b"CONNECT ")?;
    let end = rest.iter().position(|&b| b == b' ')?;
    let host_port = std::str::from_utf8(&rest[..end]).ok()?;
    let (host, port) = host_port.rsplit_once(':')?;
    let port: u16 = port.parse().ok()?;
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    if host.is_empty() || host.len() > 255 || host.contains(char::is_whitespace) || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

pub const HTTP_ESTABLISHED: &[u8] = b"HTTP/1.1 200 Connection Established\r\n\r\n";
pub const HTTP_BAD_GATEWAY: &[u8] = b"HTTP/1.1 502 Bad Gateway\r\n\r\n";

/// Total length of a SOCKS5 CONNECT reply, given at least its first 5 bytes.
pub fn socks5_reply_len(head: &[u8; 5]) -> Option<usize> {
    match head[3] {
        1 => Some(10),
        3 => Some(7 + usize::from(head[4])),
        4 => Some(22),
        _ => None,
    }
}

/// Inserts a switch into a command line, before an unquoted ` -- ` that would end Chromium's
/// switch parsing.
pub fn insert_switch(command_line: &str, switch: &str) -> String {
    let mut quoted = false;
    for (i, c) in command_line.char_indices() {
        let rest = &command_line[i..];
        if c == '"' {
            quoted = !quoted;
        } else if !quoted && (rest.starts_with(" -- ") || rest == " --") {
            return format!("{}{switch}{rest}", &command_line[..i]);
        }
    }
    format!("{command_line}{switch}")
}

/// Builds a SOCKS5 `CONNECT` (domain name) request packet.
pub fn build_socks5_connect(host: &str, port: u16) -> Option<Vec<u8>> {
    let host_bytes = host.as_bytes();
    if host_bytes.is_empty() || host_bytes.len() > 255 || port == 0 {
        return None;
    }
    let mut pkt = Vec::with_capacity(7 + host_bytes.len());
    pkt.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, host_bytes.len() as u8]);
    pkt.extend_from_slice(host_bytes);
    pkt.extend_from_slice(&port.to_be_bytes());
    Some(pkt)
}

/// Removes `switch` from a NUL-terminated UTF-16 command line buffer in-place.
pub fn strip_proxy_switch_wide(cmdline: &mut [u16], switch: &str) -> bool {
    if switch.is_empty() {
        return false;
    }
    let nul_pos = cmdline.iter().position(|&c| c == 0).unwrap_or(cmdline.len());
    let needle: Vec<u16> = switch.encode_utf16().collect();
    if needle.is_empty() || nul_pos < needle.len() {
        return false;
    }
    let Some(pos) = cmdline[..nul_pos]
        .windows(needle.len())
        .position(|w| w == needle.as_slice())
    else {
        return false;
    };
    let tail_start = pos + needle.len();
    let rest_len = nul_pos - tail_start;
    if rest_len > 0 {
        cmdline.copy_within(tail_start..nul_pos, pos);
    }
    if pos + rest_len < cmdline.len() {
        cmdline[pos + rest_len] = 0;
    }
    true
}

pub fn is_proxy_value_name(name: &str) -> bool {
    ["ProxyEnable", "ProxyServer", "ProxyOverride"]
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
}

const REGISTRY_USER_PREFIX: &str = "\\REGISTRY\\USER\\";
const INTERNET_SETTINGS_SUFFIX: &str = "\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";

pub fn is_internet_settings_path(key_path: &str, subkey: Option<&str>) -> bool {
    let mut full = key_path.to_string();
    if let Some(sub) = subkey
        && !sub.is_empty()
    {
        if !full.ends_with('\\') && !sub.starts_with('\\') {
            full.push('\\');
        }
        full.push_str(sub);
    }
    let trimmed = full.trim_end_matches('\\');
    if trimmed.len() <= REGISTRY_USER_PREFIX.len() + INTERNET_SETTINGS_SUFFIX.len() {
        return false;
    }
    trimmed[..REGISTRY_USER_PREFIX.len()].eq_ignore_ascii_case(REGISTRY_USER_PREFIX)
        && trimmed[trimmed.len() - INTERNET_SETTINGS_SUFFIX.len()..]
            .eq_ignore_ascii_case(INTERNET_SETTINGS_SUFFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"alice:s3cr3t"), "YWxpY2U6czNjcjN0");
    }

    #[test]
    fn injects_proxy_authorization_in_place() {
        let req = b"CONNECT discord.com:443 HTTP/1.1\r\nHost: discord.com:443\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36\r\n\r\n";
        let mut buf = req.to_vec();
        assert!(inject_proxy_auth_header(&mut buf, "user", "pass"));
        assert_eq!(buf.len(), req.len());
        let text = std::str::from_utf8(&buf).unwrap();
        assert!(text.contains("Proxy-Authorization: Basic dXNlcjpwYXNz\r\nX: X"));
        // Idempotent second call
        assert!(!inject_proxy_auth_header(&mut buf, "user", "pass"));
    }

    #[test]
    fn parses_http_connect_and_builds_socks5() {
        let (host, port) =
            parse_http_connect(b"CONNECT updates.discord.com:443 HTTP/1.1\r\n").unwrap();
        assert_eq!(host, "updates.discord.com");
        assert_eq!(port, 443);

        let pkt = build_socks5_connect(&host, port).unwrap();
        assert_eq!(&pkt[..5], &[0x05, 0x01, 0x00, 0x03, 19]);
        assert_eq!(&pkt[5..24], b"updates.discord.com");
        assert_eq!(&pkt[24..26], &443u16.to_be_bytes());
    }

    #[test]
    fn adds_proxy_authorization_header() {
        let req = b"CONNECT a.b:443 HTTP/1.1\r\nHost: a.b:443\r\n\r\n";
        let out = add_proxy_auth_header(req, "user", "pass").unwrap();
        assert_eq!(
            out,
            b"CONNECT a.b:443 HTTP/1.1\r\nProxy-Authorization: Basic dXNlcjpwYXNz\r\nHost: a.b:443\r\n\r\n"
        );
        assert_eq!(add_proxy_auth_header(&out, "user", "pass"), None);
        let lower = b"CONNECT a.b:443 HTTP/1.1\r\nproxy-authorization: x\r\n\r\n";
        assert_eq!(add_proxy_auth_header(lower, "user", "pass"), None);
        assert_eq!(add_proxy_auth_header(b"GET / HTTP/1.1\r\n\r\n", "user", "pass"), None);
    }

    #[test]
    fn rejects_incomplete_connect() {
        assert_eq!(parse_http_connect(b"CONNECT a.b:44"), None);
        assert_eq!(parse_http_connect(b"CONNECT a.b HTTP/1.1"), None);
        assert_eq!(parse_http_connect(b"CONNECT a.b:0 HTTP/1.1"), None);
        assert_eq!(parse_http_connect(b"GET / HTTP/1.1"), None);
        assert_eq!(parse_http_connect(b"CONNECT [::1]:443 HTTP/1.1"), Some(("::1".into(), 443)));
    }

    #[test]
    fn measures_socks5_replies() {
        assert_eq!(socks5_reply_len(&[5, 0, 0, 1, 9]), Some(10));
        assert_eq!(socks5_reply_len(&[5, 0, 0, 3, 9]), Some(16));
        assert_eq!(socks5_reply_len(&[5, 0, 0, 4, 9]), Some(22));
        assert_eq!(socks5_reply_len(&[5, 0, 0, 9, 9]), None);
    }

    #[test]
    fn inserts_switch_before_the_end_of_switches() {
        let f = |cmd| insert_switch(cmd, " --p=1");
        assert_eq!(f(r#""C:\D.exe" --x"#), r#""C:\D.exe" --x --p=1"#);
        assert_eq!(f("D.exe --x -- discord://y"), "D.exe --x --p=1 -- discord://y");
        assert_eq!(f("D.exe --"), "D.exe --p=1 --");
        assert_eq!(f(r#""C:\a -- b\D.exe" -- u"#), r#""C:\a -- b\D.exe" --p=1 -- u"#);
    }

    #[test]
    fn strips_proxy_switch_from_wide_cmdline() {
        let orig = "\"C:\\Discord\\Discord.exe\" --proxy-server=socks5://127.0.0.1:10808 --type=renderer";
        let mut wide: Vec<u16> = orig.encode_utf16().chain(std::iter::once(0)).collect();
        assert!(strip_proxy_switch_wide(&mut wide, " --proxy-server=socks5://127.0.0.1:10808"));
        let nul = wide.iter().position(|&c| c == 0).unwrap();
        let after = String::from_utf16(&wide[..nul]).unwrap();
        assert_eq!(after, "\"C:\\Discord\\Discord.exe\" --type=renderer");
    }

    #[test]
    fn matches_internet_settings_registry_paths() {
        assert!(is_proxy_value_name("ProxyEnable"));
        assert!(is_proxy_value_name("proxyserver"));
        assert!(is_proxy_value_name("ProxyOverride"));
        assert!(!is_proxy_value_name("AutoConfigURL"));

        assert!(is_internet_settings_path(
            "\\REGISTRY\\USER\\S-1-5-21-123\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
            None
        ));
        assert!(is_internet_settings_path(
            "\\REGISTRY\\USER\\CurrentUser",
            Some("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\\")
        ));
        assert!(!is_internet_settings_path(
            "\\REGISTRY\\MACHINE\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
            None
        ));
    }
}
