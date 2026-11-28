//! The desktop shell: composition root and typed IPC.
//!
//! Wires the fixture chain source, the brokerage account, the wall clock and
//! the use cases together, and exposes four commands to the UI. Command
//! logic lives in [`commands`] as plain functions; the Tauri wrappers here
//! only adapt types.

pub mod bindings;
pub mod codegen;
pub mod commands;
pub mod dto;
pub mod fixtures;
pub mod payload;
pub mod secrets;

use std::time::Duration;

use commands::{Shell, SystemClock};
use dto::{AccountView, AnalyzeRequest, ChainRequest, ChainView, FixtureView, IpcError};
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

/// Starts the app, on paper.
pub fn run() {
    let environment = Environment::default();
    let shell = Shell::with_account(SystemClock, environment, connect_account(environment));
    tauri::Builder::default()
        .manage(shell)
        .invoke_handler(tauri::generate_handler![
            load_fixture,
            analyze,
            load_account,
            load_chain
        ])
        .run(tauri::generate_context!())
        .expect("the Tauri app failed to start");
}
