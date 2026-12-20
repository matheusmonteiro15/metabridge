use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use tokio::sync::{Mutex as AsyncMutex, MutexGuard as AsyncMutexGuard};

use metabridge_client::protocol::{
    AccountInfo, CAP_SUPPORTS_BOOK_DEPTH, CAP_SUPPORTS_MILLIS_TICKS, CAP_SUPPORTS_REAL_VOLUME,
    ClosePositionRequest, CopyRatesRequest, Decode, Encode, ErrorCode, FilterRequest, MarginMode,
    ModifyOrderRequest, Opcode, OrderRequest, OrderResult, OrderSide, OrderType, PendingOrder,
    PendingOrdersResponse, PingMode, PingRequest, Platform, PongResponse, Position,
    PositionsResponse, SymbolInfo, SymbolRequest, TerminalInfo, Tick, Timeframe, TradeMode,
};
use metabridge_client::{ClientConfig, ClientError, MetaBridgeClient};
use metabridge_dll::{
    STATUS_HAS_CMD, STATUS_OK, bridge_bound_port, bridge_client_count,
    bridge_get_subscribed_symbols, bridge_is_running, bridge_poll_cmd, bridge_poll_cmd_wait,
    bridge_push_tick, bridge_reply_rates, bridge_send_error, bridge_send_reply,
    bridge_set_high_res_timer, bridge_start, bridge_stop, bridge_subscriptions_version,
};

static DLL_LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();

struct SimulatedEa {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
    port: u16,
    _lock_guard: Option<AsyncMutexGuard<'static, ()>>,
}

impl SimulatedEa {
    async fn start(token: &str, platform: Platform) -> Self {
        let guard = DLL_LOCK.get_or_init(|| AsyncMutex::new(())).lock().await;
        let host = b"127.0.0.1";
        let caps_flags = if platform == Platform::Mt5 {
            CAP_SUPPORTS_BOOK_DEPTH | CAP_SUPPORTS_REAL_VOLUME | CAP_SUPPORTS_MILLIS_TICKS
        } else {
            0
        };

        let rc = unsafe {
            bridge_start(
                host.as_ptr(),
                host.len() as i32,
                0, // ephemeral OS port
                token.as_ptr(),
                token.len() as i32,
                platform as u8,
                MarginMode::Hedging as u8,
                4620,
                caps_flags,
            )
        };
        assert_eq!(rc, STATUS_OK, "bridge_start failed with {rc}");
        assert_eq!(bridge_set_high_res_timer(1), STATUS_OK);
        assert_eq!(bridge_is_running(), 1);
        let port = bridge_bound_port();
        assert!(port > 0 && port <= 65535);

        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            let mut req_id: u32 = 0;
            let mut raw_op: u16 = 0;
            let mut payload_len: i32 = 0;
            let mut last_sub_ver: u32 = 0;
            let mut active_symbols: Vec<String> = Vec::new();
            let mut tick_seq: u64 = 0;

            while !stop_flag.load(Ordering::Acquire) {
                // Drain queued commands using event-driven wait on first poll just like MQL OnTimer().
                for i in 0..32 {
                    let polled = unsafe {
                        if i == 0 {
                            bridge_poll_cmd_wait(
                                &mut req_id,
                                &mut raw_op,
                                buf.as_mut_ptr(),
                                buf.len() as i32,
                                &mut payload_len,
                                1000,
                            )
                        } else {
                            bridge_poll_cmd(
                                &mut req_id,
                                &mut raw_op,
                                buf.as_mut_ptr(),
                                buf.len() as i32,
                                &mut payload_len,
                            )
                        }
                    };
                    if polled != STATUS_HAS_CMD {
                        break;
                    }
                    let payload = &buf[..payload_len as usize];
                    let opcode = Opcode::from_u16(raw_op).expect("valid opcode");
                    handle_simulated_ea_cmd(req_id, opcode, payload, platform);
                }

                // Check versioned subscription snapshot just like MQL EA does.
                let cur_ver = bridge_subscriptions_version();
                if cur_ver != last_sub_ver {
                    last_sub_ver = cur_ver;
                    let mut sym_buf = vec![0u8; 4096];
                    let n = unsafe {
                        bridge_get_subscribed_symbols(sym_buf.as_mut_ptr(), sym_buf.len() as i32)
                    };
                    if n > 0 {
                        let s = std::str::from_utf8(&sym_buf[..n as usize]).unwrap();
                        active_symbols = s.split('\n').map(ToOwned::to_owned).collect();
                    } else {
                        active_symbols.clear();
                    }
                }

                // Push simulated ticks for active symbols.
                if !active_symbols.is_empty() {
                    tick_seq += 1;
                    for sym in &active_symbols {
                        let b = sym.as_bytes();
                        let _ = unsafe {
                            bridge_push_tick(
                                b.as_ptr(),
                                b.len() as i32,
                                1_735_000_000_000 + (tick_seq as i64),
                                1.08500 + (tick_seq as f64) * 0.00001,
                                1.08505 + (tick_seq as f64) * 0.00001,
                                1.08502,
                                tick_seq,
                                6,
                            )
                        };
                    }
                }

                thread::sleep(Duration::from_millis(2));
            }
        });

        Self {
            stop,
            handle: Some(handle),
            port: port as u16,
            _lock_guard: Some(guard),
        }
    }

    fn addr(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }
}

