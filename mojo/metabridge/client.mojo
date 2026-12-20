"""Native Mojo 1.x MetaBridge client over POSIX TCP sockets (no Python, no GIL)."""

from std.time import perf_counter_ns

from .codec import ByteReader, ByteWriter
from .protocol import (
    HEADER_LEN,
    AccountInfo,
    CopyRatesRequest,
    ErrorPayload,
    Frame,
    FrameHeader,
    HandshakeRequest,
    ModifyOrderRequest,
    MsgType,
    Opcode,
    OrderRequest,
    OrderResult,
    PendingOrder,
    PingMode,
    Position,
    RatesBatch,
    SubscribeAction,
    SymbolInfo,
    TerminalCapabilities,
    TerminalInfo,
    Tick,
)
from .socket import TcpSocket


struct MetaBridgeClient(Movable):
    """Synchronous low-latency MetaBridge client in pure Mojo 1.x."""

    var sock: TcpSocket
    var capabilities: TerminalCapabilities
    var next_req_id: UInt32
    var timeout_ms: Int
    var buffered_ticks: List[Tick]

    def __init__(
        out self,
        var sock: TcpSocket,
        capabilities: TerminalCapabilities,
        timeout_ms: Int = 10_000,
    ):
        self.sock = sock^
        self.capabilities = capabilities.copy()
        self.next_req_id = 2
        self.timeout_ms = timeout_ms
        self.buffered_ticks = List[Tick]()

    def close(mut self):
        self.sock.close()

    @staticmethod
    def connect(
        host: String = "127.0.0.1",
        port: Int = 5555,
        auth_token: String = "",
        client_name: String = "metabridge-mojo/0.1.0",
        timeout_ms: Int = 10_000,
    ) raises -> MetaBridgeClient:
        var sock = TcpSocket.connect(host, port)
        var hs_req = HandshakeRequest(client_name, auth_token)
        var payload = hs_req.encode_bytes()
        var hdr = FrameHeader(
            msg_type=MsgType.REQUEST,
            opcode=Opcode.HANDSHAKE,
            request_id=1,
            payload_len=UInt32(len(payload)),
        )
        var frame = Frame(hdr, payload^)
        sock.send_all(frame.encode_bytes())

        var resp = _recv_frame(sock, timeout_ms)
        var msg_type = resp.header.msg_type
        var resp_payload = resp^.into_payload()
        if msg_type == MsgType.ERROR:
            var err = ErrorPayload.decode(resp_payload^)
            raise Error(
                "Handshake failed (code="
                + String(err.code)
                + "): "
                + err.message
            )
        if msg_type != MsgType.RESPONSE:
            raise Error("unexpected handshake response type: " + String(msg_type))

        var caps = TerminalCapabilities.decode(resp_payload^)
        return MetaBridgeClient(sock^, caps, timeout_ms)

    def _alloc_req_id(mut self) -> UInt32:
        var id = self.next_req_id
        self.next_req_id += 1
        if self.next_req_id == 0:
            self.next_req_id = 1
        return id

    def _rpc(
        mut self,
        msg_type: UInt8,
        opcode: UInt16,
        var payload: List[UInt8],
    ) raises -> List[UInt8]:
        var req_id = self._alloc_req_id()
        var hdr = FrameHeader(
            msg_type=msg_type,
            opcode=opcode,
            request_id=req_id,
            payload_len=UInt32(len(payload)),
        )
        var frame = Frame(hdr, payload^)
        self.sock.send_all(frame.encode_bytes())

        while True:
            var resp = _recv_frame(self.sock, self.timeout_ms)
            var r_hdr = resp.header.copy()
            var r_payload = resp^.into_payload()
            # Buffer unsolicited real-time ticks arriving while waiting for an RPC reply.
            if r_hdr.msg_type == MsgType.EVENT and r_hdr.opcode == Opcode.TICK_EVENT:
                self.buffered_ticks.append(Tick.decode(r_payload^))
                continue

            if r_hdr.request_id != req_id:
                raise Error(
                    "mismatched request_id: expected "
                    + String(req_id)
                    + ", got "
                    + String(r_hdr.request_id)
                )

            if r_hdr.msg_type == MsgType.ERROR:
                var err = ErrorPayload.decode(r_payload^)
                raise Error(
                    "Remote error (code="
                    + String(err.code)
                    + ", broker_retcode="
                    + String(err.broker_retcode)
                    + "): "
                    + err.message
                )

            if r_hdr.msg_type == MsgType.RESPONSE or r_hdr.msg_type == MsgType.HEARTBEAT:
                return r_payload^

            raise Error("unexpected wire msg_type: " + String(r_hdr.msg_type))

    def ping_ns(mut self, mode: UInt8 = PingMode.DLL_FAST_PATH) raises -> UInt64:
        """Measures round-trip latency in nanoseconds."""
        var t0 = perf_counter_ns()
        var w = ByteWriter(16)
        w.write_i64(Int64(t0))
        w.write_u8(mode)
        var _resp = self._rpc(MsgType.HEARTBEAT, Opcode.PING, w^.take_bytes())
        return UInt64(perf_counter_ns() - t0)

    def account_info(mut self) raises -> AccountInfo:
        var resp = self._rpc(MsgType.REQUEST, Opcode.GET_ACCOUNT_INFO, List[UInt8]())
        return AccountInfo.decode(resp^)

    def terminal_info(mut self) raises -> TerminalInfo:
        var resp = self._rpc(MsgType.REQUEST, Opcode.GET_TERMINAL_INFO, List[UInt8]())
        return TerminalInfo.decode(resp^)

    def symbol_info(mut self, symbol: String) raises -> SymbolInfo:
        var w = ByteWriter(32)
        w.write_str(symbol)
        var resp = self._rpc(MsgType.REQUEST, Opcode.GET_SYMBOL_INFO, w^.take_bytes())
        return SymbolInfo.decode(resp^)

    def last_tick(mut self, symbol: String) raises -> Tick:
        var w = ByteWriter(32)
        w.write_str(symbol)
        var resp = self._rpc(MsgType.REQUEST, Opcode.GET_LAST_TICK, w^.take_bytes())
        return Tick.decode(resp^)

    def copy_rates(
        mut self,
        symbol: String,
        timeframe: UInt32,
        start_pos: UInt32,
        count: UInt32,
    ) raises -> RatesBatch:
        """Fetches historical OHLCV bars in contiguous Struct-of-Arrays (SoA) layout."""
        var req = CopyRatesRequest(symbol, timeframe, start_pos, count)
        var resp = self._rpc(MsgType.REQUEST, Opcode.COPY_RATES, req.encode_bytes())
        return RatesBatch.decode(resp^)

    def subscribe_ticks(mut self, symbols: List[String]) raises -> List[String]:
        return self._mutate_subscriptions(SubscribeAction.SUBSCRIBE, symbols)

    def unsubscribe_ticks(mut self, symbols: List[String]) raises -> List[String]:
        return self._mutate_subscriptions(SubscribeAction.UNSUBSCRIBE, symbols)

    def _mutate_subscriptions(
        mut self, action: UInt8, symbols: List[String]
    ) raises -> List[String]:
        var w = ByteWriter(64)
        w.write_u8(action)
        w.write_u16(UInt16(len(symbols)))
        for i in range(len(symbols)):
            w.write_str(symbols[i])
        var resp = self._rpc(MsgType.REQUEST, Opcode.SUBSCRIBE_TICKS, w^.take_bytes())
        var r = ByteReader(resp^)
        var n = Int(r.read_u16())
        var out = List[String](capacity=n)
        for _ in range(n):
            out.append(r.read_str())
        return out^

    def poll_tick(mut self, timeout_ms: Int = 1000) raises -> Optional[Tick]:
        """Returns the next live TickEvent, or None if `timeout_ms` elapses."""
        if len(self.buffered_ticks) > 0:
            var first = self.buffered_ticks[0].copy()
            var rest = List[Tick](capacity=len(self.buffered_ticks) - 1)
            for i in range(1, len(self.buffered_ticks)):
                rest.append(self.buffered_ticks[i].copy())
            self.buffered_ticks = rest^
            return first^

        if not self.sock.poll_readable(timeout_ms):
            return None

        var frame = _recv_frame(self.sock, self.timeout_ms)
        var f_hdr = frame.header.copy()
        var f_payload = frame^.into_payload()
        if f_hdr.msg_type == MsgType.EVENT and f_hdr.opcode == Opcode.TICK_EVENT:
            return Tick.decode(f_payload^)
        return None

    def positions(mut self, symbol_filter: String = "") raises -> List[Position]:
        var w = ByteWriter(32)
        w.write_str(symbol_filter)
        var resp = self._rpc(MsgType.REQUEST, Opcode.GET_POSITIONS, w^.take_bytes())
        return Position.decode_list(resp^)

    def pending_orders(mut self, symbol_filter: String = "") raises -> List[PendingOrder]:
        var w = ByteWriter(32)
        w.write_str(symbol_filter)
        var resp = self._rpc(MsgType.REQUEST, Opcode.GET_PENDING_ORDERS, w^.take_bytes())
        return PendingOrder.decode_list(resp^)

    def send_order(mut self, req: OrderRequest) raises -> OrderResult:
        var resp = self._rpc(MsgType.REQUEST, Opcode.SEND_ORDER, req.encode_bytes())
        return OrderResult.decode(resp^)

    def modify_order(mut self, req: ModifyOrderRequest) raises -> OrderResult:
        var resp = self._rpc(MsgType.REQUEST, Opcode.MODIFY_ORDER, req.encode_bytes())
        return OrderResult.decode(resp^)

    def close_position(
        mut self,
        ticket: UInt64,
        volume: Float64 = 0.0,
        deviation_points: UInt32 = 50,
        comment: String = "",
    ) raises -> OrderResult:
        var w = ByteWriter(48)
        w.write_u64(ticket)
        w.write_f64(volume)
        w.write_u32(deviation_points)
        w.write_str(comment)
        var resp = self._rpc(MsgType.REQUEST, Opcode.CLOSE_POSITION, w^.take_bytes())
        return OrderResult.decode(resp^)

    def cancel_order(mut self, ticket: UInt64) raises -> OrderResult:
        var w = ByteWriter(16)
        w.write_u64(ticket)
        var resp = self._rpc(MsgType.REQUEST, Opcode.CANCEL_ORDER, w^.take_bytes())
        return OrderResult.decode(resp^)


def _recv_frame(sock: TcpSocket, timeout_ms: Int) raises -> Frame:
    var hdr_bytes = sock.recv_exact(HEADER_LEN, timeout_ms)
    var hdr = FrameHeader.decode(hdr_bytes^)
    var payload = sock.recv_exact(Int(hdr.payload_len), timeout_ms)
    return Frame(hdr, payload^)
