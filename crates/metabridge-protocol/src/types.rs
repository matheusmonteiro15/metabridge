use crate::codec::{BufReader, BufWriter, Decode, Encode};
use crate::error::ProtocolError;

/// Safety cap for decoded `CopyRates` batches (prevents unbounded allocations).
pub const MAX_RATES_COUNT: usize = 200_000;
/// Safety cap for decoded position/order lists.
pub const MAX_LIST_ITEMS: usize = 100_000;
/// Safety cap for subscribed symbol lists.
pub const MAX_SUBSCRIBED_SYMBOLS: usize = 2_048;

/// Capability flags bitfield returned during `Handshake`.
pub const CAP_SUPPORTS_BOOK_DEPTH: u32 = 1 << 0;
pub const CAP_SUPPORTS_REAL_VOLUME: u32 = 1 << 1;
pub const CAP_SUPPORTS_MILLIS_TICKS: u32 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Platform {
    Mt4 = 4,
    Mt5 = 5,
}

impl Platform {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            4 => Ok(Self::Mt4),
            5 => Ok(Self::Mt5),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "platform",
                value: other as u64,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MarginMode {
    Unknown = 0,
    Hedging = 1,
    Netting = 2,
}

impl MarginMode {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            0 => Ok(Self::Unknown),
            1 => Ok(Self::Hedging),
            2 => Ok(Self::Netting),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "margin_mode",
                value: other as u64,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TradeMode {
    Demo = 0,
    Contest = 1,
    Real = 2,
}

impl TradeMode {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            0 => Ok(Self::Demo),
            1 => Ok(Self::Contest),
            2 => Ok(Self::Real),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "trade_mode",
                value: other as u64,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TimestampPrecision {
    Second = 0,
    Millisecond = 1,
}

impl TimestampPrecision {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            0 => Ok(Self::Second),
            1 => Ok(Self::Millisecond),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "timestamp_precision",
                value: other as u64,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PingMode {
    /// Echoed immediately by the Rust `mio` I/O thread inside the DLL.
    DllFastPath = 0,
    /// Routed through the MQL `OnTimer`/`OnTick` main thread to measure full EA RTT.
    EaRoundTrip = 1,
}

impl PingMode {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            0 => Ok(Self::DllFastPath),
            1 => Ok(Self::EaRoundTrip),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "ping_mode",
                value: other as u64,
            }),
        }
    }
}

/// Canonical bar timeframes encoded as duration in minutes (`u32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Timeframe {
    M1 = 1,
    M2 = 2,
    M3 = 3,
    M4 = 4,
    M5 = 5,
    M6 = 6,
    M10 = 10,
    M12 = 12,
    M15 = 15,
    M20 = 20,
    M30 = 30,
    H1 = 60,
    H2 = 120,
    H3 = 180,
    H4 = 240,
    H6 = 360,
    H8 = 480,
    H12 = 720,
    D1 = 1_440,
    W1 = 10_080,
    Mn1 = 43_200,
}

impl Timeframe {
    pub const fn as_minutes(self) -> u32 {
        self as u32
    }

