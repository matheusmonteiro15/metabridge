"""MetaBridge Binary Wire Protocol v1 (MBP/1) framing, opcodes, and SoA domain types."""

from .codec import ByteReader, ByteWriter


comptime MAGIC_0: UInt8 = 0x4D  # 'M'
comptime MAGIC_1: UInt8 = 0x54  # 'T'
comptime PROTOCOL_VERSION: UInt8 = 1
comptime HEADER_LEN: Int = 16
comptime MAX_PAYLOAD_LEN: Int = 16 * 1024 * 1024
comptime MAX_RATES_COUNT: Int = 200_000


struct MsgType:
    comptime REQUEST: UInt8 = 1
    comptime RESPONSE: UInt8 = 2
    comptime EVENT: UInt8 = 3
    comptime HEARTBEAT: UInt8 = 4
    comptime ERROR: UInt8 = 5


struct Opcode:
    comptime HANDSHAKE: UInt16 = 0x0001
    comptime PING: UInt16 = 0x0002
    comptime GET_ACCOUNT_INFO: UInt16 = 0x0100
    comptime GET_TERMINAL_INFO: UInt16 = 0x0101
    comptime GET_SYMBOL_INFO: UInt16 = 0x0200
    comptime GET_LAST_TICK: UInt16 = 0x0201
    comptime COPY_RATES: UInt16 = 0x0202
    comptime SUBSCRIBE_TICKS: UInt16 = 0x0203
    comptime TICK_EVENT: UInt16 = 0x0210
    comptime GET_POSITIONS: UInt16 = 0x0300
    comptime GET_PENDING_ORDERS: UInt16 = 0x0301
    comptime SEND_ORDER: UInt16 = 0x0302
    comptime MODIFY_ORDER: UInt16 = 0x0303
    comptime CLOSE_POSITION: UInt16 = 0x0304
    comptime CANCEL_ORDER: UInt16 = 0x0305


struct ErrorCode:
    comptime AUTH_FAILED: Int32 = 1
    comptime UNSUPPORTED_OPCODE: Int32 = 2
    comptime UNSUPPORTED_ON_PLATFORM: Int32 = 3
    comptime INVALID_PAYLOAD: Int32 = 4
    comptime BROKER_REJECTED: Int32 = 5
    comptime INTERNAL: Int32 = 6
    comptime NOT_CONNECTED: Int32 = 7
    comptime BUSY: Int32 = 8
    comptime TIMEOUT: Int32 = 9
    comptime SYMBOL_NOT_FOUND: Int32 = 10


struct Platform:
    comptime MT4: UInt8 = 4
    comptime MT5: UInt8 = 5


struct PingMode:
    comptime DLL_FAST_PATH: UInt8 = 0
    comptime EA_ROUND_TRIP: UInt8 = 1


struct OrderSide:
    comptime BUY: UInt8 = 0
    comptime SELL: UInt8 = 1


struct OrderType:
    comptime MARKET: UInt8 = 0
    comptime LIMIT: UInt8 = 1
    comptime STOP: UInt8 = 2
    comptime STOP_LIMIT: UInt8 = 3


struct SubscribeAction:
    comptime SUBSCRIBE: UInt8 = 1
    comptime UNSUBSCRIBE: UInt8 = 2
    comptime REPLACE_ALL: UInt8 = 3


struct Timeframe:
    comptime M1: UInt32 = 1
    comptime M2: UInt32 = 2
    comptime M3: UInt32 = 3
    comptime M4: UInt32 = 4
    comptime M5: UInt32 = 5
    comptime M6: UInt32 = 6
    comptime M10: UInt32 = 10
    comptime M12: UInt32 = 12
    comptime M15: UInt32 = 15
    comptime M20: UInt32 = 20
    comptime M30: UInt32 = 30
    comptime H1: UInt32 = 60
    comptime H2: UInt32 = 120
    comptime H3: UInt32 = 180
    comptime H4: UInt32 = 240
    comptime H6: UInt32 = 360
    comptime H8: UInt32 = 480
    comptime H12: UInt32 = 720
    comptime D1: UInt32 = 1440
    comptime W1: UInt32 = 10080
    comptime MN1: UInt32 = 43200


