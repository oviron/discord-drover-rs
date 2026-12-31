<div align="center">

<a href="https://github.com/oviron/discord-drover-rs"><img src="https://raw.githubusercontent.com/oviron/oviron/main/brand/banner-discord-drover-rs.jpg" alt="Discord Drover (Rust): a proxy for Discord on Windows in a single drover.exe" width="100%"></a>

# Discord Drover (Rust)

**English** · [Русский](README.ru.md)

[![Release](https://img.shields.io/github/v/release/oviron/discord-drover-rs?style=flat-square&color=9D90FF&labelColor=162B3D)](https://github.com/oviron/discord-drover-rs/releases/latest)
[![Build](https://img.shields.io/github/actions/workflow/status/oviron/discord-drover-rs/release.yml?branch=main&style=flat-square&label=build&labelColor=162B3D)](https://github.com/oviron/discord-drover-rs/actions/workflows/release.yml)
[![Windows 10+](https://img.shields.io/badge/Windows-10%2B%2064--bit-2B6CB0?style=flat-square&labelColor=162B3D)](#requirements)
[![License: MIT](https://img.shields.io/badge/license-MIT-2B6CB0?style=flat-square&labelColor=162B3D)](LICENSE)

[Download `drover.exe`](https://github.com/oviron/discord-drover-rs/releases/latest) · [Command line](#command-line) · [How it works](#how-it-works) · [Troubleshooting](#troubleshooting)

</div>

Discord for Windows has no proxy settings and ignores the system proxy for most of its traffic. Discord Drover makes it use an HTTP or SOCKS5 proxy of your choice, voice and video included if the proxy can carry UDP. It can also help where only voice chat is blocked, with no proxy at all.

It works inside Discord's own processes: no driver, no TUN interface, no system-wide VPN. Other programs are not affected.

This is a from-scratch Rust rewrite of [hdrover/discord-drover](https://github.com/hdrover/discord-drover), packed into one `drover.exe`. There is also a [maintained fork of the original](#which-one-to-choose).

**Status:** v1.1.1, maintained. Every build is tested on Windows against an imitation of Discord, 64-bit and 32-bit. v1.1.1 has not been checked with the real Discord or a live call.

<p align="center"><img src="docs/screenshots/window.png" width="360" alt="The Discord Drover window: HTTP, SOCKS5 or Direct, host name and port, login and password, a checkbox for voice and video through the proxy, and the Install and Uninstall buttons"></p>

## Features

- **TCP through a proxy**: chat, voice signaling and updates go through an HTTP proxy, with or without a login, or through a SOCKS5 proxy.
- **Voice, video and screen sharing through SOCKS5**: optional. While it is on, voice is never sent directly: what cannot be relayed is refused.
- **Direct mode**: no proxy, only a few extra UDP packets before a voice connection. This helps on some networks that block voice chat.
- **One file**: `drover.exe` contains everything it installs, for both 64-bit and 32-bit Discord, and picks the right build for each folder.
- **Window and command line**: click **Install**, or script it with `--install` and `--uninstall`.
- **Both Discord clients**: the classic Electron client (`app-*` folders) and the new Rust client, Phoenix (`phoenix-*` folders), in the stable, Canary and PTB channels.
- **Survives Discord updates**: Drover stays in place when Discord updates itself, and Discord's updater uses the proxy too.

## Which one to choose

| | [discord-drover-rs](https://github.com/oviron/discord-drover-rs) (this one) | [discord-drover](https://github.com/oviron/discord-drover) |
| --- | --- | --- |
| What it is | Rewrite in Rust | Fork of the original Pascal code that merges its releases |
| Download | One `drover.exe` | A zip: `drover.exe` and the files it needs beside it |
| Installation | Window or command line | Window, or copying the files by hand |
| Proxy modes | HTTP, SOCKS5, SOCKS5 with voice (UDP), Direct | The same |
| Discord | 64-bit and 32-bit, Electron and Phoenix | The same |
| License | MIT | None: the original has not published one |

Take this one if you want a single file, a command line or an open-source license. Take the fork if you prefer the original code or want to place the files yourself. Do not install both at once: to switch, click **Uninstall** in one, then **Install** in the other.

## Install

### Requirements

- 64-bit Windows 10 or later. Discord itself may be 64-bit or 32-bit.
- The official Discord app: stable, Canary or PTB. Other clients, such as Vesktop, are not supported.
- For a proxy mode, a working HTTP or SOCKS5 proxy. Drover does not provide one.
- No administrator rights: Drover only writes to Discord's folder in your user profile.

### Steps

1. Download **`drover.exe`** from the [latest release](https://github.com/oviron/discord-drover-rs/releases/latest).
2. Close Discord completely, including its icon in the system tray.
3. Run `drover.exe` and choose the mode:
   - **HTTP** or **SOCKS5**: enter the host name and port. A login and password work with HTTP proxies only.
   - **Direct**: no proxy, only the help for blocked voice chat.
4. To send voice, video and screen sharing through the proxy as well, choose **SOCKS5** and check **Voice and video through the proxy (UDP)**. The proxy must support `UDP ASSOCIATE` (for example, an Xray or sing-box inbound with UDP enabled) and need no login. If it is unreachable, calls do not connect.
5. Click **Install** and start Discord as usual. `drover.exe` does not have to keep running.

The program is not code-signed. To check the download, compare its hash with `drover.exe.sha256` from the same release:

```powershell
Get-FileHash .\drover.exe -Algorithm SHA256
```

## Command line

```powershell
# SOCKS5 proxy for every Discord installation found
.\drover.exe --install --proxy socks5://127.0.0.1:1080

# The same, with voice, video and screen sharing (UDP) through the proxy
.\drover.exe --install --proxy socks5://127.0.0.1:1080 --udp

# HTTP proxy with a login
.\drover.exe --install --proxy http://user:pass@127.0.0.1:8080

# Direct mode: no proxy, only the help for blocked voice chat
.\drover.exe --install --direct

# One particular Discord folder instead of searching for all of them
.\drover.exe --install --direct --dir "$env:LOCALAPPDATA\Discord"

# Restore Discord
.\drover.exe --uninstall
```

| Option | Meaning |
| --- | --- |
| `--install` | Install Drover. Needs `--proxy` or `--direct`. |
| `--uninstall` | Remove Drover and restore Discord. |
| `--proxy <url>` | `http://host:port`, `http://login:password@host:port` or `socks5://host:port`. |
| `--udp` | Send voice, video and screen sharing through the SOCKS5 proxy too. |
| `--direct` | Install without a proxy. |
| `--dir <path>` | Discord's root folder, such as `%LOCALAPPDATA%\Discord`. Can be repeated. Turns the automatic search off. |
| `-V`, `--version` | Print the version. |
| `-h`, `--help` | Print the help. |

`drover.exe` is a window application, so PowerShell does not wait for it. In a script that needs the result, wait for the process and read its exit code: 0 is success, 1 a failed action, 2 wrong arguments.

```powershell
$p = Start-Process .\drover.exe -ArgumentList '--install', '--direct' -Wait -PassThru
$p.ExitCode
```

## Configuration

The settings are in `drover.ini` in Discord's root folder, usually `%LOCALAPPDATA%\Discord`. Restart Discord after editing it.

```ini
[drover]
proxy = socks5://127.0.0.1:1080
proxy-udp = 1
```

- **`proxy`**: `http://` or `socks5://` with a host and port. Empty means Direct mode. A value that is there but cannot be parsed, such as an address without a port, blocks Discord's connection. If the `proxy` line is missing or the file cannot be read, Discord connects directly, as in Direct mode.
- **`proxy-udp`**: `1` sends voice, video and screen sharing through the proxy. It needs a `socks5://` proxy without a login, given by an IPv4 address or a host name.

The login and password of an HTTP proxy are stored in this file as plain text.

### `drover-packet.bin`

In Direct mode, and whenever voice does not go through the proxy, Drover sends a few packets before the IP discovery that opens a new voice connection: the contents of `drover-packet.bin`, then `0x00`, then `0x01`, and waits 50 ms. A default `drover-packet.bin` is installed. You can replace the file in Discord's root folder while Discord is running; the next voice connection uses the new one. Installing again puts the default back.

## How it works

- The original `Discord.exe` in the root folder is renamed to `Discord_orig.exe`, and a small launcher takes its place. It starts Discord with Drover's `version.dll` loaded. This is needed for Phoenix, which ignores DLLs beside its executable.
- The DLL loads itself into the client, `discord_media.exe` and the updater. The classic client also finds a copy of it in its own `app-*` folder.
- Inside those processes it hooks Windows functions with MinHook: it gives Discord the proxy through environment variables, `--proxy-server` and the proxy settings of Windows as Discord sees them, and translates HTTP `CONNECT` for SOCKS5 proxies. The real settings of Windows are not changed.
- With `proxy-udp = 1` it relays UDP with SOCKS5 `UDP ASSOCIATE`, including Phoenix's duplicated sockets and segmented video sends.
- When Discord updates itself, the new original goes to `Discord_orig.exe`, the launcher stays, and new `app-*` folders get their copy of the DLL.

```
crates/
├── drover-common/    Proxy parser, drover.ini, PE bitness, SOCKS5 framing, DLL injection, install and uninstall
├── drover-dll/       The hook DLL, x64 and x86: 17 forwarders to the system version.dll, TCP and UDP proxying
├── drover-launcher/  Takes the place of the root Discord.exe
├── drover-testhost/  End-to-end test that plays Discord in CI, not shipped
└── drover/           drover.exe: window, command line and the embedded files
assets/               Icon and the default drover-packet.bin
```

## Limits

- Windows only.
- With an HTTP proxy, or with a SOCKS5 proxy and the UDP checkbox off, voice and video still go directly, with your own IP address.
- SOCKS5 proxies with a login are not supported. Use a SOCKS5 proxy without one, for example a local forwarder, or an HTTP proxy with a login.
- With voice through the proxy, IPv6 destinations are refused, and the proxy itself must have an IPv4 address or a host name.
- Direct mode does not hide or encrypt anything, and it does not help on every network.

## Update and uninstall

To **update** Drover, close Discord, run the new `drover.exe` and click **Install**. The window shows the settings it finds first; on the command line, give them again.

**Install** writes the same settings to every Discord it finds: stable, Canary and PTB. If yours differ, update each one separately with `--dir` and its own options.

To **uninstall**, close Discord, run `drover.exe` and click **Uninstall**, or use `--uninstall`. This restores the original `Discord.exe` and removes Drover's files from Discord's folders, `drover.ini` with the proxy login included. Drover installs no service and writes nothing to the registry, so after that you only have to delete `drover.exe`.

## Troubleshooting

- **"Discord is currently running"**: exit Discord from its icon in the system tray, then try again.
- **Voice does not connect**: if only voice is blocked, try **Direct**. If your SOCKS5 proxy supports UDP, check **Voice and video through the proxy (UDP)**. On some networks another `drover-packet.bin` helps.
- **Voice does not connect with the UDP checkbox on**: the proxy is down or does not allow UDP. In Xray, the SOCKS inbound needs `"udp": true`.
- **The Discord shortcut shows Drover's icon**: newer shortcuts take the icon from `Discord.exe`. In the shortcut's **Properties**, click **Change Icon** and choose `Discord_orig.exe` in the same folder.
- **An antivirus complains**: Drover loads a DLL into Discord and is not signed, and [heuristic scanners may flag that](https://github.com/hdrover/discord-drover/issues/95). Check the hash of your download, or [build it yourself](#development).
- **"... is missing, unreadable, or invalid"**: the original launcher was lost. Reinstall Discord, then install Drover again.

## Development

Rust stable (2024 edition) and the MSVC build tools:

```powershell
rustup target add x86_64-pc-windows-msvc i686-pc-windows-msvc

cargo build --locked --release -p drover-dll -p drover-launcher -p drover-testhost --target x86_64-pc-windows-msvc
cargo build --locked --release -p drover-dll -p drover-launcher -p drover-testhost --target i686-pc-windows-msvc

$env:DROVER_DLL_X64 = "$PWD\target\x86_64-pc-windows-msvc\release\drover_dll.dll"
$env:DROVER_DLL_X86 = "$PWD\target\i686-pc-windows-msvc\release\drover_dll.dll"
$env:DROVER_LAUNCHER_X64 = "$PWD\target\x86_64-pc-windows-msvc\release\drover-launcher.exe"
$env:DROVER_LAUNCHER_X86 = "$PWD\target\i686-pc-windows-msvc\release\drover-launcher.exe"
cargo build --locked --release -p drover --target x86_64-pc-windows-msvc
```

The result is `target\x86_64-pc-windows-msvc\release\drover.exe`.

Tests and lints:

```powershell
cargo test --workspace
cargo test -p drover-dll --target i686-pc-windows-msvc
cargo clippy --workspace --all-targets -- -D warnings
```

`cargo test --workspace` also runs on macOS, without the tests that need Winsock. The end-to-end test installs the built `drover.exe` into an imitation of Discord in a temporary folder, runs it through a SOCKS5 server and uninstalls it. Close Discord first:

```powershell
$bin = "target\x86_64-pc-windows-msvc\release"
& "$bin\drover-testhost.exe" "$bin\drover.exe" "$bin\drover-testhost.exe"
```

The [build workflow](.github/workflows/release.yml) runs all of this on every push to `main` and every pull request. Changes are listed in [CHANGELOG.md](CHANGELOG.md).

[Contributing](https://github.com/oviron/.github/blob/main/CONTRIBUTING.md) · [Security](https://github.com/oviron/.github/blob/main/SECURITY.md)

## Related projects

- [oviron/discord-drover](https://github.com/oviron/discord-drover): the maintained fork of the original Pascal version, see [Which one to choose](#which-one-to-choose).
- [hdrover/discord-drover](https://github.com/hdrover/discord-drover): the original.

## Credits

This project would not exist without the original [hdrover/discord-drover](https://github.com/hdrover/discord-drover) by [@hdrover](https://github.com/hdrover): the process-local proxy and UDP bypass, the launcher and SOCKS5 UDP design of its v0.10 and v0.11, `drover-packet.bin` and the application icon come from there.

Pull requests to the original that informed this rewrite:

- [@DarkSavci](https://github.com/DarkSavci): the proxy for the updater of Discord 1.0.9273+ through `Internet Settings` ([#84](https://github.com/hdrover/discord-drover/pull/84))
- [@Ko1dun](https://github.com/Ko1dun): choosing the x64 or x86 build for fresh installations, and removing `--proxy-server` from child processes ([#86](https://github.com/hdrover/discord-drover/pull/86))
- [@MohannedElfatih](https://github.com/MohannedElfatih): support for Discord Phoenix ([#87](https://github.com/hdrover/discord-drover/pull/87))
- [@Chara-Freedom](https://github.com/Chara-Freedom): finding the race condition in the memory manager of the original DLL ([#89](https://github.com/hdrover/discord-drover/pull/89))

API hooking is done with [MinHook](https://github.com/TsudaKageyu/minhook) by Tsuda Kageyu.

## License

[MIT](LICENSE)

Not affiliated with Discord Inc.