    pub fn from_minutes(v: u32) -> Result<Self, ProtocolError> {
        match v {
            1 => Ok(Self::M1),
            2 => Ok(Self::M2),
            3 => Ok(Self::M3),
            4 => Ok(Self::M4),
            5 => Ok(Self::M5),
            6 => Ok(Self::M6),
            10 => Ok(Self::M10),
            12 => Ok(Self::M12),
            15 => Ok(Self::M15),
            20 => Ok(Self::M20),
            30 => Ok(Self::M30),
            60 => Ok(Self::H1),
            120 => Ok(Self::H2),
            180 => Ok(Self::H3),
            240 => Ok(Self::H4),
            360 => Ok(Self::H6),
            480 => Ok(Self::H8),
            720 => Ok(Self::H12),
            1_440 => Ok(Self::D1),
            10_080 => Ok(Self::W1),
            43_200 => Ok(Self::Mn1),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "timeframe",
                value: other as u64,
            }),
        }
    }

    /// Returns `true` if the timeframe is natively available in MetaTrader 4.
    pub const fn is_supported_on_mt4(self) -> bool {
        matches!(
            self,
            Self::M1
                | Self::M5
                | Self::M15
                | Self::M30
                | Self::H1
                | Self::H4
                | Self::D1
                | Self::W1
                | Self::Mn1
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OrderSide {
    Buy = 0,
    Sell = 1,
}

impl OrderSide {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            0 => Ok(Self::Buy),
            1 => Ok(Self::Sell),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "order_side",
                value: other as u64,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OrderType {
    Market = 0,
    Limit = 1,
    Stop = 2,
    StopLimit = 3,
}

impl OrderType {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            0 => Ok(Self::Market),
            1 => Ok(Self::Limit),
            2 => Ok(Self::Stop),
            3 => Ok(Self::StopLimit),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "order_type",
                value: other as u64,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SubscribeAction {
    Subscribe = 1,
    Unsubscribe = 2,
    ReplaceAll = 3,
}

impl SubscribeAction {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        match v {
            1 => Ok(Self::Subscribe),
            2 => Ok(Self::Unsubscribe),
            3 => Ok(Self::ReplaceAll),
            other => Err(ProtocolError::InvalidEnumValue {
                field: "subscribe_action",
                value: other as u64,
            }),
        }
    }
}

// ============================================================================
// Session & Heartbeat
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandshakeRequest {
    pub protocol_version: u8,
    pub client_name: String,
    pub auth_token: String,
}

impl Encode for HandshakeRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u8(self.protocol_version);
        w.write_str(&self.client_name)?;
        w.write_str(&self.auth_token)
    }
}

impl Decode for HandshakeRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            protocol_version: r.read_u8()?,
            client_name: r.read_str()?,
            auth_token: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalCapabilities {
    pub protocol_version: u8,
    pub platform: Platform,
    pub margin_mode: MarginMode,
    pub timestamp_precision: TimestampPrecision,
    pub capabilities_flags: u32,
    pub terminal_build: u32,
}

impl TerminalCapabilities {
    pub const fn supports_book_depth(self) -> bool {
        (self.capabilities_flags & CAP_SUPPORTS_BOOK_DEPTH) != 0
    }

    pub const fn supports_real_volume(self) -> bool {
        (self.capabilities_flags & CAP_SUPPORTS_REAL_VOLUME) != 0
    }

    pub const fn supports_millis_ticks(self) -> bool {
        (self.capabilities_flags & CAP_SUPPORTS_MILLIS_TICKS) != 0
    }
}

impl Encode for TerminalCapabilities {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u8(self.protocol_version);
        w.write_u8(self.platform as u8);
        w.write_u8(self.margin_mode as u8);
        w.write_u8(self.timestamp_precision as u8);
        w.write_u32(self.capabilities_flags);
        w.write_u32(self.terminal_build);
        Ok(())
    }
}

impl Decode for TerminalCapabilities {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            protocol_version: r.read_u8()?,
            platform: Platform::from_u8(r.read_u8()?)?,
            margin_mode: MarginMode::from_u8(r.read_u8()?)?,
            timestamp_precision: TimestampPrecision::from_u8(r.read_u8()?)?,
            capabilities_flags: r.read_u32()?,
            terminal_build: r.read_u32()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PingRequest {
    pub client_ts_ns: i64,
    pub mode: PingMode,
}

impl Encode for PingRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_i64(self.client_ts_ns);
        w.write_u8(self.mode as u8);
        Ok(())
    }
}

impl Decode for PingRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            client_ts_ns: r.read_i64()?,
            mode: PingMode::from_u8(r.read_u8()?)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PongResponse {
    pub client_ts_ns: i64,
    pub server_ts_ns: i64,
}

impl Encode for PongResponse {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_i64(self.client_ts_ns);
        w.write_i64(self.server_ts_ns);
        Ok(())
    }
}

impl Decode for PongResponse {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            client_ts_ns: r.read_i64()?,
            server_ts_ns: r.read_i64()?,
        })
    }
}

// ============================================================================
// Account & Terminal Info
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct AccountInfo {
    pub login: i64,
    pub leverage: i32,
    pub trade_mode: TradeMode,
    pub margin_mode: MarginMode,
    pub trade_allowed: bool,
    pub balance: f64,
    pub equity: f64,
    pub margin: f64,
    pub margin_free: f64,
    pub profit: f64,
    pub currency: String,
    pub server: String,
    pub company: String,
}

