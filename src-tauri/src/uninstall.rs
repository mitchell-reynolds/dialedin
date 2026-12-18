//! Taking dialedin off this Mac: what it saved, what macOS keeps for it, and
//! the app itself.

use dialedin_core::uninstall::{IDENTIFIERS, places};
use std::path::Path;
use std::process::Command;
use tauri::Manager;

/// Remove everything, then quit. The files go a moment after dialedin has
/// quit, so that nothing it still has open is written back.
#[tauri::command]
pub fn uninstall(app: tauri::AppHandle) -> Result<(), String> {
    let home = app.path().home_dir().map_err(|e| e.to_string())?;
    // `$0` is dialedin's process id, the rest are the places to remove.
    let mut sweep = String::from("while kill -0 \"$0\" 2>/dev/null; do sleep 0.2; done; sleep 1; ");
    for id in IDENTIFIERS {
        // macOS also holds preferences in memory, and would write the file again.
        sweep.push_str(&format!("defaults delete {id} 2>/dev/null; "));
    }
    sweep.push_str("rm -rf -- \"$@\"");
    Command::new("/bin/sh")
        .arg("-c")
        .arg(sweep)
        .arg(std::process::id().to_string())
        .args(places(&home))
        .spawn()
        .map_err(|e| format!("Could not uninstall: {e}"))?;
    trash_the_app(&home);
    app.exit(0);
    Ok(())
}

/// Move dialedin.app to the Trash. Where that fails, show it in Finder, to be
/// dragged there. A build run with `tauri dev` is no app, and stays.
fn trash_the_app(home: &Path) {
    let Ok(exe) = std::env::current_exe() else { return };
    // dialedin.app/Contents/MacOS/dialedin
    let Some(app) = exe.ancestors().nth(3).filter(|dir| dir.extension().is_some_and(|e| e == "app")) else { return };
    // macOS runs an app that was never moved out of its download folder from a copy it cannot change.
    if app.components().any(|c| c.as_os_str() == "AppTranslocation") {
        return;
    }
    let name = app.file_stem().unwrap_or_default().to_string_lossy();
    let trashed = home.join(".Trash").join(format!("{name} {}.app", std::process::id()));
    if std::fs::rename(app, trashed).is_err() {
        let _ = Command::new("open").arg("-R").arg(app).spawn();
    }
}
