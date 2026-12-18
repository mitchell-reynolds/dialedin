//! What dialedin leaves on a Mac, so that all of it can be taken away again.
//!
//! macOS files an app's things under the app's identifier, in a handful of
//! folders in the person's Library. Builds from before the name dialedin were
//! called Split and had another identifier; their things are listed too.

use std::path::{Path, PathBuf};

/// The identifiers dialedin has had, the current one first.
pub const IDENTIFIERS: [&str; 2] = ["io.github.mitchell-reynolds.dialedin", "io.github.mitchell-reynolds.split"];

/// Every place under `home` where dialedin, its web view or macOS keeps
/// something for dialedin: pomos, schedules, settings and the Spotify sign-in
/// (Application Support), the zoom and what was folded (WebKit), and what
/// macOS writes for any app.
pub fn places(home: &Path) -> Vec<PathBuf> {
    let library = home.join("Library");
    IDENTIFIERS
        .iter()
        .flat_map(|id| {
            [
                format!("Application Support/{id}"),
                format!("Caches/{id}"),
                format!("WebKit/{id}"),
                format!("HTTPStorages/{id}"),
                format!("HTTPStorages/{id}.binarycookies"),
                format!("Cookies/{id}.binarycookies"),
                format!("Preferences/{id}.plist"),
                format!("Saved Application State/{id}.savedState"),
                format!("Logs/{id}"),
            ]
        })
        .map(|place| library.join(place))
        .collect()
}

/// The app that `exe` is run from, if it is one that can go to the Trash.
/// A build run with `tauri dev` is no app.
pub fn app_of(exe: &Path) -> Option<&Path> {
    // dialedin.app/Contents/MacOS/dialedin
    let app = exe.ancestors().nth(3).filter(|dir| dir.extension().is_some_and(|e| e == "app"))?;
    // macOS runs an app that was never moved out of its download folder from a copy it cannot change.
    (!app.components().any(|c| c.as_os_str() == "AppTranslocation")).then_some(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_installed_app_goes_to_the_trash() {
        let app = |exe: &str| app_of(Path::new(exe)).map(|p| p.to_str().unwrap().to_string());
        assert_eq!(
            app("/Applications/dialedin.app/Contents/MacOS/dialedin").as_deref(),
            Some("/Applications/dialedin.app")
        );
        assert_eq!(app("/Users/someone/dialedin/target/debug/dialedin"), None);
        assert_eq!(app("/private/var/folders/ab/T/AppTranslocation/1F2E/d/dialedin.app/Contents/MacOS/dialedin"), None);
        assert_eq!(app("/dialedin"), None);
    }

    #[test]
    fn only_dialedins_own_things_are_listed() {
        let home = Path::new("/Users/someone");
        let places = places(home);
        assert_eq!(places.len(), 18);
        assert!(places.contains(&home.join("Library/Application Support/io.github.mitchell-reynolds.dialedin")));
        assert!(places.contains(&home.join("Library/Preferences/io.github.mitchell-reynolds.split.plist")));
        for place in &places {
            // Two folders down from the Library, and named after dialedin: never a folder other apps share.
            let inside = place.strip_prefix(home.join("Library")).unwrap();
            assert_eq!(inside.components().count(), 2, "{place:?}");
            let name = place.file_name().unwrap().to_str().unwrap();
            assert!(IDENTIFIERS.iter().any(|id| name.starts_with(id)), "{place:?}");
        }
    }
}
