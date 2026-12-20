//! Standalone MetaTrader 4 (32-bit) & MetaTrader 5 (64-bit) bridge DLL (`cdylib`).
//!
//! All exported FFI entrypoints use `extern "system"` (stdcall on x86/MT4, Win64 on x64/MT5)
//! and catch panics at the FFI boundary so MetaTrader never unwinds across foreign frames.

mod server;
mod state;

use std::net::SocketAddr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(u_period: u32) -> u32;
    fn timeEndPeriod(u_period: u32) -> u32;
}

const MAX_EVENT_WAIT_US: u32 = 10_000;

struct HighResTimerGuard {
    active: bool,
}

impl HighResTimerGuard {
    fn new() -> Self {
        Self { active: false }
    }

    fn set(&mut self, enable: bool) -> i32 {
        if enable == self.active {
            return STATUS_OK;
        }
        #[cfg(windows)]
        {
            let rc = unsafe {
                if enable {
                    timeBeginPeriod(1)
                } else {
                    timeEndPeriod(1)
                }
            };
            if rc != 0 {
                return ERR_IO_INIT;
            }
        }
        self.active = enable;
        STATUS_OK
    }
}

impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        if self.active {
            #[cfg(windows)]
            unsafe {
                let _ = timeEndPeriod(1);
            }
            self.active = false;
        }
    }
}

use metabridge_protocol::{
    ErrorCode, MarginMode, Opcode, PROTOCOL_VERSION, Platform, TerminalCapabilities, Tick,
    TimestampPrecision, encode_rates_slices,
};
use mio::net::TcpListener;
use mio::{Interest, Poll, Waker};

use crate::server::{LISTENER_TOKEN, WAKER_TOKEN, run_event_loop};
use crate::state::{BridgeConfig, BridgeShared, OutboundMessage, create_shared_state};

// Standardized FFI status / error codes returned to MQL4/MQL5.
pub const STATUS_OK: i32 = 0;
pub const STATUS_HAS_CMD: i32 = 1;
pub const ERR_ALREADY_STARTED: i32 = -1;
pub const ERR_NOT_STARTED: i32 = -2;
pub const ERR_BIND_FAILED: i32 = -3;
pub const ERR_INVALID_ARG: i32 = -4;
pub const ERR_BUFFER_TOO_SMALL: i32 = -5;
pub const ERR_QUEUE_FULL: i32 = -6;
pub const ERR_IO_INIT: i32 = -7;
pub const ERR_PANIC: i32 = -99;

struct RunningBridge {
    shared: Arc<BridgeShared>,
    thread: Option<JoinHandle<()>>,
    high_res_timer: HighResTimerGuard,
}

static SHARED: OnceLock<RwLock<Option<Arc<BridgeShared>>>> = OnceLock::new();
static LIFECYCLE: OnceLock<Mutex<Option<RunningBridge>>> = OnceLock::new();

fn shared_lock() -> &'static RwLock<Option<Arc<BridgeShared>>> {
    SHARED.get_or_init(|| RwLock::new(None))
}

fn lifecycle_lock() -> &'static Mutex<Option<RunningBridge>> {
    LIFECYCLE.get_or_init(|| Mutex::new(None))
}

fn get_shared() -> Option<Arc<BridgeShared>> {
    shared_lock().read().ok()?.clone()
}

fn ffi_guard<F: FnOnce() -> i32>(f: F) -> i32 {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or(ERR_PANIC)
}

unsafe fn read_utf8_arg(ptr: *const u8, len: i32) -> Result<String, i32> {
    if len <= 0 {
        return Ok(String::new());
    }
    if ptr.is_null() {
        return Err(ERR_INVALID_ARG);
    }
    let bytes = unsafe { slice::from_raw_parts(ptr, len as usize) };
    // Strip trailing NUL bytes if MQL passed StringToCharArray including terminator.
    let trimmed = match bytes.iter().position(|&b| b == 0) {
        Some(idx) => &bytes[..idx],
        None => bytes,
    };
    std::str::from_utf8(trimmed)
        .map(ToOwned::to_owned)
        .map_err(|_| ERR_INVALID_ARG)
}

