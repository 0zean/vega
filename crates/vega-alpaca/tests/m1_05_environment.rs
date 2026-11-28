//! Plan unit M1-05, check 3: environments and their trading hosts. Check
//! numbers refer to docs/PLAN.md.

use vega_alpaca::RestConfig;
use vega_alpaca::rest::trading_url;
use vega_domain::Environment;

#[test]
fn m1_05_default_environment_is_paper() {
    assert_eq!(Environment::default(), Environment::Paper);
}

#[test]
fn m1_05_trading_host_is_paper_api_for_paper_and_api_for_live() {
    assert_eq!(
        trading_url(Environment::Paper).host_str(),
        Some("paper-api.alpaca.markets")
    );
    assert_eq!(
        trading_url(Environment::Live).host_str(),
        Some("api.alpaca.markets")
    );

    for environment in [Environment::Paper, Environment::Live] {
        let config = RestConfig::alpaca(environment);
        assert_eq!(config.trading_url, trading_url(environment));
        assert_eq!(config.trading_url.scheme(), "https");
        // Market data has one host for both.
        assert_eq!(config.data_url.as_str(), "https://data.alpaca.markets/");
    }
}

#[test]
fn m1_05_the_default_config_trades_on_paper() {
    let config = RestConfig::alpaca(Environment::default());
    assert_eq!(
        config.trading_url.host_str(),
        Some("paper-api.alpaca.markets")
    );
}
