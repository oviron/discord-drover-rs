//! Relays outgoing IPv4 UDP through a SOCKS5 proxy (UDP ASSOCIATE), one control connection and
//! relay endpoint per application socket. The design follows hdrover/discord-drover v0.11.
//!
//! What the clients do:
//! - Phoenix sends voice with `sendto`, and video and screen sharing with a synchronous
//!   `WSASendMsg` that `UDP_SEND_MSG_SIZE` cuts into many datagrams; each needs its own SOCKS5
//!   header. It duplicates every media socket within the process, sends on one handle, reads on
//!   another and changes handles during a call, so the state belongs to the underlying socket.
//!   Its region test sends 25 datagrams at once and never repeats them.
//! - Electron sends voice with an overlapped `WSASendTo`.
//! - Both read synchronously, with `recvfrom` or `WSARecvFrom`.
//!
//! Local destinations and `connect()`-ed sockets (Chromium's DNS) are left alone. Everything else is
//! relayed or refused with `WSAENETUNREACH`, never sent directly.
//!
//! The first send on a socket makes the association inline so that the first packets are not lost.
//! After that a single worker thread watches the control connections and renews them.

use core::ffi::c_void;
use std::cell::Cell;
use std::collections::HashMap;
use std::net::{Ipv6Addr, SocketAddr, SocketAddrV4, ToSocketAddrs};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use drover_common::socks5::{
    GREETING_NO_AUTH, UDP_ASSOCIATE_REQUEST, UDP_HEADER_SIZE_IPV4, UDP_HEADER_SIZE_IPV6,
    associate_reply_tail_len, build_udp_header, is_local_or_special_v4, is_local_or_special_v6,
    parse_udp_header, relay_endpoint, send_segment_size, slice_buffers,
};
use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, FIONBIO, INVALID_SOCKET, IPPROTO_TCP, IPPROTO_UDP, MSG_CTRUNC, MSG_PEEK,
    MSG_TRUNC, SO_ERROR, SO_TYPE, SOCK_DGRAM, SOCK_STREAM, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6,
    SOCKET, SOCKET_ERROR, SOL_SOCKET, UDP_RECV_MAX_COALESCED_SIZE, UDP_SEND_MSG_SIZE, WSABUF,
    WSAECONNRESET, WSAEMSGSIZE, WSAENETUNREACH, WSAEOPNOTSUPP, WSAEWOULDBLOCK, WSAMSG,
    WSAPROTOCOL_INFOW, connect, getpeername, getsockopt, ioctlsocket, setsockopt,
};
use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;

use crate::ws::{
    Completion, FnCloseSocket, FnRecv, FnSend, FnSocket, FnWSARecvFrom, FnWSARecvMsg, FnWSASendTo,
    Wait, from_sockaddr, last_error, recv_exact, send_whole, set_last_error, to_sockaddr,
    total_len, wait_ready, wsabufs,
};

const ASSOCIATE_TIMEOUT: Duration = Duration::from_secs(4);
/// Pause between associations of one socket, and of any sockets after one has failed.
const RETRY_INTERVAL: Duration = Duration::from_secs(3);
const VISIT_INTERVAL: Duration = Duration::from_millis(500);
const MAX_PENDING_DUPLICATES: usize = 64;

/// The unhooked functions.
#[derive(Clone, Copy)]
pub struct RealFns {
    pub socket: FnSocket,
    pub closesocket: FnCloseSocket,
    pub send: FnSend,
    pub recv: FnRecv,
    pub wsa_send_to: FnWSASendTo,
    pub wsa_recv_from: FnWSARecvFrom,
}

struct Config {
    real: RealFns,
    host: String,
    port: u16,
}

/// State of one underlying socket, whichever handles refer to it.
#[derive(Clone, Copy)]
struct Entry {
    /// Its first handle, for messages only.
    sock: SOCKET,
    requested: bool,
    /// The first association attempt is over and the worker has taken over.
    tried: bool,
    ctrl: Option<SOCKET>,
    relay: Option<SocketAddrV4>,
    /// Packets from it may still be queued after a reconnect.
    previous_relay: Option<SocketAddrV4>,
    associated: Option<Instant>,
}

