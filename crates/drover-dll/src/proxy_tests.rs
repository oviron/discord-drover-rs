//! Drives the proxying with the real Winsock functions against a SOCKS5 server in this process.

use core::ffi::c_void;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket};
use std::os::windows::io::{AsRawSocket, IntoRawSocket};
use std::time::{Duration, Instant};

use drover_common::proxy::ProxyConfig;
use windows_sys::Win32::Networking::WinSock::{
    INVALID_SOCKET, IPPROTO_UDP, MSG_PEEK, SOCKADDR, SOCKADDR_IN, SOCKET,
    SOCKET_ERROR, UDP_SEND_MSG_SIZE, WSABUF, WSAEMSGSIZE, WSAENETUNREACH, WSAMSG,
    WSAPROTOCOL_INFOW,
};

use crate::socket_manager::SocketManager;
use crate::tcp_proxy::{FirstSend, handle_first_send, recv_proxy_reply};
use crate::udp_proxy::{RealFns, UdpProxy};
use crate::ws::{Completion, from_sockaddr, last_error, to_sockaddr};
use socks5_server::{KILL_CONTROL, Options, Server};

#[path = "../../drover-testhost/src/socks5_server.rs"]
mod socks5_server;

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn socket(af: i32, kind: i32, protocol: i32) -> SOCKET;
    fn closesocket(sock: SOCKET) -> i32;
    fn send(sock: SOCKET, buf: *const u8, len: i32, flags: i32) -> i32;
    fn recv(sock: SOCKET, buf: *mut u8, len: i32, flags: i32) -> i32;
    fn WSASendTo(
        sock: SOCKET,
        buffers: *const WSABUF,
        count: u32,
        sent: *mut u32,
        flags: u32,
        to: *const SOCKADDR,
        to_len: i32,
        overlapped: *mut c_void,
        completion: Completion,
    ) -> i32;
    fn WSARecvFrom(
        sock: SOCKET,
        buffers: *const WSABUF,
        count: u32,
        received: *mut u32,
        flags: *mut u32,
        from: *mut SOCKADDR,
        from_len: *mut i32,
        overlapped: *mut c_void,
        completion: Completion,
    ) -> i32;
    fn WSADuplicateSocketW(sock: SOCKET, process: u32, info: *mut WSAPROTOCOL_INFOW) -> i32;
    fn WSASocketW(
        af: i32,
        kind: i32,
        protocol: i32,
        info: *const WSAPROTOCOL_INFOW,
        group: u32,
        flags: u32,
    ) -> SOCKET;
}

/// Reserved for documentation, so nothing sent there directly would ever come back.
const REMOTE: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 50001);

fn proxy_at(port: u16) -> &'static UdpProxy {
    let real = RealFns {
        socket,
        closesocket,
        send,
        recv,
        wsa_send_to: WSASendTo,
        wsa_recv_from: WSARecvFrom,
    };
    let udp = UdpProxy::new();
    udp.start(real, "127.0.0.1", port);
    udp
}

fn app_socket() -> (UdpSocket, SOCKET) {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let raw = sock.as_raw_socket() as SOCKET;
    (sock, raw)
}

fn buffers(parts: &mut [Vec<u8>]) -> Vec<WSABUF> {
    parts.iter_mut().map(|p| WSABUF { len: p.len() as u32, buf: p.as_mut_ptr() }).collect()
}

fn message(bufs: &mut [WSABUF], addr: &mut SOCKADDR_IN) -> WSAMSG {
    WSAMSG {
        name: (&raw mut *addr).cast(),
        namelen: size_of::<SOCKADDR_IN>() as i32,
        lpBuffers: bufs.as_mut_ptr(),
        dwBufferCount: bufs.len() as u32,
        Control: WSABUF { len: 0, buf: core::ptr::null_mut() },
        dwFlags: 0,
    }
}

