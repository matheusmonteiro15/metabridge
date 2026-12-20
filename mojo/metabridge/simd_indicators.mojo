"""Native SIMD[DType.float64, W] market indicators operating directly on SoA buffers."""

from std.math import sqrt
from std.sys.info import simd_width_of


comptime F64_WIDTH: Int = simd_width_of[DType.float64]()


struct BollingerBands(Movable, Sized):
    var middle: List[Float64]
    var upper: List[Float64]
    var lower: List[Float64]

    def __init__(
        out self,
        var middle: List[Float64],
        var upper: List[Float64],
        var lower: List[Float64],
    ):
        self.middle = middle^
        self.upper = upper^
        self.lower = lower^

    def __len__(self) -> Int:
        return len(self.middle)


def simd_mean(data: List[Float64]) -> Float64:
    """Computes arithmetic mean using native AVX2/AVX-512/NEON float64 SIMD lanes."""
    var n = len(data)
    if n == 0:
        return 0.0
    var ptr = data.unsafe_ptr()
    var acc = SIMD[DType.float64, F64_WIDTH](0.0)
    var i = 0
    while i + F64_WIDTH <= n:
        acc += ptr.unsafe_load[width=F64_WIDTH](i)
        i += F64_WIDTH
    var total = acc.reduce_add()
    while i < n:
        total += ptr.unsafe_load(i)
        i += 1
    return total / Float64(n)


def simd_stddev(data: List[Float64]) -> Float64:
    """Computes population standard deviation with vectorized sum of squared deviations."""
    var n = len(data)
    if n == 0:
        return 0.0
    var mean = simd_mean(data)
    var mean_v = SIMD[DType.float64, F64_WIDTH](mean)
    var ptr = data.unsafe_ptr()
    var sq_acc = SIMD[DType.float64, F64_WIDTH](0.0)
    var i = 0
    while i + F64_WIDTH <= n:
        var diff = ptr.unsafe_load[width=F64_WIDTH](i) - mean_v
        sq_acc += diff * diff
        i += F64_WIDTH
    var sq_sum = sq_acc.reduce_add()
    while i < n:
        var d = ptr.unsafe_load(i) - mean
        sq_sum += d * d
        i += 1
    return sqrt(sq_sum / Float64(n))


def simd_pct_returns(closes: List[Float64]) -> List[Float64]:
    """Vectorized bar-to-bar percentage returns: `(c[i] - c[i-1]) / c[i-1]`."""
    var n = len(closes)
    var out = List[Float64](capacity=n)
    if n == 0:
        return out^
    for _ in range(n):
        out.append(0.0)
    if n == 1:
        return out^

    var src = closes.unsafe_ptr()
    var dst = out.unsafe_ptr()
    var i = 1
    while i + F64_WIDTH <= n:
        var prev = src.unsafe_load[width=F64_WIDTH](i - 1)
        var cur = src.unsafe_load[width=F64_WIDTH](i)
        var ret = (cur - prev) / prev
        dst.unsafe_store[width=F64_WIDTH](i, ret)
        i += F64_WIDTH
    while i < n:
        var prev = src.unsafe_load(i - 1)
        var cur = src.unsafe_load(i)
        dst.unsafe_store(i, (cur - prev) / prev)
        i += 1
    return out^


def scalar_pct_returns(closes: List[Float64]) -> List[Float64]:
    """Reference scalar implementation for equivalence tests and benchmarks."""
    var n = len(closes)
    var out = List[Float64](capacity=n)
    if n == 0:
        return out^
    out.append(0.0)
    for i in range(1, n):
        var prev = closes[i - 1]
        out.append((closes[i] - prev) / prev)
    return out^


def simd_sma(closes: List[Float64], period: Int) -> List[Float64]:
    """Rolling Simple Moving Average over contiguous SoA close prices."""
    var n = len(closes)
    var out = List[Float64](capacity=n)
    if n == 0 or period <= 0:
        return out^
    for _ in range(n):
        out.append(0.0)
    if n < period:
        return out^

    var src = closes.unsafe_ptr()
    var dst = out.unsafe_ptr()
    var inv_p = 1.0 / Float64(period)

    # SIMD-accelerated initial window sum.
    var acc = SIMD[DType.float64, F64_WIDTH](0.0)
    var k = 0
    while k + F64_WIDTH <= period:
        acc += src.unsafe_load[width=F64_WIDTH](k)
        k += F64_WIDTH
    var window_sum = acc.reduce_add()
    while k < period:
        window_sum += src.unsafe_load(k)
        k += 1

    dst.unsafe_store(period - 1, window_sum * inv_p)
    for i in range(period, n):
        window_sum += src.unsafe_load(i) - src.unsafe_load(i - period)
        dst.unsafe_store(i, window_sum * inv_p)
    return out^