impl Encode for AccountInfo {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_i64(self.login);
        w.write_i32(self.leverage);
        w.write_u8(self.trade_mode as u8);
        w.write_u8(self.margin_mode as u8);
        w.write_bool(self.trade_allowed);
        w.write_f64(self.balance);
        w.write_f64(self.equity);
        w.write_f64(self.margin);
        w.write_f64(self.margin_free);
        w.write_f64(self.profit);
        w.write_str(&self.currency)?;
        w.write_str(&self.server)?;
        w.write_str(&self.company)
    }
}

impl Decode for AccountInfo {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            login: r.read_i64()?,
            leverage: r.read_i32()?,
            trade_mode: TradeMode::from_u8(r.read_u8()?)?,
            margin_mode: MarginMode::from_u8(r.read_u8()?)?,
            trade_allowed: r.read_bool()?,
            balance: r.read_f64()?,
            equity: r.read_f64()?,
            margin: r.read_f64()?,
            margin_free: r.read_f64()?,
            profit: r.read_f64()?,
            currency: r.read_str()?,
            server: r.read_str()?,
            company: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalInfo {
    pub platform: Platform,
    pub build: u32,
    pub connected: bool,
    pub trade_allowed: bool,
    pub dlls_allowed: bool,
    pub ping_last_us: i32,
    pub name: String,
    pub company: String,
}

impl Encode for TerminalInfo {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u8(self.platform as u8);
        w.write_u32(self.build);
        w.write_bool(self.connected);
        w.write_bool(self.trade_allowed);
        w.write_bool(self.dlls_allowed);
        w.write_i32(self.ping_last_us);
        w.write_str(&self.name)?;
        w.write_str(&self.company)
    }
}

impl Decode for TerminalInfo {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            platform: Platform::from_u8(r.read_u8()?)?,
            build: r.read_u32()?,
            connected: r.read_bool()?,
            trade_allowed: r.read_bool()?,
            dlls_allowed: r.read_bool()?,
            ping_last_us: r.read_i32()?,
            name: r.read_str()?,
            company: r.read_str()?,
        })
    }
}

// ============================================================================
// Market Data
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolRequest {
    pub symbol: String,
}

impl Encode for SymbolRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_str(&self.symbol)
    }
}

impl Decode for SymbolRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            symbol: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SymbolInfo {
    pub symbol: String,
    pub digits: i32,
    pub spread: i32,
    pub stops_level: i32,
    pub point: f64,
    pub tick_size: f64,
    pub tick_value: f64,
    pub contract_size: f64,
    pub volume_min: f64,
    pub volume_max: f64,
    pub volume_step: f64,
    pub bid: f64,
    pub ask: f64,
    pub currency_base: String,
    pub currency_profit: String,
}

impl Encode for SymbolInfo {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_str(&self.symbol)?;
        w.write_i32(self.digits);
        w.write_i32(self.spread);
        w.write_i32(self.stops_level);
        w.write_f64(self.point);
        w.write_f64(self.tick_size);
        w.write_f64(self.tick_value);
        w.write_f64(self.contract_size);
        w.write_f64(self.volume_min);
        w.write_f64(self.volume_max);
        w.write_f64(self.volume_step);
        w.write_f64(self.bid);
        w.write_f64(self.ask);
        w.write_str(&self.currency_base)?;
        w.write_str(&self.currency_profit)
    }
}

impl Decode for SymbolInfo {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            symbol: r.read_str()?,
            digits: r.read_i32()?,
            spread: r.read_i32()?,
            stops_level: r.read_i32()?,
            point: r.read_f64()?,
            tick_size: r.read_f64()?,
            tick_value: r.read_f64()?,
            contract_size: r.read_f64()?,
            volume_min: r.read_f64()?,
            volume_max: r.read_f64()?,
            volume_step: r.read_f64()?,
            bid: r.read_f64()?,
            ask: r.read_f64()?,
            currency_base: r.read_str()?,
            currency_profit: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    pub symbol: String,
    pub time_msc: i64,
    pub bid: f64,
    pub ask: f64,
    pub last: f64,
    pub volume: u64,
    pub flags: u32,
}