struct FrameHeader(Copyable, Movable):
    var version: UInt8
    var msg_type: UInt8
    var opcode: UInt16
    var flags: UInt16
    var request_id: UInt32
    var payload_len: UInt32

    def __init__(
        out self,
        msg_type: UInt8,
        opcode: UInt16,
        request_id: UInt32,
        payload_len: UInt32,
        flags: UInt16 = 0,
        version: UInt8 = PROTOCOL_VERSION,
    ):
        self.version = version
        self.msg_type = msg_type
        self.opcode = opcode
        self.flags = flags
        self.request_id = request_id
        self.payload_len = payload_len

    def encode(self, mut w: ByteWriter):
        w.write_u8(MAGIC_0)
        w.write_u8(MAGIC_1)
        w.write_u8(self.version)
        w.write_u8(self.msg_type)
        w.write_u16(self.opcode)
        w.write_u16(self.flags)
        w.write_u32(self.request_id)
        w.write_u32(self.payload_len)

    @staticmethod
    def decode(var bytes: List[UInt8]) raises -> FrameHeader:
        if len(bytes) != HEADER_LEN:
            raise Error("invalid header length: " + String(len(bytes)))
        var r = ByteReader(bytes^)
        var m0 = r.read_u8()
        var m1 = r.read_u8()
        if m0 != MAGIC_0 or m1 != MAGIC_1:
            raise Error("invalid MBP/1 frame magic")
        var version = r.read_u8()
        if version != PROTOCOL_VERSION:
            raise Error("unsupported protocol version: " + String(version))
        var msg_type = r.read_u8()
        var opcode = r.read_u16()
        var flags = r.read_u16()
        var request_id = r.read_u32()
        var payload_len = r.read_u32()
        if Int(payload_len) > MAX_PAYLOAD_LEN:
            raise Error("frame payload exceeds 16 MiB limit")
        return FrameHeader(
            msg_type=msg_type,
            opcode=opcode,
            request_id=request_id,
            payload_len=payload_len,
            flags=flags,
            version=version,
        )


struct Frame(Movable):
    var header: FrameHeader
    var payload: List[UInt8]

    def __init__(out self, header: FrameHeader, var payload: List[UInt8]):
        self.header = header.copy()
        self.payload = payload^

    def encode_bytes(self) -> List[UInt8]:
        var w = ByteWriter(HEADER_LEN + len(self.payload))
        var hdr = self.header.copy()
        hdr.payload_len = UInt32(len(self.payload))
        hdr.encode(w)
        w.write_bytes(self.payload)
        return w^.take_bytes()

    def into_payload(deinit self) -> List[UInt8]:
        return self.payload^


struct ErrorPayload(Copyable, Movable):
    var code: Int32
    var broker_retcode: Int32
    var message: String

    def __init__(out self, code: Int32, broker_retcode: Int32, message: String):
        self.code = code
        self.broker_retcode = broker_retcode
        self.message = message

    @staticmethod
    def decode(var payload: List[UInt8]) raises -> ErrorPayload:
        var r = ByteReader(payload^)
        var code = r.read_i32()
        var ret = r.read_i32()
        var msg = r.read_str()
        return ErrorPayload(code, ret, msg)


struct HandshakeRequest(Copyable, Movable):
    var protocol_version: UInt8
    var client_name: String
    var auth_token: String

    def __init__(out self, client_name: String, auth_token: String = ""):
        self.protocol_version = PROTOCOL_VERSION
        self.client_name = client_name
        self.auth_token = auth_token

    def encode_bytes(self) raises -> List[UInt8]:
        var w = ByteWriter(64)
        w.write_u8(self.protocol_version)
        w.write_str(self.client_name)
        w.write_str(self.auth_token)
        return w^.take_bytes()


