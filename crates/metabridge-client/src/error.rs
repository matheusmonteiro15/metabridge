use metabridge_protocol::{ErrorCode, MsgType, ProtocolError};
use thiserror::Error;

/// Errors returned by [`crate::MetaBridgeClient`].
#[derive(Debug, Error)]
pub enum ClientError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("protocol error: {0}")]
    Protocol(#[from] ProtocolError),

    #[error("remote error ({code:?}, broker_retcode={broker_retcode}): {message}")]
    Remote {
        code: ErrorCode,
        broker_retcode: i32,
        message: String,
    },

    #[error("operation timed out")]
    Timeout,

    #[error("connection closed")]
    Disconnected,

    #[error("unsupported on connected MetaTrader platform: {0}")]
    UnsupportedOnPlatform(&'static str),

    #[error("unexpected wire message type: {0:?}")]
    UnexpectedMsgType(MsgType),
}

pub type Result<T> = std::result::Result<T, ClientError>;
