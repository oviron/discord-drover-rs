//! Makes HTTP `CONNECT` requests work with SOCKS5 proxies and with HTTP proxies that want a login.
//! Discord's native code only knows HTTP proxies without one.

use std::time::{Duration, Instant};

use drover_common::protocol::{
    HTTP_BAD_GATEWAY, HTTP_ESTABLISHED, add_proxy_auth_header, build_socks5_connect,
    parse_http_connect, socks5_reply_len,
};
use drover_common::proxy::{ProxyConfig, ProxyProtocol};
use drover_common::socks5::GREETING_NO_AUTH;
use windows_sys::Win32::Networking::WinSock::{
    MSG_PEEK, SOCKET, SOCKET_ERROR, WSAECONNREFUSED, WSAECONNRESET,
};

use crate::socket_manager::SocketManager;
use crate::ws::{FnRecv, FnSend, last_error, recv_exact, send_whole, set_last_error};

const SYNC_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq, Eq)]
pub enum FirstSend {
    PassThrough,
    /// The whole request was taken care of.
    Handled,
    /// Failed with the last error set.
    Failed,
}

pub fn needs_first_send(cfg: &ProxyConfig) -> bool {
    cfg.protocol == ProxyProtocol::Socks5 || cfg.auth.is_some()
}

pub fn handle_first_send(
    cfg: &ProxyConfig,
    sockets: &SocketManager,
    sock: SOCKET,
    send: FnSend,
    recv: FnRecv,
    request: &[u8],
    flags: i32,
) -> FirstSend {
    if cfg.protocol == ProxyProtocol::Socks5 {
        return connect_through_socks5(sockets, sock, send, recv, request, flags);
    }
    let Some(with_auth) = cfg
        .auth
        .as_ref()
        .and_then(|(login, password)| add_proxy_auth_header(request, login, password))
    else {
        return FirstSend::PassThrough;
    };
    if send_whole(send, sock, &with_auth, flags) {
        FirstSend::Handled
    } else {
        FirstSend::Failed
    }
}

fn connect_through_socks5(
    sockets: &SocketManager,
    sock: SOCKET,
    send: FnSend,
    recv: FnRecv,
    request: &[u8],
    flags: i32,
) -> FirstSend {
    let Some(packet) =
        parse_http_connect(request).and_then(|(host, port)| build_socks5_connect(&host, port))
    else {
        return FirstSend::PassThrough;
    };
    let mut reply = [0u8; 2];
    if !send_whole(send, sock, &GREETING_NO_AUTH, flags)
        || !recv_exact(recv, sock, &mut reply, 0, Instant::now() + SYNC_TIMEOUT)
    {
        return FirstSend::Failed;
    }
    if reply != [5, 0] {
        set_last_error(WSAECONNREFUSED);
        return FirstSend::Failed;
    }
    if !send_whole(send, sock, &packet, flags) {
        return FirstSend::Failed;
    }
    sockets.expect_proxy_reply(sock);
    FirstSend::Handled
}

/// Reads the SOCKS5 reply except its last byte, which is only peeked at, and returns the HTTP reply
/// that stands for it.
fn read_socks5_reply(sock: SOCKET, recv: FnRecv) -> Option<&'static [u8]> {
    let deadline = Instant::now() + SYNC_TIMEOUT;
    let mut head = [0u8; 5];
    if !recv_exact(recv, sock, &mut head, 0, deadline) {
        return None;
    }
    let Some(len) = socks5_reply_len(&head) else {
        set_last_error(WSAECONNRESET);
        return None;
    };
    let mut rest = [0u8; 262];
    let mut last = [0u8; 1];
    if !recv_exact(recv, sock, &mut rest[..len - 1 - head.len()], 0, deadline)
        || !recv_exact(recv, sock, &mut last, MSG_PEEK, deadline)
    {
        return None;
    }
    let accepted = head[1] == 0 && head[2] == 0;
    Some(if accepted { HTTP_ESTABLISHED } else { HTTP_BAD_GATEWAY })
}

/// Serves the application's read with the HTTP reply when a SOCKS5 one is due. The last byte of the
/// SOCKS5 reply stays queued until the application has taken the whole HTTP reply, so the socket
/// remains readable for `select` and `WSAEventSelect`.
///
/// # Safety
/// `buf` must be null or writable for `len` bytes.
pub unsafe fn recv_proxy_reply(
    sockets: &SocketManager,
    sock: SOCKET,
    recv: FnRecv,
    buf: *mut u8,
    len: usize,
    flags: i32,
) -> Option<i32> {
    if buf.is_null() || len == 0 {
        return None;
    }
    let mut pending = sockets.proxy_reply(sock)?;

    // Also keeps the blocking, would-block and end-of-stream behaviour of the socket
    let mut first = 0u8;
    let n = unsafe { recv(sock, &mut first, 1, MSG_PEEK) };
    if n <= 0 {
        return Some(n);
    }
    if pending.is_empty() {
        if first != 5 {
            sockets.set_proxy_reply(sock, &[]);
            return None;
        }
        let Some(reply) = read_socks5_reply(sock, recv) else {
            return Some(fail(sockets, sock));
        };
        pending = reply.to_vec();
    }

    let n = pending.len().min(len);
    unsafe { core::ptr::copy_nonoverlapping(pending.as_ptr(), buf, n) };
    if flags & MSG_PEEK == 0 {
        pending.drain(..n);
        if pending.is_empty() {
            let got = unsafe { recv(sock, &mut first, 1, 0) };
            if got != 1 {
                if got == 0 {
                    set_last_error(WSAECONNRESET);
                }
                return Some(fail(sockets, sock));
            }
        }
    }
    sockets.set_proxy_reply(sock, &pending);
    Some(n as i32)
}

fn fail(sockets: &SocketManager, sock: SOCKET) -> i32 {
    let error = last_error();
    sockets.set_proxy_reply(sock, &[]);
    set_last_error(error);
    SOCKET_ERROR
}