/// A socket duplicated for this process and not opened yet.
struct PendingDuplicate {
    id: u64,
    catalog_id: u32,
    reserved: u32,
}

#[derive(Default)]
struct State {
    /// Ids are never reused, so a late association cannot end up on a recycled handle.
    entries: HashMap<u64, Entry>,
    handles: HashMap<SOCKET, u64>,
    pending: Vec<PendingDuplicate>,
    last_id: u64,
    last_failure: Option<Instant>,
    worker_started: bool,
}

pub struct UdpProxy {
    config: OnceLock<Config>,
    state: Mutex<State>,
    /// Headers of overlapped sends. The kernel may read one after the call has returned, so they
    /// are never freed; there is one per destination.
    headers: Mutex<HashMap<SocketAddrV4, &'static [u8; UDP_HEADER_SIZE_IPV4]>>,
    wake: Mutex<bool>,
    wake_signal: Condvar,
}

thread_local! {
    /// Set while this thread resolves the proxy's name, whose DNS packets must not be relayed.
    static RESOLVING: Cell<bool> = const { Cell::new(false) };
}

enum Route {
    /// Not ours: the real function has to be called.
    Direct,
    Refused,
    Relay { dst: SocketAddrV4, relay: SocketAddrV4 },
}

pub fn trace(message: &str) {
    let text: Vec<u16> = format!("[drover] UDP proxy: {message}\0").encode_utf16().collect();
    unsafe { OutputDebugStringW(text.as_ptr()) };
}

fn is_udp_socket(sock: SOCKET) -> bool {
    let mut kind = 0i32;
    let mut len = size_of::<i32>() as i32;
    let ok = unsafe {
        getsockopt(sock, SOL_SOCKET, SO_TYPE, (&raw mut kind).cast(), &mut len)
    };
    ok == 0 && kind == SOCK_DGRAM
}

fn is_connected(sock: SOCKET) -> bool {
    let mut peer = [0u64; 16];
    let mut len = size_of_val(&peer) as i32;
    unsafe { getpeername(sock, peer.as_mut_ptr().cast(), &mut len) == 0 }
}

enum Destination {
    V4(SocketAddrV4),
    V6(Ipv6Addr),
    Other,
}

unsafe fn read_destination(to: *const SOCKADDR, len: i32) -> Destination {
    if to.is_null() || len < size_of::<u16>() as i32 {
        return Destination::Other;
    }
    let len = len as usize;
    match unsafe { to.cast::<u16>().read_unaligned() } {
        AF_INET if len >= size_of::<SOCKADDR_IN>() => {
            let addr = unsafe { to.cast::<SOCKADDR_IN>().read_unaligned() };
            Destination::V4(from_sockaddr(&addr))
        }
        AF_INET6 if len >= size_of::<SOCKADDR_IN6>() => {
            let addr = unsafe { to.cast::<SOCKADDR_IN6>().read_unaligned() };
            Destination::V6(Ipv6Addr::from(unsafe { addr.sin6_addr.u.Byte }))
        }
        _ => Destination::Other,
    }
}

impl State {
    fn entry_of(&mut self, sock: SOCKET) -> (u64, &mut Entry) {
        let id = match self.handles.get(&sock) {
            Some(&id) => id,
            None => {
                self.last_id += 1;
                self.handles.insert(sock, self.last_id);
                self.last_id
            }
        };
        let entry = self.entries.entry(id).or_insert(Entry {
            sock,
            requested: false,
            tried: false,
            ctrl: None,
            relay: None,
            previous_relay: None,
            associated: None,
        });
        (id, entry)
    }

    fn drop_if_unused(&mut self, id: u64, real: &RealFns) {
        if self.handles.values().any(|&h| h == id) || self.pending.iter().any(|p| p.id == id) {
            return;
        }
        if let Some(ctrl) = self.entries.remove(&id).and_then(|e| e.ctrl) {
            unsafe { (real.closesocket)(ctrl) };
        }
    }

    fn forget(&mut self, sock: SOCKET, real: &RealFns) {
        if let Some(id) = self.handles.remove(&sock) {
            self.drop_if_unused(id, real);
        }
    }