/// Starts the single-threaded `mio` TCP bridge server.
///
/// Binds synchronously before returning so errors are immediately visible in `OnInit()`.
/// Passing `port = 0` lets the OS pick an ephemeral port (query via [`bridge_bound_port`]).
///
/// # Safety
/// - If `host_len > 0`, `host_utf8` must point to at least `host_len` readable bytes.
/// - If `token_len > 0`, `token_utf8` must point to at least `token_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn bridge_start(
    host_utf8: *const u8,
    host_len: i32,
    port: u16,
    token_utf8: *const u8,
    token_len: i32,
    platform_id: u8,
    margin_mode: u8,
    terminal_build: u32,
    capabilities_flags: u32,
) -> i32 {
    ffi_guard(|| {
        let mut guard = match lifecycle_lock().lock() {
            Ok(g) => g,
            Err(_) => return ERR_IO_INIT,
        };
        if guard.is_some() {
            return ERR_ALREADY_STARTED;
        }

        let host = match unsafe { read_utf8_arg(host_utf8, host_len) } {
            Ok(s) if !s.is_empty() => s,
            Ok(_) => "127.0.0.1".to_owned(),
            Err(code) => return code,
        };

        let auth_token = match unsafe { read_utf8_arg(token_utf8, token_len) } {
            Ok(s) => s,
            Err(code) => return code,
        };

        let platform = match Platform::from_u8(platform_id) {
            Ok(p) => p,
            Err(_) => return ERR_INVALID_ARG,
        };
        let margin_mode = MarginMode::from_u8(margin_mode).unwrap_or(MarginMode::Unknown);
        let timestamp_precision = if platform == Platform::Mt5 {
            TimestampPrecision::Millisecond
        } else {
            TimestampPrecision::Second
        };

        let addr: SocketAddr = match format!("{host}:{port}").parse() {
            Ok(a) => a,
            Err(_) => return ERR_INVALID_ARG,
        };

        let poll = match Poll::new() {
            Ok(p) => p,
            Err(_) => return ERR_IO_INIT,
        };
        let waker = match Waker::new(poll.registry(), WAKER_TOKEN) {
            Ok(w) => w,
            Err(_) => return ERR_IO_INIT,
        };
        let mut listener = match TcpListener::bind(addr) {
            Ok(l) => l,
            Err(_) => return ERR_BIND_FAILED,
        };
        let bound_port = match listener.local_addr() {
            Ok(a) => a.port(),
            Err(_) => return ERR_BIND_FAILED,
        };
        if poll
            .registry()
            .register(&mut listener, LISTENER_TOKEN, Interest::READABLE)
            .is_err()
        {
            return ERR_IO_INIT;
        }

        let config = BridgeConfig {
            auth_token,
            capabilities: TerminalCapabilities {
                protocol_version: PROTOCOL_VERSION,
                platform,
                margin_mode,
                timestamp_precision,
                capabilities_flags,
                terminal_build,
            },
        };

        let (shared, channels) = create_shared_state(waker, bound_port);
        let thread_shared = Arc::clone(&shared);

        let handle = match thread::Builder::new()
            .name("metabridge-io".into())
            .spawn(move || run_event_loop(poll, listener, config, thread_shared, channels))
        {
            Ok(h) => h,
            Err(_) => return ERR_IO_INIT,
        };

        if let Ok(mut s_guard) = shared_lock().write() {
            *s_guard = Some(Arc::clone(&shared));
        }

        *guard = Some(RunningBridge {
            shared,
            thread: Some(handle),
            high_res_timer: HighResTimerGuard::new(),
        });
        STATUS_OK
    })
}

/// Stops the TCP server and synchronously joins the `mio` I/O thread.
///
/// MUST be called from MQL `OnDeinit()` so no background threads outlive `FreeLibrary`.
#[unsafe(no_mangle)]
pub extern "system" fn bridge_stop() -> i32 {
    ffi_guard(|| {
        let running = {
            let mut guard = match lifecycle_lock().lock() {
                Ok(g) => g,
                Err(_) => return ERR_IO_INIT,
            };
            guard.take()
        };

        if let Ok(mut s_guard) = shared_lock().write() {
            *s_guard = None;
        }

        let Some(mut bridge) = running else {
            return STATUS_OK;
        };

        bridge.shared.shutdown.store(true, Ordering::Release);
        bridge.shared.wake_io();

        if let Some(handle) = bridge.thread.take() {
            let _ = handle.join();
        }
        STATUS_OK
    })
}

/// Returns `1` if the bridge is running, `0` otherwise.
#[unsafe(no_mangle)]
pub extern "system" fn bridge_is_running() -> i32 {
    ffi_guard(|| i32::from(get_shared().is_some()))
}

/// Returns the bound TCP port (`1..=65535`), or `ERR_NOT_STARTED` if stopped.
#[unsafe(no_mangle)]
pub extern "system" fn bridge_bound_port() -> i32 {
    ffi_guard(|| match get_shared() {
        Some(s) => s.bound_port as i32,
        None => ERR_NOT_STARTED,
    })
}

