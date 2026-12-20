use core::fmt;

use crate::codec::{BufReader, BufWriter, Decode, Encode};

/// Errors produced while encoding or decoding wire frames and payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    InvalidMagic([u8; 2]),
    UnsupportedVersion(u8),
    InvalidMsgType(u8),
    UnknownOpcode(u16),
    PayloadTooLarge { len: usize, max: usize },
    UnexpectedEof { needed: usize, remaining: usize },
    InvalidUtf8,
    InvalidEnumValue { field: &'static str, value: u64 },
    StringTooLong { len: usize },
    CountMismatch { expected: usize, actual: usize },
    TooManyItems { count: usize, max: usize },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic(m) => write!(f, "invalid frame magic: {m:02X?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported protocol version: {v}"),
            Self::InvalidMsgType(t) => write!(f, "invalid message type: {t}"),
            Self::UnknownOpcode(op) => write!(f, "unknown opcode: 0x{op:04X}"),
            Self::PayloadTooLarge { len, max } => {
                write!(f, "payload length {len} exceeds maximum {max}")
            }
            Self::UnexpectedEof { needed, remaining } => {
                write!(
                    f,
                    "unexpected EOF: needed {needed} bytes, only {remaining} left"
                )
            }
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 string in payload"),
            Self::InvalidEnumValue { field, value } => {
                write!(f, "invalid value {value} for enum field `{field}`")
            }
            Self::StringTooLong { len } => write!(f, "string length {len} exceeds u16::MAX"),
            Self::CountMismatch { expected, actual } => {
                write!(
                    f,
                    "column length mismatch: expected {expected}, got {actual}"
                )
            }
            Self::TooManyItems { count, max } => {
                write!(f, "item count {count} exceeds maximum {max}")
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Standardized wire error codes sent inside `MsgType::Error` frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ErrorCode {
    AuthFailed = 1,
    UnsupportedOpcode = 2,
    UnsupportedOnPlatform = 3,
    InvalidPayload = 4,
    BrokerRejected = 5,
    Internal = 6,
    NotConnected = 7,
    Busy = 8,
    Timeout = 9,
    SymbolNotFound = 10,
}

impl ErrorCode {
    pub fn as_i32(self) -> i32 {
        self as i32
    }

    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::AuthFailed,
            2 => Self::UnsupportedOpcode,
            3 => Self::UnsupportedOnPlatform,
            4 => Self::InvalidPayload,
            5 => Self::BrokerRejected,
            6 => Self::Internal,
            7 => Self::NotConnected,
            8 => Self::Busy,
            9 => Self::Timeout,
            10 => Self::SymbolNotFound,
            _ => Self::Internal,
        }
    }
}

/// Payload carried by frames with `MsgType::Error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorPayload {
    pub code: ErrorCode,
    pub broker_retcode: i32,
    pub message: String,
}

impl ErrorPayload {
    pub fn new(code: ErrorCode, broker_retcode: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            broker_retcode,
            message: message.into(),
        }
    }
}

impl Encode for ErrorPayload {
    fn encode(&self, w: &mut BufWriter) -> Result<(), ProtocolError> {
        w.write_i32(self.code.as_i32());
        w.write_i32(self.broker_retcode);
        w.write_str(&self.message)
    }
}

impl Decode for ErrorPayload {
    fn decode(r: &mut BufReader<'_>) -> Result<Self, ProtocolError> {
        let code = ErrorCode::from_i32(r.read_i32()?);
        let broker_retcode = r.read_i32()?;
        let message = r.read_str()?;
        Ok(Self {
            code,
            broker_retcode,
            message,
        })
    }
}
