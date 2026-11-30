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
pub mod history;
pub mod journal;
pub mod payload;
pub mod secrets;
pub mod store;

use std::time::Duration;

use commands::{Shell, SystemClock};
use dto::{AccountView, AnalyzeRequest, ChainRequest, ChainView, FixtureView, IpcError};
use tauri::Manager;
use tauri::ipc::Response;
use vega_alpaca::http::ReqwestTransport;
use vega_alpaca::{RestClient, RestConfig};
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

/// The account for `environment`, if API keys are saved for it (or, in a
/// debug build, found in `.env`). A failure to read the keychain is
/// reported once and treated as no keys; it never stops the app.
fn connect_account(environment: Environment) -> Option<Account> {
    let store = secrets::KeyringStore::new(secrets::KeyringStore::SERVICE);
    let credentials =
        match secrets::startup_credentials(&store, environment, &secrets::dotenv_dir()) {
            Ok(found) => found?,
            Err(e) => {
                eprintln!("vega: API keys could not be read: {e}");
                return None;
            }
        };
    match ReqwestTransport::new(REQUEST_TIMEOUT) {
        Ok(transport) => Some(RestClient::new(
            transport,
            credentials,
            RestConfig::alpaca(environment),
        )),
        Err(e) => {
            eprintln!("vega: the HTTP client could not start: {e}");
            None
        }
    }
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
    let shell = Shell::with_account(SystemClock, environment, connect_account(environment));
    tauri::Builder::default()
        .manage(shell)
        .setup(|app| {
            start_archive(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_fixture,
            analyze,
            load_account,
            load_chain
        ])
        .run(tauri::generate_context!())
        .expect("the Tauri app failed to start");
}
