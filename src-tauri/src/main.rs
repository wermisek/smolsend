// No extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod shrink;

use std::path::PathBuf;

use shrink::{Job, Media, Shrunk};
use tauri::ipc::Channel;
use tauri::{Manager, RunEvent, State};

#[tauri::command(async)]
fn probe(path: PathBuf) -> Result<Media, String> {
    shrink::probe(&path)
}

#[tauri::command(async)]
fn shrink(
    job: State<Job>,
    path: PathBuf,
    limit: u64,
    progress: Channel<f64>,
) -> Result<Shrunk, String> {
    shrink::shrink(&job, &path, limit, |done| {
        let _ = progress.send(done);
    })
}

#[tauri::command]
fn cancel(job: State<Job>) {
    job.cancel();
}

fn main() {
    tauri::Builder::default()
        .manage(Job::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![probe, shrink, cancel])
        .build(tauri::generate_context!())
        .expect("could not start smolsend")
        .run(|app, event| {
            // Closing the window mid-way should not leave ffmpeg running.
            if let RunEvent::Exit = event {
                app.state::<Job>().cancel();
            }
        });
}
