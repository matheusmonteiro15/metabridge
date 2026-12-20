use std::time::{Duration, Instant};

use metabridge_client::protocol::{
    ClosePositionRequest, ModifyOrderRequest, OrderRequest, OrderSide, OrderType, PingMode,
    TradeMode,
};
use metabridge_client::{ClientConfig, MetaBridgeClient};

fn round_digits(val: f64, digits: i32) -> f64 {
    let factor = 10_f64.powi(digits.max(0));
    (val * factor).round() / factor
}

fn summarize_latencies(label: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let n = samples.len();
    let min = samples[0];
    let median = samples[n / 2];
    let p95 = samples[((n * 95) / 100).min(n - 1)];
    let max = samples[n - 1];
    println!(
        "  {label:<26} n={n:<2} | min={:>8.1?} | median={:>8.1?} | p95={:>8.1?} | max={:>8.1?}",
        min, median, p95, max
    );
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr = std::env::var("METABRIDGE_ADDR").unwrap_or_else(|_| "127.0.0.1:5555".into());
    let token = std::env::var("METABRIDGE_TOKEN").unwrap_or_default();
    let symbol = std::env::var("METABRIDGE_SYMBOL").unwrap_or_else(|_| "BTCUSDm".into());

    let cfg = ClientConfig::new(addr)
        .with_auth_token(token)
        .with_client_name("metabridge-demo-lifecycle");

    println!("Connecting to {} ...", cfg.addr);
    let client = MetaBridgeClient::connect(cfg).await?;
    println!("Connected! Capabilities: {:?}", client.capabilities());

    // ------------------------------------------------------------------------
    // 1. Latency Benchmark (DLL Fast Path vs. EA Burst vs. EA Isolated)
    // ------------------------------------------------------------------------
    println!("\n=== 1. Latency Benchmark ===");
    // Warmup
    let _ = client.ping(PingMode::DllFastPath).await?;
    let _ = client.ping(PingMode::EaRoundTrip).await?;

    let mut dll_samples = Vec::with_capacity(30);
    for _ in 0..30 {
        dll_samples.push(client.ping(PingMode::DllFastPath).await?);
    }

    let mut ea_burst_samples = Vec::with_capacity(30);
    for _ in 0..30 {
        ea_burst_samples.push(client.ping(PingMode::EaRoundTrip).await?);
    }

    let mut ea_isolated_samples = Vec::with_capacity(15);
    for i in 0..15 {
        // Stagger sleeps across sub-ms offsets (2.1ms .. 3.5ms) to avoid phase-locking to the timer.
        tokio::time::sleep(Duration::from_micros(2100 + (i as u64) * 100)).await;
        ea_isolated_samples.push(client.ping(PingMode::EaRoundTrip).await?);
    }

    summarize_latencies("DLL fast-path (mio)", dll_samples);
    summarize_latencies("EA round-trip (burst)", ea_burst_samples);
    summarize_latencies("EA round-trip (isolated)", ea_isolated_samples);

    // ------------------------------------------------------------------------
    // 2. Hard Safety Guard: Demo Account Only
    // ------------------------------------------------------------------------
    println!("\n=== 2. Safety & Symbol Pre-flight ===");
    let acc = client.account_info().await?;
    println!(
        "Account #{} | mode={:?} | margin={:?} | trade_allowed={} | balance={:.2} {}",
        acc.login, acc.trade_mode, acc.margin_mode, acc.trade_allowed, acc.balance, acc.currency
    );
    if acc.trade_mode != TradeMode::Demo {
        return Err(format!(
            "SAFETY ABORT: refusing to place test orders on {:?} account #{}!",
            acc.trade_mode, acc.login
        )
        .into());
    }
    if !acc.trade_allowed {
        return Err("Trading is disabled on this account/terminal".into());
    }

    let sym = client.symbol_info(&symbol).await?;
    println!(
        "Symbol {} | bid={} ask={} digits={} point={} spread={} vol_min={} stops_level={}",
        sym.symbol,
        sym.bid,
        sym.ask,
        sym.digits,
        sym.point,
        sym.spread,
        sym.volume_min,
        sym.stops_level
    );

    let min_dist =
        ((sym.stops_level.max(sym.spread) as f64) * sym.point * 10.0).max(sym.ask * 0.01);
    let vol = sym.volume_min.max(0.01);
    let magic = 20261219_i64;

    let mut opened_pos_ticket: Option<u64> = None;
    let mut opened_pending_ticket: Option<u64> = None;

    let run_res: Result<(), Box<dyn std::error::Error>> = async {
        // --------------------------------------------------------------------
        // 3. Send Market BUY Order (minimum lot)
        // --------------------------------------------------------------------
        println!("\n=== 3. SendOrder (Market BUY {vol} {symbol}) ===");
        let sl_1 = round_digits(sym.bid - min_dist, sym.digits);
        let tp_1 = round_digits(sym.ask + min_dist, sym.digits);
        let t0 = Instant::now();
        let buy_res = client
            .send_order(OrderRequest {
                symbol: symbol.clone(),
                side: OrderSide::Buy,
                order_type: OrderType::Market,
                volume: vol,
                price: 0.0,
                sl: sl_1,
                tp: tp_1,
                deviation_points: 100,
                magic,
                expiration_msc: 0,
                comment: "mb-demo-buy".into(),
            })
            .await?;
        println!(
            "  OK in {:?} -> ticket={}, deal={}, retcode={}, vol={}, price={}, sl={}, tp={}",
            t0.elapsed(),
            buy_res.ticket,
            buy_res.deal_ticket,
            buy_res.retcode,
            buy_res.executed_volume,
            buy_res.executed_price,
            sl_1,
            tp_1
        );

        // Locate opened position ticket (matches buy_res.ticket on MT5 hedging).
        let positions = client.positions(Some(&symbol)).await?;
        let pos = positions
            .iter()
            .find(|p| p.ticket == buy_res.ticket || p.magic == magic)
            .ok_or("opened position not found in GetPositions")?;
        opened_pos_ticket = Some(pos.ticket);
        println!(
            "  Verified position #{}: side={:?} vol={} open={} sl={} tp={} profit={:.2}",
            pos.ticket, pos.side, pos.volume, pos.price_open, pos.sl, pos.tp, pos.profit
        );

        // --------------------------------------------------------------------
        // 4. Modify Position SL/TP
        // --------------------------------------------------------------------
        println!("\n=== 4. ModifyOrder (Position #{} SL/TP) ===", pos.ticket);
        let sl_2 = round_digits(sym.bid - min_dist * 1.25, sym.digits);
        let tp_2 = round_digits(sym.ask + min_dist * 1.25, sym.digits);
        let t0 = Instant::now();
        let mod_pos = client
            .modify_order(ModifyOrderRequest {
                ticket: pos.ticket,
                is_position: true,
                price: 0.0,
                sl: sl_2,
                tp: tp_2,
                expiration_msc: 0,
            })
            .await?;
        println!(
            "  OK in {:?} -> retcode={} ({})",
            t0.elapsed(),
            mod_pos.retcode,
            mod_pos.comment
        );

        let positions_after = client.positions(Some(&symbol)).await?;
        let pos_after = positions_after
            .iter()
            .find(|p| p.ticket == pos.ticket)
            .ok_or("position disappeared after modify")?;
        println!(
            "  Verified updated SL/TP: sl={} (expected {}), tp={} (expected {})",
            pos_after.sl, sl_2, pos_after.tp, tp_2
        );
        assert!((pos_after.sl - sl_2).abs() < sym.point * 2.0);
        assert!((pos_after.tp - tp_2).abs() < sym.point * 2.0);

        // --------------------------------------------------------------------
        // 5. Pending BUY LIMIT Order -> Verify -> Modify -> Cancel
        // --------------------------------------------------------------------
        let lim_price_1 = round_digits(sym.bid * 0.85, sym.digits);
        let lim_sl = round_digits(lim_price_1 - min_dist, sym.digits);
        let lim_tp = round_digits(lim_price_1 + min_dist, sym.digits);
        println!("\n=== 5. SendOrder (Pending BUY LIMIT @ {lim_price_1}) ===");
        let t0 = Instant::now();
        let lim_res = client
            .send_order(OrderRequest {
                symbol: symbol.clone(),
                side: OrderSide::Buy,
                order_type: OrderType::Limit,
                volume: vol,
                price: lim_price_1,
                sl: lim_sl,
                tp: lim_tp,
                deviation_points: 50,
                magic,
                expiration_msc: 0,
                comment: "mb-demo-lim".into(),
            })
            .await?;
        opened_pending_ticket = Some(lim_res.ticket);
        println!(
            "  OK in {:?} -> pending ticket={}, retcode={} ({})",
            t0.elapsed(),
            lim_res.ticket,
            lim_res.retcode,
            lim_res.comment
        );

        let pendings = client.pending_orders(Some(&symbol)).await?;
        let pend = pendings
            .iter()
            .find(|o| o.ticket == lim_res.ticket)
            .ok_or("pending order not found in GetPendingOrders")?;
        println!(
            "  Verified pending #{}: {:?} {:?} vol={} price={} sl={} tp={}",
            pend.ticket, pend.side, pend.order_type, pend.volume, pend.price_open, pend.sl, pend.tp
        );

        let lim_price_2 = round_digits(sym.bid * 0.84, sym.digits);
        println!("\n=== 6. ModifyOrder (Pending #{} -> @ {lim_price_2}) ===", pend.ticket);
        let t0 = Instant::now();
        let mod_pend = client
            .modify_order(ModifyOrderRequest {
                ticket: pend.ticket,
                is_position: false,
                price: lim_price_2,
                sl: lim_sl,
                tp: lim_tp,
                expiration_msc: 0,
            })
            .await?;
        println!(
            "  OK in {:?} -> retcode={} ({})",
            t0.elapsed(),
            mod_pend.retcode,
            mod_pend.comment
        );

        let pendings_after = client.pending_orders(Some(&symbol)).await?;
        let pend_after = pendings_after
            .iter()
            .find(|o| o.ticket == pend.ticket)
            .ok_or("pending order disappeared after modify")?;
        println!(
            "  Verified updated pending price: {} (expected {})",
            pend_after.price_open, lim_price_2
        );
        assert!((pend_after.price_open - lim_price_2).abs() < sym.point * 2.0);

        println!("\n=== 7. CancelOrder (Pending #{}) ===", pend.ticket);
        let t0 = Instant::now();
        let cancel_res = client.cancel_order(pend.ticket).await?;
        opened_pending_ticket = None;
        println!(
            "  OK in {:?} -> retcode={} ({})",
            t0.elapsed(),
            cancel_res.retcode,
            cancel_res.comment
        );

        // --------------------------------------------------------------------
        // 8. Close Market Position
        // --------------------------------------------------------------------
        println!("\n=== 8. ClosePosition (Position #{}) ===", pos.ticket);
        let t0 = Instant::now();
        let close_res = client
            .close_position(ClosePositionRequest {
                ticket: pos.ticket,
                volume: 0.0,
                deviation_points: 100,
                comment: "mb-demo-close".into(),
            })
            .await?;
        opened_pos_ticket = None;
        println!(
            "  OK in {:?} -> deal={}, retcode={}, closed_vol={}, price={} ({})",
            t0.elapsed(),
            close_res.deal_ticket,
            close_res.retcode,
            close_res.executed_volume,
            close_res.executed_price,
            close_res.comment
        );

        let final_pos = client.positions(Some(&symbol)).await?;
        let final_pend = client.pending_orders(Some(&symbol)).await?;
        println!(
            "\n=== Final Account State ===\n  Open positions on {symbol}: {}\n  Pending orders on {symbol}: {}",
            final_pos.len(),
            final_pend.len()
        );
        Ok(())
    }
    .await;

    // Best-effort cleanup if any intermediate assertion failed.
    if let Some(t) = opened_pending_ticket {
        eprintln!("Cleanup: canceling leftover pending order #{t}...");
        let _ = client.cancel_order(t).await;
    }
    if let Some(t) = opened_pos_ticket {
        eprintln!("Cleanup: closing leftover position #{t}...");
        let _ = client
            .close_position(ClosePositionRequest {
                ticket: t,
                volume: 0.0,
                deviation_points: 100,
                comment: "mb-cleanup".into(),
            })
            .await;
    }

    run_res
}