impl Encode for Tick {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_str(&self.symbol)?;
        w.write_i64(self.time_msc);
        w.write_f64(self.bid);
        w.write_f64(self.ask);
        w.write_f64(self.last);
        w.write_u64(self.volume);
        w.write_u32(self.flags);
        Ok(())
    }
}

impl Decode for Tick {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            symbol: r.read_str()?,
            time_msc: r.read_i64()?,
            bid: r.read_f64()?,
            ask: r.read_f64()?,
            last: r.read_f64()?,
            volume: r.read_u64()?,
            flags: r.read_u32()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyRatesRequest {
    pub symbol: String,
    pub timeframe: Timeframe,
    pub start_pos: u32,
    pub count: u32,
}

impl Encode for CopyRatesRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_str(&self.symbol)?;
        w.write_u32(self.timeframe.as_minutes());
        w.write_u32(self.start_pos);
        w.write_u32(self.count);
        Ok(())
    }
}

impl Decode for CopyRatesRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            symbol: r.read_str()?,
            timeframe: Timeframe::from_minutes(r.read_u32()?)?,
            start_pos: r.read_u32()?,
            count: r.read_u32()?,
        })
    }
}

/// Single OHLCV bar view yielded when iterating over [`RatesBatch`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub time_msc: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub tick_volume: i64,
    pub spread: i32,
}

/// Struct-of-Arrays (SoA) OHLCV batch designed for contiguous SIMD access in Rust and Mojo.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RatesBatch {
    pub flags: u32,
    pub times_msc: Vec<i64>,
    pub opens: Vec<f64>,
    pub highs: Vec<f64>,
    pub lows: Vec<f64>,
    pub closes: Vec<f64>,
    pub tick_volumes: Vec<i64>,
    pub spreads: Vec<i32>,
}

impl RatesBatch {
    pub fn len(&self) -> usize {
        self.times_msc.len()
    }

    pub fn is_empty(&self) -> bool {
        self.times_msc.is_empty()
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        let n = self.times_msc.len();
        for actual in [
            self.opens.len(),
            self.highs.len(),
            self.lows.len(),
            self.closes.len(),
            self.tick_volumes.len(),
            self.spreads.len(),
        ] {
            if actual != n {
                return Err(ProtocolError::CountMismatch {
                    expected: n,
                    actual,
                });
            }
        }
        if n > MAX_RATES_COUNT {
            return Err(ProtocolError::TooManyItems {
                count: n,
                max: MAX_RATES_COUNT,
            });
        }
        Ok(())
    }

    pub fn get(&self, index: usize) -> Option<Bar> {
        if index >= self.len() {
            return None;
        }
        Some(Bar {
            time_msc: self.times_msc[index],
            open: self.opens[index],
            high: self.highs[index],
            low: self.lows[index],
            close: self.closes[index],
            tick_volume: self.tick_volumes[index],
            spread: self.spreads[index],
        })
    }

    pub fn bars(&self) -> impl ExactSizeIterator<Item = Bar> + '_ {
        (0..self.len()).map(|i| Bar {
            time_msc: self.times_msc[i],
            open: self.opens[i],
            high: self.highs[i],
            low: self.lows[i],
            close: self.closes[i],
            tick_volume: self.tick_volumes[i],
            spread: self.spreads[i],
        })
    }
}

impl Encode for RatesBatch {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        self.validate()?;
        let count = self.len() as u32;
        w.write_u32(count);
        w.write_u32(self.flags);
        w.write_i64_slice(&self.times_msc);
        w.write_f64_slice(&self.opens);
        w.write_f64_slice(&self.highs);
        w.write_f64_slice(&self.lows);
        w.write_f64_slice(&self.closes);
        w.write_i64_slice(&self.tick_volumes);
        w.write_i32_slice(&self.spreads);
        Ok(())
    }
}

