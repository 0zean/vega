//! The shared fixture strategies of docs/PLAN.md, plus small builders.

use vega_domain::{Contract, Expiry, Leg, Quantity, Right, Strategy, Strike, Symbol};

pub fn symbol(text: &str) -> Symbol {
    Symbol::parse(text).expect("a valid symbol")
}

pub fn qty(n: i32) -> Quantity {
    Quantity::new(n).expect("a non-zero quantity")
}

/// 2026-12-18: the expiry of F1 and F2, and the front expiry of F3 and F4.
pub fn dec_expiry() -> Expiry {
    Expiry::from_ymd(2026, 12, 18).expect("a valid date")
}

/// 2027-01-15: the back expiry of F3 and F4.
pub fn jan_expiry() -> Expiry {
    Expiry::from_ymd(2027, 1, 15).expect("a valid date")
}

/// A standard option contract.
pub fn option(underlying: &str, expiry: Expiry, strike: &str, right: Right) -> Contract {
    Contract::standard(
        symbol(underlying),
        expiry,
        Strike::parse(strike).expect("a valid strike"),
        right,
    )
}

/// A leg in a standard option.
pub fn leg(underlying: &str, expiry: Expiry, strike: &str, right: Right, n: i32) -> Leg {
    Leg::option(option(underlying, expiry, strike, right), qty(n))
}

/// F1: iron condor on `TEST`. +1 put 90, -1 put 95, -1 call 105, +1 call 110.
pub fn f1() -> Strategy {
    Strategy::new([
        leg("TEST", dec_expiry(), "90", Right::Put, 1),
        leg("TEST", dec_expiry(), "95", Right::Put, -1),
        leg("TEST", dec_expiry(), "105", Right::Call, -1),
        leg("TEST", dec_expiry(), "110", Right::Call, 1),
    ])
    .expect("F1 is a valid strategy")
}

/// F2: long straddle on `TEST`. +1 call 100, +1 put 100.
pub fn f2() -> Strategy {
    Strategy::new([
        leg("TEST", dec_expiry(), "100", Right::Call, 1),
        leg("TEST", dec_expiry(), "100", Right::Put, 1),
    ])
    .expect("F2 is a valid strategy")
}

/// F4: calendar back ratio on `UVXY`. -2 Dec 25 call, +3 Jan 30 call.
pub fn f4() -> Strategy {
    Strategy::new([
        leg("UVXY", dec_expiry(), "25", Right::Call, -2),
        leg("UVXY", jan_expiry(), "30", Right::Call, 3),
    ])
    .expect("F4 is a valid strategy")
}

/// M3-09's short put spread on `TEST`, on F1's market: -1 put 95, +1 put
/// 90, Dec expiry, entered at a 0.50 credit (model value 0.496142).
pub fn short_put_spread() -> Strategy {
    Strategy::new([
        leg("TEST", dec_expiry(), "95", Right::Put, -1),
        leg("TEST", dec_expiry(), "90", Right::Put, 1),
    ])
    .expect("the short put spread is a valid strategy")
}
