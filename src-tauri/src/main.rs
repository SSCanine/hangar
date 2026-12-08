// Prevents an extra console window on Windows in release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `hangar task ...` runs and exits here, before Tauri (and its single-instance check) starts.
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = hangar_lib::cli(&args) {
        std::process::exit(code);
    }
    hangar_lib::run()
}