    fn take_pending(&mut self, info: &WSAPROTOCOL_INFOW) -> Option<u64> {
        let i = self.pending.iter().position(|p| {
            p.catalog_id == info.dwCatalogEntryId && p.reserved == info.dwProviderReserved
        })?;
        Some(self.pending.remove(i).id)
    }
}

impl UdpProxy {
    /// Refuses all routable UDP until `start` is called. Lives as long as the process, like the
    /// hooks that use it.
    pub fn new() -> &'static Self {
        Box::leak(Box::new(Self {
            config: OnceLock::new(),
            state: Mutex::default(),
            headers: Mutex::default(),
            wake: Mutex::new(false),
            wake_signal: Condvar::new(),
        }))
    }

    pub fn start(&self, real: RealFns, host: &str, port: u16) {
        let _ = self.config.set(Config { real, host: host.to_string(), port });
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn on_socket_created(&self, sock: SOCKET, info: Option<&WSAPROTOCOL_INFOW>) {
        let Some(config) = self.config.get() else {
            return;
        };
        if sock == INVALID_SOCKET {
            return;
        }
        let mut state = self.lock();
        state.forget(sock, &config.real); // the handle may have been closed past the hook
        if let Some(id) = info.and_then(|info| state.take_pending(info)) {
            state.handles.insert(sock, id);
        }
    }

    pub fn on_socket_duplicated(&self, sock: SOCKET, process: u32, info: &WSAPROTOCOL_INFOW) {
        let Some(config) = self.config.get() else {
            return;
        };
        // Without a token the structure cannot be told from a plain catalogue entry
        if process != unsafe { GetCurrentProcessId() }
            || info.dwProviderReserved == 0
            || !is_udp_socket(sock)
        {
            return;
        }
        let mut state = self.lock();
        let (id, _) = state.entry_of(sock);
        let replaced = state.take_pending(info);
        let evicted = (state.pending.len() >= MAX_PENDING_DUPLICATES)
            .then(|| state.pending.remove(0).id);
        state.pending.push(PendingDuplicate {
            id,
            catalog_id: info.dwCatalogEntryId,
            reserved: info.dwProviderReserved,
        });
        for unused in [replaced, evicted].into_iter().flatten() {
            state.drop_if_unused(unused, &config.real);
        }
    }

    pub fn on_socket_closed(&self, sock: SOCKET) {
        if let Some(config) = self.config.get() {
            self.lock().forget(sock, &config.real);
        }
    }

    /// The relay to send through, if there is one now. Only the first send on a socket waits for
    /// the association.
    fn request_relay(&'static self, config: &'static Config, sock: SOCKET) -> Option<SocketAddrV4> {
        let id = {
            let mut state = self.lock();
            let (id, entry) = state.entry_of(sock);
            if entry.requested {
                return entry.ctrl.and(entry.relay);
            }
            entry.requested = true;
            // Windows must not cut or merge datagrams that carry a SOCKS5 header
            let off = 0u32;
            for option in [UDP_SEND_MSG_SIZE, UDP_RECV_MAX_COALESCED_SIZE] {
                unsafe {
                    setsockopt(
                        sock,
                        IPPROTO_UDP,
                        option,
                        (&raw const off).cast(),
                        size_of::<u32>() as i32,
                    );
                }
            }
            if !state.worker_started {
                state.worker_started = std::thread::Builder::new()
                    .name("drover-udp".into())
                    .spawn(move || self.work(config))
                    .is_ok();
            }
            id
        };
        self.visit(config, id);
        let relay = {
            let mut state = self.lock();
            state.entries.get_mut(&id).and_then(|entry| {
                entry.tried = true;
                entry.ctrl.and(entry.relay)
            })
        };
        self.wake_worker();
        relay
    }

    fn wake_worker(&self) {
        *self.wake.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.wake_signal.notify_one();
    }

    fn work(&self, config: &Config) {
        loop {
            let ids: Vec<u64> = {
                let state = self.lock();
                state.entries.iter().filter(|(_, e)| e.tried).map(|(&id, _)| id).collect()
            };
            for &id in &ids {
                self.visit(config, id);
            }
            let mut woken = self.wake.lock().unwrap_or_else(|e| e.into_inner());
            if ids.is_empty() {
                while !*woken {
                    woken = self.wake_signal.wait(woken).unwrap_or_else(|e| e.into_inner());
                }
            } else if !*woken {
                woken = self
                    .wake_signal
                    .wait_timeout(woken, VISIT_INTERVAL)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            *woken = false;
        }
    }

    /// Checks the control connection of a socket and makes a new association if it is gone. One
    /// thread at a time visits a socket: its first sender, then the worker.
    fn visit(&self, config: &Config, id: u64) {
        let real = &config.real;
        let sock = {
            let mut state = self.lock();
            let last_failure = state.last_failure;
            let Some(entry) = state.entries.get_mut(&id) else {
                return;
            };
            if let Some(ctrl) = entry.ctrl {
                let mut byte = 0u8;
                let n = unsafe { (real.recv)(ctrl, &mut byte, 1, 0) };
                if n > 0 || (n < 0 && last_error() == WSAEWOULDBLOCK) {
                    return;
                }
                unsafe { (real.closesocket)(ctrl) };
                entry.ctrl = None;
            }
            let recent = |at: Option<Instant>| at.is_some_and(|at| at.elapsed() < RETRY_INTERVAL);
            if recent(last_failure) || recent(entry.associated) {
                return;
            }
            entry.sock
        };

        let started = Instant::now();
        let result = associate(config);
        let elapsed = started.elapsed().as_millis();
        let mut state = self.lock();
        match result {
            Ok((ctrl, relay)) => match state.entries.get_mut(&id) {
                Some(entry) => {
                    entry.ctrl = Some(ctrl);
                    entry.previous_relay = entry.relay;
                    entry.relay = Some(relay);
                    entry.associated = Some(Instant::now());
                    drop(state);
                    trace(&format!(
                        "Socket {sock} was associated in {elapsed} ms, the relay is {relay}."
                    ));
                }
                None => {
                    unsafe { (real.closesocket)(ctrl) };
                }
            },
            Err(error) => {
                state.last_failure = Some(Instant::now());
                drop(state);
                trace(&format!(
                    "Association of socket {sock} failed after {elapsed} ms: {error}."
                ));
            }
        }
    }

    /// A proxy may close the relay's port but not the control connection; then only an ICMP "port
    /// unreachable" tells.
    fn drop_relay(&self, config: &Config, id: u64) {
        let mut state = self.lock();
        let Some(entry) = state.entries.get_mut(&id) else {
            return;
        };
        if entry.associated.is_none_or(|at| at.elapsed() < RETRY_INTERVAL) {
            return; // may be about the previous relay
        }
        if let Some(ctrl) = entry.ctrl.take() {
            unsafe { (config.real.closesocket)(ctrl) };
            drop(state);
            self.wake_worker();
        }
    }

    fn requested_id(&self, sock: SOCKET) -> Option<u64> {
        let state = self.lock();
        let id = *state.handles.get(&sock)?;
        state.entries.get(&id)?.requested.then_some(id)
    }

    fn is_relay_of(&self, id: u64, addr: SocketAddrV4) -> bool {
        self.lock()
            .entries
            .get(&id)
            .is_some_and(|e| e.relay == Some(addr) || e.previous_relay == Some(addr))
    }

    fn kept_header(&self, dst: SocketAddrV4) -> &'static [u8; UDP_HEADER_SIZE_IPV4] {
        self.headers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(dst)
            .or_insert_with(|| Box::leak(Box::new(build_udp_header(dst))))
    }

    unsafe fn route(&'static self, sock: SOCKET, to: *const SOCKADDR, to_len: i32) -> Route {
        if RESOLVING.get() {
            return Route::Direct;
        }
        let dst = match unsafe { read_destination(to, to_len) } {
            Destination::V4(dst) if !is_local_or_special_v4(*dst.ip()) => Some(dst),
            Destination::V6(ip) if !is_local_or_special_v6(ip) => None,
            _ => return Route::Direct,
        };
        if !is_udp_socket(sock) || is_connected(sock) {
            return Route::Direct;
        }
        if let (Some(dst), Some(config)) = (dst, self.config.get())
            && let Some(relay) = self.request_relay(config, sock)
        {
            return Route::Relay { dst, relay };
        }
        Route::Refused
    }

    /// Handles a send of any kind. `None` means the real function has to be called; otherwise the
    /// result, with the last error set.
    ///
    /// Control messages are dropped: they describe the way to the destination, not to the relay.
    /// `UDP_SEND_MSG_SIZE` is carried out here.
    ///
    /// # Safety
    /// The pointers must satisfy the contract of `WSASendMsg`.
    pub unsafe fn send_msg(
        &'static self,
        sock: SOCKET,
        msg: &WSAMSG,
        flags: u32,
        sent: *mut u32,
        overlapped: *mut c_void,
        completion: Completion,
    ) -> Option<i32> {
        let buffers = unsafe { wsabufs(msg.lpBuffers, msg.dwBufferCount) };
        if buffers.is_empty() {
            return None;
        }
        let (dst, relay) = match unsafe { self.route(sock, msg.name, msg.namelen) } {
            Route::Direct => return None,
            Route::Refused => {
                set_last_error(WSAENETUNREACH);
                return Some(SOCKET_ERROR);
            }
            Route::Relay { dst, relay } => (dst, relay),
        };
        let config = self.config.get()?;
        let lens: Vec<u32> = buffers.iter().map(|b| if b.buf.is_null() { 0 } else { b.len }).collect();
        let total = total_len(buffers);
        let control = if msg.Control.buf.is_null() {
            &[]
        } else {
            unsafe {
                core::slice::from_raw_parts(msg.Control.buf.cast_const(), msg.Control.len as usize)
            }
        };
        let segment = send_segment_size(control).unwrap_or(total).min(total);
        if segment < total && !overlapped.is_null() {
            set_last_error(WSAEOPNOTSUPP); // several datagrams cannot share one OVERLAPPED
            return Some(SOCKET_ERROR);
        }

        let own_header = build_udp_header(dst);
        let header = if overlapped.is_null() { &own_header } else { self.kept_header(dst) };
        let to = to_sockaddr(relay);
        let mut offset = 0;
        loop {
            let len = segment.min(total - offset);
            let mut wrapped = vec![WSABUF { len: header.len() as u32, buf: header.as_ptr().cast_mut() }];
            wrapped.extend(slice_buffers(&lens, offset, len).into_iter().map(|(i, start, len)| {
                WSABUF { len, buf: unsafe { buffers[i].buf.add(start as usize) } }
            }));
            let mut sent_now = 0u32;
            let result = unsafe {
                (config.real.wsa_send_to)(
                    sock,
                    wrapped.as_ptr(),
                    wrapped.len() as u32,
                    if overlapped.is_null() { &mut sent_now } else { core::ptr::null_mut() },
                    flags,
                    (&raw const to).cast(),
                    size_of::<SOCKADDR_IN>() as i32,
                    overlapped,
                    completion,
                )
            };
            if result != 0 {
                if offset == 0 {
                    return Some(result);
                }
                // A failure would make the application repeat what has already been sent
                trace(&format!(
                    "Socket {sock} lost {} of {total} bytes of one send, error {}.",
                    total - offset,
                    last_error()
                ));
                break;
            }
            offset += len;
            if offset >= total {
                break;
            }
        }
        if !sent.is_null() {
            unsafe { *sent = total };
        }
        Some(0)
    }

    /// Handles a synchronous read of any kind on a socket that uses the proxy. Datagrams from its
    /// relay are unwrapped, others are delivered as they are. `recv_msg` is the provider's
    /// `WSARecvMsg` when the application called that.
    ///
    /// An unreadable frame from the relay is skipped, or reported as `WSAEMSGSIZE` to a peek, which
    /// cannot skip it.
    ///
    /// # Safety
    /// The pointers must satisfy the contract of `WSARecvMsg`.
    pub unsafe fn recv_msg(
        &self,
        sock: SOCKET,
        msg: &mut WSAMSG,
        received: *mut u32,
        recv_msg: Option<FnWSARecvMsg>,
    ) -> Option<i32> {
        let config = self.config.get()?;
        let buffers = unsafe { wsabufs(msg.lpBuffers, msg.dwBufferCount) };
        if buffers.is_empty() {
            return None;
        }
        let id = self.requested_id(sock)?;
        let capacity = total_len(buffers) as usize;
        let mut frame = vec![0u8; capacity.min(65535) + UDP_HEADER_SIZE_IPV6];
        let mut wrapped = WSABUF { len: frame.len() as u32, buf: frame.as_mut_ptr() };

        let (mut native, from, from_relay, src, header_len, mut n, mut error) = loop {
            let mut from: SOCKADDR_IN = unsafe { core::mem::zeroed() };
            let mut native = *msg;
            native.name = (&raw mut from).cast();
            native.namelen = size_of::<SOCKADDR_IN>() as i32;
            native.lpBuffers = &mut wrapped;
            native.dwBufferCount = 1;
            let mut n = 0u32;
            let result = unsafe {
                match recv_msg {
                    Some(f) => f(sock, &mut native, &mut n, core::ptr::null_mut(), None),
                    None => (config.real.wsa_recv_from)(
                        sock,
                        &wrapped,
                        1,
                        &mut n,
                        &mut native.dwFlags,
                        native.name,
                        &mut native.namelen,
                        core::ptr::null_mut(),
                        None,
                    ),
                }
            };
            let mut error = 0;
            if result != 0 {
                error = last_error();
                if error == WSAECONNRESET
                    && (from.sin_port == 0 || self.is_relay_of(id, from_sockaddr(&from)))
                {
                    self.drop_relay(config, id);
                }
                if error != WSAEMSGSIZE {
                    set_last_error(error);
                    return Some(SOCKET_ERROR);
                }
                // With WSARecvMsg it may be only the control buffer that was too small
                if recv_msg.is_none() || native.dwFlags & MSG_TRUNC != 0 {
                    n = wrapped.len;
                }
            }
            let sender = from_sockaddr(&from);
            if !self.is_relay_of(id, sender) {
                break (native, from, false, sender, 0, n as usize, error);
            }
            if let Some((src, header_len)) = parse_udp_header(&frame[..n as usize]) {
                break (native, from, true, src, header_len, n as usize, error);
            }
            if msg.dwFlags & MSG_PEEK as u32 != 0 {
                msg.Control.len = 0;
                if !received.is_null() {
                    unsafe { *received = 0 };
                }
                set_last_error(WSAEMSGSIZE);
                return Some(SOCKET_ERROR);
            }
        };

        if from_relay && recv_msg.is_some() && native.dwFlags & MSG_TRUNC == 0 {
            error = 0; // the control messages of the way from the relay are dropped anyway
        }
        n -= header_len;
        if n > capacity {
            n = capacity;
            error = WSAEMSGSIZE;
            if recv_msg.is_some() {
                native.dwFlags |= MSG_TRUNC;
            }
        }
        let mut rest = &frame[header_len..header_len + n];
        for b in buffers.iter().filter(|b| !b.buf.is_null()) {
            let (part, tail) = rest.split_at(rest.len().min(b.len as usize));
            unsafe { core::ptr::copy_nonoverlapping(part.as_ptr(), b.buf, part.len()) };
            rest = tail;
        }
        if !received.is_null() {
            unsafe { *received = n as u32 };
        }
        if !msg.name.is_null() && msg.namelen > 0 {
            let addr = if from_relay { to_sockaddr(src) } else { from };
            let len = (msg.namelen as usize).min(size_of::<SOCKADDR_IN>());
            unsafe {
                core::ptr::copy_nonoverlapping((&raw const addr).cast::<u8>(), msg.name.cast(), len);
            }
            msg.namelen = size_of::<SOCKADDR_IN>() as i32;
        }
        if recv_msg.is_some() {
            if from_relay {
                native.Control.len = 0;
                native.dwFlags &= !MSG_CTRUNC;
            }
            msg.Control.len = native.Control.len;
        }
        msg.dwFlags = native.dwFlags;
        set_last_error(error);
        Some(if error == 0 { 0 } else { SOCKET_ERROR })
    }
}

