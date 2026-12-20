# MetaBridge Native Mojo 1.x Client (Phase 2)

100% native **Mojo 1.x** client for MetaTrader 5 & MetaTrader 4 speaking the
MetaBridge Binary Wire Protocol v1 (`../spec/protocol-v1.md`):

- **Zero Python / Zero GIL**: Native POSIX TCP sockets via `std.ffi.external_call` directly against `libc` (`socket`, `setsockopt(TCP_NODELAY)`, `connect`, `send`, `recv`, `poll`, `close`).
- **SIMD-Native Market Analytics**: Operates directly on the contiguous Struct-of-Arrays (SoA) `CopyRates` buffers (`opens`, `highs`, `lows`, `closes`) using `SIMD[DType.float64, simd_width_of[DType.float64]()]` (AVX2/AVX-512/NEON).
- **WSL2 <-> Windows MT5**: Works seamlessly on Windows 11 via WSL2 (`networkingMode=mirrored` in `%USERPROFILE%\.wslconfig`) connecting directly to `MetaBridgeEA` on `127.0.0.1:5555`.

## Quick Start (Linux / WSL2 / macOS)

```bash
cd mojo
pixi run test       # Run offline protocol codec + SIMD equivalence tests
pixi run basic-mt5  # Connect live to MetaBridgeEA on 127.0.0.1:5555
```
