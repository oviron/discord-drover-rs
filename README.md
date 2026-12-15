# Discord Drover (Rust)

Single-binary Rust rewrite of [hdrover/discord-drover](https://github.com/hdrover/discord-drover) — forces Discord on Windows to use an HTTP or SOCKS5 proxy for TCP traffic and applies UDP voice-chat bypasses, with no drivers or system-wide proxy changes.

## Features

- **Single standalone executable (`drover.exe`)**: embeds `version.x64.dll`, `version.x86.dll`, and `drover-packet.bin` directly inside the binary.
- **Native Win32 GUI + CLI**: launch `drover.exe` with no arguments for the GUI, or pass `--install` / `--uninstall` flags for scripting.
- **Automatic architecture detection**: inspects the target `Discord*.exe` PE header and deploys the matching 64-bit or 32-bit DLL (supports fresh 32-bit installs).
- **Discord Phoenix (Rust client) support**: automatically detects `phoenix-*` folders and installs as `CoreMessaging.dll` with `WinHttpGetIEProxyConfigForCurrentUser` and `all_proxy` hooks.
- **Discord `1.0.9273+` updater proxy**: spoofs `HKCU\...\Internet Settings` (`ProxyEnable`/`ProxyServer`) for Electron's `updater.node` while keeping Phoenix's native SOCKS5 intact.
- **Thread-safe & self-updating**: survives Discord self-updates via `CreateProcessW` and `ExitProcess` propagation, and strips `--proxy-server` from non-browser child processes.

## Usage

### GUI
1. Download `drover.exe` from the [latest release](https://github.com/oviron/discord-drover-rs/releases/latest).
2. Run `drover.exe`, choose **HTTP**, **SOCKS5**, or **Direct** (UDP bypass only), and click **Install**.

### CLI
```powershell
# Install with SOCKS5 proxy
drover.exe --install --proxy socks5://127.0.0.1:10808

# Install in Direct mode (UDP voice bypass only)
drover.exe --install --direct

# Target specific directory (skips registry/LOCALAPPDATA discovery)
drover.exe --install --proxy http://127.0.0.1:8080 --dir "C:\Users\me\AppData\Local\Discord\app-1.0.9273"

# Uninstall
drover.exe --uninstall
```

## Building from Source (Windows)

```powershell
rustup target add x86_64-pc-windows-msvc i686-pc-windows-msvc

cargo build --release -p drover-dll --target x86_64-pc-windows-msvc
cargo build --release -p drover-dll --target i686-pc-windows-msvc

$env:DROVER_DLL_X64 = "target\x86_64-pc-windows-msvc\release\drover_dll.dll"
$env:DROVER_DLL_X86 = "target\i686-pc-windows-msvc\release\drover_dll.dll"
cargo build --release -p drover --target x86_64-pc-windows-msvc
```

Output binary: `target\x86_64-pc-windows-msvc\release\drover.exe`.
