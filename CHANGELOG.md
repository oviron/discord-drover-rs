# Changelog

All notable changes to this project are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [1.1.1] - 2026-12-31

### Added

- Russian README, a screenshot of the window and a comparison with the fork of the original.

### Changed

- Built with `windows-sys` 0.101 instead of 0.59.

### Fixed

- `Cargo.lock` is in the repository and releases are built with `--locked`, so a tag always builds with the same dependencies.

## [1.1.0] - 2026-12-30

Brings over what hdrover/discord-drover v0.10 and v0.11 do better. Files of earlier versions are cleaned up during installation: run **Install** once after updating.

### Added

- **Voice, video and screen sharing through the proxy**: the new checkbox in the window, `--udp` on the command line or `proxy-udp = 1` in `drover.ini` relays Discord's UDP through a SOCKS5 proxy (`UDP ASSOCIATE`). Off by default. While it is on, nothing is sent directly: if the proxy is down or has no UDP support, calls do not connect.
- **Launcher for Discord Phoenix and the new updater**: Phoenix loads libraries from System32 only, so `CoreMessaging.dll` in its folder was not enough. Drover now takes the place of the root `Discord.exe` (the original is kept as `Discord_orig.exe`), loads itself into Discord, its updater and `discord_media.exe`, and stays in place when Discord updates itself. Uninstalling restores the original.

### Changed

- The translation of `CONNECT` for SOCKS5 proxies now also covers Phoenix and the updater, short and non-blocking reads, and refused connections.
- A `proxy` value in `drover.ini` that cannot be parsed now blocks the connection instead of letting Discord connect directly. An empty or missing value still means no proxy.
- `--dir` takes the Discord root folder. An `app-*` or `phoenix-*` folder inside it still works.

### Fixed

- HTTP proxies with a login work for programs that send their request with `send`, and with special characters in the login or password.
- Voice bypass packets are sent before the actual IP discovery, also when it goes out with `WSASendMsg` or long after the socket was opened.
- `--proxy-server` is passed only to the classic client and is no longer lost behind a `--` argument.

## [1.0.1] - 2026-12-15

### Changed

- `drover.exe` is smaller, 394 KB instead of 544 KB: the embedded DLLs are compressed and unpacked when needed, `drover-dll` uses `minhook-sys` directly instead of `minhook` with its logging dependencies, and the release profile optimizes for size.
- README rewritten: overview, window and command line examples, troubleshooting, build instructions and credits.

## [1.0.0] - 2026-12-15

First release: a Rust rewrite of [hdrover/discord-drover](https://github.com/hdrover/discord-drover) in a single `drover.exe`.

### Added

- HTTP and SOCKS5 proxies for Discord's TCP traffic, and Direct mode, which only helps with blocked voice chat.
- A window, and a command line with `--install`, `--uninstall`, `--proxy`, `--direct` and `--dir`.
- DLLs for 64-bit and 32-bit Discord in one file; the right one is chosen for each Discord folder.
- The proxy for the updater of Discord 1.0.9273 and later.

[Unreleased]: https://github.com/oviron/discord-drover-rs/compare/v1.1.1...HEAD
[1.1.1]: https://github.com/oviron/discord-drover-rs/compare/v1.1.0...v1.1.1
[1.1.0]: https://github.com/oviron/discord-drover-rs/compare/v1.0.1...v1.1.0
[1.0.1]: https://github.com/oviron/discord-drover-rs/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/oviron/discord-drover-rs/releases/tag/v1.0.0
