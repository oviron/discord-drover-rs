//! A SOCKS5 server for the tests. Everything sent through it is echoed, as if the destination had
//! answered, so no test needs the internet. Also included by the tests of `drover-dll`.

#![allow(dead_code)]

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

/// A datagram with this payload makes the server drop the association's control connection.
pub const KILL_CONTROL: &[u8] = b"KILLCTRL";

#[derive(Clone, Default)]
pub struct Options {
    pub refuse_connect: bool,
    pub refuse_udp: bool,
    /// Send an unreadable frame before every reply.
    pub bad_frames: bool,
    pub associate_delay: Duration,
}

#[derive(Default)]
struct Stats {
    associations: AtomicU32,
    datagrams: AtomicU32,
    connects: AtomicU32,
}

pub struct Server {
    pub port: u16,
    stats: Arc<Stats>,
}

impl Server {
    pub fn start(options: Options) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stats = Arc::new(Stats::default());
        let shared = stats.clone();
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let (options, stats) = (options.clone(), shared.clone());
                thread::spawn(move || serve(client, &options, &stats));
            }
        });
        Self { port, stats }
    }

    pub fn associations(&self) -> u32 {
        self.stats.associations.load(Ordering::SeqCst)
    }

    pub fn datagrams(&self) -> u32 {
        self.stats.datagrams.load(Ordering::SeqCst)
    }

    pub fn connects(&self) -> u32 {
        self.stats.connects.load(Ordering::SeqCst)
    }
}

fn serve(mut client: TcpStream, options: &Options, stats: &Stats) -> io::Result<()> {
    let mut head = [0u8; 2];
    client.read_exact(&mut head)?;
    let mut methods = vec![0u8; usize::from(head[1])];
    client.read_exact(&mut methods)?;
    client.write_all(&[5, 0])?;

    let mut request = [0u8; 4];
    client.read_exact(&mut request)?;
    let address_len = match request[3] {
        1 => 4,
        4 => 16,
        _ => {
            let mut len = [0u8; 1];
            client.read_exact(&mut len)?;
            usize::from(len[0])
        }
    };
    client.read_exact(&mut vec![0u8; address_len + 2])?;

    if request[1] == 3 {
        if options.refuse_udp {
            return client.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]);
        }
        stats.associations.fetch_add(1, Ordering::SeqCst);
        thread::sleep(options.associate_delay);
        let relay = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = relay.local_addr()?.port().to_be_bytes();
        client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, port[0], port[1]])?;
        return relay_datagrams(&relay, &client, options, stats);
    }

    stats.connects.fetch_add(1, Ordering::SeqCst);
    let status = if options.refuse_connect { 5 } else { 0 };
    // A domain name as the bound address: the longest kind of reply
    client.write_all(&[5, status, 0, 3, 4, b'h', b'o', b's', b't', 0, 1])?;
    let mut data = [0u8; 4096];
    loop {
        let n = client.read(&mut data)?;
        if n == 0 {
            return Ok(());
        }
        client.write_all(&data[..n])?;
    }
}

fn relay_datagrams(
    relay: &UdpSocket,
    control: &TcpStream,
    options: &Options,
    stats: &Stats,
) -> io::Result<()> {
    let watched = control.try_clone()?;
    let relay_port = relay.local_addr()?.port();
    thread::spawn(move || {
        let _ = (&watched).read(&mut [0u8; 1]);
        // Wakes the loop below, which ends the association
        let waker = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let _ = waker.send_to(b"", (Ipv4Addr::LOCALHOST, relay_port));
    });
    let mut data = [0u8; 65535];
    loop {
        let (n, sender): (usize, SocketAddr) = match relay.recv_from(&mut data) {
            Ok(received) => received,
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
            Err(e) => return Err(e),
        };
        if n == 0 {
            return Ok(());
        }
        let frame = &data[..n];
        if n < 10 || frame[..4] != [0, 0, 0, 1] {
            continue;
        }
        if &frame[10..] == KILL_CONTROL {
            return control.shutdown(Shutdown::Both);
        }
        stats.datagrams.fetch_add(1, Ordering::SeqCst);
        if options.bad_frames {
            relay.send_to(&[0, 0, 1, 1, 9, 9, 9, 9, 9, 9, 9], sender)?;
        }
        relay.send_to(frame, sender)?;
    }
}
