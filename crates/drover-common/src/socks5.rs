//! Pure SOCKS5 (RFC 1928) framing and routing rules for UDP ASSOCIATE.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV4};

pub const UDP_HEADER_SIZE_IPV4: usize = 10;
pub const UDP_HEADER_SIZE_IPV6: usize = 22;

pub const GREETING_NO_AUTH: [u8; 3] = [0x05, 0x01, 0x00];
pub const UDP_ASSOCIATE_REQUEST: [u8; 10] = [0x05, 0x03, 0x00, 0x01, 0, 0, 0, 0, 0, 0];

const IPPROTO_UDP: i32 = 17;
const UDP_SEND_MSG_SIZE: i32 = 2;

pub fn build_udp_header(dst: SocketAddrV4) -> [u8; UDP_HEADER_SIZE_IPV4] {
    let mut header = [0u8; UDP_HEADER_SIZE_IPV4];
    header[3] = 1; // RSV RSV FRAG ATYP=IPv4
    header[4..8].copy_from_slice(&dst.ip().octets());
    header[8..10].copy_from_slice(&dst.port().to_be_bytes());
    header
}

/// Returns the datagram's source and the header length. Fragments and genuine IPv6 sources are
/// rejected; IPv4-mapped IPv6 is accepted.
pub fn parse_udp_header(data: &[u8]) -> Option<(SocketAddrV4, usize)> {
    if data.len() < UDP_HEADER_SIZE_IPV4 || data[..3] != [0, 0, 0] {
        return None;
    }
    let (ip, size) = match data[3] {
        1 => (
            Ipv4Addr::new(data[4], data[5], data[6], data[7]),
            UDP_HEADER_SIZE_IPV4,
        ),
        4 if data.len() >= UDP_HEADER_SIZE_IPV6 => {
            let octets: [u8; 16] = data[4..20].try_into().ok()?;
            (Ipv6Addr::from(octets).to_ipv4_mapped()?, UDP_HEADER_SIZE_IPV6)
        }
        _ => return None,
    };
    let port = u16::from_be_bytes([data[size - 2], data[size - 1]]);
    Some((SocketAddrV4::new(ip, port), size))
}

/// Number of address and port bytes that follow the 4-byte head of a UDP ASSOCIATE reply.
pub fn associate_reply_tail_len(atyp: u8) -> Option<usize> {
    match atyp {
        1 => Some(6),
        4 => Some(18),
        _ => None,
    }
}

/// Decodes the relay endpoint announced by the proxy. An unspecified address, or a loopback one
/// announced by a proxy on another host, means "the address you reached me at".
pub fn relay_endpoint(tail: &[u8], proxy_ip: Ipv4Addr) -> Result<SocketAddrV4, &'static str> {
    let announced = match tail.len() {
        6 => Ipv4Addr::new(tail[0], tail[1], tail[2], tail[3]),
        18 => {
            let octets: [u8; 16] = tail[..16].try_into().map_err(|_| "bad relay address")?;
            let v6 = Ipv6Addr::from(octets);
            match v6.to_ipv4_mapped() {
                Some(v4) => v4,
                None if v6.is_unspecified() => Ipv4Addr::UNSPECIFIED,
                None => return Err("the proxy announced an IPv6 relay address, only IPv4 is supported"),
            }
        }
        _ => return Err("bad relay address"),
    };
    let port = u16::from_be_bytes([tail[tail.len() - 2], tail[tail.len() - 1]]);
    if port == 0 {
        return Err("the proxy announced relay port 0");
    }
    let ip = if announced.is_unspecified() || (announced.is_loopback() && !proxy_ip.is_loopback()) {
        proxy_ip
    } else {
        announced
    };
    Ok(SocketAddrV4::new(ip, port))
}

/// Destinations that never go through the proxy: loopback, private, link-local, multicast,
/// broadcast and unspecified addresses.
pub fn is_local_or_special_v4(ip: Ipv4Addr) -> bool {
    ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
}

pub fn is_local_or_special_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_local_or_special_v4(v4);
    }
    let first = ip.segments()[0];
    ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (first & 0xffc0) == 0xfe80
        || (first & 0xfe00) == 0xfc00
}

/// Finds `UDP_SEND_MSG_SIZE` in a `WSAMSG` control buffer: the size of the datagrams one
/// `WSASendMsg` call has to be cut into.
pub fn send_segment_size(control: &[u8]) -> Option<u32> {
    const WORD: usize = size_of::<usize>();
    const HEADER: usize = WORD + 8; // cmsg_len, cmsg_level, cmsg_type
    const DATA: usize = HEADER.next_multiple_of(WORD);

    let mut rest = control;
    while rest.len() >= HEADER {
        let len = usize::from_ne_bytes(rest[..WORD].try_into().ok()?);
        if len < HEADER || len > rest.len() {
            return None;
        }
        let level = i32::from_ne_bytes(rest[WORD..WORD + 4].try_into().ok()?);
        let kind = i32::from_ne_bytes(rest[WORD + 4..HEADER].try_into().ok()?);
        if level == IPPROTO_UDP && kind == UDP_SEND_MSG_SIZE && len >= DATA + 4 {
            let size = u32::from_ne_bytes(rest[DATA..DATA + 4].try_into().ok()?);
            return (size != 0).then_some(size);
        }
        rest = rest.get(len.next_multiple_of(WORD)..)?;
    }
    None
}

