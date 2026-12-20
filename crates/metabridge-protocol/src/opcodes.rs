use crate::error::ProtocolError;

/// Operation codes defined by MetaBridge Binary Wire Protocol v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Opcode {
    // Session
    Handshake = 0x0001,
    Ping = 0x0002,

    // Account & Terminal
    GetAccountInfo = 0x0100,
    GetTerminalInfo = 0x0101,

    // Market Data
    GetSymbolInfo = 0x0200,
    GetLastTick = 0x0201,
    CopyRates = 0x0202,
    SubscribeTicks = 0x0203,
    TickEvent = 0x0210,

    // Trading & Orders
    GetPositions = 0x0300,
    GetPendingOrders = 0x0301,
    SendOrder = 0x0302,
    ModifyOrder = 0x0303,
    ClosePosition = 0x0304,
    CancelOrder = 0x0305,
}

impl Opcode {
    pub const fn as_u16(self) -> u16 {
        self as u16
    }

    pub fn from_u16(v: u16) -> Result<Self, ProtocolError> {
        match v {
            0x0001 => Ok(Self::Handshake),
            0x0002 => Ok(Self::Ping),
            0x0100 => Ok(Self::GetAccountInfo),
            0x0101 => Ok(Self::GetTerminalInfo),
            0x0200 => Ok(Self::GetSymbolInfo),
            0x0201 => Ok(Self::GetLastTick),
            0x0202 => Ok(Self::CopyRates),
            0x0203 => Ok(Self::SubscribeTicks),
            0x0210 => Ok(Self::TickEvent),
            0x0300 => Ok(Self::GetPositions),
            0x0301 => Ok(Self::GetPendingOrders),
            0x0302 => Ok(Self::SendOrder),
            0x0303 => Ok(Self::ModifyOrder),
            0x0304 => Ok(Self::ClosePosition),
            0x0305 => Ok(Self::CancelOrder),
            other => Err(ProtocolError::UnknownOpcode(other)),
        }
    }
}