impl Drop for SimulatedEa {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        assert_eq!(bridge_stop(), STATUS_OK);
        assert_eq!(bridge_is_running(), 0);
    }
}

fn reply_encoded<T: Encode>(req_id: u32, opcode: Opcode, val: &T) {
    let bytes = val.to_bytes().unwrap();
    let rc =
        unsafe { bridge_send_reply(req_id, opcode.as_u16(), bytes.as_ptr(), bytes.len() as i32) };
    assert_eq!(rc, STATUS_OK);
}

fn handle_simulated_ea_cmd(req_id: u32, opcode: Opcode, payload: &[u8], platform: Platform) {
    match opcode {
        Opcode::Ping => {
            let req = PingRequest::from_bytes(payload).unwrap();
            reply_encoded(
                req_id,
                opcode,
                &PongResponse {
                    client_ts_ns: req.client_ts_ns,
                    server_ts_ns: req.client_ts_ns + 100,
                },
            );
        }
        Opcode::GetAccountInfo => {
            reply_encoded(
                req_id,
                opcode,
                &AccountInfo {
                    login: 50001234,
                    leverage: 100,
                    trade_mode: TradeMode::Demo,
                    margin_mode: MarginMode::Hedging,
                    trade_allowed: true,
                    balance: 25_000.0,
                    equity: 25_150.5,
                    margin: 500.0,
                    margin_free: 24_650.5,
                    profit: 150.5,
                    currency: "USD".into(),
                    server: "MetaQuotes-Demo".into(),
                    company: "MetaQuotes".into(),
                },
            );
        }
        Opcode::GetTerminalInfo => {
            reply_encoded(
                req_id,
                opcode,
                &TerminalInfo {
                    platform,
                    build: 4620,
                    connected: true,
                    trade_allowed: true,
                    dlls_allowed: true,
                    ping_last_us: 8_500,
                    name: "MetaTrader 5".into(),
                    company: "MetaQuotes".into(),
                },
            );
        }
        Opcode::GetSymbolInfo => {
            let req = SymbolRequest::from_bytes(payload).unwrap();
            if req.symbol == "INVALID" {
                let msg = b"symbol not found";
                let _ = unsafe {
                    bridge_send_error(
                        req_id,
                        opcode.as_u16(),
                        ErrorCode::SymbolNotFound.as_i32(),
                        4301,
                        msg.as_ptr(),
                        msg.len() as i32,
                    )
                };
                return;
            }
            reply_encoded(
                req_id,
                opcode,
                &SymbolInfo {
                    symbol: req.symbol,
                    digits: 5,
                    spread: 5,
                    stops_level: 10,
                    point: 0.00001,
                    tick_size: 0.00001,
                    tick_value: 1.0,
                    contract_size: 100_000.0,
                    volume_min: 0.01,
                    volume_max: 500.0,
                    volume_step: 0.01,
                    bid: 1.08500,
                    ask: 1.08505,
                    currency_base: "EUR".into(),
                    currency_profit: "USD".into(),
                },
            );
        }
        Opcode::GetLastTick => {
            let req = SymbolRequest::from_bytes(payload).unwrap();
            reply_encoded(
                req_id,
                opcode,
                &Tick {
                    symbol: req.symbol,
                    time_msc: 1_735_000_000_500,
                    bid: 1.08500,
                    ask: 1.08505,
                    last: 1.08502,
                    volume: 7,
                    flags: 6,
                },
            );
        }
        Opcode::CopyRates => {
            let req = CopyRatesRequest::from_bytes(payload).unwrap();
            let n = req.count.min(4) as usize;
            // Provide Unix seconds (times_are_msc = 0) to verify DLL converts to ms!
            let times_sec: Vec<i64> = (0..n).map(|i| 1_735_000_000 + (i as i64) * 60).collect();
            let opens: Vec<f64> = (0..n).map(|i| 1.0800 + i as f64 * 0.001).collect();
            let highs: Vec<f64> = opens.iter().map(|o| o + 0.0008).collect();
            let lows: Vec<f64> = opens.iter().map(|o| o - 0.0005).collect();
            let closes: Vec<f64> = opens.iter().map(|o| o + 0.0003).collect();
            let vols: Vec<i64> = (0..n).map(|i| 100 + i as i64 * 10).collect();
            let spreads: Vec<i32> = vec![4; n];

            let rc = unsafe {
                bridge_reply_rates(
                    req_id,
                    times_sec.as_ptr(),
                    opens.as_ptr(),
                    highs.as_ptr(),
                    lows.as_ptr(),
                    closes.as_ptr(),
                    vols.as_ptr(),
                    spreads.as_ptr(),
                    n as i32,
                    0,
                )
            };
            assert_eq!(rc, STATUS_OK);
        }
        Opcode::GetPositions => {
            let _req = FilterRequest::from_bytes(payload).unwrap();
            reply_encoded(
                req_id,
                opcode,
                &PositionsResponse {
                    positions: vec![Position {
                        ticket: 777001,
                        symbol: "EURUSD".into(),
                        side: OrderSide::Buy,
                        volume: 0.10,
                        price_open: 1.0840,
                        price_current: 1.0850,
                        sl: 1.0800,
                        tp: 1.0920,
                        profit: 10.0,
                        swap: 0.0,
                        commission: -0.70,
                        magic: 2026,
                        time_open_msc: 1_735_000_000_000,
                        comment: "sim-pos".into(),
                    }],
                },
            );
        }
        Opcode::GetPendingOrders => {
            let _req = FilterRequest::from_bytes(payload).unwrap();
            reply_encoded(
                req_id,
                opcode,
                &PendingOrdersResponse {
                    orders: vec![PendingOrder {
                        ticket: 777002,
                        symbol: "GBPUSD".into(),
                        side: OrderSide::Sell,
                        order_type: OrderType::Limit,
                        volume: 0.05,
                        price_open: 1.3000,
                        sl: 1.3050,
                        tp: 1.2900,
                        magic: 2026,
                        time_setup_msc: 1_735_000_000_000,
                        expiration_msc: 0,
                        comment: "sim-limit".into(),
                    }],
                },
            );
        }
        Opcode::SendOrder => {
            let req = OrderRequest::from_bytes(payload).unwrap();
            reply_encoded(
                req_id,
                opcode,
                &OrderResult {
                    ticket: 888001,
                    deal_ticket: 999001,
                    retcode: 10009,
                    executed_volume: req.volume,
                    executed_price: 1.08505,
                    comment: format!("filled {}", req.symbol),
                },
            );
        }
        Opcode::ModifyOrder => {
            let req = ModifyOrderRequest::from_bytes(payload).unwrap();
            reply_encoded(
                req_id,
                opcode,
                &OrderResult {
                    ticket: req.ticket,
                    deal_ticket: 0,
                    retcode: 10009,
                    executed_volume: 0.0,
                    executed_price: req.price,
                    comment: "modified".into(),
                },
            );
        }
        Opcode::ClosePosition => {
            let req = ClosePositionRequest::from_bytes(payload).unwrap();
            reply_encoded(
                req_id,
                opcode,
                &OrderResult {
                    ticket: req.ticket,
                    deal_ticket: 999002,
                    retcode: 10009,
                    executed_volume: if req.volume == 0.0 { 0.10 } else { req.volume },
                    executed_price: 1.08500,
                    comment: "closed".into(),
                },
            );
        }
        Opcode::CancelOrder => {
            reply_encoded(
                req_id,
                opcode,
                &OrderResult {
                    ticket: 777002,
                    deal_ticket: 0,
                    retcode: 10009,
                    executed_volume: 0.0,
                    executed_price: 0.0,
                    comment: "canceled".into(),
                },
            );
        }
        other => panic!("unexpected opcode routed to EA: {other:?}"),
    }
}

