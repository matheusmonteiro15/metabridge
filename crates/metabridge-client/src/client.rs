use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use metabridge_protocol::{
    AccountInfo, CancelOrderRequest, ClosePositionRequest, CopyRatesRequest, Decode, Encode,
    ErrorPayload, FilterRequest, Frame, FrameDecoder, HandshakeRequest, ModifyOrderRequest,
    MsgType, Opcode, OrderRequest, OrderResult, PROTOCOL_VERSION, PendingOrder,
    PendingOrdersResponse, PingMode, PingRequest, Platform, PongResponse, Position,
    PositionsResponse, RatesBatch, SubscribeAction, SubscribeTicksRequest, SubscribeTicksResponse,
    SymbolInfo, SymbolRequest, TerminalCapabilities, TerminalInfo, Tick, Timeframe,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::config::ClientConfig;
use crate::error::{ClientError, Result};

type PendingMap = Arc<Mutex<HashMap<u32, oneshot::Sender<Result<Frame>>>>>;

struct ClientInner {
    config: ClientConfig,
    capabilities: TerminalCapabilities,
    write_tx: mpsc::Sender<Vec<u8>>,
    pending: PendingMap,
    next_req_id: AtomicU32,
    tick_tx: broadcast::Sender<Tick>,
    reader_task: Mutex<Option<JoinHandle<()>>>,
    writer_task: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for ClientInner {
    fn drop(&mut self) {
        if let Ok(mut g) = self.reader_task.lock()
            && let Some(h) = g.take()
        {
            h.abort();
        }
        if let Ok(mut g) = self.writer_task.lock()
            && let Some(h) = g.take()
        {
            h.abort();
        }
    }
}

/// Cross-platform async client for MetaTrader 4 & MetaTrader 5 over MetaBridge TCP.
///
/// Cheap to clone (`Arc`-backed): multiple Tokio tasks can issue concurrent requests
/// multiplexed over a single TCP connection via `request_id` correlation.
#[derive(Clone)]
pub struct MetaBridgeClient {
    inner: Arc<ClientInner>,
}

impl MetaBridgeClient {
    /// Connects to a running MetaBridge EA over TCP and performs the v1 handshake.
    pub async fn connect(config: ClientConfig) -> Result<Self> {
        let stream = timeout(config.connect_timeout, TcpStream::connect(&config.addr))
            .await
            .map_err(|_| ClientError::Timeout)??;
        let _ = stream.set_nodelay(true);

        let (mut read_half, mut write_half) = stream.into_split();
        let (write_tx, mut write_rx) = mpsc::channel::<Vec<u8>>(512);
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (tick_tx, _) = broadcast::channel::<Tick>(config.tick_channel_capacity);

        let writer_pending = Arc::clone(&pending);
        let writer_task = tokio::spawn(async move {
            while let Some(bytes) = write_rx.recv().await {
                if write_half.write_all(&bytes).await.is_err() {
                    fail_all_pending(&writer_pending, ClientError::Disconnected);
                    break;
                }
            }
            let _ = write_half.shutdown().await;
        });

        let reader_pending = Arc::clone(&pending);
        let reader_tick_tx = tick_tx.clone();
        let reader_task = tokio::spawn(async move {
            let mut decoder = FrameDecoder::new();
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                match read_half.read(&mut buf).await {
                    Ok(0) => {
                        fail_all_pending(&reader_pending, ClientError::Disconnected);
                        break;
                    }
                    Ok(n) => {
                        decoder.push_bytes(&buf[..n]);
                        loop {
                            match decoder.next_frame() {
                                Ok(Some(frame)) => {
                                    dispatch_inbound_frame(frame, &reader_pending, &reader_tick_tx);
                                }
                                Ok(None) => break,
                                Err(err) => {
                                    fail_all_pending(&reader_pending, ClientError::Protocol(err));
                                    return;
                                }
                            }
                        }
                    }
                    Err(_) => {
                        fail_all_pending(&reader_pending, ClientError::Disconnected);
                        break;
                    }
                }
            }
        });

        // Temporary capabilities replaced immediately upon handshake success.
        let placeholder_caps = TerminalCapabilities {
            protocol_version: PROTOCOL_VERSION,
            platform: Platform::Mt5,
            margin_mode: metabridge_protocol::MarginMode::Unknown,
            timestamp_precision: metabridge_protocol::TimestampPrecision::Millisecond,
            capabilities_flags: 0,
            terminal_build: 0,
        };

        let mut inner = ClientInner {
            config: config.clone(),
            capabilities: placeholder_caps,
            write_tx,
            pending,
            next_req_id: AtomicU32::new(1),
            tick_tx,
            reader_task: Mutex::new(Some(reader_task)),
            writer_task: Mutex::new(Some(writer_task)),
        };

        let handshake_req = HandshakeRequest {
            protocol_version: PROTOCOL_VERSION,
            client_name: config.client_name.clone(),
            auth_token: config.auth_token.clone(),
        };
        let caps: TerminalCapabilities = send_rpc_on(
            &inner,
            MsgType::Request,
            Opcode::Handshake,
            handshake_req.to_bytes()?,
            config.connect_timeout,
        )
        .await?;
        inner.capabilities = caps;

        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    /// Capabilities negotiated with the connected MetaTrader terminal during handshake.
    pub fn capabilities(&self) -> TerminalCapabilities {
        self.inner.capabilities
    }

    /// Creates a new broadcast receiver for real-time `TickEvent`s pushed by the terminal.
    pub fn tick_receiver(&self) -> broadcast::Receiver<Tick> {
        self.inner.tick_tx.subscribe()
    }

    /// Measures round-trip latency against either the DLL `mio` thread (`DllFastPath`)
    /// or the full MQL `OnTimer`/`OnTick` loop (`EaRoundTrip`).
    pub async fn ping(&self, mode: PingMode) -> Result<Duration> {
        let started = Instant::now();
        let req = PingRequest {
            client_ts_ns: now_unix_nanos(),
            mode,
        };
        let _pong: PongResponse = self
            .rpc(MsgType::Heartbeat, Opcode::Ping, req.to_bytes()?)
            .await?;
        Ok(started.elapsed())
    }

    pub async fn account_info(&self) -> Result<AccountInfo> {
        self.rpc(MsgType::Request, Opcode::GetAccountInfo, Vec::new())
            .await
    }

    pub async fn terminal_info(&self) -> Result<TerminalInfo> {
        self.rpc(MsgType::Request, Opcode::GetTerminalInfo, Vec::new())
            .await
    }

    pub async fn symbol_info(&self, symbol: impl Into<String>) -> Result<SymbolInfo> {
        let req = SymbolRequest {
            symbol: symbol.into(),
        };
        self.rpc(MsgType::Request, Opcode::GetSymbolInfo, req.to_bytes()?)
            .await
    }

    pub async fn last_tick(&self, symbol: impl Into<String>) -> Result<Tick> {
        let req = SymbolRequest {
            symbol: symbol.into(),
        };
        self.rpc(MsgType::Request, Opcode::GetLastTick, req.to_bytes()?)
            .await
    }

    /// Fetches historical OHLCV bars in Struct-of-Arrays (SoA) layout.
    pub async fn copy_rates(
        &self,
        symbol: impl Into<String>,
        timeframe: Timeframe,
        start_pos: u32,
        count: u32,
    ) -> Result<RatesBatch> {
        if self.inner.capabilities.platform == Platform::Mt4 && !timeframe.is_supported_on_mt4() {
            return Err(ClientError::UnsupportedOnPlatform(
                "timeframe is only supported on MetaTrader 5",
            ));
        }
        let req = CopyRatesRequest {
            symbol: symbol.into(),
            timeframe,
            start_pos,
            count,
        };
        self.rpc(MsgType::Request, Opcode::CopyRates, req.to_bytes()?)
            .await
    }

    pub async fn subscribe_ticks(
        &self,
        symbols: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Vec<String>> {
        self.mutate_subscriptions(SubscribeAction::Subscribe, symbols)
            .await
    }

    pub async fn unsubscribe_ticks(
        &self,
        symbols: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Vec<String>> {
        self.mutate_subscriptions(SubscribeAction::Unsubscribe, symbols)
            .await
    }

    pub async fn replace_tick_subscriptions(
        &self,
        symbols: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Vec<String>> {
        self.mutate_subscriptions(SubscribeAction::ReplaceAll, symbols)
            .await
    }

    async fn mutate_subscriptions(
        &self,
        action: SubscribeAction,
        symbols: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Vec<String>> {
        let req = SubscribeTicksRequest {
            action,
            symbols: symbols.into_iter().map(Into::into).collect(),
        };
        let resp: SubscribeTicksResponse = self
            .rpc(MsgType::Request, Opcode::SubscribeTicks, req.to_bytes()?)
            .await?;
        Ok(resp.symbols)
    }

    pub async fn positions(&self, symbol_filter: Option<&str>) -> Result<Vec<Position>> {
        let req = FilterRequest {
            symbol_filter: symbol_filter.unwrap_or_default().to_owned(),
        };
        let resp: PositionsResponse = self
            .rpc(MsgType::Request, Opcode::GetPositions, req.to_bytes()?)
            .await?;
        Ok(resp.positions)
    }

    pub async fn pending_orders(&self, symbol_filter: Option<&str>) -> Result<Vec<PendingOrder>> {
        let req = FilterRequest {
            symbol_filter: symbol_filter.unwrap_or_default().to_owned(),
        };
        let resp: PendingOrdersResponse = self
            .rpc(MsgType::Request, Opcode::GetPendingOrders, req.to_bytes()?)
            .await?;
        Ok(resp.orders)
    }

    pub async fn send_order(&self, req: OrderRequest) -> Result<OrderResult> {
        self.rpc(MsgType::Request, Opcode::SendOrder, req.to_bytes()?)
            .await
    }

    pub async fn modify_order(&self, req: ModifyOrderRequest) -> Result<OrderResult> {
        self.rpc(MsgType::Request, Opcode::ModifyOrder, req.to_bytes()?)
            .await
    }

    pub async fn close_position(&self, req: ClosePositionRequest) -> Result<OrderResult> {
        self.rpc(MsgType::Request, Opcode::ClosePosition, req.to_bytes()?)
            .await
    }

    pub async fn cancel_order(&self, ticket: u64) -> Result<OrderResult> {
        let req = CancelOrderRequest { ticket };
        self.rpc(MsgType::Request, Opcode::CancelOrder, req.to_bytes()?)
            .await
    }

    async fn rpc<R: Decode>(
        &self,
        msg_type: MsgType,
        opcode: Opcode,
        payload: Vec<u8>,
    ) -> Result<R> {
        send_rpc_on(
            &self.inner,
            msg_type,
            opcode,
            payload,
            self.inner.config.request_timeout,
        )
        .await
    }
}

async fn send_rpc_on<R: Decode>(
    inner: &ClientInner,
    msg_type: MsgType,
    opcode: Opcode,
    payload: Vec<u8>,
    rpc_timeout: Duration,
) -> Result<R> {
    let mut req_id = inner.next_req_id.fetch_add(1, Ordering::Relaxed);
    if req_id == 0 {
        req_id = inner.next_req_id.fetch_add(1, Ordering::Relaxed);
    }

    let frame = Frame::new(msg_type, opcode, 0, req_id, payload)?;
    let wire_bytes = frame.to_bytes();

    let (tx, rx) = oneshot::channel();
    {
        let mut map = inner.pending.lock().expect("pending mutex poisoned");
        map.insert(req_id, tx);
    }

    if inner.write_tx.send(wire_bytes).await.is_err() {
        let mut map = inner.pending.lock().expect("pending mutex poisoned");
        map.remove(&req_id);
        return Err(ClientError::Disconnected);
    }

    let response_frame = match timeout(rpc_timeout, rx).await {
        Ok(Ok(res)) => res?,
        Ok(Err(_)) => return Err(ClientError::Disconnected),
        Err(_) => {
            let mut map = inner.pending.lock().expect("pending mutex poisoned");
            map.remove(&req_id);
            return Err(ClientError::Timeout);
        }
    };

    match response_frame.header.msg_type {
        MsgType::Response | MsgType::Heartbeat => Ok(R::from_bytes(&response_frame.payload)?),
        MsgType::Error => {
            let err = ErrorPayload::from_bytes(&response_frame.payload)?;
            Err(ClientError::Remote {
                code: err.code,
                broker_retcode: err.broker_retcode,
                message: err.message,
            })
        }
        other => Err(ClientError::UnexpectedMsgType(other)),
    }
}

fn dispatch_inbound_frame(frame: Frame, pending: &PendingMap, tick_tx: &broadcast::Sender<Tick>) {
    if frame.header.msg_type == MsgType::Event && frame.header.opcode == Opcode::TickEvent {
        if let Ok(tick) = Tick::from_bytes(&frame.payload) {
            let _ = tick_tx.send(tick);
        }
        return;
    }

    let req_id = frame.header.request_id;
    let sender = {
        let mut map = pending.lock().expect("pending mutex poisoned");
        map.remove(&req_id)
    };
    if let Some(tx) = sender {
        let _ = tx.send(Ok(frame));
    }
}

fn fail_all_pending(pending: &PendingMap, err_template: ClientError) {
    let drained: Vec<_> = {
        let mut map = pending.lock().expect("pending mutex poisoned");
        map.drain().collect()
    };
    let proto_err = match err_template {
        ClientError::Protocol(p) => Some(p),
        _ => None,
    };
    for (_, tx) in drained {
        let err = match &proto_err {
            Some(p) => ClientError::Protocol(p.clone()),
            None => ClientError::Disconnected,
        };
        let _ = tx.send(Err(err));
    }
}

fn now_unix_nanos() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}
