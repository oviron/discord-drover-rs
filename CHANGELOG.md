# Changelog

## v1.1.0

Brings over what hdrover/discord-drover v0.10 and v0.11 do better.

- **Voice, video and screen sharing through the proxy**: the new checkbox in the window, `--udp` on the command line or `proxy-udp = 1` in `drover.ini` relays Discord's UDP through a SOCKS5 proxy (`UDP ASSOCIATE`). Off by default. While it is on, nothing is sent directly: if the proxy is down or has no UDP support, calls do not connect.
- **Discord Phoenix and the new updater**: Phoenix loads libraries from System32 only, so `CoreMessaging.dll` in its folder was not enough. Drover now takes the place of the root `Discord.exe` (the original is kept as `Discord_orig.exe`), loads itself into Discord, its updater and `discord_media.exe`, and stays in place when Discord updates itself. Uninstalling restores the original.
- **SOCKS5 for everything that only knows HTTP proxies**: the translation of `CONNECT` now also covers Phoenix and the updater, short and non-blocking reads, and refused connections.
- HTTP proxies with a login work for programs that send their request with `send`, and with special characters in the login or password.
- Voice bypass packets are sent before the actual IP discovery, also when it goes out with `WSASendMsg` or long after the socket was opened.
- `--proxy-server` is passed only to the classic client and is no longer lost behind a `--` argument.
- An unusable `proxy` value in `drover.ini` now blocks the connection instead of letting Discord connect directly.
- `--dir` takes the Discord root folder (an `app-*` or `phoenix-*` folder inside it still works). Files of earlier versions are cleaned up during installation; run **Install** once after updating.

## v1.0.1

- **Pareto binary size optimization**:
  - Switched `drover-dll` from `minhook` (which pulled `tracing` and `log` into both DLLs) to raw `minhook-sys` bindings.
  - Compressed the embedded `x64` and `x86` hook DLLs inside `drover.exe` with `miniz_oxide` (deflate level 10) and decompress lazily on demand.
  - Switched workspace release profile to `opt-level = "z"`.
- **Documentation**:
  - Rewrote `README.md` with badges, architecture overview, GUI/CLI examples, troubleshooting, build instructions, and full credits to `hdrover/discord-drover` and community PR authors (#84, #86, #87, #89).
