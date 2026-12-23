// SPDX-License-Identifier: AGPL-3.0-or-later
//! The CNDT desktop app: a Tauri window around the CNDT API.
//!
//! The frontend (in `ui/`) reaches the core through exactly five commands,
//! and nothing else (architecture rules 5 and 12):
//!
//! - `api`: one JSON request in, one JSON response out, exactly as
//!   `cndt_api::Api::handle_json` and `cndt api` on the command line.
//! - `step_preview`: a STEP file's display mesh as raw bytes, in the layout
//!   documented on `cndt_api::Api::step_preview`.
//! - `body_mesh`: the rebuilt part's display mesh, in the same layout.
//! - `body_edges`: the rebuilt part's edges as polylines, in the layout
//!   documented on `cndt_api::EDGES_MAGIC`.
//! - `toolpath_preview`: a setup's toolpath for the 3D view, in the layout
//!   documented on `cndt_api::Api::toolpath_preview`.
//! - `simulation_mesh`: a setup's simulated stock, as
//!   `cndt_api::Api::simulation_mesh` describes.
//! - `reference_mesh`: a reference mesh's triangles (decision 0018).
//! - `backplot_toolpath`: the drawing of the last `backplot` request, in the
//!   `toolpath_preview` layout.
//! - `posted_preview`: a setup's posted G-code read back and drawn, in the
//!   `toolpath_preview` layout.
//!
//! - `job_cancel` and `job_progress`: stop the running simulation or
//!   verification and read how far it is, without waiting for the document
//!   lock the running request holds (decision 0035).
//!
//! Both run off the main thread, so a slow import never freezes the window.

// No console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cndt_api::Api;
use tauri::State;
use tauri::ipc::Response;
#[cfg(target_os = "macos")]
use tauri::{Emitter, Manager};

/// The one open document. The API is not thread-safe, so every command
/// takes the lock.
struct AppState {
    api: Mutex<Api>,
    /// A project the system asked the app to open, until the UI takes it.
    opened: Mutex<Option<String>>,
    /// Cancel and progress of the running simulation or verification, kept
    /// outside the lock the running request holds (decision 0035).
    jobs: cndt_api::JobControl,
}