impl Decode for RatesBatch {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        let count = r.read_u32()? as usize;
        let flags = r.read_u32()?;
        if count > MAX_RATES_COUNT {
            return Err(ProtocolError::TooManyItems {
                count,
                max: MAX_RATES_COUNT,
            });
        }
        Ok(Self {
            flags,
            times_msc: r.read_i64_vec(count)?,
            opens: r.read_f64_vec(count)?,
            highs: r.read_f64_vec(count)?,
            lows: r.read_f64_vec(count)?,
            closes: r.read_f64_vec(count)?,
            tick_volumes: r.read_i64_vec(count)?,
            spreads: r.read_i32_vec(count)?,
        })
    }
}

/// Encodes raw SoA slices directly into wire payload bytes without intermediate `Vec` copies.
#[allow(clippy::too_many_arguments)]
pub fn encode_rates_slices(
    flags: u32,
    times_msc: &[i64],
    opens: &[f64],
    highs: &[f64],
    lows: &[f64],
    closes: &[f64],
    tick_volumes: &[i64],
    spreads: &[i32],
) -> Result<Vec<u8>, ProtocolError> {
    let n = times_msc.len();
    for actual in [
        opens.len(),
        highs.len(),
        lows.len(),
        closes.len(),
        tick_volumes.len(),
        spreads.len(),
    ] {
        if actual != n {
            return Err(ProtocolError::CountMismatch {
                expected: n,
                actual,
            });
        }
    }
    if n > MAX_RATES_COUNT {
        return Err(ProtocolError::TooManyItems {
            count: n,
            max: MAX_RATES_COUNT,
        });
    }
    // 8 byte header + n * (8*6 + 4) = 8 + 52 * n
    let mut w = BufWriter::with_capacity(8 + n * 52);
    w.write_u32(n as u32);
    w.write_u32(flags);
    w.write_i64_slice(times_msc);
    w.write_f64_slice(opens);
    w.write_f64_slice(highs);
    w.write_f64_slice(lows);
    w.write_f64_slice(closes);
    w.write_i64_slice(tick_volumes);
    w.write_i32_slice(spreads);
    Ok(w.into_inner())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscribeTicksRequest {
    pub action: SubscribeAction,
    pub symbols: Vec<String>,
}

impl Encode for SubscribeTicksRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        if self.symbols.len() > MAX_SUBSCRIBED_SYMBOLS {
            return Err(ProtocolError::TooManyItems {
                count: self.symbols.len(),
                max: MAX_SUBSCRIBED_SYMBOLS,
            });
        }
        w.write_u8(self.action as u8);
        w.write_u16(self.symbols.len() as u16);
        for sym in &self.symbols {
            w.write_str(sym)?;
        }
        Ok(())
    }
}

impl Decode for SubscribeTicksRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        let action = SubscribeAction::from_u8(r.read_u8()?)?;
        let count = r.read_u16()? as usize;
        if count > MAX_SUBSCRIBED_SYMBOLS {
            return Err(ProtocolError::TooManyItems {
                count,
                max: MAX_SUBSCRIBED_SYMBOLS,
            });
        }
        let mut symbols = Vec::with_capacity(count);
        for _ in 0..count {
            symbols.push(r.read_str()?);
        }
        Ok(Self { action, symbols })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscribeTicksResponse {
    pub symbols: Vec<String>,
}

impl Encode for SubscribeTicksResponse {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        if self.symbols.len() > MAX_SUBSCRIBED_SYMBOLS {
            return Err(ProtocolError::TooManyItems {
                count: self.symbols.len(),
                max: MAX_SUBSCRIBED_SYMBOLS,
            });
        }
        w.write_u16(self.symbols.len() as u16);
        for sym in &self.symbols {
            w.write_str(sym)?;
        }
        Ok(())
    }
}

impl Decode for SubscribeTicksResponse {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        let count = r.read_u16()? as usize;
        if count > MAX_SUBSCRIBED_SYMBOLS {
            return Err(ProtocolError::TooManyItems {
                count,
                max: MAX_SUBSCRIBED_SYMBOLS,
            });
        }
        let mut symbols = Vec::with_capacity(count);
        for _ in 0..count {
            symbols.push(r.read_str()?);
        }
        Ok(Self { symbols })
    }
}

// ============================================================================
// Positions & Orders
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterRequest {
    /// Empty string returns all symbols.
    pub symbol_filter: String,
}

