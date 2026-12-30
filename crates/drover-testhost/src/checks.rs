use std::env;
use std::ffi::OsString;
use std::fmt::Debug;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::os::windows::io::AsRawSocket;
use std::path::{Path, PathBuf};
use std::process::{Command, exit};
use std::time::Duration;

use windows_sys::Win32::Networking::WinSock::{
    LPFN_WSARECVMSG, LPFN_WSASENDMSG, SIO_GET_EXTENSION_FUNCTION_POINTER, SOCKADDR_IN, SOCKET,
    WSABUF, WSAID_WSARECVMSG, WSAID_WSASENDMSG, WSAIoctl, WSAMSG,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows_sys::core::GUID;

use crate::socks5_server::{Options, Server};

const REPORT: &str = "DROVER_TEST_REPORT";
const MODE: &str = "DROVER_TEST_MODE";
const PORT: &str = "DROVER_TEST_PORT";
/// Reserved for documentation: only the test's proxy answers for it.
const REMOTE: (Ipv4Addr, u16) = (Ipv4Addr::new(192, 0, 2, 1), 50001);

pub fn main() {
    if env::var_os(REPORT).is_some() {
        play_discord();
    }
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [drover, actor] = args.as_slice() else {
        eprintln!("usage: drover-testhost <drover.exe> <testhost.exe to play Discord>");
        exit(2);
    };
    for mode in ["udp", "tcp", "direct"] {
        run_installation(drover, actor, mode);
        println!("{mode}: ok");
    }
}

fn run_installation(drover: &Path, actor: &Path, mode: &str) {
    let base = env::temp_dir().join(format!("drover-e2e-{}-{mode}", std::process::id()));
    let root = base.join("Discord");
    for dir in ["app-1.0.1", "phoenix-1.0.2"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let programs = [
        "Discord.exe",
        "app-1.0.1/Discord.exe",
        "phoenix-1.0.2/Discord.exe",
        "phoenix-1.0.2/discord_media.exe",
    ];
    for program in programs {
        fs::copy(actor, root.join(program)).unwrap();
    }

    let server = Server::start(Options::default());
    let proxy = format!("socks5://127.0.0.1:{}", server.port);
    let install_args: &[&str] = match mode {
        "udp" => &["--install", "--udp", "--proxy", &proxy],
        "tcp" => &["--install", "--proxy", &proxy],
        _ => &["--install", "--direct"],
    };
    let setup = |args: &[&str]| {
        let status = Command::new(drover).args(args).arg("--dir").arg(&root).status().unwrap();
        assert!(status.success(), "drover {args:?}: {status}");
    };
    setup(install_args);
    assert!(root.join("Discord_orig.exe").is_file());
    assert_ne!(fs::read(root.join("Discord.exe")).unwrap(), fs::read(actor).unwrap());

    let report = base.join("report.txt");
    fs::write(&report, "").unwrap();
    let status = Command::new(root.join("Discord.exe"))
        .args(["--an argument", "last"])
        .env(REPORT, &report)
        .env(MODE, mode)
        .env(PORT, server.port.to_string())
        .status()
        .unwrap();
    let text = fs::read_to_string(&report).unwrap();
    print!("{text}");
    assert_eq!(status.code(), Some(42), "exit code of the launcher");
    assert!(!text.contains("FAIL"));
    for role in ["root", "app", "phoenix", "media", "updated app"] {
        assert!(text.contains(&format!("{role}: finished")), "{role} did not finish");
    }
    let (associations, connects) = match mode {
        "udp" => (4, 5),
        "tcp" => (0, 5),
        _ => (0, 0),
    };
    assert_eq!(server.associations(), associations, "associations");
    assert_eq!(server.connects(), connects, "TCP connections");

    fs::remove_file(root.join("old.tmp")).unwrap();
    setup(&["--uninstall"]);
    // The root launcher is the updated one, see `update`
    assert_eq!(fs::read(root.join("Discord.exe")).unwrap(), updated_launcher(actor));
    for dir in ["", "app-1.0.1", "app-1.0.3", "phoenix-1.0.2"] {
        for entry in fs::read_dir(root.join(dir)).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            assert!(
                programs.iter().any(|p| p.ends_with(&name))
                    || name.starts_with("app-")
                    || name.starts_with("phoenix-"),
                "{dir}/{name} was left behind"
            );
        }
    }
    let _ = fs::remove_dir_all(&base);
}

fn updated_launcher(actor: &Path) -> Vec<u8> {
    let mut bytes = fs::read(actor).unwrap();
    bytes.extend_from_slice(b"a newer version");
    bytes
}

struct Actor {
    role: &'static str,
    mode: String,
    port: u16,
    failed: bool,
}

impl Actor {
    fn write(&self, line: &str) {
        let path = env::var_os(REPORT).unwrap();
        let mut file = OpenOptions::new().append(true).open(path).unwrap();
        writeln!(file, "  {}: {line}", self.role).unwrap();
    }

    fn check<T: PartialEq + Debug>(&mut self, what: &str, got: T, expected: T) {
        if got != expected {
            self.failed = true;
            self.write(&format!("FAIL {what}: {got:?}, expected {expected:?}"));
        }
    }

    fn proxied(&self) -> bool {
        self.mode != "direct"
    }
}

fn play_discord() -> ! {
    std::panic::set_hook(Box::new(|info| {
        let mut file = OpenOptions::new().append(true).open(env::var_os(REPORT).unwrap()).unwrap();
        let _ = writeln!(file, "  FAIL {info}");
        exit(3);
    }));
    let exe = env::current_exe().unwrap();
    let dir = exe.parent().unwrap().to_path_buf();
    let folder = dir.file_name().unwrap().to_str().unwrap().to_string();
    let role = match (exe.file_name().unwrap().to_str().unwrap(), folder.as_str()) {
        ("Discord_orig.exe", _) => "root",
        ("discord_media.exe", _) => "media",
        (_, "app-1.0.1") => "app",
        (_, "app-1.0.3") => "updated app",
        (_, "phoenix-1.0.2") => "phoenix",
        other => panic!("started as {other:?}"),
    };
    let mut actor = Actor {
        role,
        mode: env::var(MODE).unwrap(),
        port: env::var(PORT).unwrap().parse().unwrap(),
        failed: false,
    };
    if role.ends_with("app") {
        // The classic client loads the DLL from its own folder
        load_version_dll(&dir);
    }

    check_settings(&mut actor);
    if actor.proxied() {
        check_tcp(&mut actor);
    }
    match (actor.mode.as_str(), role) {
        ("udp", "root") => {}
        ("udp", _) => check_proxied_udp(&mut actor),
        _ => check_bypass(&mut actor, &dir),
    }
    match role {
        "root" => {
            let args: Vec<OsString> = env::args_os().skip(1).collect();
            actor.check("arguments", args, vec!["--an argument".into(), "last".into()]);
            update(&mut actor, &dir, &exe);
            for child in ["app-1.0.1", "phoenix-1.0.2", "app-1.0.3"] {
                start(&mut actor, &dir.join(child).join("Discord.exe"));
            }
        }
        "phoenix" => start(&mut actor, &dir.join("discord_media.exe")),
        _ => {}
    }
    actor.write("finished");
    exit(match (actor.failed, role) {
        (true, _) => 1,
        (false, "root") => 42,
        (false, _) => 0,
    });
}

fn load_version_dll(dir: &Path) {
    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> isize;
    }
    let path = wide(dir.join("version.dll").to_str().unwrap());
    assert_ne!(unsafe { LoadLibraryW(path.as_ptr()) }, 0, "version.dll");
}