def simd_bollinger_bands(
    closes: List[Float64], period: Int, num_std: Float64 = 2.0
) -> BollingerBands:
    """Vectorized Bollinger Bands (Middle, Upper, Lower) using SIMD window reductions."""
    var n = len(closes)
    var mid = List[Float64](capacity=n)
    var up = List[Float64](capacity=n)
    var low = List[Float64](capacity=n)
    for _ in range(n):
        mid.append(0.0)
        up.append(0.0)
        low.append(0.0)

    if n < period or period <= 0:
        return BollingerBands(mid^, up^, low^)

    var src = closes.unsafe_ptr()
    var mid_p = mid.unsafe_ptr()
    var up_p = up.unsafe_ptr()
    var low_p = low.unsafe_ptr()
    var inv_p = 1.0 / Float64(period)

    for i in range(period - 1, n):
        var start = i - period + 1
        var sum_v = SIMD[DType.float64, F64_WIDTH](0.0)
        var j = 0
        while j + F64_WIDTH <= period:
            sum_v += src.unsafe_load[width=F64_WIDTH](start + j)
            j += F64_WIDTH
        var s = sum_v.reduce_add()
        while j < period:
            s += src.unsafe_load(start + j)
            j += 1
        var mean = s * inv_p

        var mean_v = SIMD[DType.float64, F64_WIDTH](mean)
        var var_v = SIMD[DType.float64, F64_WIDTH](0.0)
        j = 0
        while j + F64_WIDTH <= period:
            var d = src.unsafe_load[width=F64_WIDTH](start + j) - mean_v
            var_v += d * d
            j += F64_WIDTH
        var sq_sum = var_v.reduce_add()
        while j < period:
            var d = src.unsafe_load(start + j) - mean
            sq_sum += d * d
            j += 1
        var sd = sqrt(sq_sum * inv_p)

        mid_p.unsafe_store(i, mean)
        up_p.unsafe_store(i, mean + num_std * sd)
        low_p.unsafe_store(i, mean - num_std * sd)

    return BollingerBands(mid^, up^, low^)


def scalar_bollinger_bands(
    closes: List[Float64], period: Int, num_std: Float64 = 2.0
) -> BollingerBands:
    """Reference scalar Bollinger Bands for equivalence checks and SIMD speedup benchmarks."""
    var n = len(closes)
    var mid = List[Float64](capacity=n)
    var up = List[Float64](capacity=n)
    var low = List[Float64](capacity=n)
    for _ in range(n):
        mid.append(0.0)
        up.append(0.0)
        low.append(0.0)

    if n < period or period <= 0:
        return BollingerBands(mid^, up^, low^)

    var inv_p = 1.0 / Float64(period)
    for i in range(period - 1, n):
        var start = i - period + 1
        var s: Float64 = 0.0
        for j in range(period):
            s += closes[start + j]
        var mean = s * inv_p
        var sq_sum: Float64 = 0.0
        for j in range(period):
            var d = closes[start + j] - mean
            sq_sum += d * d
        var sd = sqrt(sq_sum * inv_p)
        mid[i] = mean
        up[i] = mean + num_std * sd
        low[i] = mean - num_std * sd

    return BollingerBands(mid^, up^, low^)


def simd_rsi(closes: List[Float64], period: Int = 14) -> List[Float64]:
    """Wilder RSI with SIMD-vectorized bar delta pass."""
    var n = len(closes)
    var out = List[Float64](capacity=n)
    for _ in range(n):
        out.append(0.0)
    if n <= period or period <= 0:
        return out^

    var gains = List[Float64](capacity=n)
    var losses = List[Float64](capacity=n)
    for _ in range(n):
        gains.append(0.0)
        losses.append(0.0)

    var src = closes.unsafe_ptr()
    var g_ptr = gains.unsafe_ptr()
    var l_ptr = losses.unsafe_ptr()
    var zero_v = SIMD[DType.float64, F64_WIDTH](0.0)

    var i = 1
    while i + F64_WIDTH <= n:
        var diff = src.unsafe_load[width=F64_WIDTH](i) - src.unsafe_load[width=F64_WIDTH](i - 1)
        var pos = diff.gt(zero_v).select(diff, zero_v)
        var neg = diff.lt(zero_v).select(-diff, zero_v)
        g_ptr.unsafe_store[width=F64_WIDTH](i, pos)
        l_ptr.unsafe_store[width=F64_WIDTH](i, neg)
        i += F64_WIDTH
    while i < n:
        var d = src.unsafe_load(i) - src.unsafe_load(i - 1)
        if d > 0.0:
            g_ptr.unsafe_store(i, d)
        else:
            l_ptr.unsafe_store(i, -d)
        i += 1

    var avg_gain: Float64 = 0.0
    var avg_loss: Float64 = 0.0
    for j in range(1, period + 1):
        avg_gain += gains[j]
        avg_loss += losses[j]
    avg_gain /= Float64(period)
    avg_loss /= Float64(period)

    var inv_p = 1.0 / Float64(period)
    var p_minus_1 = Float64(period - 1)

    if avg_loss == 0.0:
        out[period] = 100.0
    else:
        var rs = avg_gain / avg_loss
        out[period] = 100.0 - (100.0 / (1.0 + rs))

    for j in range(period + 1, n):
        avg_gain = (avg_gain * p_minus_1 + gains[j]) * inv_p
        avg_loss = (avg_loss * p_minus_1 + losses[j]) * inv_p
        if avg_loss == 0.0:
            out[j] = 100.0
        else:
            var rs = avg_gain / avg_loss
            out[j] = 100.0 - (100.0 / (1.0 + rs))

    return out^
