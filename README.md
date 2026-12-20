# MetaBridge

[![CI](https://github.com/matheusmonteiro15/metabridge/actions/workflows/ci.yml/badge.svg)](https://github.com/matheusmonteiro15/metabridge/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

Open-source, cross-platform algorithmic trading bridge for **MetaTrader 5 (64-bit)** and **MetaTrader 4 (32-bit)** — built from the ground up with low-level systems primitives (no closed-source `_core.pyd`, no legacy C++ `libzmq.dll`, no Python GIL).

## Architecture

| Component | Path | Highlights |
| :--- | :--- | :--- |
| **Wire Protocol (`MBP/1`)** | `crates/metabridge-protocol` | Zero external dependencies, 16-byte aligned Little-Endian header, incremental TCP `FrameDecoder`, Struct-of-Arrays (SoA) `CopyRates` layout ready for SIMD. |
| **Standalone Bridge DLL** | `crates/metabridge-dll` | Single-threaded `mio` TCP server + bounded `crossbeam-channel` queues, optional RAII `timeBeginPeriod(1)` + condvar event-driven wake-up (`< 1 ms` median EA RTT), safe synchronous `FreeLibrary` teardown, static CRT (~366 KB x64 for MT5, ~339 KB x86 for MT4, zero external DLL dependencies). |
| **Async Rust Client** | `crates/metabridge-client` | OS-agnostic (`tokio`) for Linux, macOS, and Windows; multiplexed `request_id` RPCs, real-time broadcast tick streaming, unified MT4/MT5 typed API. |
| **Expert Advisors** | `mql/` | 100% original thin EAs (`MetaBridgeEA.mq5` and `MetaBridgeEA.mq4`) sharing `MetaBridgeFFI.mqh` / `MetaBridgeCodec.mqh`. |
| **Native Mojo 1.x Client** | `mojo/` | Pure Mojo 1.3+ client over POSIX `libc` sockets (`std.ffi.external_call`, zero Python/GIL) + native AVX2/FMA `SIMD[DType.float64, W]` market indicators directly over SoA `CopyRates` columns. |

## Measured Live Benchmarks (Windows 11 + WSL2)

Both **MetaTrader 5 (64-bit, `metabridge_x64.dll`)** and **MetaTrader 4 (32-bit, `metabridge_x86.dll`)** have been live-verified end-to-end against real Demo terminals (Exness) with both the Rust async client and the native Mojo 1.3 Linux client, including full market/pending order lifecycles, Struct-of-Arrays `CopyRates`, and real-time tick streaming:

### MetaTrader 5 (64-bit, port `5555`)
- **Rust Client (Windows native) → MT5 DLL (`mio`) fast-path**: median **`99.3 µs`** (`min 90.2 µs`)
- **Rust Client (Windows native) → MT5 EA round-trip**: median **`858.7 µs`** (`min 255.2 µs`)
- **Mojo 1.3 Client (WSL2 Linux) → Windows MT5 DLL fast-path**: median **`178.4 µs`** (`min 97.3 µs`)
- **Mojo 1.3 Client (WSL2 Linux) → Windows MT5 EA round-trip**: median **`938.6 µs`** (`min 133.6 µs`)
- **Mojo AVX2 SIMD (`4× Float64`) Bollinger(20) on 5,000 real M1 bars**: **`41.1 µs`** vs `119.7 µs` scalar LLVM (**`2.91×` speedup**)

### MetaTrader 4 (32-bit, port `5556`)
- **Rust Client (Windows native) → MT4 DLL (`mio`) fast-path**: median **`343.5 µs`** (`min 141.4 µs`)
- **Rust Client (Windows native) → MT4 EA round-trip**: median **`473.2 µs`** burst / **`824.2 µs`** isolated (`min 223.8 µs`)
- **Mojo 1.3 Client (WSL2 Linux) → Windows MT4**: live handshake (`build 1492`), 200 H1 SoA bars + SIMD indicators (`SMA20`, `RSI14`, `BB`), and real-time POSIX `poll()` tick streaming verified.

## Building from Source

```powershell
# Format, lint, and run unit + end-to-end integration tests
cargo test --workspace

# Build standalone 64-bit DLL for MetaTrader 5
cargo build --release -p metabridge-dll --target x86_64-pc-windows-msvc

# Build standalone 32-bit DLL for MetaTrader 4
rustup target add i686-pc-windows-msvc
cargo build --release -p metabridge-dll --target i686-pc-windows-msvc

# Verify PE export tables (14 undecorated exports, zero external runtime DLLs)
./scripts/verify_pe_exports.ps1 -DllPath target/x86_64-pc-windows-msvc/release/metabridge_dll.dll -ExpectedArch x64
./scripts/verify_pe_exports.ps1 -DllPath target/i686-pc-windows-msvc/release/metabridge_dll.dll -ExpectedArch x86
```

## Installing into MetaTrader 5 / MetaTrader 4

### MetaTrader 5 (64-bit)
1. Copy `metabridge_x64.dll` (from Release or `target/x86_64-pc-windows-msvc/release/metabridge_dll.dll`) to `<MT5 Data Folder>/MQL5/Libraries/metabridge_x64.dll`.
2. Copy `mql/shared/*.mqh` to `<MT5 Data Folder>/MQL5/Include/MetaBridge/`.
3. Copy `mql/mt5/MetaBridgeEA.mq5` to `<MT5 Data Folder>/MQL5/Experts/` and compile in MetaEditor 5.
4. Attach `MetaBridgeEA` to a chart with **Allow DLL imports** and **Algo Trading** enabled.

### MetaTrader 4 (32-bit)
1. Copy `metabridge_x86.dll` (from Release or `target/i686-pc-windows-msvc/release/metabridge_dll.dll`) to `<MT4 Data Folder>/MQL4/Libraries/metabridge_x86.dll`.
2. Copy `mql/shared/*.mqh` to `<MT4 Data Folder>/MQL4/Include/MetaBridge/`.
3. Copy `mql/mt4/MetaBridgeEA.mq4` to `<MT4 Data Folder>/MQL4/Experts/` and compile in MetaEditor 4.
4. Attach `MetaBridgeEA` to a chart with **Allow DLL imports** and **AutoTrading** enabled (default port `5556`).

## Quick Start

### Rust (`metabridge-client`)

```powershell
# Read-only telemetry, SoA CopyRates, and live tick stream (MT5 default: 127.0.0.1:5555)
$env:METABRIDGE_SYMBOL = "BTCUSDm"
cargo run -p metabridge-client --example basic_mt5

# Point the same client at MetaTrader 4 (default port 5556)
$env:METABRIDGE_ADDR = "127.0.0.1:5556"
cargo run -p metabridge-client --example basic_mt5

# Latency benchmark + full order lifecycle (strictly guarded to Demo accounts only)
cargo run -p metabridge-client --example demo_order_lifecycle
```

### Mojo 1.x (`mojo/`)

On Linux, macOS, or Windows 11 via WSL2 (`networkingMode=mirrored` in `%USERPROFILE%\.wslconfig`):

```bash
cd mojo
pixi run test       # Offline MBP/1 codec + SIMD numerical parity tests
pixi run basic-mt5  # Live MT5 telemetry, 5,000-bar SoA SIMD indicators & tick stream
```

## Protocol Specification

See [spec/protocol-v1.md](spec/protocol-v1.md) for the normative `MBP/1` framing and Struct-of-Arrays wire specification.

## License

Dual-licensed under either of:
- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

at your option.