fn start(actor: &mut Actor, program: &Path) {
    let status = Command::new(program).status().unwrap();
    actor.check(program.to_str().unwrap(), status.code(), Some(0));
}

/// What Discord's updater does: a new root launcher and a new client folder, moved into place.
fn update(actor: &mut Actor, root: &Path, exe: &Path) {
    let shim = fs::read(root.join("Discord.exe")).unwrap();
    // Discord_orig.exe is running, so Windows only lets it be renamed, as an updater would do first
    fs::rename(exe, root.join("old.tmp")).unwrap();
    let new = updated_launcher(&root.join("old.tmp"));
    fs::write(root.join("new.tmp"), &new).unwrap();
    let verbatim = format!(r"\\?\{}", root.join("Discord.exe").display());
    fs::rename(root.join("new.tmp"), verbatim).unwrap();
    actor.check("the shim is kept", fs::read(root.join("Discord.exe")).unwrap() == shim, true);
    let original = fs::read(root.join("Discord_orig.exe")).unwrap();
    actor.check("the original is updated", original == new, true);

    fs::create_dir_all(root.join("tmp")).unwrap();
    fs::copy(root.join("old.tmp"), root.join("tmp/Discord.exe")).unwrap();
    fs::rename(root.join("tmp"), root.join("app-1.0.3")).unwrap();
    for file in ["version.dll", "drover.ini", "drover-packet.bin"] {
        actor.check(file, root.join("app-1.0.3").join(file).is_file(), true);
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn check_settings(actor: &mut Actor) {
    let address = format!("127.0.0.1:{}", actor.port);
    let expected = actor.proxied().then(|| format!("http://{address}"));
    actor.check("https_proxy", env::var("https_proxy").ok(), expected);

    let line = unsafe {
        #[link(name = "kernel32", kind = "raw-dylib")]
        unsafe extern "system" {
            fn GetCommandLineW() -> *const u16;
        }
        let line = GetCommandLineW();
        let len = (0..).take_while(|&i| *line.add(i) != 0).count();
        String::from_utf16_lossy(core::slice::from_raw_parts(line, len))
    };
    let switch = format!(" --proxy-server=socks5://{address}");
    let expected = actor.proxied() && actor.role.ends_with("app");
    actor.check("--proxy-server", line.contains(&switch), expected);

    if actor.proxied() {
        actor.check("ProxyServer", read_internet_setting("ProxyServer"), Some(address));
    }
}

fn read_internet_setting(name: &str) -> Option<String> {
    let path = wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let mut key = core::ptr::null_mut();
    let mut data = [0u16; 256];
    let mut size = size_of_val(&data) as u32;
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return None;
        }
        let name = wide(name);
        let bytes = data.as_mut_ptr().cast();
        let (reserved, kind) = (core::ptr::null(), core::ptr::null_mut());
        let error = RegQueryValueExW(key, name.as_ptr(), reserved, kind, bytes, &mut size);
        RegCloseKey(key);
        (error == 0).then(|| String::from_utf16_lossy(&data[..size as usize / 2 - 1]))
    }
}