impl AppState {
    fn api(&self) -> MutexGuard<'_, Api> {
        // A poisoned lock means a command panicked mid-request. The document
        // itself is only changed through commands that either finish or
        // change nothing, so it is still consistent.
        self.api.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[tauri::command(async)]
fn api(request: String, state: State<'_, AppState>) -> String {
    let response = state.api().handle_json(&request);
    // Debug builds trace the API traffic, to check the frontend end to end.
    if cfg!(debug_assertions) {
        eprintln!("api> {request}");
        eprintln!("api< {}", response.chars().take(200).collect::<String>());
    }
    response
}

/// Asks the running simulation or verification to stop. It does not wait for
/// the document lock, which that request holds.
#[tauri::command]
fn job_cancel(state: State<'_, AppState>) {
    state.jobs.cancel();
}

/// How far the running simulation has got: steps done and steps in all.
#[tauri::command]
fn job_progress(state: State<'_, AppState>) -> (usize, usize) {
    state.jobs.progress()
}

#[tauri::command(async)]
fn step_preview(path: String, state: State<'_, AppState>) -> Result<Response, String> {
    state
        .api()
        .step_preview(Path::new(&path))
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn body_mesh(state: State<'_, AppState>) -> Result<Response, String> {
    state
        .api()
        .body_mesh()
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn assembly_mesh(state: State<'_, AppState>) -> Result<Response, String> {
    state
        .api()
        .assembly_mesh()
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn other_body_mesh(state: State<'_, AppState>, feature: u32) -> Result<Response, String> {
    state
        .api()
        .other_body_mesh(feature)
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn body_edges(state: State<'_, AppState>) -> Result<Response, String> {
    state
        .api()
        .body_edges()
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn toolpath_preview(setup: Option<u32>, state: State<'_, AppState>) -> Result<Response, String> {
    state
        .api()
        .toolpath_preview(setup)
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn simulation_mesh(setup: Option<u32>, state: State<'_, AppState>) -> Result<Response, String> {
    state
        .api()
        .simulation_mesh(setup)
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn posted_preview(
    setup: Option<u32>,
    post: String,
    definition: Option<String>,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    state
        .api()
        .posted_preview(setup, &post, definition)
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn backplot_toolpath(state: State<'_, AppState>) -> Result<Response, String> {
    state
        .api()
        .backplot_toolpath()
        .map(Response::new)
        .map_err(|error| error.message)
}

#[tauri::command(async)]
fn reference_mesh(feature: u32, state: State<'_, AppState>) -> Result<Response, String> {
    state
        .api()
        .reference_mesh(feature)
        .map(Response::new)
        .map_err(|error| error.message)
}

/// The project double-clicked or dropped on the app, once. The UI asks at
/// start and when told `open-file`, and guards unsaved work before opening.
#[tauri::command]
fn take_opened_file(state: State<'_, AppState>) -> Option<String> {
    state
        .opened
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
}

/// Keeps the first project the system asks for and tells the UI.
#[cfg(target_os = "macos")]
fn opened(app: &tauri::AppHandle, urls: &[tauri::Url]) {
    let path = urls.iter().find_map(|url| url.to_file_path().ok());
    let Some(path) = path.as_deref().and_then(Path::to_str) else {
        return;
    };
    let state = app.state::<AppState>();
    *state.opened.lock().unwrap_or_else(PoisonError::into_inner) = Some(path.to_owned());
    // Before the window has loaded nothing hears this; it asks at start.
    if let Err(error) = app.emit("open-file", ()) {
        eprintln!("CNDT could not pass on a file to open: {error}");
    }
}

/// Tauri's generated startup context uses `HashMap` internally. It is
/// configuration loading, not anything that reaches a toolpath or a file, so
/// the determinism rule (architecture rule 11) does not apply to it.
#[allow(clippy::disallowed_types)]
fn context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

fn new_state() -> AppState {
    let api = Api::new();
    let jobs = api.job_control();
    AppState {
        api: Mutex::new(api),
        opened: Mutex::new(None),
        jobs,
    }
}

/// Builds a small solid and reports whether that worked, without opening a
/// window: the installers' check that every library came with them
/// (decision 0008, TODO D10).
fn self_check() -> Result<(), String> {
    let mut api = Api::new();
    let requests = [
        r#"{"method":"execute","command":"sketch.create","args":{"plane":"xy"}}"#,
        r#"{"method":"execute","command":"sketch.add_rectangle","args":{"sketch":0,"from":{"x":0,"y":0},"to":{"x":10,"y":10}}}"#,
        r#"{"method":"execute","command":"feature.extrude","args":{"sketch":0,"distance":5}}"#,
    ];
    for request in requests {
        let reply = api.handle_json(request);
        if !reply.contains("\"ok\":true") {
            return Err(reply);
        }
    }
    let mesh = api.body_mesh().map_err(|error| error.message)?;
    if mesh.is_empty() {
        return Err(String::from("the solid has no mesh"));
    }
    Ok(())
}

fn main() {
    if std::env::args().any(|a| a == "--self-check") {
        match self_check() {
            Ok(()) => println!("self-check passed"),
            Err(error) => {
                eprintln!("self-check failed: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(new_state())
        .invoke_handler(tauri::generate_handler![
            api,
            job_cancel,
            job_progress,
            step_preview,
            body_mesh,
            other_body_mesh,
            assembly_mesh,
            body_edges,
            toolpath_preview,
            simulation_mesh,
            reference_mesh,
            posted_preview,
            backplot_toolpath,
            take_opened_file
        ])
        .build(context());
    match result {
        Ok(app) => app.run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &event {
                opened(app, urls);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        }),
        Err(error) => {
            eprintln!("CNDT could not start: {error}");
            std::process::exit(1);
        }
    }
}
