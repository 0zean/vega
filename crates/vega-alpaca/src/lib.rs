//! Alpaca adapter: REST and websocket payloads mapped to domain types.
//!
//! See `docs/DESIGN.md` section 4 for what this crate may depend on, and
//! section 9 for what Alpaca provides.

mod dto;
pub mod http;
pub mod limiter;
pub mod mapping;
pub mod rest;
pub mod stream;

pub use mapping::{
    AccountFigures, ListedContract, MappingError, MappingReport, OptionSnapshot, Page, Problem,
    VendorGreeks,
};
pub use rest::{Listing, OptionFeed, RestClient, RestConfig, RestError};
pub use stream::{QuoteStream, StreamConfig, StreamError, StreamStats};
pub use vega_app::secrets::Credentials;
