//! Command handlers as plain functions of the shell state, so they can be
//! called and tested without a window. `lib.rs` wraps them for Tauri.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use vega_analytics::baseline::{Baseline, baseline, baseline_on};
use vega_analytics::iv_history::iv_standing;
use vega_analytics::market::MarketModel;

use vega_app::analysis::{AnalysisRequest, Entry, MarketParams, ModelChoice};
use vega_app::chain::{ChainListing, LiveChains, Series};
use vega_app::history::{Fetched, history_start, price_history};
use vega_app::ports::{
    AccountSource, AnalysisSink, Balances, Clock, History, LiveChainSource, PortError, PositionLeg,
};
use vega_app::service::Analyzer;
use vega_domain::{
    ChainSnapshot, Environment, Leg, NaiveDate, OccSymbol, Price, Quantity, Stat, Strategy, Symbol,
    TimeDelta, Timestamp, market_date,
};

use crate::bars::BarCache;
use crate::dto::{
    AccountView, AnalysisSource, AnalysisView, AnalyzeRequest, BalancesView, ChainRequest,
    ChainView, DistributionKey, FixtureView, IpcError, IvStandingView, LegRequest, RatesView,
    ScoreboardView, StatisticsRequest, StatisticsView,
};
use crate::fixtures::Fixtures;
use crate::history::{self, BarSource, HISTORY_FAILED, LiveHistory};
use crate::journal::Journal;
use crate::payload;
use crate::rates::RateTable;
use crate::store::Archive;
use crate::trading::Trading;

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

/// The broker of a shell with no brokerage account. It is never asked: a
/// shell without one answers that no keys are saved.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoAccount;

impl AccountSource for NoAccount {
    async fn balances(&self) -> Result<Balances, PortError> {
        Err(PortError::new("no brokerage account is connected"))
    }

    async fn positions(&self) -> Result<Vec<PositionLeg>, PortError> {
        Err(PortError::new("no brokerage account is connected"))
    }
}

impl vega_app::ports::OrderGateway for NoAccount {
    fn client_order_id(&self, _: &vega_domain::ReviewedOrder) -> String {
        String::new()
    }

    async fn report(&self, _: &str) -> Result<Option<vega_app::ports::OrderReport>, PortError> {
        Err(PortError::new("no brokerage account is connected"))
    }

    async fn submit(
        &self,
        _: &vega_domain::ReviewedOrder,
    ) -> Result<vega_domain::SubmittedOrder, PortError> {
        Err(PortError::new("no brokerage account is connected"))
    }

    async fn cancel(&self, _: &str) -> Result<(), PortError> {
        Err(PortError::new("no brokerage account is connected"))
    }
}

impl LiveChainSource for NoAccount {
    async fn listing(&self, _: &Symbol) -> Result<ChainListing, PortError> {
        Err(PortError::new("no brokerage account is connected"))
    }
}

/// A market model and the chain it was built from.
type BuiltModel = (Arc<ChainSnapshot>, Arc<MarketModel>);

