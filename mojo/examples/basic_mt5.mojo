"""Live Mojo 1.3.0 client example talking directly to Windows MT5 over POSIX TCP + SIMD analytics."""

from std.time import perf_counter_ns
from std.sys.info import CompilationTarget

from metabridge import (
    MetaBridgeClient,
    PingMode,
    Timeframe,
    simd_bollinger_bands,
    simd_mean,
    simd_pct_returns,
    simd_rsi,
    simd_sma,
    simd_stddev,
)
from metabridge.simd_indicators import F64_WIDTH, scalar_bollinger_bands


def _median_us(mut samples: List[UInt64]) -> Float64:
    # Simple insertion sort (n <= 50)
    for i in range(1, len(samples)):
        var key = samples[i]
        var j = i - 1
        while j >= 0 and samples[j] > key:
            samples[j + 1] = samples[j]
            j -= 1
        samples[j + 1] = key
    return Float64(samples[len(samples) // 2]) / 1000.0


def main() raises:
    var host = String("127.0.0.1")
    var port = 5555
    var symbol = String("BTCUSDm")

    print(
        "=== MetaBridge Native Mojo Client (SIMD f64 width="
        + String(F64_WIDTH)
        + ", AVX2="
        + String(CompilationTarget.has_avx2())
        + ", FMA="
        + String(CompilationTarget.has_fma())
        + ") ==="
    )
    print("Connecting via native POSIX libc socket to " + host + ":" + String(port) + " ...")

    var client = MetaBridgeClient.connect(host, port, "", "metabridge-mojo/0.1.0")
    print(
        "Connected! Platform=MT"
        + String(client.capabilities.platform)
        + " | Build="
        + String(client.capabilities.terminal_build)
        + " | MarginMode="
        + String(client.capabilities.margin_mode)
    )

    # 1. Ping Latency Benchmark (WSL2 Mojo -> Windows MT5 DLL & EA)
    _ = client.ping_ns(PingMode.DLL_FAST_PATH)
    _ = client.ping_ns(PingMode.EA_ROUND_TRIP)

    var dll_rtts = List[UInt64](capacity=30)
    var ea_rtts = List[UInt64](capacity=30)
    for _ in range(30):
        dll_rtts.append(client.ping_ns(PingMode.DLL_FAST_PATH))
    for _ in range(30):
        ea_rtts.append(client.ping_ns(PingMode.EA_ROUND_TRIP))

    var dll_med = _median_us(dll_rtts)
    var ea_med = _median_us(ea_rtts)
    print(
        "Ping RTT (WSL2 Mojo -> Win MT5) | DLL fast-path median="
        + String(dll_med)
        + " us (min="
        + String(Float64(dll_rtts[0]) / 1000.0)
        + " us) | EA round-trip median="
        + String(ea_med)
        + " us (min="
        + String(Float64(ea_rtts[0]) / 1000.0)
        + " us)"
    )

    # 2. Terminal, Account & Symbol Info
    var term = client.terminal_info()
    var acc = client.account_info()
    var sym = client.symbol_info(symbol)
    print("Terminal: " + term.name + " (build=" + String(term.build) + ", connected=" + String(term.connected) + ")")
    print(
        "Account #"
        + String(acc.login)
        + " ("
        + acc.currency
        + "): balance="
        + String(acc.balance)
        + ", equity="
        + String(acc.equity)
        + ", server="
        + acc.server
    )
    print(
        "Symbol "
        + sym.symbol
        + ": bid="
        + String(sym.bid)
        + ", ask="
        + String(sym.ask)
        + ", spread="
        + String(sym.spread)
        + ", digits="
        + String(sym.digits)
    )

    # 3. Fetch 5,000 M1 Bars in SoA Layout & Run Native Mojo SIMD Analytics + Benchmark
    var t_fetch = perf_counter_ns()
    var rates = client.copy_rates(symbol, Timeframe.M1, 0, 5000)
    var fetch_ms = Float64(perf_counter_ns() - t_fetch) / 1_000_000.0
    var n = len(rates)
    print("\n=== CopyRates SoA + Native Mojo SIMD Analytics ===")
    print("Fetched " + String(n) + " M1 bars in " + String(fetch_ms) + " ms")

    if n >= 25:
        var mean_close = simd_mean(rates.closes)
        var std_close = simd_stddev(rates.closes)
        var rets = simd_pct_returns(rates.closes)
        var sma20 = simd_sma(rates.closes, 20)
        var rsi14 = simd_rsi(rates.closes, 14)

        # Benchmark Scalar vs SIMD Bollinger Bands(20, 2.0) over 50 iterations on real MT5 data
        var iters = 50
        var t_s0 = perf_counter_ns()
        var bb_s = scalar_bollinger_bands(rates.closes, 20, 2.0)
        for _ in range(iters - 1):
            bb_s = scalar_bollinger_bands(rates.closes, 20, 2.0)
        var scalar_us = Float64(perf_counter_ns() - t_s0) / (1000.0 * Float64(iters))

        var t_v0 = perf_counter_ns()
        var bb_v = simd_bollinger_bands(rates.closes, 20, 2.0)
        for _ in range(iters - 1):
            bb_v = simd_bollinger_bands(rates.closes, 20, 2.0)
        var simd_us = Float64(perf_counter_ns() - t_v0) / (1000.0 * Float64(iters))

        var last = n - 1
        print("  Close mean=" + String(mean_close) + ", stddev=" + String(std_close))
        print(
            "  Latest bar ["
            + String(rates.times_msc[last])
            + "]: close="
            + String(rates.closes[last])
            + ", ret="
            + String(rets[last] * 100.0)
            + "%, SMA20="
            + String(sma20[last])
            + ", RSI14="
            + String(rsi14[last])
        )
        print(
            "  Bollinger(20, 2.0): lower="
            + String(bb_v.lower[last])
            + ", mid="
            + String(bb_v.middle[last])
            + ", upper="
            + String(bb_v.upper[last])
        )
        print(
            "  Bollinger(20) x"
            + String(n)
            + " bars avg -> Scalar="
            + String(scalar_us)
            + " us | Mojo SIMD="
            + String(simd_us)
            + " us | Speedup="
            + String(scalar_us / simd_us)
            + "x"
        )
        _ = bb_s^

    # 4. Live Real-Time Tick Stream into Mojo (no GIL, POSIX poll())
    print("\n=== Live Tick Stream (POSIX poll -> Windows MT5) ===")
    var subs_req = List[String]()
    subs_req.append(symbol)
    var active = client.subscribe_ticks(subs_req)
    print("Subscribed to " + String(len(active)) + " symbol(s). Waiting for 5 live ticks...")

    var received = 0
    var attempts = 0
    while received < 5 and attempts < 10:
        attempts += 1
        var maybe_tick = client.poll_tick(1500)
        if maybe_tick:
            var tk = maybe_tick.value().copy()
            received += 1
            print(
                "  [MOJO TICK #"
                + String(received)
                + "] "
                + tk.symbol
                + " bid="
                + String(tk.bid)
                + " ask="
                + String(tk.ask)
                + " ts="
                + String(tk.time_msc)
            )

    client.close()
    print("\nMojo client disconnected cleanly.")
