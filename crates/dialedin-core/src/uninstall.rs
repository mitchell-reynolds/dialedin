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

#[cfg(test)]
mod tests {
    use super::*;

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