/// Returns the number of currently authenticated TCP clients.
#[unsafe(no_mangle)]
pub extern "system" fn bridge_client_count() -> i32 {
    ffi_guard(|| match get_shared() {
        Some(s) => s.client_count.load(Ordering::Acquire) as i32,
        None => 0,
    })
}

/// Optionally enables (`enable != 0`) or disables (`enable == 0`) 1 ms Windows multimedia timer
/// resolution via `timeBeginPeriod(1)` so MQL's `EventSetMillisecondTimer(1)` wakes at ~1 ms
/// instead of the default 15.6 ms system tick.
///
/// Automatically balanced with `timeEndPeriod(1)` inside [`bridge_stop`].
#[unsafe(no_mangle)]
pub extern "system" fn bridge_set_high_res_timer(enable: i32) -> i32 {
    ffi_guard(|| {
        let mut guard = match lifecycle_lock().lock() {
            Ok(g) => g,
            Err(_) => return ERR_IO_INIT,
        };
        let Some(bridge) = guard.as_mut() else {
            return ERR_NOT_STARTED;
        };
        bridge.high_res_timer.set(enable != 0)
    })
}

unsafe fn write_polled_cmd(
    shared: &BridgeShared,
    cmd: crate::state::InboundCommand,
    out_req_id: *mut u32,
    out_opcode: *mut u16,
    out_buf: *mut u8,
    out_cap: i32,
    out_payload_len: *mut i32,
) -> i32 {
    let len = cmd.payload.len();
    if len > out_cap as usize || (len > 0 && out_buf.is_null()) {
        // Auto-reply with Internal error so the client does not hang waiting for a dropped command.
        let _ = shared.outbound_tx.try_send(OutboundMessage::Error {
            internal_req_id: cmd.internal_req_id,
            opcode: cmd.opcode,
            code: ErrorCode::Internal,
            broker_retcode: 0,
            message: format!("EA poll buffer too small: needed {len} bytes, cap {out_cap}"),
        });
        shared.wake_io();
        unsafe {
            *out_payload_len = len as i32;
        }
        return ERR_BUFFER_TOO_SMALL;
    }

    unsafe {
        *out_req_id = cmd.internal_req_id;
        *out_opcode = cmd.opcode.as_u16();
        *out_payload_len = len as i32;
        if len > 0 {
            std::ptr::copy_nonoverlapping(cmd.payload.as_ptr(), out_buf, len);
        }
    }
    STATUS_HAS_CMD
}

/// Non-blocking poll for the next client command on the MQL EA main thread.
///
/// Return values:
/// - `1` (`STATUS_HAS_CMD`): command written into out parameters
/// - `0` (`STATUS_OK`): queue empty
/// - `< 0`: error code (`ERR_NOT_STARTED`, `ERR_INVALID_ARG`, `ERR_BUFFER_TOO_SMALL`)
///
/// # Safety
/// - `out_req_id`, `out_opcode`, and `out_payload_len` must be valid, aligned writable pointers.
/// - If `out_cap > 0`, `out_buf` must point to at least `out_cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn bridge_poll_cmd(
    out_req_id: *mut u32,
    out_opcode: *mut u16,
    out_buf: *mut u8,
    out_cap: i32,
    out_payload_len: *mut i32,
) -> i32 {
    unsafe { bridge_poll_cmd_wait(out_req_id, out_opcode, out_buf, out_cap, out_payload_len, 0) }
}

