"""MetaBridge native Mojo 1.x client package (MBP/1 over POSIX FFI + SIMD)."""

from .codec import ByteReader, ByteWriter
from .protocol import (
    AccountInfo,
    CopyRatesRequest,
    ErrorCode,
    ErrorPayload,
    Frame,
    FrameHeader,
    HandshakeRequest,
    ModifyOrderRequest,
    MsgType,
    Opcode,
    OrderRequest,
    OrderResult,
    OrderSide,
    OrderType,
    PendingOrder,
    PingMode,
    Platform,
    Position,
    RatesBatch,
    SubscribeAction,
    SymbolInfo,
    TerminalCapabilities,
    TerminalInfo,
    Tick,
    Timeframe,
)
from .socket import TcpSocket
from .client import MetaBridgeClient
from .simd_indicators import (
    BollingerBands,
    simd_bollinger_bands,
    simd_mean,
    simd_pct_returns,
    simd_rsi,
    simd_sma,
    simd_stddev,
)