struct TerminalCapabilities(Copyable, Movable):
    var protocol_version: UInt8
    var platform: UInt8
    var margin_mode: UInt8
    var timestamp_precision: UInt8
    var capabilities_flags: UInt32
    var terminal_build: UInt32

    def __init__(
        out self,
        protocol_version: UInt8 = PROTOCOL_VERSION,
        platform: UInt8 = Platform.MT5,
        margin_mode: UInt8 = 0,
        timestamp_precision: UInt8 = 1,
        capabilities_flags: UInt32 = 0,
        terminal_build: UInt32 = 0,
    ):
        self.protocol_version = protocol_version
        self.platform = platform
        self.margin_mode = margin_mode
        self.timestamp_precision = timestamp_precision
        self.capabilities_flags = capabilities_flags
        self.terminal_build = terminal_build

    @staticmethod
    def decode(var payload: List[UInt8]) raises -> TerminalCapabilities:
        var r = ByteReader(payload^)
        return TerminalCapabilities(
            protocol_version=r.read_u8(),
            platform=r.read_u8(),
            margin_mode=r.read_u8(),
            timestamp_precision=r.read_u8(),
            capabilities_flags=r.read_u32(),
            terminal_build=r.read_u32(),
        )


struct AccountInfo(Copyable, Movable):
    var login: Int64
    var leverage: Int32
    var trade_mode: UInt8
    var margin_mode: UInt8
    var trade_allowed: Bool
    var balance: Float64
    var equity: Float64
    var margin: Float64
    var margin_free: Float64
    var profit: Float64
    var currency: String
    var server: String
    var company: String

    def __init__(
        out self,
        login: Int64,
        leverage: Int32,
        trade_mode: UInt8,
        margin_mode: UInt8,
        trade_allowed: Bool,
        balance: Float64,
        equity: Float64,
        margin: Float64,
        margin_free: Float64,
        profit: Float64,
        currency: String,
        server: String,
        company: String,
    ):
        self.login = login
        self.leverage = leverage
        self.trade_mode = trade_mode
        self.margin_mode = margin_mode
        self.trade_allowed = trade_allowed
        self.balance = balance
        self.equity = equity
        self.margin = margin
        self.margin_free = margin_free
        self.profit = profit
        self.currency = currency
        self.server = server
        self.company = company

    @staticmethod
    def decode(var payload: List[UInt8]) raises -> AccountInfo:
        var r = ByteReader(payload^)
        return AccountInfo(
            login=r.read_i64(),
            leverage=r.read_i32(),
            trade_mode=r.read_u8(),
            margin_mode=r.read_u8(),
            trade_allowed=r.read_bool(),
            balance=r.read_f64(),
            equity=r.read_f64(),
            margin=r.read_f64(),
            margin_free=r.read_f64(),
            profit=r.read_f64(),
            currency=r.read_str(),
            server=r.read_str(),
            company=r.read_str(),
        )


struct TerminalInfo(Copyable, Movable):
    var platform: UInt8
    var build: UInt32
    var connected: Bool
    var trade_allowed: Bool
    var dlls_allowed: Bool
    var ping_last_us: Int32
    var name: String
    var company: String

    def __init__(
        out self,
        platform: UInt8,
        build: UInt32,
        connected: Bool,
        trade_allowed: Bool,
        dlls_allowed: Bool,
        ping_last_us: Int32,
        name: String,
        company: String,
    ):
        self.platform = platform
        self.build = build
        self.connected = connected
        self.trade_allowed = trade_allowed
        self.dlls_allowed = dlls_allowed
        self.ping_last_us = ping_last_us
        self.name = name
        self.company = company

    @staticmethod
    def decode(var payload: List[UInt8]) raises -> TerminalInfo:
        var r = ByteReader(payload^)
        return TerminalInfo(
            platform=r.read_u8(),
            build=r.read_u32(),
            connected=r.read_bool(),
            trade_allowed=r.read_bool(),
            dlls_allowed=r.read_bool(),
            ping_last_us=r.read_i32(),
            name=r.read_str(),
            company=r.read_str(),
        )


