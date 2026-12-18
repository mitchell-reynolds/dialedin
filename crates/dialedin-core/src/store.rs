//! What dialedin remembers between launches: saved pomos and schedules, the
//! session being put together, the music that was added, settings. Plain JSON
//! in the app data folder. Nothing in it is secret: dialedin holds no key to
//! anyone's Spotify account.

use crate::model::{Pomo, Preset, Schedule, Settings, Source, SourceKind};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

const VERSION: u32 = 3;
const FILE: &str = "dialedin.json";
/// What is made in demo mode plays music that only the demo has, so it is
/// kept in a file of its own.
const DEMO_FILE: &str = "demo.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppData {
    pub version: u32,
    /// The playlists, albums and artists the person added, newest first.
    pub music: Vec<Source>,
    /// The aliases, here and in `model`, are the names used before 1.0.
    #[serde(alias = "splits")]
    pub pomos: Vec<Pomo>,
    #[serde(alias = "days")]
    pub schedules: Vec<Schedule>,
    /// The session on the Session page, as the person left it.
    #[serde(alias = "day", alias = "schedule", alias = "stack")]
    pub draft: Schedule,
    pub settings: Settings,
}

impl Default for AppData {
    fn default() -> Self {
        AppData {
            version: VERSION,
            music: Vec::new(),
            pomos: Vec::new(),
            schedules: Vec::new(),
            draft: Schedule::default(),
            settings: Settings::default(),
        }
    }
}

impl AppData {
    fn upgraded(mut self) -> Self {
        // Deep Work was 75/33 in version 1. Change it once, and only if it was never edited.
        if self.version < 2 {
            let is_old = |p: &&mut Preset| (p.name.as_str(), p.focus_min, p.recharge_min) == ("Deep work", 75, 33);
            if let Some(old) = self.settings.presets.iter_mut().find(is_old) {
                *old = Settings::default().presets.remove(2);
            }
        }
        // Before version 3 music was picked from the person's Spotify library.
        // What their pomos play is the music they have now.
        if self.version < 3 {
            let sides = self.pomos.iter().flat_map(|p| [&p.focus, &p.recharge]);
            for source in sides.filter_map(|side| side.source.as_ref()) {
                let link = matches!(source.kind, SourceKind::Playlist | SourceKind::Album | SourceKind::Artist);
                if link && !self.music.iter().any(|m| m.uri == source.uri) {
                    self.music.push(source.clone());
                }
            }
        }
        self.version = VERSION;
        self
    }
}

pub struct Store {
    dir: PathBuf,
    file: &'static str,
    pub data: AppData,
}

impl Store {
    /// Load from `dir`, starting fresh if nothing (or something unreadable) is there.
    pub fn load(dir: impl Into<PathBuf>) -> Store {
        let dir = dir.into();
        // Before version 3 dialedin signed in to Spotify and kept the tokens
        // here. Nothing uses them any more, and they should not lie around.
        let _ = std::fs::remove_file(dir.join("auth.json"));
        Self::read(dir, FILE)
    }

    /// The pomos and schedules made in demo mode.
    pub fn load_demo(dir: impl Into<PathBuf>) -> Store {
        Self::read(dir.into(), DEMO_FILE)
    }

    fn read(dir: PathBuf, file: &'static str) -> Store {
        let data = std::fs::read_to_string(dir.join(file))
            .ok()
            .and_then(|s| serde_json::from_str::<AppData>(&s).ok())
            .unwrap_or_default()
            .upgraded();
        Store { dir, file, data }
    }

    pub fn is_demo(&self) -> bool {
        self.file == DEMO_FILE
    }

