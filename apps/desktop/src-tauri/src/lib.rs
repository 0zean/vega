//! The desktop shell: composition root and typed IPC.
//!
//! Wires the fixture chain source, the brokerage account, the wall clock and
//! the use cases together, and exposes four commands to the UI. Command
//! logic lives in [`commands`] as plain functions; the Tauri wrappers here
//! only adapt types.

pub mod activities;
pub mod archive;
pub mod backtests;
pub mod bars;
pub mod bindings;
pub mod codegen;
pub mod commands;
pub mod dto;
pub mod fixtures;
pub mod hedging;
pub mod history;
pub mod journal;
pub mod payload;
pub mod positions;
pub mod quotes;
pub mod rates;
pub mod secrets;
pub mod settings;
pub mod store;
pub mod templates;
pub mod trading;

use std::time::Duration;

use commands::{Shell, SystemClock};
use dto::{
    AccountView, AnalyzeRequest, ChainRequest, ChainView, FixtureView, HedgeRequest, HedgeView,
    IpcError, OpenOrdersView, OrderStatusView, ReviewedView, StatisticsRequest, StatisticsView,
    SubmittedView, TicketRequest, TicketView,
};
use tauri::Manager;
use tauri::ipc::Response;
use vega_alpaca::http::ReqwestTransport;
use vega_alpaca::stream::{QuoteStream, StreamConfig, WebSocketConnector, option_stream_url};
use vega_alpaca::trade_stream::{TradeStream, trade_stream_url};
use vega_alpaca::{Credentials, RestClient, RestConfig};
use vega_domain::Environment;

type Account = RestClient<ReqwestTransport>;
type AppShell = Shell<SystemClock, Account>;

/// How long one REST call may take, connecting included.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[tauri::command]
fn load_fixture(shell: tauri::State<'_, AppShell>, name: String) -> Result<FixtureView, IpcError> {
    commands::load_fixture(&shell, &name)
}

/// Replies with an analysis message: bytes, which the UI receives as an
/// `ArrayBuffer`.
#[tauri::command]
async fn analyze(
    shell: tauri::State<'_, AppShell>,
    request: AnalyzeRequest,
) -> Result<Response, IpcError> {
    commands::analyze(&shell, &request).await.map(Response::new)
}

#[tauri::command]
async fn load_account(shell: tauri::State<'_, AppShell>) -> Result<AccountView, IpcError> {
    commands::load_account(&shell).await
}

#[tauri::command]
async fn load_chain(
    shell: tauri::State<'_, AppShell>,
    request: ChainRequest,
) -> Result<ChainView, IpcError> {
    commands::load_chain(&shell, &request).await
}

/// Where quote events go: the channel the screen last handed over.
#[derive(Default)]
struct QuoteSink(std::sync::Mutex<Option<tauri::ipc::Channel<dto::QuoteEvent>>>);

/// The screen shows a live underlying: its quotes are streamed to
/// `on_event` from now on, in place of whatever was streamed before.
/// Without API keys there is no stream, and nothing is sent.
#[tauri::command]
fn watch_quotes(
    shell: tauri::State<'_, AppShell>,
    sink: tauri::State<'_, QuoteSink>,
    request: dto::QuoteWatchRequest,
    on_event: tauri::ipc::Channel<dto::QuoteEvent>,
) -> Result<(), IpcError> {
    *sink.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(on_event);
    quotes::watch(&shell, &request)
}

