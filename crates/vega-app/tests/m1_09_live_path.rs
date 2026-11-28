//! Plan unit M1-09, check 3: F3 loaded as a live chain (a broker listing,
//! through `LiveChains`) gives M0-12's expected move.

use vega_analytics::baseline::{Rates, baseline};
use vega_analytics::stats::expected_move;
use vega_app::chain::{ChainListing, ListedEntry, LiveChains, Series};
use vega_app::ports::{LiveChainSource, PortError};
use vega_domain::{Expiry, OccSymbol, Symbol, TimeDelta};
use vega_testkit::fixtures::{anchors, uvxy_chain};

const STALE_AFTER: TimeDelta = TimeDelta::minutes(15);

/// F3 as a broker would list it, contracts in reverse order.
struct F3Broker;

impl LiveChainSource for F3Broker {
    async fn listing(&self, _: &Symbol) -> Result<ChainListing, PortError> {
        let chain = uvxy_chain().snapshot;
        let mut entries: Vec<ListedEntry> = chain
            .slices()
            .iter()
            .flat_map(|s| [s.calls(), s.puts()])
            .flat_map(|side| side.rows())
            .map(|row| {
                let c = row.contract;
                ListedEntry {
                    symbol: OccSymbol::new(c.underlying.clone(), c.expiry, c.right, c.strike)
                        .unwrap(),
                    contract: c.clone(),
                    quote: row.quote,
                }
            })
            .collect();
        entries.reverse();
        Ok(ChainListing {
            underlying: chain.underlying().clone(),
            as_of: chain.as_of(),
            spot: chain.spot(),
            entries,
        })
    }
}

#[tokio::test]
async fn m1_09_3_expected_move_through_the_live_path_equals_m0_12s() {
    let uvxy = Symbol::parse("UVXY").unwrap();
    let live = LiveChains::new()
        .load(&F3Broker, &uvxy, Series::Standard)
        .await
        .unwrap();
    let rates = Rates {
        rate: 0.04,
        carry_yield: 0.0,
    };
    let figures = baseline(&live.snapshot, rates, STALE_AFTER);

    let dec = Expiry::from_ymd(2026, 12, 18).unwrap();
    let direct = expected_move(&uvxy_chain().snapshot, dec, STALE_AFTER);
    let through_live = &figures.expiries[0];
    assert_eq!(through_live.expiry, dec);
    assert_eq!(through_live.days, 21);
    assert_eq!(through_live.expected_move, direct);

    let amount = through_live.expected_move.value().unwrap().amount.as_f64();
    let anchor = anchors().number("f3.expected_move");
    assert!((amount - anchor).abs() <= 1e-5, "{amount} against {anchor}");
}
