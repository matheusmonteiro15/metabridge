"""Offline unit tests for MetaBridge Mojo MBP/1 codec, framing, SoA decode, and SIMD parity."""

from std.math import abs

from metabridge.codec import ByteReader, ByteWriter
from metabridge.protocol import (
    FrameHeader,
    MsgType,
    Opcode,
    RatesBatch,
)
from metabridge.simd_indicators import (
    F64_WIDTH,
    scalar_bollinger_bands,
    scalar_pct_returns,
    simd_bollinger_bands,
    simd_mean,
    simd_pct_returns,
    simd_rsi,
    simd_sma,
    simd_stddev,
)


def assert_close(a: Float64, b: Float64, eps: Float64 = 1e-10) raises:
    if abs(a - b) > eps:
        raise Error("mismatch: " + String(a) + " != " + String(b))


def test_codec_and_header() raises:
    var w = ByteWriter(64)
    w.write_u8(42)
    w.write_bool(True)
    w.write_u16(0x1234)
    w.write_i32(-987654)
    w.write_i64(1_797_704_825_771)
    w.write_f64(46737.91)
    w.write_str("BTCUSDm")

    var r = ByteReader(w^.take_bytes())
    if r.read_u8() != 42:
        raise Error("u8 mismatch")
    if not r.read_bool():
        raise Error("bool mismatch")
    if r.read_u16() != 0x1234:
        raise Error("u16 mismatch")
    if r.read_i32() != -987654:
        raise Error("i32 mismatch")
    if r.read_i64() != 1_797_704_825_771:
        raise Error("i64 mismatch")
    assert_close(r.read_f64(), 46737.91)
    if r.read_str() != "BTCUSDm":
        raise Error("str mismatch")

    var hdr = FrameHeader(MsgType.REQUEST, Opcode.COPY_RATES, 99, 128, flags=1)
    var hw = ByteWriter(16)
    hdr.encode(hw)
    var raw = hw^.take_bytes()
    if raw[0] != 0x4D or raw[1] != 0x54:
        raise Error("magic bytes mismatch")
    var decoded = FrameHeader.decode(raw^)
    if decoded.opcode != Opcode.COPY_RATES or decoded.request_id != 99 or decoded.payload_len != 128:
        raise Error("header round-trip mismatch")
    print("  [PASS] test_codec_and_header")


def test_soa_rates_decode() raises:
    var w = ByteWriter(256)
    w.write_u32(3)  # count
    w.write_u32(0)  # flags
    # times
    w.write_i64(1000)
    w.write_i64(2000)
    w.write_i64(3000)
    # opens
    w.write_f64(100.0)
    w.write_f64(101.0)
    w.write_f64(102.0)
    # highs
    w.write_f64(105.0)
    w.write_f64(106.0)
    w.write_f64(107.0)
    # lows
    w.write_f64(99.0)
    w.write_f64(100.0)
    w.write_f64(101.0)
    # closes
    w.write_f64(101.5)
    w.write_f64(102.5)
    w.write_f64(103.5)
    # tick_vols
    w.write_i64(10)
    w.write_i64(20)
    w.write_i64(30)
    # spreads
    w.write_i32(4)
    w.write_i32(5)
    w.write_i32(6)

    var batch = RatesBatch.decode(w^.take_bytes())
    if len(batch) != 3:
        raise Error("unexpected batch len")
    assert_close(batch.closes[2], 103.5)
    if batch.times_msc[1] != 2000 or batch.spreads[2] != 6:
        raise Error("SoA field mismatch")
    print("  [PASS] test_soa_rates_decode")


def test_simd_parity() raises:
    var n = 257  # Non-multiple of SIMD width to exercise tail loops!
    var closes = List[Float64](capacity=n)
    for i in range(n):
        closes.append(100.0 + Float64(i) * 0.25 + Float64((i * 17) % 11) * 0.1)

    var r_simd = simd_pct_returns(closes)
    var r_scal = scalar_pct_returns(closes)
    for i in range(n):
        assert_close(r_simd[i], r_scal[i], 1e-12)

    var bb_simd = simd_bollinger_bands(closes, 20, 2.0)
    var bb_scal = scalar_bollinger_bands(closes, 20, 2.0)
    for i in range(n):
        assert_close(bb_simd.middle[i], bb_scal.middle[i], 1e-9)
        assert_close(bb_simd.upper[i], bb_scal.upper[i], 1e-9)
        assert_close(bb_simd.lower[i], bb_scal.lower[i], 1e-9)

    var sma20 = simd_sma(closes, 20)
    assert_close(sma20[n - 1], bb_scal.middle[n - 1], 1e-9)

    var rsi = simd_rsi(closes, 14)
    if rsi[n - 1] < 0.0 or rsi[n - 1] > 100.0:
        raise Error("RSI out of [0, 100] range")

    var m = simd_mean(closes)
    var sd = simd_stddev(closes)
    if m <= 100.0 or sd <= 0.0:
        raise Error("invalid mean/stddev")

    print("  [PASS] test_simd_parity (SIMD width=" + String(F64_WIDTH) + "x float64)")


def main() raises:
    print("=== MetaBridge Mojo 1.3 Offline Test Suite ===")
    test_codec_and_header()
    test_soa_rates_decode()
    test_simd_parity()
    print("All Mojo tests passed!")