/// Event-driven poll for the next client command on the MQL EA main thread.
///
/// Performs a zero-overhead non-blocking `try_recv` first. If the queue is empty, `timeout_us > 0`,
/// and at least one authenticated client is connected, parks on the channel condvar for up to
/// `min(timeout_us, 10_000)` microseconds — waking immediately (~20-50 µs) when `mio` enqueues a
/// command with zero CPU spin.
///
/// # Safety
/// - `out_req_id`, `out_opcode`, and `out_payload_len` must be valid, aligned writable pointers.
/// - If `out_cap > 0`, `out_buf` must point to at least `out_cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn bridge_poll_cmd_wait(
    out_req_id: *mut u32,
    out_opcode: *mut u16,
    out_buf: *mut u8,
    out_cap: i32,
    out_payload_len: *mut i32,
    timeout_us: u32,
) -> i32 {
    ffi_guard(|| {
        if out_req_id.is_null() || out_opcode.is_null() || out_payload_len.is_null() || out_cap < 0
        {
            return ERR_INVALID_ARG;
        }
        let Some(shared) = get_shared() else {
            return ERR_NOT_STARTED;
        };

        if let Ok(cmd) = shared.cmd_rx.try_recv() {
            return unsafe {
                write_polled_cmd(
                    &shared,
                    cmd,
                    out_req_id,
                    out_opcode,
                    out_buf,
                    out_cap,
                    out_payload_len,
                )
            };
        }

        if timeout_us > 0
            && shared.client_count.load(Ordering::Relaxed) > 0
            && !shared.shutdown.load(Ordering::Acquire)
        {
            let clamped = Duration::from_micros(u64::from(timeout_us.min(MAX_EVENT_WAIT_US)));
            if let Ok(cmd) = shared.cmd_rx.recv_timeout(clamped) {
                return unsafe {
                    write_polled_cmd(
                        &shared,
                        cmd,
                        out_req_id,
                        out_opcode,
                        out_buf,
                        out_cap,
                        out_payload_len,
                    )
                };
            }
        }

        unsafe {
            *out_payload_len = 0;
        }
        STATUS_OK
    })
}

/// Sends a raw binary response payload for a previously polled `req_id`.
///
/// # Safety
/// - If `payload_len > 0`, `payload` must point to at least `payload_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn bridge_send_reply(
    req_id: u32,
    opcode: u16,
    payload: *const u8,
    payload_len: i32,
) -> i32 {
    ffi_guard(|| {
        if payload_len < 0 || (payload_len > 0 && payload.is_null()) {
            return ERR_INVALID_ARG;
        }
        let Ok(op) = Opcode::from_u16(opcode) else {
            return ERR_INVALID_ARG;
        };
        let Some(shared) = get_shared() else {
            return ERR_NOT_STARTED;
        };

        let bytes = if payload_len > 0 {
            unsafe { slice::from_raw_parts(payload, payload_len as usize) }.to_vec()
        } else {
            Vec::new()
        };

        match shared.outbound_tx.try_send(OutboundMessage::Reply {
            internal_req_id: req_id,
            opcode: op,
            payload: bytes,
        }) {
            Ok(()) => {
                shared.wake_io();
                STATUS_OK
            }
            Err(_) => ERR_QUEUE_FULL,
        }
    })
}

/// Sends a structured `MsgType::Error` response for a previously polled `req_id`.
///
/// # Safety
/// - If `msg_len > 0`, `msg_utf8` must point to at least `msg_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn bridge_send_error(
    req_id: u32,
    opcode: u16,
    error_code: i32,
    broker_retcode: i32,
    msg_utf8: *const u8,
    msg_len: i32,
) -> i32 {
    ffi_guard(|| {
        let Ok(op) = Opcode::from_u16(opcode) else {
            return ERR_INVALID_ARG;
        };
        let message = match unsafe { read_utf8_arg(msg_utf8, msg_len) } {
            Ok(s) => s,
            Err(code) => return code,
        };
        let Some(shared) = get_shared() else {
            return ERR_NOT_STARTED;
        };

        match shared.outbound_tx.try_send(OutboundMessage::Error {
            internal_req_id: req_id,
            opcode: op,
            code: ErrorCode::from_i32(error_code),
            broker_retcode,
            message,
        }) {
            Ok(()) => {
                shared.wake_io();
                STATUS_OK
            }
            Err(_) => ERR_QUEUE_FULL,
        }
    })
}