#[tokio::test]
async fn end_to_end_mt5_bridge_flow() {
    let ea = SimulatedEa::start("top-secret-token", Platform::Mt5).await;

    // 1. Wrong auth token must fail with ErrorCode::AuthFailed.
    let bad =
        MetaBridgeClient::connect(ClientConfig::new(ea.addr()).with_auth_token("wrong-token"))
            .await;
    assert!(matches!(
        bad,
        Err(ClientError::Remote {
            code: ErrorCode::AuthFailed,
            ..
        })
    ));

    // 2. Connect two concurrent clients with valid token.
    let client =
        MetaBridgeClient::connect(ClientConfig::new(ea.addr()).with_auth_token("top-secret-token"))
            .await
            .expect("handshake should succeed");
    let client2 =
        MetaBridgeClient::connect(ClientConfig::new(ea.addr()).with_auth_token("top-secret-token"))
            .await
            .expect("second client handshake should succeed");

    assert_eq!(client.capabilities().platform, Platform::Mt5);
    assert_eq!(client.capabilities().terminal_build, 4620);
    assert!(client.capabilities().supports_millis_ticks());
    assert_eq!(bridge_client_count(), 2);

    // 3. Ping both DLL fast path and EA round-trip.
    let fast_rtt = client.ping(PingMode::DllFastPath).await.unwrap();
    let ea_rtt = client.ping(PingMode::EaRoundTrip).await.unwrap();
    assert!(fast_rtt < Duration::from_secs(1));
    assert!(ea_rtt < Duration::from_secs(1));

    // 4. Concurrent multiplexed RPCs over a single TCP connection.
    let (acc, term, sym, rates, positions, pending) = tokio::try_join!(
        client.account_info(),
        client.terminal_info(),
        client.symbol_info("EURUSD"),
        client.copy_rates("EURUSD", Timeframe::M1, 0, 4),
        client.positions(None),
        client.pending_orders(None),
    )
    .unwrap();

    assert_eq!(acc.login, 50001234);
    assert_eq!(term.platform, Platform::Mt5);
    assert_eq!(sym.digits, 5);
    assert_eq!(rates.len(), 4);
    // Verify DLL multiplied MQL seconds by 1000 into canonical milliseconds.
    assert_eq!(rates.times_msc[0], 1_735_000_000_000);
    assert_eq!(rates.times_msc[1], 1_735_000_060_000);
    assert_eq!(positions.len(), 1);
    assert_eq!(pending.len(), 1);

    // 5. Remote error propagation from EA.
    let err = client.symbol_info("INVALID").await.unwrap_err();
    assert!(matches!(
        err,
        ClientError::Remote {
            code: ErrorCode::SymbolNotFound,
            broker_retcode: 4301,
            ..
        }
    ));

    // 6. Trading commands.
    let order_res = client
        .send_order(OrderRequest {
            symbol: "EURUSD".into(),
            side: OrderSide::Buy,
            order_type: OrderType::Market,
            volume: 0.10,
            price: 0.0,
            sl: 1.0800,
            tp: 1.0920,
            deviation_points: 20,
            magic: 2026,
            expiration_msc: 0,
            comment: "e2e".into(),
        })
        .await
        .unwrap();
    assert_eq!(order_res.ticket, 888001);
    assert_eq!(order_res.retcode, 10009);

    let mod_res = client
        .modify_order(ModifyOrderRequest {
            ticket: 888001,
            is_position: true,
            price: 0.0,
            sl: 1.0810,
            tp: 1.0930,
            expiration_msc: 0,
        })
        .await
        .unwrap();
    assert_eq!(mod_res.ticket, 888001);

    let close_res = client
        .close_position(ClosePositionRequest {
            ticket: 888001,
            volume: 0.0,
            deviation_points: 20,
            comment: "close-e2e".into(),
        })
        .await
        .unwrap();
    assert_eq!(close_res.executed_volume, 0.10);

    let cancel_res = client.cancel_order(777002).await.unwrap();
    assert_eq!(cancel_res.ticket, 777002);

    // 7. Real-time multi-symbol tick streaming across two clients.
    let mut rx1 = client.tick_receiver();
    let mut rx2 = client2.tick_receiver();

    let subs1 = client.subscribe_ticks(["EURUSD", "XAUUSD"]).await.unwrap();
    assert_eq!(subs1, vec!["EURUSD", "XAUUSD"]);
    let subs2 = client2.subscribe_ticks(["XAUUSD"]).await.unwrap();
    assert_eq!(subs2, vec!["XAUUSD"]);

    let tick1 = tokio::time::timeout(Duration::from_secs(2), rx1.recv())
        .await
        .expect("timed out waiting for client1 tick")
        .unwrap();
    assert!(tick1.symbol == "EURUSD" || tick1.symbol == "XAUUSD");

    let tick2 = tokio::time::timeout(Duration::from_secs(2), rx2.recv())
        .await
        .expect("timed out waiting for client2 tick")
        .unwrap();
    assert_eq!(tick2.symbol, "XAUUSD");

    // Unsubscribe and clean drop.
    let remaining = client.unsubscribe_ticks(["EURUSD"]).await.unwrap();
    assert_eq!(remaining, vec!["XAUUSD"]);

    drop(client);
    drop(client2);
    drop(ea);
}

#[tokio::test]
async fn mt4_client_rejects_mt5_only_timeframes() {
    let ea = SimulatedEa::start("", Platform::Mt4).await;
    let client = MetaBridgeClient::connect(ClientConfig::new(ea.addr()))
        .await
        .unwrap();
    assert_eq!(client.capabilities().platform, Platform::Mt4);

    // M2 is MT5-only; client should reject before hitting the wire.
    let res = client.copy_rates("EURUSD", Timeframe::M2, 0, 10).await;
    assert!(matches!(res, Err(ClientError::UnsupportedOnPlatform(_))));

    // M15 is valid on MT4.
    let ok = client
        .copy_rates("EURUSD", Timeframe::M15, 0, 3)
        .await
        .unwrap();
    assert_eq!(ok.len(), 3);

    drop(client);
    drop(ea);
}