/// An HTTP CONNECT, which is all that Discord's updater can do, through the SOCKS5 proxy.
fn check_tcp(actor: &mut Actor) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, actor.port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(b"CONNECT discord.com:443 HTTP/1.1\r\n\r\n").unwrap();
    let mut reply = [0u8; 39];
    stream.read_exact(&mut reply).unwrap();
    actor.check("CONNECT", &reply[..], b"HTTP/1.1 200 Connection Established\r\n\r\n");
    stream.write_all(b"hello").unwrap();
    let mut echo = [0u8; 5];
    stream.read_exact(&mut echo).unwrap();
    actor.check("tunnel", &echo, b"hello");
}

fn bind_udp() -> UdpSocket {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    sock
}

fn check_proxied_udp(actor: &mut Actor) {
    let sock = bind_udp();
    let remote = SocketAddr::from(REMOTE);
    let mut data = [0u8; 100];
    sock.send_to(b"voice", remote).unwrap();
    let (n, from) = sock.recv_from(&mut data).unwrap();
    actor.check("sendto and recvfrom", (&data[..n], from), (b"voice".as_slice(), remote));

    // The way Phoenix does it: other handles of the same socket, and functions looked up by GUID
    let other = sock.try_clone().unwrap();
    drop(sock);
    let (n, from) = send_and_receive_msg(&other, b"video", &mut data);
    actor.check("WSASendMsg and WSARecvMsg", (&data[..n], from), (b"video".as_slice(), remote));

    if let Ok(v6) = UdpSocket::bind("[::]:0") {
        let error = v6.send_to(b"leak", "[2001:db8::1]:443").unwrap_err();
        actor.check("IPv6", error.raw_os_error(), Some(10051));
    }
}

