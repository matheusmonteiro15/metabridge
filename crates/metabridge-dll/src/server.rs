use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{ErrorKind, Read, Write};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use metabridge_protocol::{
    Decode, Encode, ErrorCode, ErrorPayload, Frame, FrameDecoder, HandshakeRequest, MsgType,
    Opcode, PROTOCOL_VERSION, PingMode, PingRequest, PongResponse, SubscribeAction,
    SubscribeTicksRequest, SubscribeTicksResponse, Tick,
};
use mio::net::{TcpListener, TcpStream};
use mio::{Events, Interest, Poll, Token};

use crate::state::{BridgeConfig, BridgeShared, InboundCommand, IoChannels, OutboundMessage};

pub const LISTENER_TOKEN: Token = Token(0);
pub const WAKER_TOKEN: Token = Token(1);
const FIRST_CLIENT_TOKEN: usize = 2;

const MAX_CLIENTS: usize = 64;
const MAX_WRITE_BUF_TICKS: usize = 4 * 1024 * 1024;
const MAX_WRITE_BUF_HARD: usize = 32 * 1024 * 1024;
const POLL_TIMEOUT: Duration = Duration::from_millis(250);

struct ClientConn {
    stream: TcpStream,
    authenticated: bool,
    decoder: FrameDecoder,
    write_buf: Vec<u8>,
    write_offset: usize,
    want_writable: bool,
    subscriptions: HashSet<String>,
}

impl ClientConn {
    fn new(stream: TcpStream) -> Self {
        let _ = stream.set_nodelay(true);
        Self {
            stream,
            authenticated: false,
            decoder: FrameDecoder::new(),
            write_buf: Vec::with_capacity(4096),
            write_offset: 0,
            want_writable: false,
            subscriptions: HashSet::new(),
        }
    }

    fn pending_write_bytes(&self) -> usize {
        self.write_buf.len().saturating_sub(self.write_offset)
    }

    fn enqueue_frame(&mut self, frame: &Frame, is_tick: bool) -> bool {
        let pending = self.pending_write_bytes();
        if is_tick && pending >= MAX_WRITE_BUF_TICKS {
            // Drop real-time tick for slow consumer rather than backpressuring MetaTrader.
            return true;
        }
        if pending >= MAX_WRITE_BUF_HARD {
            return false;
        }
        if self.write_offset == self.write_buf.len() {
            self.write_buf.clear();
            self.write_offset = 0;
        }
        frame.encode_into(&mut self.write_buf);
        true
    }

    fn flush_writes(&mut self) -> Result<(), std::io::Error> {
        while self.write_offset < self.write_buf.len() {
            match self.stream.write(&self.write_buf[self.write_offset..]) {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        ErrorKind::WriteZero,
                        "socket write returned 0 bytes",
                    ));
                }
                Ok(n) => {
                    self.write_offset += n;
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                    break;
                }
                Err(ref e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        if self.write_offset == self.write_buf.len() {
            self.write_buf.clear();
            self.write_offset = 0;
        } else if self.write_offset >= 64 * 1024 {
            self.write_buf.drain(..self.write_offset);
            self.write_offset = 0;
        }
        Ok(())
    }
}

struct PendingRequest {
    client_token: Token,
    client_req_id: u32,
}

