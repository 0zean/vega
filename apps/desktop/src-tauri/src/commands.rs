//! Command handlers as plain functions of the shell state, so they can be
//! called and tested without a window. `lib.rs` wraps them for Tauri.

use vega_app::analysis::AnalysisRequest;
use vega_app::ports::{AnalysisSink, Clock};
use vega_app::service::Analyzer;
use vega_domain::{TimeDelta, Timestamp, market_date};

use crate::dto::{AnalysisView, AnalyzeRequest, FixtureView, IpcError};
use crate::fixtures::Fixtures;
use crate::payload;

/// Quotes older than this at the chain's as-of time are not used.
pub const STALE_AFTER: TimeDelta = TimeDelta::minutes(15);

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

/// Everything the commands share.
pub struct Shell<K> {
    fixtures: Fixtures,
    analyzer: Analyzer<Fixtures, K, ReplyOnly>,
}

impl<K: Clock> Shell<K> {
    pub fn new(clock: K) -> Self {
        let fixtures = Fixtures::load();
        Self {
            analyzer: Analyzer::new(fixtures.clone(), clock, ReplyOnly),
            fixtures,
        }
    }

    pub fn fixtures(&self) -> &Fixtures {
        &self.fixtures
    }
}

fn not_found(name: &str) -> IpcError {
    IpcError::NotFound {
        name: name.to_string(),
    }
}

/// The fixture's market and the strategies it offers.
pub fn load_fixture<K: Clock>(shell: &Shell<K>, name: &str) -> Result<FixtureView, IpcError> {
    shell
        .fixtures
        .get(name)
        .map(FixtureView::of)
        .ok_or_else(|| not_found(name))
}

/// Builds the preset into a full analysis request.
pub fn resolve<K: Clock>(
    shell: &Shell<K>,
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
pub async fn analyze<K: Clock>(
    shell: &Shell<K>,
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