/// `F` is a nullable function pointer.
fn extension<F: Default>(sock: SOCKET, guid: GUID) -> F {
    assert_eq!(size_of::<F>(), size_of::<usize>());
    let mut found = F::default();
    let mut returned = 0;
    let result = unsafe {
        WSAIoctl(
            sock,
            SIO_GET_EXTENSION_FUNCTION_POINTER,
            (&raw const guid).cast(),
            size_of::<GUID>() as u32,
            (&raw mut found).cast(),
            size_of::<usize>() as u32,
            &mut returned,
            core::ptr::null_mut(),
            None,
        )
    };
    assert_eq!(result, 0, "WSAIoctl");
    found
}

fn send_and_receive_msg(sock: &UdpSocket, payload: &[u8], out: &mut [u8]) -> (usize, SocketAddr) {
    let raw = sock.as_raw_socket() as SOCKET;
    let send: LPFN_WSASENDMSG = extension(raw, WSAID_WSASENDMSG);
    let receive: LPFN_WSARECVMSG = extension(raw, WSAID_WSARECVMSG);

    let mut addr: SOCKADDR_IN = unsafe { core::mem::zeroed() };
    addr.sin_family = 2;
    addr.sin_port = REMOTE.1.to_be();
    addr.sin_addr.S_un.S_addr = u32::from_ne_bytes(REMOTE.0.octets());
    let mut payload = payload.to_vec();
    let mut buffer = WSABUF { len: payload.len() as u32, buf: payload.as_mut_ptr() };
    let mut msg: WSAMSG = unsafe { core::mem::zeroed() };
    msg.name = (&raw mut addr).cast();
    msg.namelen = size_of::<SOCKADDR_IN>() as i32;
    msg.lpBuffers = &mut buffer;
    msg.dwBufferCount = 1;
    let mut n = 0;
    let null = core::ptr::null_mut();
    assert_eq!(unsafe { send.unwrap()(raw, &msg, 0, &mut n, null, None) }, 0, "WSASendMsg");

    let mut from: SOCKADDR_IN = unsafe { core::mem::zeroed() };
    let mut buffer = WSABUF { len: out.len() as u32, buf: out.as_mut_ptr() };
    msg.name = (&raw mut from).cast();
    msg.lpBuffers = &mut buffer;
    assert_eq!(unsafe { receive.unwrap()(raw, &mut msg, &mut n, null, None) }, 0, "WSARecvMsg");
    let ip = Ipv4Addr::from(unsafe { from.sin_addr.S_un.S_addr }.to_ne_bytes());
    (n as usize, SocketAddr::from((ip, u16::from_be(from.sin_port))))
}

/// Without `proxy-udp` the voice IP discovery is preceded by the bypass packets.
fn check_bypass(actor: &mut Actor, dir: &Path) {
    let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    server.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let to = server.local_addr().unwrap();
    let sock = bind_udp();
    let mut discovery = vec![0u8; 74];
    discovery[..4].copy_from_slice(&[0, 1, 0, 70]);
    sock.send_to(&[7; 74], to).unwrap();
    sock.send_to(&discovery, to).unwrap();
    sock.send_to(&discovery, to).unwrap();

    let config_dir = if dir.join("drover-packet.bin").is_file() { dir } else { dir.parent().unwrap() };
    let packet = fs::read(config_dir.join("drover-packet.bin")).unwrap();
    let expected = [vec![7; 74], packet, vec![0], vec![1], discovery.clone(), discovery];
    let mut data = [0u8; 65535];
    for (i, expected) in expected.into_iter().enumerate() {
        let (n, _) = server.recv_from(&mut data).unwrap();
        actor.check(&format!("packet {i}"), data[..n].to_vec(), expected);
    }
}