struct SymbolInfo(Copyable, Movable):
    var symbol: String
    var digits: Int32
    var spread: Int32
    var stops_level: Int32
    var point: Float64
    var tick_size: Float64
    var tick_value: Float64
    var contract_size: Float64
    var volume_min: Float64
    var volume_max: Float64
    var volume_step: Float64
    var bid: Float64
    var ask: Float64
    var currency_base: String
    var currency_profit: String

    def __init__(
        out self,
        symbol: String,
        digits: Int32,
        spread: Int32,
        stops_level: Int32,
        point: Float64,
        tick_size: Float64,
        tick_value: Float64,
        contract_size: Float64,
        volume_min: Float64,
        volume_max: Float64,
        volume_step: Float64,
        bid: Float64,
        ask: Float64,
        currency_base: String,
        currency_profit: String,
    ):
        self.symbol = symbol
        self.digits = digits
        self.spread = spread
        self.stops_level = stops_level
        self.point = point
        self.tick_size = tick_size
        self.tick_value = tick_value
        self.contract_size = contract_size
        self.volume_min = volume_min
        self.volume_max = volume_max
        self.volume_step = volume_step
        self.bid = bid
        self.ask = ask
        self.currency_base = currency_base
        self.currency_profit = currency_profit

    @staticmethod
    def decode(var payload: List[UInt8]) raises -> SymbolInfo:
        var r = ByteReader(payload^)
        return SymbolInfo(
            symbol=r.read_str(),
            digits=r.read_i32(),
            spread=r.read_i32(),
            stops_level=r.read_i32(),
            point=r.read_f64(),
            tick_size=r.read_f64(),
            tick_value=r.read_f64(),
            contract_size=r.read_f64(),
            volume_min=r.read_f64(),
            volume_max=r.read_f64(),
            volume_step=r.read_f64(),
            bid=r.read_f64(),
            ask=r.read_f64(),
            currency_base=r.read_str(),
            currency_profit=r.read_str(),
        )


struct Tick(Copyable, Movable):
    var symbol: String
    var time_msc: Int64
    var bid: Float64
    var ask: Float64
    var last: Float64
    var volume: UInt64
    var flags: UInt32

    def __init__(
        out self,
        symbol: String,
        time_msc: Int64,
        bid: Float64,
        ask: Float64,
        last: Float64,
        volume: UInt64,
        flags: UInt32,
    ):
        self.symbol = symbol
        self.time_msc = time_msc
        self.bid = bid
        self.ask = ask
        self.last = last
        self.volume = volume
        self.flags = flags

    @staticmethod
    def decode(var payload: List[UInt8]) raises -> Tick:
        var r = ByteReader(payload^)
        return Tick(
            symbol=r.read_str(),
            time_msc=r.read_i64(),
            bid=r.read_f64(),
            ask=r.read_f64(),
            last=r.read_f64(),
            volume=r.read_u64(),
            flags=r.read_u32(),
        )


struct CopyRatesRequest(Copyable, Movable):
    var symbol: String
    var timeframe: UInt32
    var start_pos: UInt32
    var count: UInt32

    def __init__(out self, symbol: String, timeframe: UInt32, start_pos: UInt32, count: UInt32):
        self.symbol = symbol
        self.timeframe = timeframe
        self.start_pos = start_pos
        self.count = count

    def encode_bytes(self) raises -> List[UInt8]:
        var w = ByteWriter(32)
        w.write_str(self.symbol)
        w.write_u32(self.timeframe)
        w.write_u32(self.start_pos)
        w.write_u32(self.count)
        return w^.take_bytes()


