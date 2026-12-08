// A release build on Windows is a windowed program: without this, Windows
// opens a console window beside the app. Debug builds keep the console, so
// `tauri dev` still shows what the shell prints.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    vega_desktop::run();
}