/// Everything the commands share.
pub struct Shell<K, A = NoAccount> {
    fixtures: Fixtures,
    analyzer: Analyzer<Fixtures, K, ReplyOnly>,
    environment: Environment,
    /// The brokerage connection, for balances and market data. `None` when
    /// no API keys are saved for `environment`. Saving keys in Settings
    /// puts one here, or replaces the one there, with no restart (M10-06).
    account: RwLock<Option<Arc<A>>>,
    live: LiveChains,
    /// Each underlying's market model, with the chain it was built from.
    models: Mutex<HashMap<Symbol, BuiltModel>>,
    /// The snapshot archive, once opened: the job writes it, and chain
    /// loads read IV history from it.
    archive: OnceLock<Mutex<Archive>>,
    /// Reviews waiting to be submitted, and the live-trading switch.
    trading: Trading,
    /// The trade journal, once opened, beside the archive.
    journal: OnceLock<Mutex<Journal>>,
    /// The risk-free rate table: yours or FRED's once read, the built-in
    /// one until. A fetch from FRED replaces it (M8-07).
    rates: RwLock<Option<Arc<RateTable>>>,
    /// Why the last attempt to bring the rates up to date failed, if it
    /// did.
    rates_problem: Mutex<Option<String>>,
    /// Where daily bars and splits come from. Without one a live
    /// underlying has no history.
    history_source: RwLock<Option<Arc<dyn BarSource>>>,
    /// The bars fetched so far, once opened, beside the archive.
    bar_cache: OnceLock<Mutex<BarCache>>,
    /// Each live underlying's history, for the chain date it was built on.
    histories: Mutex<HashMap<Symbol, LiveHistory>>,
    /// The number of the latest policy simulation asked for: an earlier one
    /// still running stops when it sees a later number (M10-05).
    policy_asked: AtomicU64,
    /// The number of the latest hedge plan asked for, likewise.
    plan_asked: AtomicU64,
    /// The number of the latest backtest asked for, or of the latest call to
    /// stop one: a run still going stops when it sees a later number
    /// (M11-08).
    backtest_asked: AtomicU64,
    /// What the screen is showing live, for the quote stream (M8-06).
    quotes: crate::quotes::Quotes,
}

impl<K: Clock> Shell<K> {
    /// A shell on the offline fixtures, with no brokerage account.
    pub fn new(clock: K) -> Self {
        Shell::with_account(clock, Environment::default(), None)
    }
}