/// The screen shows nothing live any more: the quote stream is closed.
#[tauri::command]
fn unwatch_quotes(shell: tauri::State<'_, AppShell>, sink: tauri::State<'_, QuoteSink>) {
    quotes::unwatch(&shell);
    *sink.0.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// The API keys for `environment`, if saved (or, in a debug build, found
/// in `.env`). A failure to read the keychain is reported once and treated
/// as no keys; it never stops the app.
fn saved_keys(environment: Environment) -> Option<Credentials> {
    let store = keychain();
    match secrets::startup_credentials(&store, environment, &secrets::dotenv_dir()) {
        Ok(found) => found,
        Err(e) => {
            eprintln!("vega: API keys could not be read: {e}");
            None
        }
    }
}

// The hedge strip and tickets read the account's holdings first: the
// explorer and adjustments act only on what it holds (M7-01).

#[tauri::command]
async fn hedge(
    shell: tauri::State<'_, AppShell>,
    request: HedgeRequest,
) -> Result<HedgeView, IpcError> {
    trading::refresh_holdings(&shell, trading::HOLDINGS_MAX_AGE).await;
    // Whether the stock can be borrowed decides whether short shares are
    // offered as a hedge.
    if let dto::AnalysisSource::Live { underlying, .. } = &request.source
        && let Ok(underlying) = vega_domain::Symbol::parse(underlying.trim())
    {
        trading::refresh_asset(&shell, &underlying).await;
        // The IV response is fitted on the underlying's history: have it
        // loaded, as the analysis does.
        if let Some(chain) = shell.live().latest(&underlying) {
            shell
                .load_history(&underlying, vega_domain::market_date(chain.as_of()))
                .await;
        }
    }
    hedging::hedge(&shell, &request)
}

/// The policy simulation prices the position on a grid at every step, on
/// trees for a live chain: seconds, not milliseconds. An async command, so
/// it runs on the runtime's threads and not the window's; and one asked
/// for later stops it (`IpcError::Superseded`).
#[tauri::command]
async fn policy(
    shell: tauri::State<'_, AppShell>,
    request: HedgeRequest,
) -> Result<dto::PolicyView, IpcError> {
    hedging::policy(&shell, &request)
}

/// The hedge plan searches for up to six prices and, where shares cannot
/// be sold short, ranks option candidates at each: on a live chain every
/// one of those is priced on trees. An async command, so it runs on the
/// runtime's threads and not the window's; and one asked for later stops
/// it (`IpcError::Superseded`).
#[tauri::command]
async fn hedge_plan(
    shell: tauri::State<'_, AppShell>,
    request: dto::HedgePlanRequest,
) -> Result<dto::HedgePlanView, IpcError> {
    // Taken before anything is awaited: a plan asked for after this one
    // supersedes it however long the reads below take.
    let ticket = shell.begin_plan();
    trading::refresh_holdings(&shell, trading::HOLDINGS_MAX_AGE).await;
    if let dto::AnalysisSource::Live { underlying, .. } = &request.analysis.source
        && let Ok(underlying) = vega_domain::Symbol::parse(underlying.trim())
    {
        trading::refresh_asset(&shell, &underlying).await;
        if let Some(chain) = shell.live().latest(&underlying) {
            shell
                .load_history(&underlying, vega_domain::market_date(chain.as_of()))
                .await;
        }
    }
    hedging::plan_as(&shell, &request, ticket, &|_| {})
}

/// Path statistics take tens of milliseconds offline and longer on a live
/// chain, whose legs are priced on a tree: an async command, so they run
/// on the runtime's threads and the window stays responsive.
#[tauri::command]
async fn statistics(
    shell: tauri::State<'_, AppShell>,
    request: StatisticsRequest,
) -> Result<StatisticsView, IpcError> {
    commands::statistics(&shell, &request)
}

#[tauri::command]
async fn ticket(
    shell: tauri::State<'_, AppShell>,
    request: TicketRequest,
) -> Result<TicketView, IpcError> {
    trading::refresh_holdings(&shell, trading::HOLDINGS_MAX_AGE).await;
    trading::ticket(&shell, &request)
}

/// A review always reads the holdings again, whatever their age.
#[tauri::command]
async fn review_order(
    shell: tauri::State<'_, AppShell>,
    request: TicketRequest,
) -> Result<ReviewedView, IpcError> {
    trading::refresh_holdings(&shell, vega_domain::TimeDelta::zero()).await;
    trading::review_order(&shell, &request)
}

#[tauri::command]
async fn submit_order(
    shell: tauri::State<'_, AppShell>,
    review_id: String,
) -> Result<SubmittedView, IpcError> {
    trading::submit_order(&shell, &review_id).await
}

#[tauri::command]
async fn cancel_order(
    shell: tauri::State<'_, AppShell>,
    broker_id: String,
) -> Result<(), IpcError> {
    trading::cancel_order(&shell, &broker_id).await
}

#[tauri::command]
fn order_status(
    shell: tauri::State<'_, AppShell>,
    broker_id: String,
) -> Result<OrderStatusView, IpcError> {
    trading::order_status(&shell, &broker_id)
}

#[tauri::command]
async fn resolve_order(
    shell: tauri::State<'_, AppShell>,
    review_id: String,
) -> Result<dto::ResolvedView, IpcError> {
    trading::resolve_order(&shell, &review_id).await
}

#[tauri::command]
fn open_orders(shell: tauri::State<'_, AppShell>) -> Result<OpenOrdersView, IpcError> {
    trading::open_orders(&shell)
}

/// A backtest prices a chain at every close of the history: seconds. An
/// async command, so it runs on the runtime's threads and the window stays
/// responsive; it reports how far it is on `on_progress`, and
/// `cancel_backtest` or a later run stops it (`IpcError::Superseded`).
#[tauri::command]
async fn backtest(
    shell: tauri::State<'_, AppShell>,
    request: dto::BacktestRequest,
    on_progress: tauri::ipc::Channel<dto::BacktestProgress>,
) -> Result<dto::BacktestView, IpcError> {
    if let dto::AnalysisSource::Live { underlying, .. } = &request.source
        && let Ok(underlying) = vega_domain::Symbol::parse(underlying.trim())
        && let Some(chain) = shell.live().latest(&underlying)
    {
        shell
            .load_history(&underlying, vega_domain::market_date(chain.as_of()))
            .await;
    }
    backtests::backtest_watched(&shell, &request, &|progress| {
        // A window that has gone away is no reason to stop.
        let _ = on_progress.send(progress);
    })
}

#[tauri::command]
fn cancel_backtest(shell: tauri::State<'_, AppShell>) {
    backtests::cancel(&shell);
}

#[tauri::command]
fn journal_report(shell: tauri::State<'_, AppShell>) -> Result<dto::JournalReportView, IpcError> {
    backtests::journal_report(&shell)
}

#[tauri::command]
fn positions(shell: tauri::State<'_, AppShell>) -> Result<dto::PositionsView, IpcError> {
    positions::positions(&shell)
}

#[tauri::command]
fn group_lots(
    shell: tauri::State<'_, AppShell>,
    lots: Vec<u32>,
) -> Result<dto::PositionsView, IpcError> {
    positions::group_lots(&shell, &lots)
}

/// Keeps a profit target and a loss limit with a journal position.
#[tauri::command]
fn set_position_exits(
    shell: tauri::State<'_, AppShell>,
    id: u32,
    target: Option<f64>,
    limit: Option<f64>,
) -> Result<dto::PositionsView, IpcError> {
    positions::set_exits(&shell, id, target, limit)
}

#[tauri::command]
fn enable_live_trading(
    shell: tauri::State<'_, AppShell>,
    confirmation: String,
) -> Result<(), IpcError> {
    trading::enable_live_trading(&shell, &confirmation)
}

fn keychain() -> secrets::KeyringStore {
    secrets::KeyringStore::new(secrets::KeyringStore::SERVICE)
}

#[tauri::command]
fn settings(shell: tauri::State<'_, AppShell>) -> Result<dto::SettingsView, IpcError> {
    settings::settings(&shell, &keychain())
}

/// Saves a pair of keys and, when they are for this session's
/// environment, connects the account and starts the trade stream on them.
#[tauri::command]
fn save_keys(
    app: tauri::AppHandle,
    shell: tauri::State<'_, AppShell>,
    request: dto::SaveKeysRequest,
) -> Result<dto::SettingsView, IpcError> {
    settings::save_keys(&shell, &keychain(), &AppConnector(app), &request)
}

#[tauri::command]
fn choose_environment(
    shell: tauri::State<'_, AppShell>,
    environment: dto::EnvironmentView,
) -> Result<dto::SettingsView, IpcError> {
    settings::choose_environment(&shell, &keychain(), environment)
}

/// FRED, asked with `key`.
fn fred(
    key: &vega_app::rates::FredKey,
) -> Result<vega_fred::Fred<vega_fred::ReqwestFetch>, String> {
    vega_fred::ReqwestFetch::new(REQUEST_TIMEOUT)
        .map(|fetch| vega_fred::Fred::new(fetch, key.clone()))
        .map_err(|e| format!("the HTTP client could not start: {e}"))
}

/// Where `rates.json` and the table from FRED are kept.
fn rates_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, IpcError> {
    app.path().app_config_dir().map_err(|e| IpcError::Data {
        message: format!("The config folder is unknown: {e}"),
    })
}

/// Saves a FRED key and fetches the rates with it at once.
#[tauri::command]
async fn save_fred_key(
    app: tauri::AppHandle,
    shell: tauri::State<'_, AppShell>,
    request: dto::SaveFredKeyRequest,
) -> Result<dto::SettingsView, IpcError> {
    let dir = rates_dir(&app)?;
    settings::save_fred_key(&shell, &keychain(), &dir, fred, &request).await
}

/// Fetches the rates from FRED now.
#[tauri::command]
async fn update_rates(
    app: tauri::AppHandle,
    shell: tauri::State<'_, AppShell>,
) -> Result<dto::SettingsView, IpcError> {
    let dir = rates_dir(&app)?;
    settings::update_rates(&shell, &keychain(), &dir, fred).await
}

/// The account for `environment` on `keys`.
fn connect(environment: Environment, keys: Credentials) -> Result<Account, String> {
    ReqwestTransport::new(REQUEST_TIMEOUT)
        .map(|transport| RestClient::new(transport, keys, RestConfig::alpaca(environment)))
        .map_err(|e| format!("the HTTP client could not start: {e}"))
}

/// [`connect`], with a failure reported and passed over.
fn connect_account(environment: Environment, keys: Credentials) -> Option<Account> {
    connect(environment, keys)
        .map_err(|e| eprintln!("vega: {e}"))
        .ok()
}

/// The tasks following the trade stream and the quote stream, so that new
/// keys can stop the ones running on the old.
#[derive(Default)]
struct Streams(std::sync::Mutex<Vec<tauri::async_runtime::JoinHandle<()>>>);

/// What keys saved in Settings are turned into, in the running app.
struct AppConnector(tauri::AppHandle);

impl settings::Connector<Account> for AppConnector {
    fn account(&self, environment: Environment, keys: &Credentials) -> Result<Account, String> {
        connect(environment, keys.clone())
    }

    fn start_stream(&self, environment: Environment, keys: Credentials) {
        // Daily bars come over a connection of their own, on the same keys.
        if let Some(history) = connect_account(environment, keys.clone()) {
            self.0.state::<AppShell>().replace_history(history);
        }
        start_trade_stream(self.0.clone(), environment, keys);
    }
}

/// How often the trade stream is asked whether it has started listening
/// again.
const LISTEN_CHECK: Duration = Duration::from_secs(2);

/// Asks the broker about every order that could have changed unseen. What
/// goes wrong is kept by the shell for the order views to show, so the
/// result needs no reporting here.
async fn reread(app: &tauri::AppHandle) {
    let _ = trading::reread_orders(&app.state::<AppShell>()).await;
}

/// Follows the trading stream for as long as the app is open, feeding the
/// order tracker and the journal. Alpaca does not replay what the stream
/// missed, so each time it starts listening, the first time included, the
/// open orders are read again.
fn start_trade_stream(app: tauri::AppHandle, environment: Environment, keys: Credentials) {
    let streams = app.state::<Streams>();
    let mut running = streams.0.lock().unwrap_or_else(|p| p.into_inner());
    // A stream on keys since replaced is stopped first.
    for task in running.drain(..) {
        task.abort();
    }
    let (updates, mut received) = tokio::sync::mpsc::channel(64);
    let stream = TradeStream::new(
        WebSocketConnector::json(trade_stream_url(environment)),
        keys.clone(),
        StreamConfig::default(),
    );
    // Option quotes, on the same keys: connected only while a live
    // strategy is on screen (M8-06).
    let quotes = QuoteStream::new(
        WebSocketConnector::new(option_stream_url(RestConfig::alpaca(environment).feed)),
        keys,
        StreamConfig::default(),
    );
    let watching = app.clone();
    running.push(tauri::async_runtime::spawn(async move {
        let sink = watching.clone();
        let emit = move |event: dto::QuoteEvent| {
            let sink = sink.state::<QuoteSink>();
            let channel = sink.0.lock().unwrap_or_else(|p| p.into_inner());
            // A window that has gone away is no reason to stop.
            if let Some(channel) = channel.as_ref() {
                let _ = channel.send(event);
            }
        };
        quotes::follow(&watching.state::<AppShell>(), &quotes, &emit).await;
    }));
    let stats = stream.stats();
    running.push(tauri::async_runtime::spawn(async move {
        if let Err(e) = stream.run(updates).await {
            eprintln!("vega: the trade stream stopped: {e}");
        }
    }));
    let app = app.clone();
    running.push(tauri::async_runtime::spawn(async move {
        let mut watch = trading::ListenWatch::default();
        let mut check = tokio::time::interval(LISTEN_CHECK);
        loop {
            let again = tokio::select! {
                update = received.recv() => match update {
                    Some(update) => trading::apply_update(&app.state::<AppShell>(), &update),
                    None => break,
                },
                _ = check.tick() => watch.moved(stats.listens()),
            };
            if again {
                reread(&app).await;
            }
        }
    }));
}

/// The file the archive, the bar cache and the journal share, in the app's
/// data folder. Paper and live each have their own, so the journal of one
/// never shows, or is traded against, in the other.
fn archive_file(environment: Environment) -> &'static str {
    match environment {
        Environment::Paper => "vega.sqlite",
        Environment::Live => "vega-live.sqlite",
    }
}

