//! A tiny HTTP bridge around the dialedin core.
//!
//! The desktop app talks to the core through Tauri IPC. This binary exposes the
//! same two things over HTTP instead (`POST /rpc` and a server-sent event
//! stream at `GET /events`) so the interface can run in any browser, which is
//! how the UI is developed and how the end-to-end checks drive it.
//!
//! ```text
//! dialedin-devserver --demo 30 --static dist --port 4747
//! ```
//!
//! `--demo N` starts against the simulated Spotify at N times real speed.
//! Without it the server drives the Spotify app on this Mac, like the
//! desktop app does.
//!
//! `--offline` keeps everything inside: links are written to the log and
//! not opened, and Spotify is not asked what a pasted link is called. The
//! end-to-end checks run that way.

use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use dialedin_core::app::{App, AppOptions, Describe, launch_spotify_app, open_link};
use dialedin_core::spotify::link::Link;
use futures_util::stream::Stream;
use serde::Deserialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;

#[derive(Deserialize)]
struct RpcCall {
    method: String,
    #[serde(default)]
    params: Value,
}

async fn rpc(State(app): State<App>, Json(call): Json<RpcCall>) -> Json<Value> {
    match app.rpc(&call.method, call.params).await {
        Ok(result) => Json(json!({ "ok": true, "result": result })),
        Err(error) => Json(json!({ "ok": false, "error": error })),
    }
}

async fn events(State(app): State<App>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = app.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    let data = serde_json::to_string(&ev).unwrap_or_else(|_| "{}".into());
                    return Some((Ok(Event::default().data(data)), rx));
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args: Vec<String> = std::env::args().collect();
    let port: u16 = flag(&args, "--port").and_then(|p| p.parse().ok()).unwrap_or(4747);
    let data_dir =
        flag(&args, "--data-dir").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("dialedin-devserver"));

    let offline = args.iter().any(|a| a == "--offline");
    let open_url: Arc<dyn Fn(&str) + Send + Sync> =
        if offline { Arc::new(|url| tracing::info!("not opened: {url}")) } else { Arc::new(open_link) };
    let unnamed: Describe = Arc::new(|_: &Link| None);

    let app = App::new(AppOptions {
        data_dir,
        open_url,
        launch_spotify: Arc::new(launch_spotify_app),
        describe: offline.then_some(unnamed),
        platform: "browser".into(),
    });
    match flag(&args, "--demo").and_then(|r| r.parse::<f64>().ok()) {
        Some(rate) => app.start_demo(rate).await,
        None => app.boot().await,
    }

    let mut router = Router::new().route("/rpc", post(rpc)).route("/events", get(events));
    if let Some(dir) = flag(&args, "--static") {
        router = router.fallback_service(tower_http::services::ServeDir::new(dir));
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    tracing::info!("dialedin dev server on http://127.0.0.1:{port}");
    axum::serve(listener, router.with_state(app)).await?;
    Ok(())
}
