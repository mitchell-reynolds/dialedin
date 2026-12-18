//! The macOS shell around the dialedin core.
//!
//! All behavior lives in `dialedin-core`. This file only adapts it to the
//! desktop: one `rpc` command, one event channel, a menu bar item that shows
//! the time left, a window that hides instead of quitting, the bell, and the
//! uninstall.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bell;
mod tray;
mod uninstall;

use dialedin_core::app::{App, AppEvent, AppOptions, RpcError, computer_names, launch_spotify_app, open_in_browser};
use std::sync::Arc;
use tauri::{Emitter, Manager, RunEvent, WindowEvent};
use tokio::sync::broadcast::error::RecvError;

/// What the UI calls. Everything but the uninstall is inside the core.
#[tauri::command]
async fn rpc(
    core: tauri::State<'_, App>,
    method: String,
    params: serde_json::Value,
) -> Result<serde_json::Value, RpcError> {
    core.rpc(&method, params).await
}

pub fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();

    let app = tauri::Builder::default()
        .setup(|app| {
            // A timer that naps is not much of a timer. macOS reads this
            // preference at launch, so it applies from the second start on.
            if cfg!(target_os = "macos") {
                let _ = std::process::Command::new("defaults")
                    .args(["write", &app.config().identifier, "NSAppSleepDisabled", "-bool", "YES"])
                    .spawn();
            }
            let data_dir = app.path().app_data_dir()?;
            let core = App::new(AppOptions {
                data_dir,
                open_url: Arc::new(open_in_browser),
                launch_spotify: Arc::new(launch_spotify_app),
                computer_names: computer_names(),
                describe: None,
                platform: std::env::consts::OS.to_string(),
            });
            app.manage(core.clone());

            let bell_path = app.path().resolve("resources/bell.wav", tauri::path::BaseDirectory::Resource).ok();
            let tray_state = tray::build(app.handle())?;

            // Engine events go to the window, the menu bar, and the bell.
            let mut events = core.subscribe();
            let handle = app.handle().clone();
            let state = tray_state.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let ev = match events.recv().await {
                        Ok(ev) => ev,
                        Err(RecvError::Lagged(_)) => continue,
                        Err(RecvError::Closed) => break,
                    };
                    match &ev {
                        AppEvent::Bell => bell::ring(bell_path.as_deref()),
                        AppEvent::Snapshot { snapshot } => state.set(Some(snapshot.clone())),
                        AppEvent::Status { status } if status.connection != "connected" => state.set(None),
                        _ => {}
                    }
                    let _ = handle.emit("dialedin-event", &ev);
                }
            });

            // DIALEDIN_DEMO=30 starts against the simulated Spotify at 30x speed.
            tauri::async_runtime::spawn(async move {
                match std::env::var("DIALEDIN_DEMO").ok().and_then(|r| r.parse::<f64>().ok()) {
                    Some(rate) => core.start_demo(rate).await,
                    None => core.boot().await,
                }
            });

            tray::run_clock(app.handle().clone(), tray_state);
            Ok(())
        })
        .on_window_event(|window, event| {
            // On macOS the red button hides the window; dialedin keeps running in
            // the menu bar. Cmd+Q quits.
            if let WindowEvent::CloseRequested { api, .. } = event
                && cfg!(target_os = "macos")
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![rpc, uninstall::uninstall])
        .build(tauri::generate_context!())
        .expect("failed to start dialedin");

    app.run(|handle, event| {
        // Clicking the dock icon brings the window back.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            show_main(handle);
        }
        let _: (&tauri::AppHandle, &RunEvent) = (handle, &event);
    });
}