fn send_parts(
    udp: &'static UdpProxy,
    sock: SOCKET,
    to: SocketAddrV4,
    parts: &[&[u8]],
    control: &mut [u8],
    overlapped: *mut c_void,
) -> Option<Result<u32, i32>> {
    let mut parts: Vec<Vec<u8>> = parts.iter().map(|p| p.to_vec()).collect();
    let mut bufs = buffers(&mut parts);
    let mut addr = to_sockaddr(to);
    let mut msg = message(&mut bufs, &mut addr);
    if !control.is_empty() {
        msg.Control = WSABUF { len: control.len() as u32, buf: control.as_mut_ptr() };
    }
    let mut sent = 0;
    let result = unsafe { udp.send_msg(sock, &msg, 0, &mut sent, overlapped, None) }?;
    Some(if result == 0 { Ok(sent) } else { Err(last_error()) })
}

fn send_one(udp: &'static UdpProxy, sock: SOCKET, data: &[u8]) -> Option<Result<u32, i32>> {
    send_parts(udp, sock, REMOTE, &[data], &mut [], core::ptr::null_mut())
}

fn recv_parts(
    udp: &UdpProxy,
    sock: SOCKET,
    sizes: &[usize],
    flags: u32,
) -> Option<(Result<(), i32>, Vec<u8>, SocketAddrV4)> {
    let mut parts: Vec<Vec<u8>> = sizes.iter().map(|&n| vec![0; n]).collect();
    let mut bufs = buffers(&mut parts);
    let mut addr = to_sockaddr(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
    let mut msg = message(&mut bufs, &mut addr);
    msg.dwFlags = flags;
    let mut received = 0;
    let result = unsafe { udp.recv_msg(sock, &mut msg, &mut received, None) }?;
    let result = if result == 0 { Ok(()) } else { Err(last_error()) };
    let mut data = parts.concat();
    data.truncate(received as usize);
    Some((result, data, from_sockaddr(&addr)))
}

fn assert_echo(udp: &'static UdpProxy, sender: SOCKET, reader: SOCKET, data: &[u8]) {
    assert_eq!(send_one(udp, sender, data), Some(Ok(data.len() as u32)));
    assert_eq!(recv_parts(udp, reader, &[2000], 0), Some((Ok(()), data.to_vec(), REMOTE)));
}

#[test]
fn relays_datagrams_both_ways() {
    let server = Server::start(Options::default());
    let udp = proxy_at(server.port);
    let (_keep, sock) = app_socket();

    assert_eq!(recv_parts(udp, sock, &[10], 0), None, "an unused socket is left alone");
    assert_echo(udp, sock, sock, b"voice");
    assert_echo(udp, sock, sock, b"");

    let null = core::ptr::null_mut();
    let parts: [&[u8]; 3] = [b"scat", b"", b"tered"];
    assert_eq!(send_parts(udp, sock, REMOTE, &parts, &mut [], null), Some(Ok(9)));
    let peeked = recv_parts(udp, sock, &[100], MSG_PEEK as u32);
    assert_eq!(peeked, Some((Ok(()), b"scattered".to_vec(), REMOTE)));
    let read = recv_parts(udp, sock, &[2, 0, 100], 0);
    assert_eq!(read, Some((Ok(()), b"scattered".to_vec(), REMOTE)));

    assert_eq!(send_one(udp, sock, b"too long"), Some(Ok(8)));
    assert_eq!(
        recv_parts(udp, sock, &[3], 0),
        Some((Err(WSAEMSGSIZE), b"too".to_vec(), REMOTE))
    );
    assert_eq!(server.associations(), 1);
}

#[test]
fn delivers_direct_datagrams_unchanged() {
    let server = Server::start(Options::default());
    let udp = proxy_at(server.port);
    let (app, sock) = app_socket();
    assert_echo(udp, sock, sock, b"first");

    let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let std::net::SocketAddr::V4(from) = peer.local_addr().unwrap() else { unreachable!() };
    let frame_like = [0, 0, 0, 1, 1, 2, 3, 4, 0, 5, 6];
    peer.send_to(&frame_like, (Ipv4Addr::LOCALHOST, app.local_addr().unwrap().port())).unwrap();
    assert_eq!(recv_parts(udp, sock, &[100], 0), Some((Ok(()), frame_like.to_vec(), from)));

    let local = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 1), 53);
    let null = core::ptr::null_mut();
    assert_eq!(send_parts(udp, sock, local, &[b"x"], &mut [], null), None);
    let (connected, raw) = app_socket();
    connected.connect(REMOTE).unwrap();
    assert_eq!(send_one(udp, raw, b"dns"), None);
}

