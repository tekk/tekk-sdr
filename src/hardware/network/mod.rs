pub mod iiod;
pub mod rtl_tcp;
pub mod soapy_remote;
pub mod spyserver;
pub mod usrp_uhd;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TransportPreference {
    #[default]
    Auto,
    WebSocket,
    WebSocketTls,
    DirectTcp,
}

impl TransportPreference {
    pub const ALL: [TransportPreference; 4] = [
        TransportPreference::Auto,
        TransportPreference::WebSocket,
        TransportPreference::WebSocketTls,
        TransportPreference::DirectTcp,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TransportPreference::Auto => "Auto (Direct / Gateway / ws://)",
            TransportPreference::WebSocket => "WebSocket (ws://)",
            TransportPreference::WebSocketTls => "WebSocket TLS (wss://)",
            TransportPreference::DirectTcp => "Direct TCP (Chromium IWA)",
        }
    }

    pub fn js_mode(self) -> &'static str {
        match self {
            TransportPreference::Auto => "auto",
            TransportPreference::WebSocket => "ws",
            TransportPreference::WebSocketTls => "wss",
            TransportPreference::DirectTcp => "tcp",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConnectedSocketInfo {
    pub id: u32,
    pub transport: String,
}
