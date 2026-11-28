//! The desktop shell: composition root and typed IPC.
//!
//! Wires the fixture chain source, the wall clock and the use cases together,
//! and exposes two commands to the UI. Command logic lives in [`commands`] as
//! plain functions; the Tauri wrappers here only adapt types.

pub mod bindings;
pub mod codegen;
pub mod commands;
pub mod dto;
pub mod fixtures;
pub mod payload;
pub mod secrets;

use commands::{Shell, SystemClock};
use dto::{AnalyzeRequest, FixtureView, IpcError};
use tauri::ipc::Response;

type AppShell = Shell<SystemClock>;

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

/// Starts the app.
pub fn run() {
    tauri::Builder::default()
        .manage(Shell::new(SystemClock))
        .invoke_handler(tauri::generate_handler![load_fixture, analyze])
        .run(tauri::generate_context!())
        .expect("the Tauri app failed to start");
}