impl Encode for FilterRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_str(&self.symbol_filter)
    }
}

impl Decode for FilterRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            symbol_filter: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    pub ticket: u64,
    pub symbol: String,
    pub side: OrderSide,
    pub volume: f64,
    pub price_open: f64,
    pub price_current: f64,
    pub sl: f64,
    pub tp: f64,
    pub profit: f64,
    pub swap: f64,
    pub commission: f64,
    pub magic: i64,
    pub time_open_msc: i64,
    pub comment: String,
}

impl Encode for Position {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u64(self.ticket);
        w.write_str(&self.symbol)?;
        w.write_u8(self.side as u8);
        w.write_f64(self.volume);
        w.write_f64(self.price_open);
        w.write_f64(self.price_current);
        w.write_f64(self.sl);
        w.write_f64(self.tp);
        w.write_f64(self.profit);
        w.write_f64(self.swap);
        w.write_f64(self.commission);
        w.write_i64(self.magic);
        w.write_i64(self.time_open_msc);
        w.write_str(&self.comment)
    }
}

impl Decode for Position {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            ticket: r.read_u64()?,
            symbol: r.read_str()?,
            side: OrderSide::from_u8(r.read_u8()?)?,
            volume: r.read_f64()?,
            price_open: r.read_f64()?,
            price_current: r.read_f64()?,
            sl: r.read_f64()?,
            tp: r.read_f64()?,
            profit: r.read_f64()?,
            swap: r.read_f64()?,
            commission: r.read_f64()?,
            magic: r.read_i64()?,
            time_open_msc: r.read_i64()?,
            comment: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PositionsResponse {
    pub positions: Vec<Position>,
}

impl Encode for PositionsResponse {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        if self.positions.len() > MAX_LIST_ITEMS {
            return Err(ProtocolError::TooManyItems {
                count: self.positions.len(),
                max: MAX_LIST_ITEMS,
            });
        }
        w.write_u32(self.positions.len() as u32);
        for p in &self.positions {
            p.encode(w)?;
        }
        Ok(())
    }
}

impl Decode for PositionsResponse {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        let count = r.read_u32()? as usize;
        if count > MAX_LIST_ITEMS {
            return Err(ProtocolError::TooManyItems {
                count,
                max: MAX_LIST_ITEMS,
            });
        }
        let mut positions = Vec::with_capacity(count);
        for _ in 0..count {
            positions.push(Position::decode(r)?);
        }
        Ok(Self { positions })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingOrder {
    pub ticket: u64,
    pub symbol: String,
    pub side: OrderSide,
    pub order_type: OrderType,
    pub volume: f64,
    pub price_open: f64,
    pub sl: f64,
    pub tp: f64,
    pub magic: i64,
    pub time_setup_msc: i64,
    pub expiration_msc: i64,
    pub comment: String,
}

impl Encode for PendingOrder {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u64(self.ticket);
        w.write_str(&self.symbol)?;
        w.write_u8(self.side as u8);
        w.write_u8(self.order_type as u8);
        w.write_f64(self.volume);
        w.write_f64(self.price_open);
        w.write_f64(self.sl);
        w.write_f64(self.tp);
        w.write_i64(self.magic);
        w.write_i64(self.time_setup_msc);
        w.write_i64(self.expiration_msc);
        w.write_str(&self.comment)
    }
}

impl Decode for PendingOrder {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            ticket: r.read_u64()?,
            symbol: r.read_str()?,
            side: OrderSide::from_u8(r.read_u8()?)?,
            order_type: OrderType::from_u8(r.read_u8()?)?,
            volume: r.read_f64()?,
            price_open: r.read_f64()?,
            sl: r.read_f64()?,
            tp: r.read_f64()?,
            magic: r.read_i64()?,
            time_setup_msc: r.read_i64()?,
            expiration_msc: r.read_i64()?,
            comment: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingOrdersResponse {
    pub orders: Vec<PendingOrder>,
}

impl Encode for PendingOrdersResponse {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        if self.orders.len() > MAX_LIST_ITEMS {
            return Err(ProtocolError::TooManyItems {
                count: self.orders.len(),
                max: MAX_LIST_ITEMS,
            });
        }
        w.write_u32(self.orders.len() as u32);
        for o in &self.orders {
            o.encode(w)?;
        }
        Ok(())
    }
}

