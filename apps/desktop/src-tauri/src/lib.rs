//! The desktop shell: composition root and typed IPC.
//!
//! Wires the fixture chain source, the brokerage account, the wall clock and
//! the use cases together, and exposes four commands to the UI. Command
//! logic lives in [`commands`] as plain functions; the Tauri wrappers here
//! only adapt types.

pub mod archive;
pub mod bindings;
pub mod codegen;
pub mod commands;
pub mod dto;
pub mod fixtures;
pub mod hedging;
pub mod history;
pub mod journal;
pub mod payload;
pub mod secrets;
pub mod store;
pub mod trading;

use std::time::Duration;

use commands::{Shell, SystemClock};
use dto::{
    AccountView, AnalyzeRequest, ChainRequest, ChainView, FixtureView, HedgeRequest, HedgeView,
    IpcError, OrderStatusView, ReviewedView, SubmittedView, TicketRequest, TicketView,
};
use tauri::Manager;
use tauri::ipc::Response;
use vega_alpaca::http::ReqwestTransport;
use vega_alpaca::stream::{StreamConfig, WebSocketConnector};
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

/// The API keys for `environment`, if saved (or, in a debug build, found
/// in `.env`). A failure to read the keychain is reported once and treated
/// as no keys; it never stops the app.
fn saved_keys(environment: Environment) -> Option<Credentials> {
    let store = secrets::KeyringStore::new(secrets::KeyringStore::SERVICE);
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
    hedging::hedge(&shell, &request)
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
fn enable_live_trading(
    shell: tauri::State<'_, AppShell>,
    confirmation: String,
) -> Result<(), IpcError> {
    trading::enable_live_trading(&shell, &confirmation)
}

/// The account for `environment` on `keys`.
fn connect_account(environment: Environment, keys: Credentials) -> Option<Account> {
    match ReqwestTransport::new(REQUEST_TIMEOUT) {
        Ok(transport) => Some(RestClient::new(
            transport,
            keys,
            RestConfig::alpaca(environment),
        )),
        Err(e) => {
            eprintln!("vega: the HTTP client could not start: {e}");
            None
        }
    }
}

/// Follows the trading stream for as long as the app is open, feeding the
/// order tracker and the journal.
fn start_trade_stream(app: tauri::AppHandle, environment: Environment, keys: Credentials) {
    let (updates, mut received) = tokio::sync::mpsc::channel(64);
    let stream = TradeStream::new(
        WebSocketConnector::json(trade_stream_url(environment)),
        keys,
        StreamConfig::default(),
    );
    tauri::async_runtime::spawn(async move {
        if let Err(e) = stream.run(updates).await {
            eprintln!("vega: the trade stream stopped: {e}");
        }
    });
    tauri::async_runtime::spawn(async move {
        while let Some(update) = received.recv().await {
            trading::apply_update(&app.state::<AppShell>(), &update);
        }
    });
}

/// The archive's file, in the app's data folder.
const ARCHIVE_FILE: &str = "vega.sqlite";

/// Opens the archive and runs its job for as long as the app is open. A
/// failure to open it is reported once and the app carries on without one.
fn start_archive(app: tauri::AppHandle) {
    let opened = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            store::Archive::open(&dir.join(ARCHIVE_FILE)).map_err(|e| e.to_string())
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
    // The journal shares the archive's file.
    let journal = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| journal::Journal::open(&dir.join(ARCHIVE_FILE)).map_err(|e| e.to_string()));
    match journal {
        Ok(journal) => {
            if app.state::<AppShell>().attach_journal(journal).is_err() {
                eprintln!("vega: the journal was already open");
            }
        }
        Err(e) => eprintln!("vega: the journal could not be opened: {e}"),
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

/// Starts the app, on paper.
pub fn run() {
    let environment = Environment::default();
    let keys = saved_keys(environment);
    let account = keys
        .clone()
        .and_then(|keys| connect_account(environment, keys));
    let shell = Shell::with_account(SystemClock, environment, account);
    tauri::Builder::default()
        .manage(shell)
        .setup(move |app| {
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
            enable_live_trading,
            hedge
        ])
        .run(tauri::generate_context!())
        .expect("the Tauri app failed to start");
}