/// Maps the byte range `offset..offset + len` of a scatter-gather list to `(buffer, start, len)`.
pub fn slice_buffers(lens: &[u32], mut offset: u32, mut len: u32) -> Vec<(usize, u32, u32)> {
    let mut out = Vec::new();
    for (i, &size) in lens.iter().enumerate() {
        if len == 0 {
            break;
        }
        if offset >= size {
            offset -= size;
            continue;
        }
        let part = (size - offset).min(len);
        out.push((i, offset, part));
        len -= part;
        offset = 0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(s: &str) -> SocketAddrV4 {
        s.parse().unwrap()
    }

    #[test]
    fn udp_header_roundtrips() {
        let dst = addr("162.159.1.2:50001");
        let mut packet = build_udp_header(dst).to_vec();
        packet.extend_from_slice(b"voice");
        assert_eq!(packet[..4], [0, 0, 0, 1]);
        assert_eq!(parse_udp_header(&packet), Some((dst, 10)));
    }

    #[test]
    fn udp_header_accepts_mapped_and_rejects_the_rest() {
        let mut mapped = vec![0, 0, 0, 4];
        mapped.extend_from_slice(&"1.2.3.4".parse::<Ipv4Addr>().unwrap().to_ipv6_mapped().octets());
        mapped.extend_from_slice(&443u16.to_be_bytes());
        assert_eq!(parse_udp_header(&mapped), Some((addr("1.2.3.4:443"), 22)));
        assert_eq!(parse_udp_header(&mapped[..21]), None);

        let mut v6 = mapped.clone();
        v6[4] = 0x20;
        assert_eq!(parse_udp_header(&v6), None);

        let mut fragment = build_udp_header(addr("1.2.3.4:5"));
        fragment[2] = 1;
        assert_eq!(parse_udp_header(&fragment), None);
        assert_eq!(parse_udp_header(&[0, 0, 0, 1, 1]), None);
        assert_eq!(parse_udp_header(&[]), None);
    }

    #[test]
    fn relay_endpoint_substitutes_the_proxy_address() {
        let proxy = Ipv4Addr::new(203, 0, 113, 5);
        let tail = |ip: [u8; 4], port: u16| {
            let mut t = ip.to_vec();
            t.extend_from_slice(&port.to_be_bytes());
            t
        };
        assert_eq!(relay_endpoint(&tail([0; 4], 9), proxy), Ok(addr("203.0.113.5:9")));
        assert_eq!(relay_endpoint(&tail([127, 0, 0, 1], 9), proxy), Ok(addr("203.0.113.5:9")));
        assert_eq!(
            relay_endpoint(&tail([127, 0, 0, 1], 9), Ipv4Addr::LOCALHOST),
            Ok(addr("127.0.0.1:9"))
        );
        assert_eq!(relay_endpoint(&tail([198, 51, 100, 7], 9), proxy), Ok(addr("198.51.100.7:9")));
        assert!(relay_endpoint(&tail([1, 2, 3, 4], 0), proxy).is_err());

        let mut v6_any = vec![0u8; 16];
        v6_any.extend_from_slice(&9u16.to_be_bytes());
        assert_eq!(relay_endpoint(&v6_any, proxy), Ok(addr("203.0.113.5:9")));
        v6_any[0] = 0x20;
        assert!(relay_endpoint(&v6_any, proxy).is_err());
    }

    #[test]
    fn local_destinations_stay_direct() {
        for ip in [
            "0.0.0.0", "255.255.255.255", "224.0.0.251", "127.0.0.1", "10.1.2.3", "172.16.0.1",
            "172.31.255.255", "192.168.1.1", "169.254.1.1",
        ] {
            assert!(is_local_or_special_v4(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["172.32.0.1", "162.159.1.2", "8.8.8.8", "192.0.2.1"] {
            assert!(!is_local_or_special_v4(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["::", "::1", "ff02::fb", "fe80::1", "fd00::1", "::ffff:192.168.0.1"] {
            assert!(is_local_or_special_v6(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["2606:4700::1111", "::ffff:8.8.8.8"] {
            assert!(!is_local_or_special_v6(ip.parse().unwrap()), "{ip}");
        }
    }

    fn cmsg(level: i32, kind: i32, data: &[u8]) -> Vec<u8> {
        let header = size_of::<usize>() + 8;
        let mut out = (header + data.len()).to_ne_bytes().to_vec();
        out.extend_from_slice(&level.to_ne_bytes());
        out.extend_from_slice(&kind.to_ne_bytes());
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(size_of::<usize>()), 0);
        out
    }

    #[test]
    fn finds_the_segment_size_among_control_messages() {
        let seg = cmsg(IPPROTO_UDP, UDP_SEND_MSG_SIZE, &1200u32.to_ne_bytes());
        assert_eq!(send_segment_size(&seg), Some(1200));
        let mut both = cmsg(0, 19, &[1, 2, 3, 4, 5]);
        both.extend_from_slice(&seg);
        assert_eq!(send_segment_size(&both), Some(1200));

        assert_eq!(send_segment_size(&[]), None);
        assert_eq!(send_segment_size(&seg[..seg.len() - 5]), None);
        assert_eq!(send_segment_size(&cmsg(0, 19, &[1])), None);
        assert_eq!(send_segment_size(&cmsg(17, 2, &0u32.to_ne_bytes())), None);
        assert_eq!(send_segment_size(&[0xff; 64]), None);
        assert_eq!(send_segment_size(&[0; 64]), None);
    }

    #[test]
    fn slices_scattered_buffers() {
        assert_eq!(slice_buffers(&[4, 0, 6], 0, 10), [(0, 0, 4), (2, 0, 6)]);
        assert_eq!(slice_buffers(&[4, 0, 6], 3, 3), [(0, 3, 1), (2, 0, 2)]);
        assert_eq!(slice_buffers(&[4, 6], 4, 6), [(1, 0, 6)]);
        assert_eq!(slice_buffers(&[4, 6], 8, 9), [(1, 4, 2)]);
        assert!(slice_buffers(&[4], 0, 0).is_empty());
    }
}