/// Makes one association: the control connection and the relay's address. The proxy's name is
/// resolved every time, so a changed address is picked up.
fn associate(config: &Config) -> Result<(SOCKET, SocketAddrV4), String> {
    RESOLVING.set(true);
    let resolved = (config.host.as_str(), config.port).to_socket_addrs();
    RESOLVING.set(false);
    // The name is left out: in a mistyped URL it may contain a password
    let proxy = resolved
        .ok()
        .and_then(|mut addrs| {
            addrs.find_map(|a| match a {
                SocketAddr::V4(v4) => Some(v4),
                SocketAddr::V6(_) => None,
            })
        })
        .ok_or("cannot resolve the proxy's host to an IPv4 address")?;

    let real = &config.real;
    let ctrl = unsafe { (real.socket)(i32::from(AF_INET), SOCK_STREAM, IPPROTO_TCP) };
    if ctrl == INVALID_SOCKET {
        return Err(format!("socket() failed, error {}", last_error()));
    }
    // A child process that inherited it would keep the relay open
    unsafe { SetHandleInformation(ctrl as HANDLE, HANDLE_FLAG_INHERIT, 0) };
    handshake(real, ctrl, proxy, Instant::now() + ASSOCIATE_TIMEOUT)
        .map(|relay| (ctrl, relay))
        .map_err(|error| {
            let code = last_error();
            unsafe { (real.closesocket)(ctrl) };
            format!("{error}, error {code}")
        })
}

