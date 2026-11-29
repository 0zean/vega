//! Plan unit M2-02: the American pricer behind `Pricer`. The pricer's own
//! checks are in `crates/vega-quant/tests/m2_02_american_pricer.rs`.

use vega_analytics::pricer::{BlackScholes, LeisenReimer, MarketPoint, OptionTerms, Pricer};
use vega_domain::ExerciseStyle;
use vega_domain::Right::{Call, Put};
use vega_quant::american;
use vega_quant::black::Market;

#[test]
fn m2_02_leisen_reimer_prices_american_terms_on_the_tree_and_european_in_closed_form() {
    let at = MarketPoint {
        spot: 23.41,
        rate: 0.04,
        carry_yield: 0.30,
        vol: 1.0,
    };
    let market = Market {
        spot: at.spot,
        rate: at.rate,
        carry_yield: at.carry_yield,
    };
    let pricer = LeisenReimer::default();
    assert_eq!(pricer.steps, 201);
    for right in [Call, Put] {
        let american_terms = OptionTerms {
            right,
            style: ExerciseStyle::American,
            strike: 20.0,
            years: 49.0 / 365.0,
        };
        let european_terms = OptionTerms {
            style: ExerciseStyle::European,
            ..american_terms
        };
        assert_eq!(
            pricer.value(&american_terms, &at),
            american::value(right, &market, 20.0, 1.0, 49.0 / 365.0, 201)
        );
        assert_eq!(
            pricer.greeks(&american_terms, &at),
            american::greeks(right, &market, 20.0, 1.0, 49.0 / 365.0, 201)
        );
        assert_eq!(
            pricer.value(&european_terms, &at),
            BlackScholes.value(&european_terms, &at)
        );
        assert_eq!(
            pricer.greeks(&european_terms, &at),
            BlackScholes.greeks(&european_terms, &at)
        );
    }
    // The borrow makes the American call worth more: check 3 through the seam.
    let call = OptionTerms {
        right: Call,
        style: ExerciseStyle::American,
        strike: 20.0,
        years: 49.0 / 365.0,
    };
    assert!(pricer.value(&call, &at) > BlackScholes.value(&call, &at) + 0.1);
}