struct RatesBatch(Movable, Sized):
    """Contiguous Struct-of-Arrays (SoA) OHLCV batch ready for SIMD vectorization."""

    var flags: UInt32
    var times_msc: List[Int64]
    var opens: List[Float64]
    var highs: List[Float64]
    var lows: List[Float64]
    var closes: List[Float64]
    var tick_volumes: List[Int64]
    var spreads: List[Int32]

    def __init__(
        out self,
        flags: UInt32,
        var times_msc: List[Int64],
        var opens: List[Float64],
        var highs: List[Float64],
        var lows: List[Float64],
        var closes: List[Float64],
        var tick_volumes: List[Int64],
        var spreads: List[Int32],
    ):
        self.flags = flags
        self.times_msc = times_msc^
        self.opens = opens^
        self.highs = highs^
        self.lows = lows^
        self.closes = closes^
        self.tick_volumes = tick_volumes^
        self.spreads = spreads^

    def __len__(self) -> Int:
        return len(self.closes)

    @staticmethod
    def decode(var payload: List[UInt8]) raises -> RatesBatch:
        var r = ByteReader(payload^)
        var count = Int(r.read_u32())
        var flags = r.read_u32()
        if count > MAX_RATES_COUNT:
            raise Error("RatesBatch count exceeds limit: " + String(count))
        var times = r.read_i64_list(count)
        var opens = r.read_f64_list(count)
        var highs = r.read_f64_list(count)
        var lows = r.read_f64_list(count)
        var closes = r.read_f64_list(count)
        var vols = r.read_i64_list(count)
        var spreads = r.read_i32_list(count)
        return RatesBatch(flags, times^, opens^, highs^, lows^, closes^, vols^, spreads^)


struct Position(Copyable, Movable):
    var ticket: UInt64
    var symbol: String
    var side: UInt8
    var volume: Float64
    var price_open: Float64
    var price_current: Float64
    var sl: Float64
    var tp: Float64
    var profit: Float64
    var swap: Float64
    var commission: Float64
    var magic: Int64
    var time_open_msc: Int64
    var comment: String

    def __init__(
        out self,
        ticket: UInt64,
        symbol: String,
        side: UInt8,
        volume: Float64,
        price_open: Float64,
        price_current: Float64,
        sl: Float64,
        tp: Float64,
        profit: Float64,
        swap: Float64,
        commission: Float64,
        magic: Int64,
        time_open_msc: Int64,
        comment: String,
    ):
        self.ticket = ticket
        self.symbol = symbol
        self.side = side
        self.volume = volume
        self.price_open = price_open
        self.price_current = price_current
        self.sl = sl
        self.tp = tp
        self.profit = profit
        self.swap = swap
        self.commission = commission
        self.magic = magic
        self.time_open_msc = time_open_msc
        self.comment = comment

    @staticmethod
    def decode_list(var payload: List[UInt8]) raises -> List[Position]:
        var r = ByteReader(payload^)
        var count = Int(r.read_u32())
        var out = List[Position](capacity=count)
        for _ in range(count):
            out.append(
                Position(
                    ticket=r.read_u64(),
                    symbol=r.read_str(),
                    side=r.read_u8(),
                    volume=r.read_f64(),
                    price_open=r.read_f64(),
                    price_current=r.read_f64(),
                    sl=r.read_f64(),
                    tp=r.read_f64(),
                    profit=r.read_f64(),
                    swap=r.read_f64(),
                    commission=r.read_f64(),
                    magic=r.read_i64(),
                    time_open_msc=r.read_i64(),
                    comment=r.read_str(),
                )
            )
        return out^


struct PendingOrder(Copyable, Movable):
    var ticket: UInt64
    var symbol: String
    var side: UInt8
    var order_type: UInt8
    var volume: Float64
    var price_open: Float64
    var sl: Float64
    var tp: Float64
    var magic: Int64
    var time_setup_msc: Int64
    var expiration_msc: Int64
    var comment: String

    def __init__(
        out self,
        ticket: UInt64,
        symbol: String,
        side: UInt8,
        order_type: UInt8,
        volume: Float64,
        price_open: Float64,
        sl: Float64,
        tp: Float64,
        magic: Int64,
        time_setup_msc: Int64,
        expiration_msc: Int64,
        comment: String,
    ):
        self.ticket = ticket
        self.symbol = symbol
        self.side = side
        self.order_type = order_type
        self.volume = volume
        self.price_open = price_open
        self.sl = sl
        self.tp = tp
        self.magic = magic
        self.time_setup_msc = time_setup_msc
        self.expiration_msc = expiration_msc
        self.comment = comment

    @staticmethod
    def decode_list(var payload: List[UInt8]) raises -> List[PendingOrder]:
        var r = ByteReader(payload^)
        var count = Int(r.read_u32())
        var out = List[PendingOrder](capacity=count)
        for _ in range(count):
            out.append(
                PendingOrder(
                    ticket=r.read_u64(),
                    symbol=r.read_str(),
                    side=r.read_u8(),
                    order_type=r.read_u8(),
                    volume=r.read_f64(),
                    price_open=r.read_f64(),
                    sl=r.read_f64(),
                    tp=r.read_f64(),
                    magic=r.read_i64(),
                    time_setup_msc=r.read_i64(),
                    expiration_msc=r.read_i64(),
                    comment=r.read_str(),
                )
            )
        return out^


