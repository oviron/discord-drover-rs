//! What drover has to remember about each socket for the first packets sent on it.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SOCK_STREAM: i32 = 1;
const SOCK_DGRAM: i32 = 2;
const IPPROTO_TCP: i32 = 6;
const IPPROTO_UDP: i32 = 17;
const TCP_TTL: Duration = Duration::from_secs(30);
/// Discord may open a voice socket long before it sends an IP discovery on it.
const UDP_TTL: Duration = Duration::from_secs(10 * 60);

#[derive(Debug)]
struct SocketEntry {
    sock: usize,
    is_tcp: bool,
    is_udp: bool,
    has_sent: bool,
    udp_discovery_done: bool,
    /// A SOCKS5 reply is due, or the HTTP reply made of it is not fully read yet.
    awaiting_proxy_reply: bool,
    proxy_reply: Vec<u8>,
    touched: Instant,
}

#[derive(Debug, Default)]
pub struct SocketManager {
    entries: Mutex<Vec<SocketEntry>>,
}

impl SocketManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<SocketEntry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with<R>(&self, sock: usize, f: impl FnOnce(&mut SocketEntry) -> R) -> Option<R> {
        self.lock().iter_mut().find(|e| e.sock == sock).map(f)
    }

    pub fn add(&self, sock: usize, sock_type: i32, sock_protocol: i32) {
        self.add_at(sock, sock_type, sock_protocol, Instant::now());
    }

    fn add_at(&self, sock: usize, sock_type: i32, sock_protocol: i32, now: Instant) {
        let entry = SocketEntry {
            sock,
            is_tcp: sock_type == SOCK_STREAM && (sock_protocol == IPPROTO_TCP || sock_protocol == 0),
            is_udp: sock_type == SOCK_DGRAM && (sock_protocol == IPPROTO_UDP || sock_protocol == 0),
            has_sent: false,
            udp_discovery_done: false,
            awaiting_proxy_reply: false,
            proxy_reply: Vec::new(),
            touched: now,
        };
        let mut entries = self.lock();
        entries.retain(|e| {
            let ttl = if e.is_udp { UDP_TTL } else { TCP_TTL };
            e.sock != sock && now.saturating_duration_since(e.touched) < ttl
        });
        entries.push(entry);
    }

    pub fn remove(&self, sock: usize) {
        self.lock().retain(|e| e.sock != sock);
    }

    /// True once per TCP socket, for the first data sent on it.
    pub fn take_first_tcp_send(&self, sock: usize) -> bool {
        self.with(sock, |e| e.is_tcp && !std::mem::replace(&mut e.has_sent, true))
            .unwrap_or(false)
    }

    /// True once per UDP socket, for the first voice IP discovery sent on it.
    pub fn take_udp_discovery(&self, sock: usize) -> bool {
        self.with(sock, |e| e.is_udp && !std::mem::replace(&mut e.udp_discovery_done, true))
            .unwrap_or(false)
    }

    pub fn expect_proxy_reply(&self, sock: usize) {
        self.with(sock, |e| {
            e.awaiting_proxy_reply = true;
            e.proxy_reply.clear();
            e.touched = Instant::now();
        });
    }

    /// The part of the HTTP reply still to be read, empty while the SOCKS5 reply has not been read;
    /// `None` when the socket has no reply due.
    pub fn proxy_reply(&self, sock: usize) -> Option<Vec<u8>> {
        self.with(sock, |e| e.awaiting_proxy_reply.then(|| e.proxy_reply.clone()))?
    }

    /// Stores what is left of the HTTP reply; nothing left ends the translation.
    pub fn set_proxy_reply(&self, sock: usize, rest: &[u8]) {
        self.with(sock, |e| {
            e.proxy_reply = rest.to_vec();
            e.awaiting_proxy_reply = !rest.is_empty();
            e.touched = Instant::now();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_first_send_per_protocol() {
        let mgr = SocketManager::new();
        mgr.add(10, SOCK_STREAM, IPPROTO_TCP);
        mgr.add(11, SOCK_STREAM, 0);
        mgr.add(12, SOCK_DGRAM, IPPROTO_UDP);
        mgr.add(13, SOCK_DGRAM, 0);

        for tcp in [10, 11] {
            assert!(!mgr.take_udp_discovery(tcp));
            assert!(mgr.take_first_tcp_send(tcp));
            assert!(!mgr.take_first_tcp_send(tcp));
        }
        for udp in [12, 13] {
            assert!(!mgr.take_first_tcp_send(udp));
            assert!(mgr.take_udp_discovery(udp));
            assert!(!mgr.take_udp_discovery(udp));
        }
        assert!(!mgr.take_first_tcp_send(999));
        assert!(!mgr.take_udp_discovery(999));
    }

    #[test]
    fn keeps_the_rest_of_a_proxy_reply() {
        let mgr = SocketManager::new();
        mgr.add(20, SOCK_STREAM, IPPROTO_TCP);
        assert_eq!(mgr.proxy_reply(20), None);
        mgr.expect_proxy_reply(20);
        assert_eq!(mgr.proxy_reply(20), Some(vec![]));
        mgr.set_proxy_reply(20, b"rest");
        assert_eq!(mgr.proxy_reply(20), Some(b"rest".to_vec()));
        mgr.set_proxy_reply(20, b"");
        assert_eq!(mgr.proxy_reply(20), None);
    }

    #[test]
    fn forgets_tcp_sooner_than_udp() {
        let mgr = SocketManager::new();
        let start = Instant::now();
        let after = |secs| start + Duration::from_secs(secs);
        mgr.add_at(1, SOCK_STREAM, IPPROTO_TCP, start);
        mgr.add_at(2, SOCK_DGRAM, IPPROTO_UDP, start);
        mgr.add_at(3, SOCK_STREAM, IPPROTO_TCP, after(31));
        assert!(!mgr.take_first_tcp_send(1));
        assert!(mgr.take_udp_discovery(2));
        mgr.add_at(4, SOCK_STREAM, IPPROTO_TCP, after(601));
        assert!(mgr.with(2, |_| ()).is_none());
        assert!(mgr.with(3, |_| ()).is_none());
    }

    #[test]
    fn a_reused_or_closed_handle_starts_over() {
        let mgr = SocketManager::new();
        mgr.add(50, SOCK_STREAM, IPPROTO_TCP);
        mgr.expect_proxy_reply(50);
        assert!(mgr.take_first_tcp_send(50));
        mgr.add(50, SOCK_STREAM, IPPROTO_TCP);
        assert_eq!(mgr.proxy_reply(50), None);
        assert!(mgr.take_first_tcp_send(50));
        mgr.remove(50);
        assert!(!mgr.take_first_tcp_send(50));
    }
}
