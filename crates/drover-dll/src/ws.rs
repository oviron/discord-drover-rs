//! Winsock function types and small helpers shared by the TCP and UDP proxying.

use core::ffi::c_void;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Instant;

use windows_sys::Win32::Networking::WinSock::{
    AF_INET, FD_SET, IN_ADDR, IN_ADDR_0, SOCKADDR, SOCKADDR_IN, SOCKET, SOCKET_ERROR, TIMEVAL,
    WSABUF, WSAECONNABORTED, WSAECONNRESET, WSAETIMEDOUT, WSAEWOULDBLOCK, WSAGetLastError, WSAMSG,
    WSAPROTOCOL_INFOW, WSASetLastError, select,
};

pub type Completion = Option<unsafe extern "system" fn(u32, u32, *mut c_void, u32)>;
pub type FnSocket = unsafe extern "system" fn(i32, i32, i32) -> SOCKET;
pub type FnWSASocketW =
    unsafe extern "system" fn(i32, i32, i32, *const WSAPROTOCOL_INFOW, u32, u32) -> SOCKET;
pub type FnCloseSocket = unsafe extern "system" fn(SOCKET) -> i32;
pub type FnSend = unsafe extern "system" fn(SOCKET, *const u8, i32, i32) -> i32;
pub type FnRecv = unsafe extern "system" fn(SOCKET, *mut u8, i32, i32) -> i32;
pub type FnSendTo =
    unsafe extern "system" fn(SOCKET, *const u8, i32, i32, *const SOCKADDR, i32) -> i32;
pub type FnRecvFrom =
    unsafe extern "system" fn(SOCKET, *mut u8, i32, i32, *mut SOCKADDR, *mut i32) -> i32;
pub type FnWSASend = unsafe extern "system" fn(
    SOCKET,
    *const WSABUF,
    u32,
    *mut u32,
    u32,
    *mut c_void,
    Completion,
) -> i32;
pub type FnWSARecv = unsafe extern "system" fn(
    SOCKET,
    *const WSABUF,
    u32,
    *mut u32,
    *mut u32,
    *mut c_void,
    Completion,
) -> i32;
pub type FnWSASendTo = unsafe extern "system" fn(
    SOCKET,
    *const WSABUF,
    u32,
    *mut u32,
    u32,
    *const SOCKADDR,
    i32,
    *mut c_void,
    Completion,
) -> i32;
pub type FnWSARecvFrom = unsafe extern "system" fn(
    SOCKET,
    *const WSABUF,
    u32,
    *mut u32,
    *mut u32,
    *mut SOCKADDR,
    *mut i32,
    *mut c_void,
    Completion,
) -> i32;
pub type FnWSASendMsg = unsafe extern "system" fn(
    SOCKET,
    *const WSAMSG,
    u32,
    *mut u32,
    *mut c_void,
    Completion,
) -> i32;
pub type FnWSARecvMsg =
    unsafe extern "system" fn(SOCKET, *mut WSAMSG, *mut u32, *mut c_void, Completion) -> i32;
pub type FnWSAIoctl = unsafe extern "system" fn(
    SOCKET,
    u32,
    *const c_void,
    u32,
    *mut c_void,
    u32,
    *mut u32,
    *mut c_void,
    Completion,
) -> i32;
pub type FnWSADuplicateSocketW =
    unsafe extern "system" fn(SOCKET, u32, *mut WSAPROTOCOL_INFOW) -> i32;

pub fn last_error() -> i32 {
    unsafe { WSAGetLastError() }
}

pub fn set_last_error(error: i32) {
    unsafe { WSASetLastError(error) }
}

pub fn to_sockaddr(addr: SocketAddrV4) -> SOCKADDR_IN {
    SOCKADDR_IN {
        sin_family: AF_INET,
        sin_port: addr.port().to_be(),
        sin_addr: IN_ADDR {
            S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(addr.ip().octets()) },
        },
        sin_zero: [0; 8],
    }
}

pub fn from_sockaddr(addr: &SOCKADDR_IN) -> SocketAddrV4 {
    let octets = unsafe { addr.sin_addr.S_un.S_addr }.to_ne_bytes();
    SocketAddrV4::new(Ipv4Addr::from(octets), u16::from_be(addr.sin_port))
}

/// # Safety
/// `buffers` must be null or point to `count` valid `WSABUF`s.
pub unsafe fn wsabufs<'a>(buffers: *const WSABUF, count: u32) -> &'a [WSABUF] {
    if buffers.is_null() || count == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(buffers, count as usize) }
    }
}

pub fn total_len(buffers: &[WSABUF]) -> u32 {
    buffers
        .iter()
        .filter(|b| !b.buf.is_null())
        .fold(0u32, |sum, b| sum.saturating_add(b.len))
}

/// # Safety
/// Every buffer must be readable for its whole length.
pub unsafe fn gather(buffers: &[WSABUF]) -> Vec<u8> {
    let mut out = Vec::with_capacity(total_len(buffers) as usize);
    for b in buffers.iter().filter(|b| !b.buf.is_null()) {
        out.extend_from_slice(unsafe { core::slice::from_raw_parts(b.buf, b.len as usize) });
    }
    out
}

pub enum Wait {
    Read,
    Connect,
}

/// Waits for the socket until `deadline`; on failure the last error is set.
pub fn wait_ready(sock: SOCKET, wait: Wait, deadline: Instant) -> bool {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        set_last_error(WSAETIMEDOUT);
        return false;
    }
    let mut set = FD_SET { fd_count: 1, fd_array: [0; 64] };
    set.fd_array[0] = sock;
    let mut failed = set;
    let timeout = TIMEVAL {
        tv_sec: left.as_secs() as i32,
        tv_usec: left.subsec_micros() as i32,
    };
    let null = core::ptr::null_mut();
    let ready = unsafe {
        match wait {
            Wait::Read => select(0, &mut set, null, null, &timeout),
            // A failed connection is reported in the exception set
            Wait::Connect => select(0, null, &mut set, &mut failed, &timeout),
        }
    };
    if ready == 0 {
        set_last_error(WSAETIMEDOUT);
    }
    ready > 0
}

/// Reads exactly `buf.len()` bytes from a blocking or non-blocking socket.
pub fn recv_exact(
    recv: FnRecv,
    sock: SOCKET,
    buf: &mut [u8],
    flags: i32,
    deadline: Instant,
) -> bool {
    let mut got = 0;
    while got < buf.len() {
        if !wait_ready(sock, Wait::Read, deadline) {
            return false;
        }
        let rest = &mut buf[got..];
        let n = unsafe { recv(sock, rest.as_mut_ptr(), rest.len() as i32, flags) };
        if n > 0 {
            got += n as usize;
        } else if n == 0 {
            set_last_error(WSAECONNRESET);
            return false;
        } else if last_error() != WSAEWOULDBLOCK {
            return false;
        }
    }
    true
}

/// Sends a short message in one piece. The caller cannot repeat it, so "would block" and partial
/// sends are reported as a broken connection.
pub fn send_whole(send: FnSend, sock: SOCKET, data: &[u8], flags: i32) -> bool {
    let n = unsafe { send(sock, data.as_ptr(), data.len() as i32, flags) };
    if n == data.len() as i32 {
        return true;
    }
    if n != SOCKET_ERROR || last_error() == WSAEWOULDBLOCK {
        set_last_error(WSAECONNABORTED);
    }
    false
}
