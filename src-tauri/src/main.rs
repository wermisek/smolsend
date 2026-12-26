// No extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod shrink;

use std::path::PathBuf;

use shrink::{Shrunk, Video};
use tauri::ipc::Channel;

#[tauri::command(async)]
fn probe(path: PathBuf) -> Result<Video, String> {
    shrink::probe(&path)
}

#[tauri::command(async)]
fn shrink(path: PathBuf, limit: u64, progress: Channel<f64>) -> Result<Shrunk, String> {
    shrink::shrink(&path, limit, |done| {
        let _ = progress.send(done);
    })
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![probe, shrink])
        .run(tauri::generate_context!())
        .expect("could not start smolsend");
}
