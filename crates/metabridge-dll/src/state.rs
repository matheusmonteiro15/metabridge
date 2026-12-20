use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use crossbeam_channel::{Receiver, Sender, bounded};
use metabridge_protocol::{ErrorCode, Opcode, Platform, TerminalCapabilities, Tick};
use mio::Waker;

/// Maximum queued commands waiting for the MQL EA main thread to poll.
pub const CMD_QUEUE_CAPACITY: usize = 1024;
/// Maximum queued outbound responses/events from MQL waiting for the `mio` I/O thread.
pub const OUTBOUND_QUEUE_CAPACITY: usize = 4096;

/// Command routed from an external TCP client to the MQL EA main thread.
#[derive(Debug)]
pub struct InboundCommand {
    pub internal_req_id: u32,
    pub opcode: Opcode,
    pub payload: Vec<u8>,
}

/// Message pushed by the MQL EA main thread back to the `mio` I/O thread.
#[derive(Debug)]
pub enum OutboundMessage {
    Reply {
        internal_req_id: u32,
        opcode: Opcode,
        payload: Vec<u8>,
    },
    Error {
        internal_req_id: u32,
        opcode: Opcode,
        code: ErrorCode,
        broker_retcode: i32,
        message: String,
    },
    Tick(Tick),
}

/// Configuration captured at `bridge_start`.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub auth_token: String,
    pub capabilities: TerminalCapabilities,
}

impl BridgeConfig {
    pub fn header_flags(&self) -> u16 {
        if self.capabilities.platform == Platform::Mt5 {
            metabridge_protocol::FLAG_IS_MT5
        } else {
            0
        }
    }
}

/// Lock-free / low-contention handle shared between FFI entrypoints and the `mio` I/O thread.
pub struct BridgeShared {
    pub cmd_rx: Receiver<InboundCommand>,
    pub outbound_tx: Sender<OutboundMessage>,
    pub waker: Waker,
    pub shutdown: AtomicBool,
    pub bound_port: u16,
    pub client_count: AtomicUsize,
    pub subscriptions_version: AtomicU32,
    pub subscribed_symbols: RwLock<Vec<String>>,
}

/// Channels owned exclusively by the `mio` I/O thread.
pub struct IoChannels {
    pub cmd_tx: Sender<InboundCommand>,
    pub outbound_rx: Receiver<OutboundMessage>,
}

pub fn create_shared_state(waker: Waker, bound_port: u16) -> (Arc<BridgeShared>, IoChannels) {
    let (cmd_tx, cmd_rx) = bounded(CMD_QUEUE_CAPACITY);
    let (outbound_tx, outbound_rx) = bounded(OUTBOUND_QUEUE_CAPACITY);

    let shared = Arc::new(BridgeShared {
        cmd_rx,
        outbound_tx,
        waker,
        shutdown: AtomicBool::new(false),
        bound_port,
        client_count: AtomicUsize::new(0),
        subscriptions_version: AtomicU32::new(0),
        subscribed_symbols: RwLock::new(Vec::new()),
    });

    (
        shared,
        IoChannels {
            cmd_tx,
            outbound_rx,
        },
    )
}

impl BridgeShared {
    pub fn update_subscribed_symbols(&self, mut symbols: Vec<String>) {
        symbols.sort();
        symbols.dedup();
        if let Ok(mut guard) = self.subscribed_symbols.write()
            && *guard != symbols
        {
            *guard = symbols;
            self.subscriptions_version.fetch_add(1, Ordering::Release);
        }
    }

    pub fn wake_io(&self) {
        let _ = self.waker.wake();
    }
}