    pub fn save(&self) -> io::Result<()> {
        write_atomic(&self.dir.join(self.file), &serde_json::to_vec_pretty(&self.data)?)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// Write to a temp file and rename, so a crash never leaves half a file.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PlayOrder, Side};

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(crate::util::new_id("dialedin-test"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trips_and_survives_garbage() {
        let dir = tmp();
        let mut s = Store::load(&dir);
        assert_eq!(s.data, AppData::default());
        s.data.music.push(Source::liked());
        s.data.pomos.push(Pomo {
            id: "s1".into(),
            name: "Metal 45/15".into(),
            description: String::new(),
            focus: Side { secs: 2700, source: None, order: PlayOrder::Shuffle },
            recharge: Side { secs: 900, source: None, order: PlayOrder::InOrder },
        });
        s.data.draft.pomos = vec!["s1".into(); 3];
        s.data.schedules.push(Schedule { id: "d1".into(), name: "Monday".into(), pomos: vec!["s1".into()] });
        s.save().unwrap();
        assert_eq!(Store::load(&dir).data, s.data);

        std::fs::write(dir.join("dialedin.json"), "{not json").unwrap();
        assert_eq!(Store::load(&dir).data, AppData::default());
        // Unknown and missing fields are fine (older or newer files).
        std::fs::write(dir.join("dialedin.json"), r#"{"client_id":"x","future_field":1}"#).unwrap();
        let s = Store::load(&dir);
        assert_eq!((s.data.version, s.data.music.len()), (VERSION, 0));
        assert_eq!(s.data.settings.wind_down_secs, 150);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Reads `old`, and checks that what is written back still loads the same.
    fn upgrade(old: &str) -> AppData {
        let dir = tmp();
        std::fs::write(dir.join("dialedin.json"), old).unwrap();
        let s = Store::load(&dir);
        s.save().unwrap();
        assert_eq!(Store::load(&dir).data, s.data);
        std::fs::remove_dir_all(&dir).unwrap();
        s.data
    }

    #[test]
    fn reads_files_with_splits_and_a_stack() {
        let data = upgrade(
            r#"{"version":1,"client_id":"x","redirect_port":8888,
            "splits":[{"id":"split_1","name":"Metal","focus":{"secs":2700,"source":null,"order":"shuffle"},
                       "rest":{"secs":900,"source":null,"order":"in_order"}}],
            "stack":{"entries":[{"split_id":"split_1","repeat":3}],"finish_at":"17:00"},
            "settings":{"wind_down_secs":60}}"#,
        );
        assert_eq!((data.pomos[0].name.as_str(), data.pomos[0].recharge.secs), ("Metal", 900));
        assert_eq!(data.draft.pomos, ["split_1"; 3]);
        assert_eq!(data.settings.wind_down_secs, 60);
        assert_eq!(data.settings.presets, Settings::default().presets);
    }

    #[test]
    fn reads_files_with_a_schedule_and_rest() {
        let old = |deep: &str| {
            format!(
                r#"{{"version":1,"client_id":"x","redirect_port":8888,
                "pomos":[{{"id":"a","name":"A","description":"d","focus":{{"secs":1500,"source":null,"order":"shuffle"}},
                           "rest":{{"secs":300,"source":null,"order":"in_order"}}}}],
                "schedule":{{"entries":[{{"pomo_id":"a","repeat":2}},{{"pomo_id":"b","repeat":1}},{{"pomo_id":"a","repeat":1}}]}},
                "settings":{{"presets":[{{"name":"Manager mode","focus_min":25,"rest_min":5}},{deep}],
                             "wind_down_secs":90,"bell":false,"lead_ms":700,"cut_fade_secs":5,
                             "launch_spotify":true,"pause_at_end":true,"tutorial_seen":true}}}}"#
            )
        };
        let data = upgrade(&old(r#"{"name":"Deep work","focus_min":75,"rest_min":33}"#));
        assert_eq!((data.pomos[0].description.as_str(), data.pomos[0].recharge.secs), ("d", 300));
        assert_eq!(data.draft.pomos, ["a", "a", "b", "a"]);
        assert!(!data.settings.bell && data.settings.tutorial_seen);
        let preset = |d: &AppData, i: usize| {
            let p = &d.settings.presets[i];
            (p.name.clone(), p.focus_min, p.recharge_min)
        };
        assert_eq!(preset(&data, 0), ("Manager mode".into(), 25, 5));
        assert_eq!(preset(&data, 1), ("Deep Work".into(), 90, 25), "the old default moves to the new one");

        // A preset the person changed stays, and so does one set back to 75/33 later.
        let data = upgrade(&old(r#"{"name":"Deep work","focus_min":80,"rest_min":20}"#));
        assert_eq!(preset(&data, 1), ("Deep work".into(), 80, 20));
        let again =
            old(r#"{"name":"Deep work","focus_min":75,"rest_min":33}"#).replace(r#""version":1"#, r#""version":2"#);
        assert_eq!(preset(&upgrade(&again), 1), ("Deep work".into(), 75, 33));
    }

    #[test]
    fn reads_files_with_days() {
        let data = upgrade(
            r#"{"version":2,"client_id":"x","redirect_port":8888,
            "days":[{"id":"day_1","name":"Monday","pomos":["a","b"]}],
            "day":{"id":"day_1","name":"Monday","pomos":["a","b","a"]}}"#,
        );
        assert_eq!((data.schedules[0].id.as_str(), data.schedules[0].name.as_str()), ("day_1", "Monday"));
        assert_eq!(data.schedules[0].pomos, ["a", "b"]);
        assert_eq!(data.draft.pomos, ["a", "b", "a"]);
    }

    #[test]
    fn music_from_before_links_is_what_the_pomos_play() {
        let side = |uri: &str, kind: &str, name: &str| {
            format!(
                r#"{{"secs":1500,"order":"shuffle","source":{{"uri":"{uri}","kind":"{kind}","name":"{name}","total":40}}}}"#
            )
        };
        let pomo = |id: &str, focus: String, recharge: String| {
            format!(r#"{{"id":"{id}","name":"{id}","focus":{focus},"recharge":{recharge}}}"#)
        };
        let old = format!(
            r#"{{"version":2,"client_id":"x","redirect_port":8888,"pomos":[{},{}]}}"#,
            pomo(
                "a",
                side("spotify:playlist:p1", "playlist", "Iron Hours"),
                side("dialedin:liked", "liked", "Liked Songs")
            ),
            pomo(
                "b",
                side("spotify:album:a1", "album", "Flint Season"),
                side("spotify:playlist:p1", "playlist", "Iron Hours")
            ),
        );
        let data = upgrade(&old);
        let names: Vec<&str> = data.music.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Iron Hours", "Flint Season"], "once each, and Liked Songs has no link");
        assert_eq!(data.pomos[0].recharge.source.as_ref().unwrap().kind, SourceKind::Liked);

        // Music that was removed since does not come back.
        let later = old.replace(r#""version":2"#, r#""version":3,"music":[]"#);
        assert!(upgrade(&later).music.is_empty());
    }

    #[test]
    fn tokens_from_before_are_thrown_away() {
        let dir = tmp();
        std::fs::write(dir.join("auth.json"), r#"{"access_token":"a","refresh_token":"r"}"#).unwrap();
        Store::load(&dir);
        assert!(!dir.join("auth.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
