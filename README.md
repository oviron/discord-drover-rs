<div align="center">

# Discord Drover (Rust)

**Single-binary proxy & voice-chat UDP bypass for Discord on Windows — rewritten from scratch in Rust.**

[![Release](https://img.shields.io/github/v/release/oviron/discord-drover-rs?style=flat-square&color=blue)](https://github.com/oviron/discord-drover-rs/releases/latest)
[![Build](https://img.shields.io/github/actions/workflow/status/oviron/discord-drover-rs/release.yml?branch=main&style=flat-square)](https://github.com/oviron/discord-drover-rs/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-green?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-orange?style=flat-square)](https://www.rust-lang.org/)

[Download Latest `drover.exe`](https://github.com/oviron/discord-drover-rs/releases/latest) · [CLI Usage](#cli) · [Architecture](#architecture) · [Credits](#credits--acknowledgements)

</div>

---

## Why `discord-drover-rs`?

Discord for Windows has no built-in proxy settings and ignores the system proxy for most traffic. **Discord Drover** injects a lightweight proxy DLL into Discord at the process level (no TUN drivers, no system-wide VPN, no admin rights required) to:

- Route Discord's TCP traffic (chat, voice signaling, updates) through an **HTTP** or **SOCKS5** proxy.
- Apply minimal **UDP voice-chat bypass** payloads (plus optional `drover-packet.bin`) so voice works in restricted networks — even in **Direct** mode with no proxy.

This repository is a clean-room Rust rewrite of [hdrover/discord-drover](https://github.com/hdrover/discord-drover) with all community fixes built in:

- **Single standalone `drover.exe`**: embeds deflate-compressed 64-bit & 32-bit hook DLLs and `drover-packet.bin` in one executable (no zip archive, no extra files to keep together).
- **Native Win32 GUI + CLI**: double-click for a DPI-aware (`PerMonitorV2`) GUI, or use `--install` / `--uninstall` flags for scripting.
- **Automatic x64 / x86 detection**: inspects the target `Discord*.exe` PE header and deploys the matching 64-bit or 32-bit DLL (fixes fresh 32-bit Discord installations).
- **Discord Phoenix (Rust client) support**: automatically detects `phoenix-*` folders and deploys as `CoreMessaging.dll` with `WinHttpGetIEProxyConfigForCurrentUser` and `all_proxy` hooks.
- **Discord `1.0.9273+` updater fix**: spoofs `HKCU\...\Internet Settings` (`ProxyEnable` / `ProxyServer`) for Electron's `updater.node` while keeping Phoenix's native SOCKS5 intact.
- **Self-update survival & stability**: propagates across `app-*` and `phoenix-*` updates via `CreateProcessW` / `ExitProcess`, strips `--proxy-server` from non-browser child processes, and uses thread-safe Rust synchronization (`OnceLock` / `Mutex` / `AtomicPtr`) with zero-overhead naked `jmp` export forwarders.

---

## Usage

### GUI

1. Download **`drover.exe`** from the [latest release](https://github.com/oviron/discord-drover-rs/releases/latest).
2. Run `drover.exe`.
3. Choose **HTTP**, **SOCKS5**, or **Direct** (UDP voice bypass only), enter host/port (and optional HTTP credentials), and click **Install**.
4. To remove Drover from all detected Discord installations, open `drover.exe` and click **Uninstall**.

### CLI

```powershell
# Install with a SOCKS5 proxy across all detected Discord installs (Electron + Phoenix)
drover.exe --install --proxy socks5://127.0.0.1:10808

# Install with an authenticated HTTP proxy
drover.exe --install --proxy http://user:pass@127.0.0.1:8080

# Install in Direct mode (UDP voice-chat bypass only, no proxy)
drover.exe --install --direct

# Target specific folder(s) manually (skips registry / LOCALAPPDATA discovery)
drover.exe --install --proxy socks5://127.0.0.1:10808 --dir "C:\Users\me\AppData\Local\Discord\app-1.0.9273"

# Uninstall from all detected folders (or specific --dir)
drover.exe --uninstall
```

### Custom `drover-packet.bin`

A default `drover-packet.bin` is embedded and written alongside `drover.ini`. On the first 74-byte UDP packet of a new voice connection, `drover-dll` sends the contents of `drover-packet.bin` followed by `[0x00]`, `[0x01]`, and a 50 ms pause. You can replace `drover-packet.bin` in your Discord `app-*` / `phoenix-*` folder at any time without restarting Discord.

---

## Architecture

```
discord-drover-rs/
├── crates/
│   ├── drover-common/   # Pure-Rust shared library: proxy parser, drover.ini, PE32/PE64 detector,
│   │                    # Phoenix detection, HTTP Proxy-Auth & SOCKS5 framing, install/uninstall
│   ├── drover-dll/      # cdylib (x86_64 + i686): 48 naked asm forwarders (17 version.dll +
│   │                    # 31 CoreMessaging.dll), MinHook API detours, thread-safe SocketManager
│   └── drover/          # Single drover.exe: embeds deflate-compressed x64/x86 DLLs + packet.bin,
│                        # native Win32 GUI (windows-sys) & CLI
└── assets/              # AppIcon.ico & drover-packet.bin
```

---

## Troubleshooting

- **Discord is running error**: Exit Discord completely (including the system tray icon) before clicking **Install** or **Uninstall**.
- **Voice chat still blocked**: Switch to **Direct** (if only voice is blocked) or try a SOCKS5 proxy; if needed, replace `drover-packet.bin` in the Discord `app-*` / `phoenix-*` directory.
- **SOCKS5 authentication**: Electron/Chromium's `--proxy-server=socks5://...` path does not support SOCKS5 username/password auth; use an unauthenticated local SOCKS5 forwarder (e.g. `127.0.0.1:10808`) or an HTTP proxy with auth.

---

## Building from Source

Requires Rust (`stable`, 2024 edition) and the MSVC Windows targets:

```powershell
rustup target add x86_64-pc-windows-msvc i686-pc-windows-msvc

cargo build --release -p drover-dll --target x86_64-pc-windows-msvc
cargo build --release -p drover-dll --target i686-pc-windows-msvc

$env:DROVER_DLL_X64 = "$PWD\target\x86_64-pc-windows-msvc\release\drover_dll.dll"
$env:DROVER_DLL_X86 = "$PWD\target\i686-pc-windows-msvc\release\drover_dll.dll"
cargo build --release -p drover --target x86_64-pc-windows-msvc
```

The standalone executable is written to `target\x86_64-pc-windows-msvc\release\drover.exe`.

Run the test suite and lints:

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

---

## Credits & Acknowledgements

This project would not exist without the original **[hdrover/discord-drover](https://github.com/hdrover/discord-drover)** by **[@hdrover](https://github.com/hdrover)** — including the process-local proxy/UDP-bypass architecture, `drover-packet.bin`, and application icon.

Special thanks to the community contributors whose PRs in `hdrover/discord-drover` directly informed the fixes in this rewrite:
- **[@DarkSavci](https://github.com/DarkSavci)** — Discord `1.0.9273+` updater proxy via `Internet Settings` registry spoofing ([PR #84](https://github.com/hdrover/discord-drover/pull/84))
- **[@Ko1dun](https://github.com/Ko1dun)** — x64/x86 PE bitness auto-selection for fresh installs & child `--proxy-server` stripping ([PR #86](https://github.com/hdrover/discord-drover/pull/86))
- **[@MohannedElfatih](https://github.com/MohannedElfatih)** — Discord Phoenix (`phoenix-*`) `CoreMessaging.dll` & WinHTTP support ([PR #87](https://github.com/hdrover/discord-drover/pull/87))
- **[@Chara-Freedom](https://github.com/Chara-Freedom)** — identifying the multi-threaded memory-manager race condition in the original DLL ([PR #89](https://github.com/hdrover/discord-drover/pull/89))

API hooking in `drover-dll` is powered by **[MinHook](https://github.com/TsudaKageyu/minhook)** by TsudaKageyu.

---

## License

[MIT](LICENSE)
