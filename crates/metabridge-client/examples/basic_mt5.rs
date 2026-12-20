use std::time::Duration;

use metabridge_client::protocol::{PingMode, Timeframe};
use metabridge_client::{ClientConfig, MetaBridgeClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr = std::env::var("METABRIDGE_ADDR").unwrap_or_else(|_| "127.0.0.1:5555".into());
    let token = std::env::var("METABRIDGE_TOKEN").unwrap_or_default();

    let cfg = ClientConfig::new(addr)
        .with_auth_token(token)
        .with_client_name("metabridge-example-basic");

    println!("Connecting to {} ...", cfg.addr);
    let client = MetaBridgeClient::connect(cfg).await?;
    println!("Connected! Capabilities: {:?}", client.capabilities());

    let dll_rtt = client.ping(PingMode::DllFastPath).await?;
    let ea_rtt = client.ping(PingMode::EaRoundTrip).await?;
    println!(
        "Ping RTT -> DLL fast path: {:?}, EA round-trip: {:?}",
        dll_rtt, ea_rtt
    );

    let term = client.terminal_info().await?;
    println!(
        "Terminal: {} (build {}, connected={})",
        term.name, term.build, term.connected
    );

    let acc = client.account_info().await?;
    println!(
        "Account #{} ({:?}, {:?}): balance={:.2} {}, equity={:.2}",
        acc.login, acc.trade_mode, acc.margin_mode, acc.balance, acc.currency, acc.equity
    );

    let symbol = std::env::var("METABRIDGE_SYMBOL").unwrap_or_else(|_| "EURUSD".into());
    let info = client.symbol_info(&symbol).await?;
    println!(
        "Symbol {}: bid={}, ask={}, digits={}, spread={}",
        info.symbol, info.bid, info.ask, info.digits, info.spread
    );

    let rates = client.copy_rates(&symbol, Timeframe::M1, 0, 5).await?;
    println!(
        "Fetched {} M1 bars (SoA closes slice len={}):",
        rates.len(),
        rates.closes.len()
    );
    for bar in rates.bars() {
        println!(
            "  ts={} O={:.5} H={:.5} L={:.5} C={:.5} vol={}",
            bar.time_msc, bar.open, bar.high, bar.low, bar.close, bar.tick_volume
        );
    }

    let mut ticks = client.tick_receiver();
    let active = client.subscribe_ticks([&symbol]).await?;
    println!(
        "Subscribed to ticks: {:?}. Waiting up to 5s for live ticks...",
        active
    );

    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    let mut received = 0usize;
    loop {
        tokio::select! {
            _ = &mut deadline => break,
            res = ticks.recv() => {
                if let Ok(tick) = res {
                    received += 1;
                    println!("  [TICK #{received}] {} bid={} ask={} ts={}", tick.symbol, tick.bid, tick.ask, tick.time_msc);
                    if received >= 5 {
                        break;
                    }
                }
            }
        }
    }

    Ok(())
}