#[test]
fn cuts_segmented_sends() {
    let server = Server::start(Options::default());
    let udp = proxy_at(server.port);
    let (_keep, sock) = app_socket();

    let header = size_of::<usize>() + 8;
    let mut control = (header + 4).to_ne_bytes().to_vec();
    control.extend_from_slice(&IPPROTO_UDP.to_ne_bytes());
    control.extend_from_slice(&UDP_SEND_MSG_SIZE.to_ne_bytes());
    control.extend_from_slice(&1000u32.to_ne_bytes());
    control.resize(control.len().next_multiple_of(size_of::<usize>()), 0);

    let data: Vec<u8> = (0..3300u32).map(|i| (i / 13) as u8).collect();
    let parts = [&data[..1500], &data[1500..]];
    let sent = send_parts(udp, sock, REMOTE, &parts, &mut control, core::ptr::null_mut());
    assert_eq!(sent, Some(Ok(3300)));
    for chunk in data.chunks(1000) {
        assert_eq!(recv_parts(udp, sock, &[2000], 0), Some((Ok(()), chunk.to_vec(), REMOTE)));
    }
    assert_eq!(server.datagrams(), 4);
}

#[test]
fn relays_overlapped_sends() {
    let server = Server::start(Options::default());
    let udp = proxy_at(server.port);
    let (_keep, sock) = app_socket();
    for _ in 0..20 {
        let overlapped = Box::leak(Box::new([0u64; 8])).as_mut_ptr().cast();
        let sent = send_parts(udp, sock, REMOTE, &[b"opus"], &mut [], overlapped);
        assert!(matches!(sent, Some(Ok(_)) | Some(Err(997))), "{sent:?}");
        assert_eq!(recv_parts(udp, sock, &[100], 0), Some((Ok(()), b"opus".to_vec(), REMOTE)));
    }
}

#[test]
fn duplicated_handles_share_an_association() {
    let server = Server::start(Options::default());
    let udp = proxy_at(server.port);
    // Bound: Windows refuses to read from a handle that was not when the other one was used
    let first = app_socket().0.into_raw_socket() as SOCKET;
    udp.on_socket_created(first, None);

    let duplicate = |sock| unsafe {
        let mut info: WSAPROTOCOL_INFOW = core::mem::zeroed();
        assert_eq!(WSADuplicateSocketW(sock, std::process::id(), &mut info), 0);
        udp.on_socket_duplicated(sock, std::process::id(), &info);
        let new = WSASocketW(-1, -1, -1, &info, 0, 1);
        assert_ne!(new, INVALID_SOCKET);
        udp.on_socket_created(new, Some(&info));
        new
    };
    let close = |sock| {
        udp.on_socket_closed(sock);
        unsafe { closesocket(sock) };
    };

    let second = duplicate(first);
    assert_echo(udp, second, first, b"sent on a duplicate");
    let third = duplicate(second);
    close(first);
    assert_echo(udp, second, third, b"after a rotation");
    close(second);
    assert_echo(udp, third, third, b"the last one");
    close(third);
    assert_eq!(server.associations(), 1);
}

#[test]
fn skips_unreadable_frames() {
    let server = Server::start(Options { bad_frames: true, ..Options::default() });
    let udp = proxy_at(server.port);
    let (_keep, sock) = app_socket();
    assert_echo(udp, sock, sock, b"good");
    assert_eq!(send_one(udp, sock, b"again"), Some(Ok(5)));
    let (peeked, _, _) = recv_parts(udp, sock, &[100], MSG_PEEK as u32).unwrap();
    assert_eq!(peeked, Err(WSAEMSGSIZE), "a peek must not show the frame");
    assert_eq!(recv_parts(udp, sock, &[100], 0), Some((Ok(()), b"again".to_vec(), REMOTE)));
}