impl Decode for PendingOrdersResponse {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        let count = r.read_u32()? as usize;
        if count > MAX_LIST_ITEMS {
            return Err(ProtocolError::TooManyItems {
                count,
                max: MAX_LIST_ITEMS,
            });
        }
        let mut orders = Vec::with_capacity(count);
        for _ in 0..count {
            orders.push(PendingOrder::decode(r)?);
        }
        Ok(Self { orders })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderRequest {
    pub symbol: String,
    pub side: OrderSide,
    pub order_type: OrderType,
    pub volume: f64,
    pub price: f64,
    pub sl: f64,
    pub tp: f64,
    pub deviation_points: u32,
    pub magic: i64,
    pub expiration_msc: i64,
    pub comment: String,
}

impl Encode for OrderRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_str(&self.symbol)?;
        w.write_u8(self.side as u8);
        w.write_u8(self.order_type as u8);
        w.write_f64(self.volume);
        w.write_f64(self.price);
        w.write_f64(self.sl);
        w.write_f64(self.tp);
        w.write_u32(self.deviation_points);
        w.write_i64(self.magic);
        w.write_i64(self.expiration_msc);
        w.write_str(&self.comment)
    }
}

impl Decode for OrderRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            symbol: r.read_str()?,
            side: OrderSide::from_u8(r.read_u8()?)?,
            order_type: OrderType::from_u8(r.read_u8()?)?,
            volume: r.read_f64()?,
            price: r.read_f64()?,
            sl: r.read_f64()?,
            tp: r.read_f64()?,
            deviation_points: r.read_u32()?,
            magic: r.read_i64()?,
            expiration_msc: r.read_i64()?,
            comment: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModifyOrderRequest {
    pub ticket: u64,
    pub is_position: bool,
    pub price: f64,
    pub sl: f64,
    pub tp: f64,
    pub expiration_msc: i64,
}

impl Encode for ModifyOrderRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u64(self.ticket);
        w.write_bool(self.is_position);
        w.write_f64(self.price);
        w.write_f64(self.sl);
        w.write_f64(self.tp);
        w.write_i64(self.expiration_msc);
        Ok(())
    }
}

impl Decode for ModifyOrderRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            ticket: r.read_u64()?,
            is_position: r.read_bool()?,
            price: r.read_f64()?,
            sl: r.read_f64()?,
            tp: r.read_f64()?,
            expiration_msc: r.read_i64()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClosePositionRequest {
    pub ticket: u64,
    /// `0.0` closes the full position; `> 0.0` performs a partial close.
    pub volume: f64,
    pub deviation_points: u32,
    pub comment: String,
}

impl Encode for ClosePositionRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u64(self.ticket);
        w.write_f64(self.volume);
        w.write_u32(self.deviation_points);
        w.write_str(&self.comment)
    }
}

impl Decode for ClosePositionRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            ticket: r.read_u64()?,
            volume: r.read_f64()?,
            deviation_points: r.read_u32()?,
            comment: r.read_str()?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelOrderRequest {
    pub ticket: u64,
}

impl Encode for CancelOrderRequest {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u64(self.ticket);
        Ok(())
    }
}

impl Decode for CancelOrderRequest {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            ticket: r.read_u64()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OrderResult {
    pub ticket: u64,
    pub deal_ticket: u64,
    pub retcode: i32,
    pub executed_volume: f64,
    pub executed_price: f64,
    pub comment: String,
}

impl Encode for OrderResult {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_u64(self.ticket);
        w.write_u64(self.deal_ticket);
        w.write_i32(self.retcode);
        w.write_f64(self.executed_volume);
        w.write_f64(self.executed_price);
        w.write_str(&self.comment)
    }
}

impl Decode for OrderResult {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        Ok(Self {
            ticket: r.read_u64()?,
            deal_ticket: r.read_u64()?,
            retcode: r.read_i32()?,
            executed_volume: r.read_f64()?,
            executed_price: r.read_f64()?,
            comment: r.read_str()?,
        })
    }
}
