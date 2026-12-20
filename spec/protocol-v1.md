# MetaBridge Binary Wire Protocol v1 (`MBP/1`)

This specification is the single source of truth shared across:
- `crates/metabridge-protocol` (Rust codec)
- `crates/metabridge-dll` (MetaTrader 4/5 `cdylib` bridge)
- `crates/metabridge-client` (Rust async Tokio client)
- `mql/` (MQL5 and MQL4 Expert Advisors)
- `mojo/` (Phase 2 native Mojo 1.x client with POSIX sockets + SIMD)

---

## 1. Endianness & Primitive Types

All multi-byte integers and IEEE 754 floats are encoded in **Little-Endian (LE)**:
- `u8`, `u16`, `u32`, `u64`, `i32`, `i64`
- `f64` (IEEE 754 binary64, LE)
- `bool`: `u8` (`0 = false`, `1 = true`)
- `str`: `len: u16` followed by `len` raw UTF-8 bytes (no NUL terminator)

---

## 2. Frame Layout (16-Byte Fixed Header)

Every message on the TCP stream (or future Named Pipe / Unix Socket) consists of a
16-byte naturally aligned header followed by `payload_len` bytes:

```text
Offset  Size  Field        Type   Description
------  ----  -----------  -----  --------------------------------------------------
0       2     magic        [u8;2] ASCII "MT" (bytes 0x4D, 0x54)
2       1     version      u8     Protocol version = 1
3       1     msg_type     u8     1=Request, 2=Response, 3=Event, 4=Heartbeat, 5=Error
4       2     opcode       u16    Operation code (LE)
6       2     flags        u16    Bitfield (bit 0 = 0x0001: IS_MT5)
8       4     request_id   u32    Client correlation ID (0 for server-push Event)
12      4     payload_len  u32    Payload byte count (max 16 MiB = 16_777_216)
16      N     payload      [u8;N] Opcode-specific LE binary payload
```

---

## 3. Opcodes

| Opcode | Name | MsgType | Handled By |
| :--- | :--- | :--- | :--- |
| `0x0001` | `Handshake` | Request / Response | DLL I/O thread |
| `0x0002` | `Ping` | Heartbeat (Req / Resp) | DLL I/O thread (`mode=0`) or EA (`mode=1`) |
| `0x0100` | `GetAccountInfo` | Request / Response | EA |
| `0x0101` | `GetTerminalInfo` | Request / Response | EA |
| `0x0200` | `GetSymbolInfo` | Request / Response | EA |
| `0x0201` | `GetLastTick` | Request / Response | EA |
| `0x0202` | `CopyRates` | Request / Response (SoA) | EA + DLL SoA encoder |
| `0x0203` | `SubscribeTicks` | Request / Response | DLL subscription table + EA MarketWatch sync |
| `0x0210` | `TickEvent` | Event (`request_id = 0`) | EA -> DLL fan-out |
| `0x0300` | `GetPositions` | Request / Response | EA |
| `0x0301` | `GetPendingOrders` | Request / Response | EA |
| `0x0302` | `SendOrder` | Request / Response | EA |
| `0x0303` | `ModifyOrder` | Request / Response | EA |
| `0x0304` | `ClosePosition` | Request / Response | EA |
| `0x0305` | `CancelOrder` | Request / Response | EA |

---

## 4. Struct-of-Arrays (SoA) Layout for `CopyRates` (`0x0202`)

```text
count:        u32
flags:        u32          (reserved = 0)
times_msc:    [i64; count] (Unix epoch milliseconds, LE)
opens:        [f64; count] (LE)
highs:        [f64; count] (LE)
lows:         [f64; count] (LE)
closes:       [f64; count] (LE)
tick_volumes: [i64; count] (LE)
spreads:      [i32; count] (LE)
```

Contiguous columns allow zero-copy SIMD vectorization in Mojo (`SIMD[DType.float64, W]`)
and auto-vectorization in Rust slices (`&[f64]`) without AoS strided gathers.

---

## 5. Error Payload (`msg_type = 5`)

```text
code:           i32   (ErrorCode enum)
broker_retcode: i32   (MT5 TRADE_RETCODE_* or MT4 GetLastError(), 0 if N/A)
message:        str   (Human-readable UTF-8 detail)
```

### Standard `ErrorCode` Values
- `1`: `AuthFailed`
- `2`: `UnsupportedOpcode`
- `3`: `UnsupportedOnPlatform`
- `4`: `InvalidPayload`
- `5`: `BrokerRejected`
- `6`: `Internal`
- `7`: `NotConnected`
- `8`: `Busy`
- `9`: `Timeout`
- `10`: `SymbolNotFound`
