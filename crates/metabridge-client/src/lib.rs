//! Cross-platform async Rust client for MetaTrader 4 and MetaTrader 5 via MetaBridge.

pub mod client;
pub mod config;
pub mod error;

pub use client::MetaBridgeClient;
pub use config::ClientConfig;
pub use error::{ClientError, Result};
pub use metabridge_protocol as protocol;
