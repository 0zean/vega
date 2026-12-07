//! Alpaca adapter: REST and websocket payloads mapped to domain types.
//!
//! See `docs/DESIGN.md` section 4 for what this crate may depend on, and
//! section 9 for what Alpaca provides.

mod dto;
pub mod fill_probe;
pub mod gateway;
pub mod history_probe;
pub mod http;
pub mod limiter;
pub mod mapping;
pub mod order_probe;
pub mod orders;
pub mod record;
pub mod rest;
pub mod stream;
pub mod trade_stream;

pub use mapping::{
    AccountFigures, JoinReport, ListedContract, MappingError, MappingReport, OptionSnapshot, Page,
    Problem, UnderlyingTrade, VendorGreeks,
};
pub use rest::{Listing, OptionFeed, RestClient, RestConfig, RestError, StockFeed};
pub use stream::{QuoteStream, StreamConfig, StreamError, StreamStats};
pub use vega_app::secrets::Credentials;
