# Changelog

## v0.1.1

- **Pareto binary size optimization**:
  - Switched `drover-dll` from `minhook` (which pulled `tracing` and `log` into both DLLs) to raw `minhook-sys` bindings.
  - Compressed the embedded `x64` and `x86` hook DLLs inside `drover.exe` with `miniz_oxide` (deflate level 10) and decompress lazily on demand.
  - Switched workspace release profile to `opt-level = "z"`.
- **Documentation**:
  - Rewrote `README.md` with badges, architecture overview, GUI/CLI examples, troubleshooting, build instructions, and full credits to `hdrover/discord-drover` and community PR authors (#84, #86, #87, #89).
