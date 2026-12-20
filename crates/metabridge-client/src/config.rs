use std::time::Duration;

/// Connection and runtime settings for [`crate::MetaBridgeClient`].
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Target bridge TCP address (e.g. `"127.0.0.1:5555"`).
    pub addr: String,
    /// Human-readable client label sent in `Handshake`.
    pub client_name: String,
    /// Optional pre-shared authentication token matching the EA input.
    pub auth_token: String,
    /// TCP connect + handshake timeout.
    pub connect_timeout: Duration,
    /// Per-RPC default timeout.
    pub request_timeout: Duration,
    /// Broadcast ring capacity for incoming real-time `TickEvent`s.
    pub tick_channel_capacity: usize,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            addr: "127.0.0.1:5555".to_owned(),
            client_name: format!("metabridge-client/{}", env!("CARGO_PKG_VERSION")),
            auth_token: String::new(),
            connect_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(10),
            tick_channel_capacity: 4096,
        }
    }
}

impl ClientConfig {
    pub fn new(addr: impl Into<String>) -> Self {
        Self {
            addr: addr.into(),
            ..Self::default()
        }
    }

    pub fn with_auth_token(mut self, token: impl Into<String>) -> Self {
        self.auth_token = token.into();
        self
    }

    pub fn with_client_name(mut self, name: impl Into<String>) -> Self {
        self.client_name = name.into();
        self
    }

    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    pub fn with_tick_channel_capacity(mut self, capacity: usize) -> Self {
        self.tick_channel_capacity = capacity.max(16);
        self
    }
}