#[test]
fn reconnects_after_losing_the_control_connection() {
    let server = Server::start(Options::default());
    let udp = proxy_at(server.port);
    let (_keep, sock) = app_socket();
    assert_echo(udp, sock, sock, b"before");
    assert!(matches!(send_one(udp, sock, KILL_CONTROL), Some(Ok(_))));

    let deadline = Instant::now() + Duration::from_secs(10);
    while server.associations() < 2 {
        assert!(Instant::now() < deadline, "no new association");
        std::thread::sleep(Duration::from_millis(50));
    }
    while send_one(udp, sock, b"after") != Some(Ok(5)) {
        assert!(Instant::now() < deadline, "the new association is not used");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (result, data, from) = recv_parts(udp, sock, &[100], 0).unwrap();
    assert_eq!((result, data.as_slice(), from), (Ok(()), b"after".as_slice(), REMOTE));
}

#[test]
fn refuses_when_there_is_no_relay() {
    let refusing = Server::start(Options { refuse_udp: true, ..Options::default() });
    let unused = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let dead_port = unused.local_addr().unwrap().port();
    drop(unused);
    for udp in [UdpProxy::new(), proxy_at(refusing.port), proxy_at(dead_port)] {
        let (_keep, sock) = app_socket();
        for _ in 0..3 {
            assert_eq!(send_one(udp, sock, b"x"), Some(Err(WSAENETUNREACH)));
        }
    }
}

#[test]
fn only_the_first_send_waits_for_the_association() {
    let delay = Duration::from_millis(700);
    let server = Server::start(Options { associate_delay: delay, ..Options::default() });
    let udp = proxy_at(server.port);
    let (_keep, sock) = app_socket();
    let first = std::thread::spawn(move || send_one(udp, sock, b"first"));
    std::thread::sleep(delay / 3);
    let started = Instant::now();
    assert_eq!(send_one(udp, sock, b"early"), Some(Err(WSAENETUNREACH)));
    assert!(started.elapsed() < delay / 3);
    assert_eq!(first.join().unwrap(), Some(Ok(5)));
    assert_eq!(server.associations(), 1);
}

const REQUEST: &[u8] = b"CONNECT discord.com:443 HTTP/1.1\r\nHost: discord.com:443\r\n\r\n";

fn proxied_stream(server: &Server, nonblocking: bool) -> (TcpStream, SOCKET, SocketManager) {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).unwrap();
    stream.set_nonblocking(nonblocking).unwrap();
    let sock = stream.as_raw_socket() as SOCKET;
    let sockets = SocketManager::new();
    sockets.add(sock, 1, 6);
    let cfg = ProxyConfig::parse("socks5://127.0.0.1:1").unwrap();
    let handled = handle_first_send(&cfg, &sockets, sock, send, recv, REQUEST, 0);
    assert_eq!(handled, FirstSend::Handled);
    (stream, sock, sockets)
}

fn read_reply(sockets: &SocketManager, sock: SOCKET, step: usize) -> Vec<u8> {
    let mut reply = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline);
        let mut part = vec![0u8; step];
        match unsafe { recv_proxy_reply(sockets, sock, recv, part.as_mut_ptr(), step, 0) } {
            None => return reply,
            Some(SOCKET_ERROR) => std::thread::sleep(Duration::from_millis(5)), // would block
            Some(n) => reply.extend_from_slice(&part[..n as usize]),
        }
    }
}

#[test]
fn turns_http_connect_into_socks5() {
    let server = Server::start(Options::default());
    for (nonblocking, step) in [(false, 4096), (false, 1), (true, 7)] {
        let (mut stream, sock, sockets) = proxied_stream(&server, nonblocking);
        let reply = read_reply(&sockets, sock, step);
        assert_eq!(reply, b"HTTP/1.1 200 Connection Established\r\n\r\n");
        stream.set_nonblocking(false).unwrap();
        stream.write_all(b"tls").unwrap();
        let mut echo = [0u8; 3];
        stream.read_exact(&mut echo).unwrap();
        assert_eq!(&echo, b"tls", "nothing of the SOCKS5 reply is left in the stream");
    }
}

#[test]
fn reports_a_refused_connect_as_bad_gateway() {
    let server = Server::start(Options { refuse_connect: true, ..Options::default() });
    let (_stream, sock, sockets) = proxied_stream(&server, false);
    assert!(read_reply(&sockets, sock, 4096).starts_with(b"HTTP/1.1 502 "));
}