/// Fast path for `CopyRates`: accepts contiguous MQL arrays and encodes the SoA wire payload in Rust.
///
/// When `times_are_msc == 0`, `times` are treated as Unix epoch seconds (MQL `datetime`) and
/// multiplied by `1000` into canonical `times_msc`.
///
/// # Safety
/// - If `count > 0`, each array pointer (`times`, `opens`, `highs`, `lows`, `closes`, `tick_vols`,
///   `spreads`) must be aligned and point to at least `count` initialized elements.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn bridge_reply_rates(
    req_id: u32,
    times: *const i64,
    opens: *const f64,
    highs: *const f64,
    lows: *const f64,
    closes: *const f64,
    tick_vols: *const i64,
    spreads: *const i32,
    count: i32,
    times_are_msc: i32,
) -> i32 {
    ffi_guard(|| {
        if count < 0 {
            return ERR_INVALID_ARG;
        }
        let Some(shared) = get_shared() else {
            return ERR_NOT_STARTED;
        };
        let n = count as usize;

        let payload = if n == 0 {
            match encode_rates_slices(0, &[], &[], &[], &[], &[], &[], &[]) {
                Ok(b) => b,
                Err(_) => return ERR_INVALID_ARG,
            }
        } else {
            if times.is_null()
                || opens.is_null()
                || highs.is_null()
                || lows.is_null()
                || closes.is_null()
                || tick_vols.is_null()
                || spreads.is_null()
            {
                return ERR_INVALID_ARG;
            }
            let raw_times = unsafe { slice::from_raw_parts(times, n) };
            let opens_s = unsafe { slice::from_raw_parts(opens, n) };
            let highs_s = unsafe { slice::from_raw_parts(highs, n) };
            let lows_s = unsafe { slice::from_raw_parts(lows, n) };
            let closes_s = unsafe { slice::from_raw_parts(closes, n) };
            let vols_s = unsafe { slice::from_raw_parts(tick_vols, n) };
            let spreads_s = unsafe { slice::from_raw_parts(spreads, n) };

            let converted: Vec<i64>;
            let times_msc = if times_are_msc != 0 {
                raw_times
            } else {
                converted = raw_times.iter().map(|&t| t.saturating_mul(1000)).collect();
                &converted
            };

            match encode_rates_slices(
                0, times_msc, opens_s, highs_s, lows_s, closes_s, vols_s, spreads_s,
            ) {
                Ok(b) => b,
                Err(_) => return ERR_INVALID_ARG,
            }
        };

        match shared.outbound_tx.try_send(OutboundMessage::Reply {
            internal_req_id: req_id,
            opcode: Opcode::CopyRates,
            payload,
        }) {
            Ok(()) => {
                shared.wake_io();
                STATUS_OK
            }
            Err(_) => ERR_QUEUE_FULL,
        }
    })
}

/// Pushes a live tick event from MQL (`OnTick` / `OnTimer`) to all subscribed TCP clients.
///
/// # Safety
/// - `symbol_utf8` must point to at least `symbol_len` readable UTF-8 bytes when `symbol_len > 0`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn bridge_push_tick(
    symbol_utf8: *const u8,
    symbol_len: i32,
    time_msc: i64,
    bid: f64,
    ask: f64,
    last: f64,
    volume: u64,
    flags: u32,
) -> i32 {
    ffi_guard(|| {
        let symbol = match unsafe { read_utf8_arg(symbol_utf8, symbol_len) } {
            Ok(s) if !s.is_empty() => s,
            _ => return ERR_INVALID_ARG,
        };
        let Some(shared) = get_shared() else {
            return ERR_NOT_STARTED;
        };
        // Fast bail-out if nobody is connected.
        if shared.client_count.load(Ordering::Relaxed) == 0 {
            return STATUS_OK;
        }

        let tick = Tick {
            symbol,
            time_msc,
            bid,
            ask,
            last,
            volume,
            flags,
        };
        match shared.outbound_tx.try_send(OutboundMessage::Tick(tick)) {
            Ok(()) => {
                shared.wake_io();
                STATUS_OK
            }
            Err(_) => ERR_QUEUE_FULL,
        }
    })
}

/// Monotonic version counter incremented whenever the global subscribed symbol set changes.
///
/// MQL checks this O(1) atomic before calling [`bridge_get_subscribed_symbols`].
#[unsafe(no_mangle)]
pub extern "system" fn bridge_subscriptions_version() -> u32 {
    catch_unwind(AssertUnwindSafe(|| match get_shared() {
        Some(s) => s.subscriptions_version.load(Ordering::Acquire),
        None => 0,
    }))
    .unwrap_or(0)
}

/// Writes the newline-separated (`\n`) union of active subscribed symbols as UTF-8 into `out_buf`.
///
/// Returns the number of bytes written (`>= 0`), or a negative error code.
///
/// # Safety
/// - If `out_cap > 0`, `out_buf` must point to at least `out_cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn bridge_get_subscribed_symbols(out_buf: *mut u8, out_cap: i32) -> i32 {
    ffi_guard(|| {
        if out_cap < 0 {
            return ERR_INVALID_ARG;
        }
        let Some(shared) = get_shared() else {
            return ERR_NOT_STARTED;
        };
        let joined = match shared.subscribed_symbols.read() {
            Ok(list) => list.join("\n"),
            Err(_) => return ERR_IO_INIT,
        };
        let bytes = joined.as_bytes();
        if bytes.is_empty() {
            return 0;
        }
        if bytes.len() > out_cap as usize || out_buf.is_null() {
            return ERR_BUFFER_TOO_SMALL;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, bytes.len());
        }
        bytes.len() as i32
    })
}