struct OrderRequest(Copyable, Movable):
    var symbol: String
    var side: UInt8
    var order_type: UInt8
    var volume: Float64
    var price: Float64
    var sl: Float64
    var tp: Float64
    var deviation_points: UInt32
    var magic: Int64
    var expiration_msc: Int64
    var comment: String

    def __init__(
        out self,
        symbol: String,
        side: UInt8,
        order_type: UInt8,
        volume: Float64,
        price: Float64 = 0.0,
        sl: Float64 = 0.0,
        tp: Float64 = 0.0,
        deviation_points: UInt32 = 50,
        magic: Int64 = 0,
        expiration_msc: Int64 = 0,
        comment: String = "",
    ):
        self.symbol = symbol
        self.side = side
        self.order_type = order_type
        self.volume = volume
        self.price = price
        self.sl = sl
        self.tp = tp
        self.deviation_points = deviation_points
        self.magic = magic
        self.expiration_msc = expiration_msc
        self.comment = comment

    def encode_bytes(self) raises -> List[UInt8]:
        var w = ByteWriter(96)
        w.write_str(self.symbol)
        w.write_u8(self.side)
        w.write_u8(self.order_type)
        w.write_f64(self.volume)
        w.write_f64(self.price)
        w.write_f64(self.sl)
        w.write_f64(self.tp)
        w.write_u32(self.deviation_points)
        w.write_i64(self.magic)
        w.write_i64(self.expiration_msc)
        w.write_str(self.comment)
        return w^.take_bytes()


struct ModifyOrderRequest(Copyable, Movable):
    var ticket: UInt64
    var is_position: Bool
    var price: Float64
    var sl: Float64
    var tp: Float64
    var expiration_msc: Int64

    def __init__(
        out self,
        ticket: UInt64,
        is_position: Bool,
        price: Float64 = 0.0,
        sl: Float64 = 0.0,
        tp: Float64 = 0.0,
        expiration_msc: Int64 = 0,
    ):
        self.ticket = ticket
        self.is_position = is_position
        self.price = price
        self.sl = sl
        self.tp = tp
        self.expiration_msc = expiration_msc

    def encode_bytes(self) -> List[UInt8]:
        var w = ByteWriter(48)
        w.write_u64(self.ticket)
        w.write_bool(self.is_position)
        w.write_f64(self.price)
        w.write_f64(self.sl)
        w.write_f64(self.tp)
        w.write_i64(self.expiration_msc)
        return w^.take_bytes()


struct OrderResult(Copyable, Movable):
    var ticket: UInt64
    var deal_ticket: UInt64
    var retcode: Int32
    var executed_volume: Float64
    var executed_price: Float64
    var comment: String

    def __init__(
        out self,
        ticket: UInt64,
        deal_ticket: UInt64,
        retcode: Int32,
        executed_volume: Float64,
        executed_price: Float64,
        comment: String,
    ):
        self.ticket = ticket
        self.deal_ticket = deal_ticket
        self.retcode = retcode
        self.executed_volume = executed_volume
        self.executed_price = executed_price
        self.comment = comment

    @staticmethod
    def decode(var payload: List[UInt8]) raises -> OrderResult:
        var r = ByteReader(payload^)
        return OrderResult(
            ticket=r.read_u64(),
            deal_ticket=r.read_u64(),
            retcode=r.read_i32(),
            executed_volume=r.read_f64(),
            executed_price=r.read_f64(),
            comment=r.read_str(),
        )