impl<K, A> Shell<K, A> {
    /// Takes the number of a new policy simulation, which supersedes every
    /// one before it.
    pub fn begin_policy(&self) -> u64 {
        self.policy_asked.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The number of the latest policy simulation asked for.
    pub fn latest_policy(&self) -> u64 {
        self.policy_asked.load(Ordering::SeqCst)
    }

    /// Takes the number of a new hedge plan, which supersedes every one
    /// before it.
    pub fn begin_plan(&self) -> u64 {
        self.plan_asked.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The number of the latest hedge plan asked for.
    pub fn latest_plan(&self) -> u64 {
        self.plan_asked.load(Ordering::SeqCst)
    }

    /// Takes the number of a new backtest, which stops every one before it.
    pub fn begin_backtest(&self) -> u64 {
        self.backtest_asked.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The number of the latest backtest asked for or stopped.
    pub fn latest_backtest(&self) -> u64 {
        self.backtest_asked.load(Ordering::SeqCst)
    }

    /// Reviews and the live-trading switch.
    pub fn trading(&self) -> &Trading {
        &self.trading
    }

    /// Paper or live, fixed for the session.
    pub fn environment(&self) -> Environment {
        self.environment
    }

    /// Gives the shell its journal. Only the first one is kept.
    pub fn attach_journal(&self, journal: Journal) -> Result<(), Journal> {
        self.journal
            .set(Mutex::new(journal))
            .map_err(|m| m.into_inner().unwrap_or_else(|p| p.into_inner()))
    }

    /// Gives the shell its rate table. Only the first one is kept. Market
    /// models built before it was known are dropped, so the next use of
    /// each is on this table.
    pub fn attach_rates(&self, table: RateTable) -> Result<(), RateTable> {
        {
            let mut held = self
                .rates
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if held.is_some() {
                return Err(table);
            }
            *held = Some(Arc::new(table));
        }
        self.forget_models();
        Ok(())
    }

    /// Puts `table` in place of whatever table is in use: what a fetch
    /// from FRED does. Market models built on the old one are dropped.
    pub fn replace_rates(&self, table: RateTable) {
        *self
            .rates
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(table));
        self.forget_models();
    }

    fn forget_models(&self) {
        self.models
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// The rate table in use: the one attached, or else the built-in one.
    /// Asking before a table is attached does not keep one from being
    /// attached later.
    pub fn rates(&self) -> Arc<RateTable> {
        static BUILT_IN: std::sync::LazyLock<Arc<RateTable>> = std::sync::LazyLock::new(|| {
            Arc::new(RateTable::built_in("no rate table has been read"))
        });
        self.rates
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .unwrap_or_else(|| Arc::clone(&BUILT_IN))
    }

    /// Why the rates were last not brought up to date, if they were not.
    pub fn rates_problem(&self) -> Option<String> {
        self.rates_problem
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Records how the last attempt to update the rates went: why it
    /// failed, or `None` when it did not.
    pub fn note_rates_problem(&self, problem: Option<String>) {
        *self
            .rates_problem
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = problem;
    }

    /// The journal, if one is attached.
    pub fn journal(&self) -> Option<&Mutex<Journal>> {
        self.journal.get()
    }

    /// Gives the shell its source of daily bars and splits. Only the
    /// first one is kept; the answer is whether this was it.
    pub fn attach_history(&self, source: impl History + Send + Sync + 'static) -> bool {
        let mut held = self
            .history_source
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.is_some() {
            return false;
        }
        *held = Some(Arc::new(source));
        true
    }

    /// Puts `source` in place of whatever daily bars came from before:
    /// new API keys make a new connection.
    pub fn replace_history(&self, source: impl History + Send + Sync + 'static) {
        *self
            .history_source
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(source));
    }

    /// The brokerage connection, if API keys are saved.
    pub fn account(&self) -> Option<Arc<A>> {
        self.account
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Connects `account` as the session's brokerage account, in place of
    /// any connected before. What was read of the old one's holdings is
    /// forgotten, so nothing is traded against another account's positions.
    pub fn connect(&self, account: A) {
        *self
            .account
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(account));
        self.trading.forget_holdings();
    }

    /// Gives the shell its bar cache. Only the first one is kept.
    pub fn attach_bar_cache(&self, cache: BarCache) -> Result<(), BarCache> {
        self.bar_cache
            .set(Mutex::new(cache))
            .map_err(|m| m.into_inner().unwrap_or_else(|p| p.into_inner()))
    }

    /// `underlying`'s history as held for a chain dated `day`, if it has
    /// been loaded for that day.
    pub fn history_on(&self, underlying: &Symbol, day: NaiveDate) -> Option<LiveHistory> {
        self.histories
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(underlying)
            .filter(|held| held.day == day)
            .cloned()
    }

    /// Everything known of `underlying`'s bars before `day`: read from the
    /// cache when it is already asked up to the day before, and otherwise
    /// fetched from the cache's last day on and added to it.
    async fn bars_before(&self, underlying: &Symbol, day: NaiveDate) -> Result<Fetched, String> {
        let source = self
            .history_source
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some(source) = source else {
            return Ok(Fetched::default());
        };
        let to = day - TimeDelta::days(1);
        let cache = |f: &mut dyn FnMut(&mut BarCache) -> Result<Option<Fetched>, String>| match self
            .bar_cache
            .get()
        {
            Some(cache) => f(&mut cache.lock().unwrap_or_else(|p| p.into_inner())),
            None => Ok(None),
        };
        let mut through = None;
        let held = cache(&mut |cache| {
            through = cache.through(underlying).map_err(|e| e.to_string())?;
            match through {
                Some(day) if day >= to => cache.read(underlying).map(Some),
                _ => Ok(None),
            }
            .map_err(|e| e.to_string())
        })?;
        if let Some(held) = held {
            return Ok(held);
        }
        let from = through.map_or_else(history_start, |day| day + TimeDelta::days(1));
        let fetched = source
            .fetch(underlying, from, to)
            .await
            .map_err(|e| e.message)?;
        let all = cache(&mut |cache| {
            cache
                .store(underlying, &fetched, to)
                .and_then(|()| cache.read(underlying))
                .map(Some)
                .map_err(|e| e.to_string())
        })?;
        // With no cache nothing was held, so what was fetched is all there is.
        Ok(all.unwrap_or(fetched))
    }

    /// `underlying`'s history for a chain dated `day`: its closes before
    /// that day, adjusted and filtered. Built once per underlying per day;
    /// a fetch that fails is said so and tried again at the next call.
    pub async fn load_history(&self, underlying: &Symbol, day: NaiveDate) -> LiveHistory {
        if let Some(held) = self.history_on(underlying, day)
            && !held.failed()
        {
            return held;
        }
        let prices = match self.bars_before(underlying, day).await {
            Ok(fetched) => price_history(underlying, fetched.bars, &fetched.splits).map(Arc::new),
            Err(message) => {
                eprintln!("vega: {underlying}'s price history could not be had: {message}");
                Stat::unavailable(HISTORY_FAILED)
            }
        };
        let history = LiveHistory::of(underlying, day, prices);
        self.histories
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(underlying.clone(), history.clone());
        history
    }
}

impl<K: Clock, A> Shell<K, A> {
    pub fn with_account(clock: K, environment: Environment, account: Option<A>) -> Self {
        let fixtures = Fixtures::load();
        let clock_now = clock.now();
        Self {
            analyzer: Analyzer::new(fixtures.clone(), clock, ReplyOnly),
            fixtures,
            environment,
            account: RwLock::new(account.map(Arc::new)),
            live: LiveChains::new(),
            models: Mutex::new(HashMap::new()),
            archive: OnceLock::new(),
            trading: Trading::new(&clock_now),
            journal: OnceLock::new(),
            rates: RwLock::new(None),
            rates_problem: Mutex::new(None),
            history_source: RwLock::new(None),
            bar_cache: OnceLock::new(),
            histories: Mutex::new(HashMap::new()),
            policy_asked: AtomicU64::new(0),
            plan_asked: AtomicU64::new(0),
            backtest_asked: AtomicU64::new(0),
            quotes: crate::quotes::Quotes::default(),
        }
    }

    /// Gives the shell its archive. Only the first one is kept; a second
    /// is handed back.
    pub fn attach_archive(&self, archive: Archive) -> Result<(), Archive> {
        self.archive
            .set(Mutex::new(archive))
            .map_err(|m| m.into_inner().unwrap_or_else(|p| p.into_inner()))
    }

    /// The archive, if one is attached.
    pub fn archive(&self) -> Option<&Mutex<Archive>> {
        self.archive.get()
    }

    pub fn fixtures(&self) -> &Fixtures {
        &self.fixtures
    }

    pub fn clock(&self) -> &K {
        self.analyzer.clock()
    }

    /// The live chains loaded so far, shared by the drawer and the archive.
    pub fn live(&self) -> &LiveChains {
        &self.live
    }

    /// What the screen is showing live, for the quote stream.
    pub fn quotes(&self) -> &crate::quotes::Quotes {
        &self.quotes
    }

    /// The baseline figures of a live `chain`: read from its market model,
    /// so each expiry's ATM vol is the surface's at the implied forward. A
    /// chain too thin to make a model falls back to the first method, its
    /// quotes around a forward on the table's rate with no carry, and the
    /// figures say which they are.
    pub fn live_baseline(&self, underlying: &Symbol, chain: &Arc<ChainSnapshot>) -> Baseline {
        match self.market_model(underlying, chain) {
            Ok(model) => baseline_on(chain, &model, STALE_AFTER),
            Err(_) => baseline(chain, self.rates().baseline(), STALE_AFTER),
        }
    }

    /// The market model of `chain`: built the first time it is asked for,
    /// then reused until a refresh replaces the chain.
    pub fn market_model(
        &self,
        underlying: &Symbol,
        chain: &Arc<ChainSnapshot>,
    ) -> Result<Arc<MarketModel>, IpcError> {
        let mut models = self
            .models
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((built_on, model)) = models.get(underlying)
            && Arc::ptr_eq(built_on, chain)
        {
            return Ok(Arc::clone(model));
        }
        let rates = self.rates().curve.clone();
        let model = MarketModel::build(chain, rates, STALE_AFTER).map_err(|e| IpcError::Data {
            message: format!("{underlying}: {e}"),
        })?;
        let model = Arc::new(model);
        models.insert(underlying.clone(), (Arc::clone(chain), Arc::clone(&model)));
        Ok(model)
    }
}

/// The environment, and the account's balances if keys are saved for it.
pub async fn load_account<K, A: AccountSource>(
    shell: &Shell<K, A>,
) -> Result<AccountView, IpcError> {
    let balances = match shell.account() {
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
        live_trading: shell.trading().live_enabled(),
    })
}

/// The live chain of an underlying. A second load of the same underlying is
/// a refresh, merged into the chain already held.
pub async fn load_chain<K: Clock, A: LiveChainSource>(
    shell: &Shell<K, A>,
    request: &ChainRequest,
) -> Result<ChainView, IpcError> {
    let underlying = Symbol::parse(request.underlying.trim()).map_err(|e| IpcError::Invalid {
        message: e.to_string(),
    })?;
    let Some(account) = shell.account() else {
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
    let now = shell.analyzer.clock().now();
    let chain = shell
        .live
        .load_at(account.as_ref(), &underlying, series, now)
        .await?;
    let rates = shell.rates().baseline();
    let figures = shell.live_baseline(&underlying, &chain.snapshot);
    let mut view = ChainView::of(&chain, &figures, rates);
    view.templates = crate::templates::views(&chain.snapshot, |expiry| {
        live_market(shell, &underlying, &chain.snapshot, expiry).ok()
    });
    view.iv_standing = shell.archive.get().and_then(|archive| {
        let series = archive
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            // Only days archived by the method today's figure uses.
            .atm_iv_series(&underlying, figures.iv_method)
            // History is a nicety: an unreadable archive shows none.
            .ok()?;
        standing_against(&series, market_date(chain.snapshot.as_of()), &figures)
    });
    Ok(view)
}

/// Where `figures`' 30-day IV stands against the archived `series`, using
/// only the days before `today`.
pub fn standing_against(
    series: &[(NaiveDate, Option<f64>)],
    today: NaiveDate,
    figures: &Baseline,
) -> Option<IvStandingView> {
    let history: Vec<Option<f64>> = series
        .iter()
        .filter(|(day, _)| *day < today)
        .map(|(_, iv)| *iv)
        .collect();
    iv_standing(&history, figures.iv30.value().copied())
        .value()
        .map(IvStandingView::of)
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
        .map(|f| FixtureView::of(f, &shell.fixtures))
        .ok_or_else(|| not_found(name))
}

/// An analysis request, and the live chain it is to run on, if any.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub request: AnalysisRequest,
    /// The live chain last loaded; `None` for a fixture, whose chain the
    /// analyzer fetches.
    pub live_chain: Option<Arc<ChainSnapshot>>,
}

/// Builds the request's source into a full analysis request. Every leg is
/// checked here, so a refused leg stops the request before any analysis.
pub fn resolve<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &AnalyzeRequest,
) -> Result<Resolved, IpcError> {
    let model = request.model.choice().map_err(invalid)?;
    match &request.source {
        AnalysisSource::Fixture {
            fixture,
            preset,
            legs,
        } => resolve_fixture(
            shell,
            fixture,
            preset,
            legs.as_deref(),
            request.evaluate_days,
            model,
        ),
        AnalysisSource::Live { underlying, legs } => {
            resolve_live(shell, underlying, legs, request.evaluate_days, model)
        }
    }
}

fn evaluate_on(as_of: Timestamp, days: u32) -> Option<vega_domain::NaiveDate> {
    Some(market_date(as_of) + TimeDelta::days(i64::from(days)))
}

fn resolve_fixture<K: Clock, A>(
    shell: &Shell<K, A>,
    fixture: &str,
    preset: &str,
    legs: Option<&[LegRequest]>,
    days: u32,
    model: ModelChoice,
) -> Result<Resolved, IpcError> {
    let fixture = shell
        .fixtures
        .get(fixture)
        .ok_or_else(|| not_found(fixture))?;
    let (strategy, entry) = match legs {
        // The preset as it stands, at the entry it states.
        None => {
            let preset = fixture.preset(preset).ok_or_else(|| not_found(preset))?;
            let strategy = preset
                .template
                .build(&fixture.chain)
                .map_err(|e| invalid(e.to_string()))?;
            (strategy, preset.entry)
        }
        // Edited legs are another position: entered at the chain's mids.
        Some(legs) => {
            if legs.is_empty() {
                return Err(invalid("there are no legs to analyse"));
            }
            let underlying = fixture.chain.underlying();
            let legs = legs
                .iter()
                .map(|leg| live_leg(&fixture.chain, underlying, leg))
                .collect::<Result<Vec<_>, _>>()?;
            let strategy = Strategy::new(legs).map_err(|e| invalid(e.to_string()))?;
            (strategy, Entry::Mid)
        }
    };
    Ok(Resolved {
        request: AnalysisRequest {
            strategy,
            entry,
            market: fixture.market,
            stale_after: STALE_AFTER,
            evaluate_on: evaluate_on(fixture.chain.as_of(), days),
            model,
            market_model: None,
            history: Stat::Value(history::synthetic(fixture).filtered.clone()),
            etp: history::synthetic_etp(fixture),
        },
        live_chain: None,
    })
}

fn invalid(message: impl Into<String>) -> IpcError {
    IpcError::Invalid {
        message: message.into(),
    }
}

/// Explicit legs as a strategy on the live chain last loaded for
/// `underlying`: every leg checked, nothing analysed. What an order ticket
/// needs, which prices from the quotes and so must work when the legs
/// cannot be analysed, such as when the first expiry has no ATM vol or has
/// passed.
pub fn live_position<K, A>(
    shell: &Shell<K, A>,
    underlying: &str,
    legs: &[LegRequest],
) -> Result<(Symbol, Strategy, Arc<ChainSnapshot>), IpcError> {
    let underlying =
        Symbol::parse(underlying.trim()).map_err(|e| invalid(format!("{underlying}: {e}")))?;
    let chain = shell
        .live
        .latest(&underlying)
        .ok_or_else(|| IpcError::Data {
            message: format!("no live chain is loaded for {underlying}; open the chain first"),
        })?;
    if legs.is_empty() {
        return Err(invalid("there are no legs to analyse"));
    }
    let legs = legs
        .iter()
        .map(|leg| live_leg(&chain, &underlying, leg))
        .collect::<Result<Vec<_>, _>>()?;
    let strategy = Strategy::new(legs).map_err(|e| invalid(e.to_string()))?;
    Ok((underlying, strategy, chain))
}

/// What an analysis is refused with once the first expiry's close has
/// passed, on the chain's time or the clock's.
pub const FRONT_EXPIRED: &str = "front_expired";

/// Explicit legs on the live chain last loaded for `underlying`, entered at
/// mid, or at their own entry prices when they state them (M10-03), and
/// priced on the chain's market model (M2-12). The distribution and
/// grid take the first expiry's ATM vol from that model (M8-02), on that
/// expiry's implied carry.
fn resolve_live<K: Clock, A>(
    shell: &Shell<K, A>,
    underlying: &str,
    legs: &[LegRequest],
    days: u32,
    model: ModelChoice,
) -> Result<Resolved, IpcError> {
    let entry = live_entry(legs)?;
    let (underlying, strategy, chain) = live_position(shell, underlying, legs)?;
    let expiry = *strategy
        .expiries()
        .first()
        .ok_or_else(|| invalid("there are no option legs to analyse"))?;
    if expiry.has_passed(chain.as_of()) || expiry.has_passed(shell.clock().now()) {
        return Err(IpcError::Refused {
            code: FRONT_EXPIRED.to_string(),
            message: format!(
                "The first expiry, {expiry}, has passed its 16:00 New York close, so there is \
                 nothing left to analyse it over. Remove its legs to analyse the rest."
            ),
        });
    }
    let model_of_chain = shell.market_model(&underlying, &chain)?;
    let market = live_market(shell, &underlying, &chain, expiry)?;
    // The history the last analysis of this chain's day loaded, if any.
    let held = shell.history_on(&underlying, market_date(chain.as_of()));
    let etp = match &held {
        Some(held) => held.etp(),
        None if vega_app::analysis::is_volatility_etp(&underlying) => {
            Stat::unavailable(vega_app::analysis::NO_HISTORY)
        }
        None => Stat::unavailable(vega_app::analysis::NOT_VOLATILITY_ETP),
    };
    let history = match held {
        Some(held) => held.prices.map(|prices| prices.filtered.clone()),
        None => Stat::unavailable(vega_app::analysis::NO_HISTORY),
    };
    Ok(Resolved {
        request: AnalysisRequest {
            strategy,
            entry,
            market,
            stale_after: STALE_AFTER,
            evaluate_on: evaluate_on(chain.as_of(), days),
            model,
            market_model: Some(model_of_chain),
            history,
            etp,
        },
        live_chain: Some(chain),
    })
}

/// The parameters a live chain's L0 distribution and grid are drawn with at
/// `expiry`: its ATM vol and implied carry on the chain's market model, and
/// the rate table's rate to it.
pub fn live_market<K: Clock, A>(
    shell: &Shell<K, A>,
    underlying: &Symbol,
    chain: &Arc<ChainSnapshot>,
    expiry: vega_domain::Expiry,
) -> Result<MarketParams, IpcError> {
    let carry_yield = shell
        .market_model(underlying, chain)?
        .expiries()
        .iter()
        .find(|e| e.expiry == expiry)
        .and_then(|e| e.carry_yield.value().copied())
        .unwrap_or(0.0);
    let figures = shell.live_baseline(underlying, chain);
    let atm = figures
        .expiries
        .iter()
        .find(|e| e.expiry == expiry)
        .map(|e| e.atm_iv.clone())
        .unwrap_or_else(|| Stat::unavailable("no_such_expiry"));
    let vol = match atm {
        Stat::Value(atm) => atm.vol,
        Stat::Unavailable(reason) => {
            return Err(invalid(format!(
                "{expiry} has no at-the-money implied vol to analyse with ({})",
                reason.code()
            )));
        }
    };
    Ok(MarketParams {
        vol,
        rate: shell.rates().rate_to(expiry, market_date(chain.as_of())),
        carry_yield,
    })
}

/// One requested leg as a leg on a contract of `chain`, or why not.
fn live_leg(chain: &ChainSnapshot, underlying: &Symbol, leg: &LegRequest) -> Result<Leg, IpcError> {
    let symbol =
        OccSymbol::parse(&leg.symbol).map_err(|e| invalid(format!("{}: {e}", leg.symbol)))?;
    if symbol.root() != underlying {
        return Err(invalid(if symbol.is_adjusted_root() {
            format!(
                "{symbol} is an adjusted series: it does not deliver 100 shares, so it is not analysed"
            )
        } else {
            format!("{symbol} is not an option on {underlying}")
        }));
    }
    let row = chain
        .get(symbol.expiry(), symbol.strike(), symbol.right())
        .ok_or_else(|| {
            invalid(format!(
                "{symbol} is not in the {underlying} chain as of {}",
                chain.as_of().format("%Y-%m-%d %H:%M UTC")
            ))
        })?;
    let quantity = Quantity::new(leg.quantity).map_err(|e| invalid(format!("{symbol}: {e}")))?;
    let built = Leg::option(row.contract.clone(), quantity);
    Ok(match leg.entry.as_deref().map(str::trim) {
        None => built,
        Some(text) => built.with_entry(
            Price::parse(text)
                .map_err(|_| invalid(format!("{symbol}: `{text}` is not an entry price")))?,
        ),
    })
}

/// How live legs are entered: at their own entry prices when every leg
/// states one (a held position, M10-03), at the chain's mids when none
/// does. Some and not others is refused: a cost that is part paid and part
/// quoted is neither.
fn live_entry(legs: &[LegRequest]) -> Result<Entry, IpcError> {
    match legs.iter().filter(|leg| leg.entry.is_some()).count() {
        0 => Ok(Entry::Mid),
        n if n == legs.len() => Ok(Entry::LegPrices),
        _ => Err(invalid(
            "some legs state an entry price and some do not: state every leg's, or none",
        )),
    }
}

/// Analyses the request's strategy and encodes the result as an analysis
/// message.
pub async fn analyze<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &AnalyzeRequest,
) -> Result<Vec<u8>, IpcError> {
    // A live underlying's history is loaded first, so the analysis has L2.
    let live_history = match &request.source {
        AnalysisSource::Live { underlying, .. } => match Symbol::parse(underlying.trim()) {
            Ok(underlying) => match shell.live.latest(&underlying) {
                Some(chain) => Some((
                    shell
                        .load_history(&underlying, market_date(chain.as_of()))
                        .await,
                    underlying,
                )),
                None => None,
            },
            Err(_) => None,
        },
        AnalysisSource::Fixture { .. } => None,
    };
    let resolved = resolve(shell, request)?;
    let analysis = match &resolved.live_chain {
        None => shell.analyzer.analyze_strategy(&resolved.request).await?,
        Some(chain) => shell.analyzer.analyze_on(&resolved.request, chain)?,
    };
    let mut view = AnalysisView::of(&analysis, &resolved.request.strategy, request);
    if let Some(chain) = &resolved.live_chain {
        view.assumptions.rates = Some(RatesView::of(
            &shell.rates(),
            &resolved.request.strategy,
            chain.as_of(),
            shell.clock().now(),
        ));
    }
    if let AnalysisSource::Fixture { fixture, .. } = &request.source
        && let Some(fixture) = shell.fixtures.get(fixture)
    {
        let rows = history::scoreboard(fixture);
        view.default_distribution = DistributionKey::of(history::default_distribution(&rows));
        view.scoreboard = Some(ScoreboardView::of(
            &rows,
            history::SCORE_HORIZON,
            "synthetic history",
        ));
    }
    if let Some((history, underlying)) = &live_history
        && let Some(prices) = history.prices.value()
        && let Some(rows) =
            history.scoreboard(resolved.request.market.vol, shell.rates().baseline().rate)
    {
        let first = prices.dates.first().map(ToString::to_string);
        view.scoreboard = Some(ScoreboardView::of(
            &rows,
            history::SCORE_HORIZON,
            &format!(
                "{underlying}'s daily closes from {}, split-adjusted",
                first.unwrap_or_default()
            ),
        ));
    }
    let mut curves: Vec<&[f64]> = vec![
        &analysis.grid,
        &analysis.evaluated.pnl,
        &analysis.at_horizon.pnl,
        &analysis.density,
    ];
    if let Some(band) = &analysis.band {
        curves.extend([band.low.as_slice(), band.high.as_slice()]);
    }
    let bytes = payload::encode_message(&view, &curves).map_err(|e| invalid(e.to_string()))?;
    // What the screen shows is what a review of this strategy records.
    shell.trading().record_shown(request, &bytes);
    Ok(bytes)
}

/// The path statistics of the request's strategy: the same strategy, chain
/// and model `analyze` resolves it to, simulated (M10-01). Asked for apart
/// from the analysis, so the curves never wait on the paths.
pub fn statistics<K: Clock, A>(
    shell: &Shell<K, A>,
    request: &StatisticsRequest,
) -> Result<StatisticsView, IpcError> {
    let resolved = resolve(shell, &request.analysis)?;
    let asked = vega_app::statistics::StatisticsRequest::standard(resolved.request, request.target)
        .with_limit(request.limit);
    let statistics = match (&resolved.live_chain, &request.analysis.source) {
        (Some(chain), _) => vega_app::statistics::path_statistics(&asked, chain),
        (None, AnalysisSource::Fixture { fixture, .. }) => {
            let fixture = shell
                .fixtures
                .get(fixture)
                .ok_or_else(|| not_found(fixture))?;
            vega_app::statistics::path_statistics(&asked, &fixture.chain)
        }
        (None, AnalysisSource::Live { underlying, .. }) => {
            return Err(IpcError::Data {
                message: format!("no live chain is loaded for {underlying}; open the chain first"),
            });
        }
    }?;
    Ok(StatisticsView::of(&statistics))
}