fn connect_with_deadline(sock: SOCKET, addr: SocketAddrV4, deadline: Instant) -> bool {
    let to = to_sockaddr(addr);
    let len = size_of::<SOCKADDR_IN>() as i32;
    if unsafe { connect(sock, (&raw const to).cast(), len) } == 0 {
        return true;
    }
    if last_error() != WSAEWOULDBLOCK || !wait_ready(sock, Wait::Connect, deadline) {
        return false;
    }
    let mut error = 0i32;
    let mut len = size_of::<i32>() as i32;
    unsafe { getsockopt(sock, SOL_SOCKET, SO_ERROR, (&raw mut error).cast(), &mut len) };
    set_last_error(error);
    error == 0
}

fn handshake(
    real: &RealFns,
    ctrl: SOCKET,
    proxy: SocketAddrV4,
    deadline: Instant,
) -> Result<SocketAddrV4, String> {
    let ask = |request: &[u8], reply: &mut [u8]| {
        send_whole(real.send, ctrl, request, 0) && recv_exact(real.recv, ctrl, reply, 0, deadline)
    };
    // `visit` polls the connection under the lock, so it must not block
    let mut on = 1u32;
    if unsafe { ioctlsocket(ctrl, FIONBIO, &mut on) } != 0 {
        return Err("ioctlsocket(FIONBIO) failed".into());
    }
    if !connect_with_deadline(ctrl, proxy, deadline) {
        return Err("cannot connect to the proxy".into());
    }
    let mut method = [0u8; 2];
    if !ask(&GREETING_NO_AUTH, &mut method) {
        return Err("no answer to the greeting".into());
    }
    if method != [5, 0] {
        return Err(format!("the proxy does not accept a connection without a login ({method:?})"));
    }
    let mut head = [0u8; 4];
    if !ask(&UDP_ASSOCIATE_REQUEST, &mut head) {
        return Err("no answer to UDP ASSOCIATE".into());
    }
    if head[..3] != [5, 0, 0] {
        return Err(format!("UDP ASSOCIATE refused ({:?})", &head[..3]));
    }
    let tail_len = associate_reply_tail_len(head[3])
        .ok_or_else(|| format!("the proxy announced a relay address of type {}", head[3]))?;
    let mut tail = [0u8; 18];
    let tail = &mut tail[..tail_len];
    if !recv_exact(real.recv, ctrl, tail, 0, deadline) {
        return Err("the answer to UDP ASSOCIATE is cut off".into());
    }
    relay_endpoint(tail, *proxy.ip()).map_err(str::to_string)
}
