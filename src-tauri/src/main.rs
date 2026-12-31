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

/// Copies the file itself, so it can be pasted straight into a chat.
#[cfg(not(target_os = "linux"))]
#[tauri::command]
fn copy(path: PathBuf) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.set().file_list(&[path]))
        .map_err(|_| "Could not copy the file. Is it still there?".into())
}

/// On Wayland only the window you clicked in may copy, so here it has to go through GTK.
#[cfg(target_os = "linux")]
#[tauri::command]
fn copy(path: PathBuf) -> Result<(), String> {
    let uri = gtk::glib::filename_to_uri(path, None)
        .map_err(|e| format!("Could not copy the file: {e}"))?;
    let files = gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::empty(), 0);
    let copied = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_with_data(
        &[files],
        move |_, selection, _| {
            selection.set_uris(&[uri.as_str()]);
        },
    );
    copied
        .then_some(())
        .ok_or("Could not copy the file.".into())
}

fn main() {
    tauri::Builder::default()
        .manage(Job::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![probe, shrink, cancel, copy])
        .build(tauri::generate_context!())
        .expect("could not start smolsend")
        .run(|app, event| {
            // Closing the window mid-way should not leave ffmpeg running.
            if let RunEvent::Exit = event {
                app.state::<Job>().cancel();
            }
        });
}