/// Opens the archive and runs its job for as long as the app is open. A
/// failure to open it is reported once and the app carries on without one.
fn start_archive(app: tauri::AppHandle) {
    let file = archive_file(app.state::<AppShell>().environment());
    let opened = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            store::Archive::open(&dir.join(file)).map_err(|e| e.to_string())
        });
    let archive = match opened {
        Ok(archive) => archive,
        Err(e) => {
            eprintln!("vega: the snapshot archive could not be opened: {e}");
            return;
        }
    };
    if app.state::<AppShell>().attach_archive(archive).is_err() {
        eprintln!("vega: the snapshot archive was already open");
        return;
    }
    // The bar cache shares the archive's file too. Without it every
    // underlying's bars are fetched again each day.
    let cache = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| bars::BarCache::open(&dir.join(file)).map_err(|e| e.to_string()));
    match cache {
        Ok(cache) => {
            if app.state::<AppShell>().attach_bar_cache(cache).is_err() {
                eprintln!("vega: the bar cache was already open");
            }
        }
        Err(e) => eprintln!("vega: the bar cache could not be opened: {e}"),
    }
    // The journal shares the archive's file.
    let journal = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| journal::Journal::open(&dir.join(file)).map_err(|e| e.to_string()));
    match journal {
        Ok(journal) => {
            if app.state::<AppShell>().attach_journal(journal).is_err() {
                eprintln!("vega: the journal was already open");
            }
            // Orders from earlier sessions: the journal's view at once,
            // then the broker's.
            let rereading = app.clone();
            tauri::async_runtime::spawn(async move { reread(&rereading).await });
            // Assignments, exercises and expiries, at the times they are
            // read at.
            let polling = app.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match activities::poll_if_due(&polling.state::<AppShell>()).await {
                        Ok(activities::Poll::Read(read)) => eprintln!(
                            "vega: account activities read: {} applied, {} matched nothing held",
                            read.applied.len(),
                            read.unmatched.len()
                        ),
                        Ok(_) => {}
                        Err(e) => eprintln!("vega: account activities could not be read: {e}"),
                    }
                    tokio::time::sleep(activities::TICK).await;
                }
            });
        }
        Err(e) => {
            app.state::<AppShell>()
                .trading()
                .note_journal_problem(format!("The journal could not be opened: {e}"));
        }
    }
    tauri::async_runtime::spawn(async move {
        loop {
            let shell = app.state::<AppShell>();
            let archive = shell.archive().expect("the archive was attached above");
            for outcome in archive::run_due(&shell, archive).await {
                match outcome {
                    archive::JobOutcome::Archived {
                        underlying,
                        day,
                        archived,
                    } => eprintln!("vega: archived {underlying} for {day}: {archived:?}"),
                    archive::JobOutcome::Failed {
                        underlying,
                        day,
                        message,
                    } => eprintln!("vega: archiving {underlying} for {day} failed: {message}"),
                }
            }
            tokio::time::sleep(archive::TICK).await;
        }
    });
}

