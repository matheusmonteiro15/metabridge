# Changelog

All notable changes to MetaBridge are documented in this file.

## [Unreleased]

### Fixed
- **MT4 Expert Advisor (`MetaBridgeEA.mq4`)**:
  - Added `RefreshRates()` and `NormalizeDouble()` on execution prices, SL, and TP across `HandleSendOrder`, `HandleModifyOrder`, and `HandleClosePosition` for stricter broker price precision compliance.
  - Added bounded retry (`10 × 50 ms`) and `MB_EC_BUSY` error reporting in `HandleCopyRates` for MT4's asynchronous history download errors (`4066` / `4073`) when querying unopened timeframes.

### Docs
- Added live-verified MetaTrader 4 (32-bit) Rust and Mojo benchmarks and MT4 quick-start port instructions to `README.md`.

## [0.1.0] - 2026-12-19

### Added
- **Binary Wire Protocol v1 (`metabridge-protocol`)**: Zero-dependency Little-Endian framing (16-byte aligned header), incremental `FrameDecoder` safe against TCP fragmentation, full trading/market-data opcode set, and Struct-of-Arrays (SoA) `RatesBatch` encoding.
- **Standalone Bridge DLL (`metabridge-dll`)**: Single-threaded `mio` TCP server with bounded `crossbeam-channel` queues, optional RAII `timeBeginPeriod(1)` (`winmm.dll`) + condvar event-driven wake-up (`bridge_poll_cmd_wait`) delivering `< 1 ms` median EA RTT, safe synchronous `FreeLibrary` teardown, and standalone static-CRT builds for both MT5 64-bit (`x86_64`, ~366 KB) and MT4 32-bit (`i686`, ~339 KB) with 14 clean undecorated exports.
- **Cross-Platform Async Rust Client (`metabridge-client`)**: OS-agnostic `tokio` client (Linux, macOS, Windows) with multiplexed `request_id` correlation, broadcast tick streaming, platform capability checks, `basic_mt5` and `demo_order_lifecycle` examples, and end-to-end integration tests.
- **Original Expert Advisors (`mql/`)**: Shared `MetaBridgeFFI.mqh` / `MetaBridgeCodec.mqh` plus full `MetaBridgeEA.mq5` (MT5) and `MetaBridgeEA.mq4` (MT4) under dual MIT / Apache-2.0.
- **Native Mojo 1.3 Client (`mojo/`)**: Pure Mojo client over native POSIX `libc` sockets (`std.ffi.external_call`, zero Python/GIL) with AVX2/FMA `SIMD[DType.float64, W]` indicators directly on SoA `CopyRates` buffers.
