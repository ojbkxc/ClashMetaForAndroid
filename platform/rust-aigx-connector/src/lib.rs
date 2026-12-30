//! Optional AIGX disclosure transaction and transport boundary. No actual HTTP,
//! proxy, sockets, secret vault, service, storage, scheduler, guest or approval UI.
//! The base engine and APK have no dependency on this crate.
#![forbid(unsafe_code)]
mod model;
mod transaction;
mod transport;
pub use model::*;
pub use transaction::*;
pub use transport::*;

pub const CONTRACT_VERSION: u16 = 1;
pub const AIGX_CHAT_PATH: &str = "/v1/chat/completions";
pub const AIGX_HTTP_METHOD: &str = "POST";
pub const AIGX_MEDIA_TYPE: &str = "application/json";
pub const MAX_COMPLETION_TOKENS: u16 = 128;
pub const MAX_REQUEST_BYTES: usize = 2048;
pub const MAX_RESPONSE_BYTES: usize = 32_768;
pub const MAX_ADVICE_BYTES: usize = 1024;
pub const MAX_REVIEW_MS: u64 = 120_000;
pub const MAX_HTTP_MS: u64 = 10_000;
pub const MAX_NATIVE_PROPOSAL_MS: u64 = 30_000;
pub const MAX_ATTEMPTS_PER_OWNER: usize = 128;
pub const MAX_AUDIT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectorError {
    InvalidConfiguration,
    InvalidIntent,
    Unauthorized,
    Stale,
    Expired,
    Busy,
    Capacity,
    Cancelled,
    ClockRegression,
    Unavailable,
    RejectedResponse,
    Uncertain,
}
impl std::fmt::Display for ConnectorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ConnectorError {}