/// Reads the rate table from the app's config folder. Without one the
/// built-in table stands, and the analyses say the rate is assumed.
fn load_rates(app: &tauri::AppHandle) {
    let table = match app.path().app_config_dir() {
        Ok(dir) => rates::RateTable::load(&dir),
        Err(e) => rates::RateTable::built_in(format!("the config folder is unknown: {e}")),
    };
    // Only the first table is kept, and this is the first.
    let _ = app.state::<AppShell>().attach_rates(table);
    // With a FRED key saved, a table from FRED more than a day old is
    // fetched again: once, now, and otherwise only when Settings asks.
    let Ok(dir) = app.path().app_config_dir() else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let shell = app.state::<AppShell>();
        match rates::startup(&shell, &keychain(), &dir, fred).await {
            rates::Startup::Updated => {
                eprintln!(
                    "vega: rates updated from FRED, as of {}",
                    shell.rates().as_of
                );
            }
            rates::Startup::Failed(why) => eprintln!("vega: the rates were not updated: {why}"),
            rates::Startup::NoKey | rates::Startup::Fresh => {}
        }
    });
}

/// Starts the app on the environment chosen in Settings: paper, unless
/// live was chosen and live keys are saved.
pub fn run() {
    let environment = settings::startup_environment(&keychain());
    let keys = saved_keys(environment);
    let account = keys
        .clone()
        .and_then(|keys| connect_account(environment, keys));
    let shell = Shell::with_account(SystemClock, environment, account);
    // Daily bars and splits come over a connection of their own: a few
    // requests per underlying per day, beside the account's.
    if let Some(history) = keys
        .clone()
        .and_then(|keys| connect_account(environment, keys))
    {
        shell.attach_history(history);
    }
    tauri::Builder::default()
        .manage(shell)
        .manage(Streams::default())
        .manage(QuoteSink::default())
        .setup(move |app| {
            load_rates(app.handle());
            start_archive(app.handle().clone());
            if let Some(keys) = keys {
                start_trade_stream(app.handle().clone(), environment, keys);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_fixture,
            analyze,
            load_account,
            load_chain,
            ticket,
            review_order,
            submit_order,
            cancel_order,
            order_status,
            open_orders,
            resolve_order,
            enable_live_trading,
            hedge,
            policy,
            hedge_plan,
            backtest,
            cancel_backtest,
            journal_report,
            statistics,
            positions,
            group_lots,
            set_position_exits,
            settings,
            save_keys,
            choose_environment,
            save_fred_key,
            update_rates,
            watch_quotes,
            unwatch_quotes
        ])
        .run(tauri::generate_context!())
        .expect("the Tauri app failed to start");
}