pub fn run_event_loop(
    mut poll: Poll,
    mut listener: TcpListener,
    config: BridgeConfig,
    shared: Arc<BridgeShared>,
    channels: IoChannels,
) {
    let mut events = Events::with_capacity(128);
    let mut clients: HashMap<Token, ClientConn> = HashMap::new();
    let mut pending: HashMap<u32, PendingRequest> = HashMap::new();
    let mut next_client_token: usize = FIRST_CLIENT_TOKEN;
    let mut next_internal_req_id: u32 = 1;
    let mut read_scratch = [0u8; 16 * 1024];

    let header_flags = config.header_flags();

    while !shared.shutdown.load(Ordering::Acquire) {
        if let Err(e) = poll.poll(&mut events, Some(POLL_TIMEOUT)) {
            if e.kind() == ErrorKind::Interrupted {
                continue;
            }
            break;
        }

        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }

        let mut disconnected: Vec<Token> = Vec::new();
        let mut subscriptions_dirty = false;

        for event in events.iter() {
            match event.token() {
                LISTENER_TOKEN => loop {
                    match listener.accept() {
                        Ok((mut stream, _addr)) => {
                            if clients.len() >= MAX_CLIENTS {
                                drop(stream);
                                continue;
                            }
                            let token = Token(next_client_token);
                            next_client_token = next_client_token.wrapping_add(1);
                            if next_client_token < FIRST_CLIENT_TOKEN {
                                next_client_token = FIRST_CLIENT_TOKEN;
                            }
                            if poll
                                .registry()
                                .register(&mut stream, token, Interest::READABLE)
                                .is_ok()
                            {
                                clients.insert(token, ClientConn::new(stream));
                            }
                        }
                        Err(ref e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(ref e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                },
                WAKER_TOKEN => {
                    // Drained unconditionally below on every iteration.
                }
                token => {
                    let Some(conn) = clients.get_mut(&token) else {
                        continue;
                    };

                    if event.is_readable() {
                        let mut alive = true;
                        loop {
                            match conn.stream.read(&mut read_scratch) {
                                Ok(0) => {
                                    alive = false;
                                    break;
                                }
                                Ok(n) => {
                                    conn.decoder.push_bytes(&read_scratch[..n]);
                                }
                                Err(ref e) if e.kind() == ErrorKind::WouldBlock => break,
                                Err(ref e) if e.kind() == ErrorKind::Interrupted => continue,
                                Err(_) => {
                                    alive = false;
                                    break;
                                }
                            }
                        }

                        if !alive {
                            disconnected.push(token);
                            continue;
                        }

                        // Decode all complete frames received from this client.
                        loop {
                            match conn.decoder.next_frame() {
                                Ok(Some(frame)) => {
                                    let keep = handle_client_frame(
                                        token,
                                        conn,
                                        frame,
                                        &config,
                                        header_flags,
                                        &channels,
                                        &mut pending,
                                        &mut next_internal_req_id,
                                        &mut subscriptions_dirty,
                                    );
                                    if !keep {
                                        disconnected.push(token);
                                        break;
                                    }
                                }
                                Ok(None) => break,
                                Err(err) => {
                                    let _ = send_error_frame(
                                        conn,
                                        Opcode::Handshake,
                                        header_flags,
                                        0,
                                        ErrorCode::InvalidPayload,
                                        0,
                                        &format!("framing error: {err}"),
                                    );
                                    let _ = conn.flush_writes();
                                    disconnected.push(token);
                                    break;
                                }
                            }
                        }
                    }

                    if event.is_writable()
                        && !disconnected.contains(&token)
                        && let Some(conn) = clients.get_mut(&token)
                    {
                        if conn.flush_writes().is_err() {
                            disconnected.push(token);
                        } else {
                            update_write_interest(&poll, token, conn);
                        }
                    }
                }
            }
        }

        // Drain all outbound responses and ticks produced by MQL EA thread.
        while let Ok(msg) = channels.outbound_rx.try_recv() {
            match msg {
                OutboundMessage::Reply {
                    internal_req_id,
                    opcode,
                    payload,
                } => {
                    if let Some(req) = pending.remove(&internal_req_id)
                        && let Some(conn) = clients.get_mut(&req.client_token)
                    {
                        let msg_type = if opcode == Opcode::Ping {
                            MsgType::Heartbeat
                        } else {
                            MsgType::Response
                        };
                        if let Ok(frame) =
                            Frame::new(msg_type, opcode, header_flags, req.client_req_id, payload)
                            && !conn.enqueue_frame(&frame, false)
                        {
                            disconnected.push(req.client_token);
                        }
                    }
                }
                OutboundMessage::Error {
                    internal_req_id,
                    opcode,
                    code,
                    broker_retcode,
                    message,
                } => {
                    if let Some(req) = pending.remove(&internal_req_id)
                        && let Some(conn) = clients.get_mut(&req.client_token)
                        && !send_error_frame(
                            conn,
                            opcode,
                            header_flags,
                            req.client_req_id,
                            code,
                            broker_retcode,
                            &message,
                        )
                    {
                        disconnected.push(req.client_token);
                    }
                }
                OutboundMessage::Tick(tick) => {
                    dispatch_tick(&tick, header_flags, &mut clients, &mut disconnected);
                }
            }
        }

        // Flush pending writes for all connected clients and adjust WRITABLE interest.
        for (&token, conn) in clients.iter_mut() {
            if disconnected.contains(&token) {
                continue;
            }
            if conn.pending_write_bytes() > 0 && conn.flush_writes().is_err() {
                disconnected.push(token);
                continue;
            }
            update_write_interest(&poll, token, conn);
        }

        // Clean up disconnected peers.
        if !disconnected.is_empty() {
            disconnected.sort_unstable_by_key(|t| t.0);
            disconnected.dedup();
            for token in disconnected {
                if let Some(mut conn) = clients.remove(&token) {
                    let _ = poll.registry().deregister(&mut conn.stream);
                    if !conn.subscriptions.is_empty() {
                        subscriptions_dirty = true;
                    }
                }
                pending.retain(|_, p| p.client_token != token);
            }
        }

        // Keep atomic authenticated client count and global subscription union in sync.
        let authed = clients.values().filter(|c| c.authenticated).count();
        shared.client_count.store(authed, Ordering::Release);

        if subscriptions_dirty {
            let union: Vec<String> = clients
                .values()
                .filter(|c| c.authenticated)
                .flat_map(|c| c.subscriptions.iter().cloned())
                .collect();
            shared.update_subscribed_symbols(union);
        }
    }

    // Explicit cleanup before thread exit (critical for safe Windows FreeLibrary).
    for (_, mut conn) in clients.drain() {
        let _ = poll.registry().deregister(&mut conn.stream);
    }
    let _ = poll.registry().deregister(&mut listener);
    shared.client_count.store(0, Ordering::Release);
    shared.update_subscribed_symbols(Vec::new());
}

#[allow(clippy::too_many_arguments)]
fn handle_client_frame(
    token: Token,
    conn: &mut ClientConn,
    frame: Frame,
    config: &BridgeConfig,
    header_flags: u16,
    channels: &IoChannels,
    pending: &mut HashMap<u32, PendingRequest>,
    next_internal_req_id: &mut u32,
    subscriptions_dirty: &mut bool,
) -> bool {
    let req_id = frame.header.request_id;
    let opcode = frame.header.opcode;

    // Handshake must succeed before any other opcode is accepted.
    if opcode == Opcode::Handshake {
        let req = match HandshakeRequest::from_bytes(&frame.payload) {
            Ok(r) => r,
            Err(e) => {
                return send_error_frame(
                    conn,
                    opcode,
                    header_flags,
                    req_id,
                    ErrorCode::InvalidPayload,
                    0,
                    &format!("invalid handshake payload: {e}"),
                );
            }
        };

        if req.protocol_version != PROTOCOL_VERSION {
            return send_error_frame(
                conn,
                opcode,
                header_flags,
                req_id,
                ErrorCode::InvalidPayload,
                0,
                &format!("unsupported protocol version {}", req.protocol_version),
            );
        }

        if !config.auth_token.is_empty()
            && !constant_time_eq(config.auth_token.as_bytes(), req.auth_token.as_bytes())
        {
            return send_error_frame(
                conn,
                opcode,
                header_flags,
                req_id,
                ErrorCode::AuthFailed,
                0,
                "invalid auth token",
            );
        }

        conn.authenticated = true;
        if let Ok(payload) = config.capabilities.to_bytes()
            && let Ok(resp) = Frame::new(
                MsgType::Response,
                Opcode::Handshake,
                header_flags,
                req_id,
                payload,
            )
        {
            return conn.enqueue_frame(&resp, false);
        }
        return true;
    }

    if !conn.authenticated {
        return send_error_frame(
            conn,
            opcode,
            header_flags,
            req_id,
            ErrorCode::AuthFailed,
            0,
            "handshake required before sending commands",
        );
    }

    // Fast-path Ping directly on the Rust mio I/O thread when mode == DllFastPath.
    if opcode == Opcode::Ping
        && let Ok(ping) = PingRequest::from_bytes(&frame.payload)
        && ping.mode == PingMode::DllFastPath
    {
        let pong = PongResponse {
            client_ts_ns: ping.client_ts_ns,
            server_ts_ns: now_unix_nanos(),
        };
        if let Ok(payload) = pong.to_bytes()
            && let Ok(resp) = Frame::new(
                MsgType::Heartbeat,
                Opcode::Ping,
                header_flags,
                req_id,
                payload,
            )
        {
            return conn.enqueue_frame(&resp, false);
        }
        return true;
    }

    // Subscriptions are managed directly inside the DLL I/O thread and synced to MQL via versioned snapshot.
    if opcode == Opcode::SubscribeTicks {
        let req = match SubscribeTicksRequest::from_bytes(&frame.payload) {
            Ok(r) => r,
            Err(e) => {
                return send_error_frame(
                    conn,
                    opcode,
                    header_flags,
                    req_id,
                    ErrorCode::InvalidPayload,
                    0,
                    &format!("invalid subscribe payload: {e}"),
                );
            }
        };

        match req.action {
            SubscribeAction::Subscribe => {
                for s in req.symbols {
                    if !s.is_empty() {
                        conn.subscriptions.insert(s);
                    }
                }
            }
            SubscribeAction::Unsubscribe => {
                for s in req.symbols {
                    conn.subscriptions.remove(&s);
                }
            }
            SubscribeAction::ReplaceAll => {
                conn.subscriptions.clear();
                for s in req.symbols {
                    if !s.is_empty() {
                        conn.subscriptions.insert(s);
                    }
                }
            }
        }
        *subscriptions_dirty = true;

        let sorted: BTreeSet<String> = conn.subscriptions.iter().cloned().collect();
        let resp = SubscribeTicksResponse {
            symbols: sorted.into_iter().collect(),
        };
        if let Ok(payload) = resp.to_bytes()
            && let Ok(resp_frame) = Frame::new(
                MsgType::Response,
                Opcode::SubscribeTicks,
                header_flags,
                req_id,
                payload,
            )
        {
            return conn.enqueue_frame(&resp_frame, false);
        }
        return true;
    }

    // All remaining opcodes are routed to the MQL EA main thread via bounded command queue.
    let internal_id = alloc_internal_id(next_internal_req_id, pending);
    let cmd = InboundCommand {
        internal_req_id: internal_id,
        opcode,
        payload: frame.payload,
    };

    match channels.cmd_tx.try_send(cmd) {
        Ok(()) => {
            pending.insert(
                internal_id,
                PendingRequest {
                    client_token: token,
                    client_req_id: req_id,
                },
            );
            true
        }
        Err(_) => send_error_frame(
            conn,
            opcode,
            header_flags,
            req_id,
            ErrorCode::Busy,
            0,
            "EA command queue is full",
        ),
    }
}

fn dispatch_tick(
    tick: &Tick,
    header_flags: u16,
    clients: &mut HashMap<Token, ClientConn>,
    disconnected: &mut Vec<Token>,
) {
    let any_subscribed = clients
        .values()
        .any(|c| c.authenticated && c.subscriptions.contains(&tick.symbol));
    if !any_subscribed {
        return;
    }

    let Ok(payload) = tick.to_bytes() else {
        return;
    };
    let Ok(frame) = Frame::new(MsgType::Event, Opcode::TickEvent, header_flags, 0, payload) else {
        return;
    };

    for (&token, conn) in clients.iter_mut() {
        if conn.authenticated
            && conn.subscriptions.contains(&tick.symbol)
            && !conn.enqueue_frame(&frame, true)
        {
            disconnected.push(token);
        }
    }
}

fn send_error_frame(
    conn: &mut ClientConn,
    opcode: Opcode,
    header_flags: u16,
    req_id: u32,
    code: ErrorCode,
    broker_retcode: i32,
    message: &str,
) -> bool {
    let err_payload = ErrorPayload::new(code, broker_retcode, message);
    if let Ok(payload) = err_payload.to_bytes()
        && let Ok(frame) = Frame::new(MsgType::Error, opcode, header_flags, req_id, payload)
    {
        return conn.enqueue_frame(&frame, false);
    }
    true
}

fn update_write_interest(poll: &Poll, token: Token, conn: &mut ClientConn) {
    let need_write = conn.pending_write_bytes() > 0;
    if need_write != conn.want_writable {
        let interest = if need_write {
            Interest::READABLE | Interest::WRITABLE
        } else {
            Interest::READABLE
        };
        if poll
            .registry()
            .reregister(&mut conn.stream, token, interest)
            .is_ok()
        {
            conn.want_writable = need_write;
        }
    }
}

fn alloc_internal_id(next: &mut u32, pending: &HashMap<u32, PendingRequest>) -> u32 {
    loop {
        let id = *next;
        *next = next.wrapping_add(1);
        if *next == 0 {
            *next = 1;
        }
        if id != 0 && !pending.contains_key(&id) {
            return id;
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn now_unix_nanos() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}
