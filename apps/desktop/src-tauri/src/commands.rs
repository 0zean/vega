//! Command handlers as plain functions of the shell state, so they can be
//! called and tested without a window. `lib.rs` wraps them for Tauri.

use vega_analytics::baseline::{Rates, baseline};
use vega_app::analysis::AnalysisRequest;
use vega_app::chain::{ChainListing, LiveChains, Series};
use vega_app::ports::{AccountSource, AnalysisSink, Balances, Clock, LiveChainSource, PortError};
use vega_app::service::Analyzer;
use vega_domain::{Environment, Symbol, TimeDelta, Timestamp, market_date};

use crate::dto::{
    AccountView, AnalysisView, AnalyzeRequest, BalancesView, ChainRequest, ChainView, FixtureView,
    IpcError,
};
use crate::fixtures::Fixtures;
use crate::payload;

/// Quotes older than this at the chain's as-of time are not used.
pub const STALE_AFTER: TimeDelta = TimeDelta::minutes(15);

/// The rates live forwards assume: a placeholder until M2-01's rate table.
/// UVXY pays no dividend; its borrow cost waits for M2-04.
pub const LIVE_RATES: Rates = Rates {
    rate: 0.04,
    carry_yield: 0.0,
};

/// Results return to the UI as each command's reply, so nothing is pushed.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReplyOnly;

impl AnalysisSink for ReplyOnly {
    fn publish(&self, _: &vega_app::analysis::Analysis) {}
}

/// The wall clock, for the running app only.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        chrono::Utc::now()
    }
}

/// The broker of a shell with no brokerage account. It is never asked: a
/// shell without one answers that no keys are saved.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoAccount;

impl AccountSource for NoAccount {
    async fn balances(&self) -> Result<Balances, PortError> {
        Err(PortError::new("no brokerage account is connected"))
    }
}

impl LiveChainSource for NoAccount {
    async fn listing(&self, _: &Symbol) -> Result<ChainListing, PortError> {
        Err(PortError::new("no brokerage account is connected"))
    }
}

/// Everything the commands share.
pub struct Shell<K, A = NoAccount> {
    fixtures: Fixtures,
    analyzer: Analyzer<Fixtures, K, ReplyOnly>,
    environment: Environment,
    /// The brokerage connection, for balances and market data. `None` when
    /// no API keys are saved for `environment`.
    account: Option<A>,
    live: LiveChains,
}

impl<K: Clock> Shell<K> {
    /// A shell on the offline fixtures, with no brokerage account.
    pub fn new(clock: K) -> Self {
        Shell::with_account(clock, Environment::default(), None)
    }
}

impl<K: Clock, A> Shell<K, A> {
    pub fn with_account(clock: K, environment: Environment, account: Option<A>) -> Self {
        let fixtures = Fixtures::load();
        Self {
            analyzer: Analyzer::new(fixtures.clone(), clock, ReplyOnly),
            fixtures,
            environment,
            account,
            live: LiveChains::new(),
        }
    }

    pub fn fixtures(&self) -> &Fixtures {
        &self.fixtures
    }

    pub fn clock(&self) -> &K {
        self.analyzer.clock()
    }

    /// The brokerage connection, if API keys are saved.
    pub fn account(&self) -> Option<&A> {
        self.account.as_ref()
    }

    /// The live chains loaded so far, shared by the drawer and the archive.
    pub fn live(&self) -> &LiveChains {
        &self.live
    }
}

/// The environment, and the account's balances if keys are saved for it.
pub async fn load_account<K, A: AccountSource>(
    shell: &Shell<K, A>,
) -> Result<AccountView, IpcError> {
    let balances = match &shell.account {
        None => None,
        Some(account) => Some(
            account
                .balances()
                .await
                .map_err(|e| IpcError::Data { message: e.message })?,
        ),
    };
    Ok(AccountView {
        environment: shell.environment.into(),
        balances: balances.as_ref().map(BalancesView::of),
    })
}

/// The live chain of an underlying. A second load of the same underlying is
/// a refresh, merged into the chain already held.
pub async fn load_chain<K, A: LiveChainSource>(
    shell: &Shell<K, A>,
    request: &ChainRequest,
) -> Result<ChainView, IpcError> {
    let underlying = Symbol::parse(request.underlying.trim()).map_err(|e| IpcError::Invalid {
        message: e.to_string(),
    })?;
    let Some(account) = &shell.account else {
        let environment = match shell.environment {
            Environment::Paper => "paper",
            Environment::Live => "live",
        };
        return Err(IpcError::Data {
            message: format!("no API keys are saved for {environment}"),
        });
    };
    let series = if request.include_nonstandard {
        Series::All
    } else {
        Series::Standard
    };
    let chain = shell.live.load(account, &underlying, series).await?;
    let figures = baseline(&chain.snapshot, LIVE_RATES, STALE_AFTER);
    Ok(ChainView::of(&chain, &figures, LIVE_RATES))
}

fn not_found(name: &str) -> IpcError {
    IpcError::NotFound {
        name: name.to_string(),
    }
}

/// The fixture's market and the strategies it offers.
pub fn load_fixture<K: Clock, A>(shell: &Shell<K, A>, name: &str) -> Result<FixtureView, IpcError> {
    shell
        .fixtures
        .get(name)
        .map(FixtureView::of)
        .ok_or_else(|| not_found(name))
}

/// Builds the preset into a full analysis request.
pub fn resolve<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &AnalyzeRequest,
) -> Result<AnalysisRequest, IpcError> {
    let fixture = shell
        .fixtures
        .get(&request.fixture)
        .ok_or_else(|| not_found(&request.fixture))?;
    let preset = fixture
        .preset(&request.preset)
        .ok_or_else(|| not_found(&request.preset))?;
    let strategy = preset
        .template
        .build(&fixture.chain)
        .map_err(|e| IpcError::Invalid {
            message: e.to_string(),
        })?;
    let today = market_date(fixture.chain.as_of());
    Ok(AnalysisRequest {
        strategy,
        entry: preset.entry,
        market: fixture.market,
        stale_after: STALE_AFTER,
        evaluate_on: Some(today + TimeDelta::days(i64::from(request.evaluate_days))),
    })
}

/// Analyses a preset and encodes the result as an analysis message.
pub async fn analyze<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &AnalyzeRequest,
) -> Result<Vec<u8>, IpcError> {
    let resolved = resolve(shell, request)?;
    let analysis = shell.analyzer.analyze_strategy(&resolved).await?;
    let view = AnalysisView::of(&analysis, &resolved.strategy, request);
    payload::encode_message(
        &view,
        &[
            &analysis.grid,
            &analysis.evaluated.pnl,
            &analysis.at_horizon.pnl,
            &analysis.density,
        ],
    )
    .map_err(|e| IpcError::Invalid {
        message: e.to_string(),
    })
}
