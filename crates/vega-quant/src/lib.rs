//! Pure numerics: pricers, implied vol, surfaces, densities, simulation.
//!
//! Everything here is a function of plain numbers. No I/O, no clock, no
//! async, and no knowledge of positions or brokers.
//!
//! See `docs/DESIGN.md` section 4 for what this crate may depend on.

pub mod american;
pub mod american_gamma;
pub mod arbitrage;
pub mod black;
pub mod essvi;
pub mod har;
pub mod implied_vol;
pub mod lognormal;
pub mod normal;
pub mod paths;
pub mod rates;
pub mod roots;
pub mod surface;
