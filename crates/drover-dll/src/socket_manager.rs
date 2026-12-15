use std::sync::Mutex;
use std::time::{Duration, Instant};

const SOCK_STREAM: i32 = 1;
const SOCK_DGRAM: i32 = 2;
const IPPROTO_TCP: i32 = 6;
const IPPROTO_UDP: i32 = 17;
const GC_TTL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketEntry {
    pub sock: usize,
    pub is_tcp: bool,
    pub is_udp: bool,
    pub has_sent: bool,
    pub fake_http_proxy_flag: bool,
    pub created_at: Instant,
}

#[derive(Debug, Default)]
pub struct SocketManager {
    entries: Mutex<Vec<SocketEntry>>,
}

impl SocketManager {
    pub fn new() -> Self {
        Self::default()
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
            fake_http_proxy_flag: false,
            created_at: now,
        };

        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        Self::collect_garbage(&mut guard, now);

        if let Some(existing) = guard.iter_mut().find(|e| e.sock == sock) {
            *existing = entry;
        } else {
            guard.push(entry);
        }
    }

    pub fn is_first_send(&self, sock: usize) -> Option<SocketEntry> {
        self.consume_first_send_if(sock, |_| true)
    }

    /// Consumes the first-send flag only when `predicate` returns true for the socket entry.
    pub fn consume_first_send_if<F>(&self, sock: usize, predicate: F) -> Option<SocketEntry>
    where
        F: FnOnce(&SocketEntry) -> bool,
    {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.iter_mut().find(|e| e.sock == sock)?;
        if entry.has_sent || !predicate(entry) {
            return None;
        }
        entry.has_sent = true;
        Some(*entry)
    }

    pub fn set_fake_http_proxy_flag(&self, sock: usize) {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.iter_mut().find(|e| e.sock == sock) {
            entry.fake_http_proxy_flag = true;
        }
    }

    pub fn reset_fake_http_proxy_flag(&self, sock: usize) -> bool {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = guard.iter_mut().find(|e| e.sock == sock) else {
            return false;
        };
        if !entry.fake_http_proxy_flag {
            return false;
        }
        entry.fake_http_proxy_flag = false;
        true
    }

    fn collect_garbage(entries: &mut Vec<SocketEntry>, now: Instant) {
        let mut i = entries.len();
        while i > 0 {
            i -= 1;
            if now.saturating_duration_since(entries[i].created_at) >= GC_TTL {
                entries.swap_remove(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_first_send_and_protocol_types() {
        let mgr = SocketManager::new();
        mgr.add(10, SOCK_STREAM, IPPROTO_TCP);
        mgr.add(11, SOCK_STREAM, 0);
        mgr.add(12, SOCK_DGRAM, IPPROTO_UDP);
        mgr.add(13, SOCK_DGRAM, 0);

        let e10 = mgr.is_first_send(10).unwrap();
        assert!(e10.is_tcp);
        assert!(!e10.is_udp);
        assert!(e10.has_sent);
        assert!(mgr.is_first_send(10).is_none());

        assert!(mgr.is_first_send(11).unwrap().is_tcp);
        assert!(mgr.is_first_send(12).unwrap().is_udp);
        assert!(mgr.is_first_send(13).unwrap().is_udp);
        assert!(mgr.is_first_send(999).is_none());
    }

    #[test]
    fn consume_first_send_if_preserves_flag_when_predicate_false() {
        let mgr = SocketManager::new();
        mgr.add(42, SOCK_STREAM, IPPROTO_TCP);
        assert!(mgr.consume_first_send_if(42, |e| e.is_udp).is_none());
        assert!(mgr.consume_first_send_if(42, |e| e.is_tcp).is_some());
        assert!(mgr.consume_first_send_if(42, |e| e.is_tcp).is_none());
    }

    #[test]
    fn toggles_fake_http_proxy_flag() {
        let mgr = SocketManager::new();
        mgr.add(20, SOCK_STREAM, IPPROTO_TCP);
        assert!(!mgr.reset_fake_http_proxy_flag(20));

        mgr.set_fake_http_proxy_flag(20);
        assert!(mgr.reset_fake_http_proxy_flag(20));
        assert!(!mgr.reset_fake_http_proxy_flag(20));
    }

    #[test]
    fn collects_stale_entries_after_30_seconds() {
        let mgr = SocketManager::new();
        let now = Instant::now();
        let stale = now - Duration::from_secs(31);
        let fresh = now - Duration::from_secs(5);

        mgr.add_at(1, SOCK_STREAM, IPPROTO_TCP, stale);
        mgr.add_at(2, SOCK_DGRAM, IPPROTO_UDP, fresh);
        // Adding a new socket at `now` triggers GC of socket 1
        mgr.add_at(3, SOCK_STREAM, IPPROTO_TCP, now);

        assert!(mgr.is_first_send(1).is_none());
        assert!(mgr.is_first_send(2).is_some());
        assert!(mgr.is_first_send(3).is_some());
    }

    #[test]
    fn re_adding_same_socket_resets_state() {
        let mgr = SocketManager::new();
        mgr.add(50, SOCK_STREAM, IPPROTO_TCP);
        mgr.set_fake_http_proxy_flag(50);
        assert!(mgr.is_first_send(50).is_some());
        assert!(mgr.is_first_send(50).is_none());

        mgr.add(50, SOCK_DGRAM, IPPROTO_UDP);
        let entry = mgr.is_first_send(50).unwrap();
        assert!(entry.is_udp);
        assert!(!entry.is_tcp);
        assert!(!mgr.reset_fake_http_proxy_flag(50));
    }
}
