//! The menu bar item: time left in the current block, plus a small menu.

use dialedin_core::app::App;
use dialedin_core::engine::{SessionStatus, Snapshot};
use dialedin_core::model::PhaseKind;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

const TRAY_ID: &str = "dialedin";

type Latest = Option<(Arc<Snapshot>, Instant)>;

/// Latest snapshot plus when it arrived, so the title can count down between
/// engine updates.
#[derive(Clone, Default)]
pub struct TrayState(Arc<Mutex<Latest>>);

impl TrayState {
    pub fn set(&self, snap: Option<Arc<Snapshot>>) {
        *self.0.lock().unwrap() = snap.map(|s| (s, Instant::now()));
    }

    fn get(&self) -> Latest {
        self.0.lock().unwrap().clone()
    }
}

/// "● 32m" in focus, "○ 4m" in rest, nothing when no stack runs.
pub fn title(snap: &Snapshot, since: Duration) -> Option<String> {
    let s = snap.core.session.as_ref()?;
    if s.status == SessionStatus::Done {
        return None;
    }
    let phase = s.phases.get(s.current)?;
    let last = s.current + 1 == s.phases.len();
    let end = if last { s.ends_at_ms } else { s.target_ms };
    let now = match s.paused_since_ms {
        Some(p) if s.status == SessionStatus::Paused => p,
        _ => snap.now_ms + (since.as_millis() as f64 * snap.rate) as i64,
    };
    let left_min = ((end - now).max(0) as f64 / 60_000.0).ceil() as i64;
    let glyph = match (s.status, phase.kind) {
        (SessionStatus::Paused, _) => "Ⅱ",
        (_, PhaseKind::Focus) => "●",
        (_, PhaseKind::Rest) => "○",
    };
    Some(format!("{glyph} {left_min}m"))
}

pub fn build(app: &AppHandle) -> tauri::Result<TrayState> {
    let state = TrayState::default();
    let open = MenuItemBuilder::with_id("open", "Open DialedIn").build(app)?;
    let toggle = MenuItemBuilder::with_id("toggle", "Pause or resume").build(app)?;
    let next = MenuItemBuilder::with_id("next", "Skip song").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit DialedIn").build(app)?;
    let menu = MenuBuilder::new(app).items(&[&open, &toggle, &next]).separator().item(&quit).build()?;

    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    let menu_state = state.clone();
    TrayIconBuilder::with_id(TRAY_ID)
        .icon_templated(icon)
        .tooltip("DialedIn")
        .menu(&menu)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "open" => crate::show_main(app),
            "quit" => app.exit(0),
            id @ ("toggle" | "next") => {
                let core = app.state::<App>().inner().clone();
                let playing =
                    menu_state.get().and_then(|(s, _)| s.core.playback.as_ref().map(|p| p.is_playing)).unwrap_or(false);
                let method = match id {
                    "next" => "player.next",
                    _ if playing => "player.pause",
                    _ => "player.resume",
                };
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = core.rpc(method, json!({})).await {
                        tracing::warn!("{method} from the menu bar failed: {}", e.message);
                    }
                });
            }
            _ => {}
        })
        .build(app)?;
    Ok(state)
}

/// Refresh the menu bar title once a second (it only changes each minute).
pub fn run_clock(app: AppHandle, state: TrayState) {
    tauri::async_runtime::spawn(async move {
        let mut shown: Option<String> = None;
        loop {
            let text = state.get().and_then(|(snap, at)| title(&snap, at.elapsed()));
            if text != shown {
                if let Some(tray) = app.tray_by_id(TRAY_ID) {
                    let _ = tray.set_title(text.as_deref());
                }
                shown = text;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}
