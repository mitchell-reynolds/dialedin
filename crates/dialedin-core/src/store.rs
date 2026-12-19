//! What dialedin remembers between launches: saved pomos and schedules, the
//! schedule being put together, music added by link, settings, the Spotify
//! Client ID. Plain JSON in the app data folder. Tokens live in a separate
//! file readable only by the user.

use crate::model::{Pomo, Preset, Schedule, Settings, Source};
use crate::spotify::auth::{DEFAULT_PORT, Tokens};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

const VERSION: u32 = 3;
const FILE: &str = "dialedin.json";
/// What is made in demo mode plays music that only the demo has, so it is
/// kept in a file of its own.
const DEMO_FILE: &str = "demo.json";
const AUTH_FILE: &str = "auth.json";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppData {
    pub version: u32,
    pub client_id: Option<String>,
    pub redirect_port: u16,
    /// Playlists, albums and artists added by pasting their link, newest first.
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
            client_id: None,
            redirect_port: DEFAULT_PORT,
            music: Vec::new(),
            pomos: Vec::new(),
            schedules: Vec::new(),
            draft: Schedule::default(),
            settings: Settings::default(),
        }
    }
}

impl AppData {
    /// Deep Work was 75/33 in version 1. Change it once, and only if it was never edited.
    fn upgraded(mut self) -> Self {
        if self.version < 2 {
            let is_old = |p: &&mut Preset| (p.name.as_str(), p.focus_min, p.recharge_min) == ("Deep work", 75, 33);
            if let Some(old) = self.settings.presets.iter_mut().find(is_old) {
                *old = Settings::default().presets.remove(2);
            }
        }
        self.version = VERSION;
        self
    }

    /// Settings, the Client ID and its port are the person's own, in the demo too.
    fn share(&mut self, own: &AppData) {
        self.settings = own.settings.clone();
        self.client_id = own.client_id.clone();
        self.redirect_port = own.redirect_port;
    }
}

pub struct Store {
    dir: PathBuf,
    file: &'static str,
    pub data: AppData,
}

impl Store {
    /// Load from `dir`, starting fresh if nothing (or something unreadable) is there.
    /// A file that cannot be read is kept, under the name `dialedin.bad`.
    /// With `demo`, the pomos and schedules made in demo mode.
    pub fn load(dir: impl Into<PathBuf>, demo: bool) -> Store {
        let dir = dir.into();
        if !demo {
            return Self::read(dir, FILE);
        }
        let mut store = Self::read(dir.clone(), DEMO_FILE);
        store.data.share(&Self::read(dir, FILE).data);
        store
    }

    fn read(dir: PathBuf, file: &'static str) -> Store {
        let path = dir.join(file);
        let bytes = std::fs::read(&path);
        let data = bytes.as_ref().ok().and_then(|b| serde_json::from_slice::<AppData>(b).ok());
        // Bytes, not text: a file that is no longer UTF-8 is still a file to keep.
        let there = !matches!(&bytes, Err(e) if e.kind() == io::ErrorKind::NotFound);
        if there && data.is_none() {
            // The next save would write over it, and with it every pomo and schedule.
            tracing::warn!("{} cannot be read. It is kept as a .bad file.", path.display());
            let _ = std::fs::rename(&path, path.with_extension("bad"));
        }
        Store { dir, file, data: data.unwrap_or_default().upgraded() }
    }

    pub fn is_demo(&self) -> bool {
        self.file == DEMO_FILE
    }

    pub fn save(&self) -> io::Result<()> {
        write_atomic(&self.dir.join(self.file), &serde_json::to_vec_pretty(&self.data)?, false)?;
        if self.is_demo() {
            // What the demo shares with the person's own data is kept there too.
            let mut own = Self::read(self.dir.clone(), FILE);
            own.data.share(&self.data);
            own.save()?;
        }
        Ok(())
    }
}

/// The Spotify sign-in saved in `dir`, if there is one.
pub fn load_tokens(dir: &Path) -> Option<Tokens> {
    serde_json::from_str(&std::fs::read_to_string(dir.join(AUTH_FILE)).ok()?).ok()
}

pub fn save_tokens(dir: &Path, t: &Tokens) -> io::Result<()> {
    write_atomic(&dir.join(AUTH_FILE), &serde_json::to_vec(t)?, true)
}

/// Tokens Spotify renewed replace the saved ones only while there are saved
/// ones: a renewal that comes back after signing out signs nobody in again.
pub fn renew_tokens(dir: &Path, t: &Tokens) -> io::Result<()> {
    if dir.join(AUTH_FILE).exists() { save_tokens(dir, t) } else { Ok(()) }
}

pub fn clear_tokens(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(AUTH_FILE));
}

/// Write to a temp file and rename, so a crash never leaves half a file.
fn write_atomic(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    // One left behind by a crash would keep the permissions it has.
    let _ = std::fs::remove_file(&tmp);
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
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
        let mut s = Store::load(&dir, false);
        assert_eq!(s.data, AppData::default());
        s.data.client_id = Some("abc".into());
        s.data.pomos.push(Pomo {
            id: "s1".into(),
            name: "Metal 45/15".into(),
            description: String::new(),
            focus: Side { secs: 2700, source: None, order: PlayOrder::Shuffle },
            recharge: Side { secs: 900, source: None, order: PlayOrder::InOrder },
        });
        s.data.draft.pomos = vec!["s1".into(); 3];
        s.data.schedules.push(Schedule {
            id: "d1".into(),
            name: "Monday".into(),
            pomos: vec!["s1".into()],
            ends_at: Some("17:00".into()),
        });
        s.save().unwrap();
        assert_eq!(Store::load(&dir, false).data, s.data);

        std::fs::write(dir.join("dialedin.json"), "{not json").unwrap();
        let fresh = Store::load(&dir, false);
        assert_eq!(fresh.data, AppData::default());
        // What could not be read is still there after the next save.
        fresh.save().unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("dialedin.bad")).unwrap(), "{not json");
        // The same for a file that is no longer text at all.
        std::fs::write(dir.join("dialedin.json"), [b'{', 0xff]).unwrap();
        Store::load(&dir, false).save().unwrap();
        assert_eq!(std::fs::read(dir.join("dialedin.bad")).unwrap(), [b'{', 0xff]);
        // Unknown and missing fields are fine (older or newer files).
        std::fs::write(dir.join("dialedin.json"), r#"{"client_id":"x","future_field":1}"#).unwrap();
        let s = Store::load(&dir, false);
        assert_eq!(s.data.client_id.as_deref(), Some("x"));
        assert_eq!(s.data.settings.wind_down_secs, 150);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Reads `old`, and checks that what is written back still loads the same.
    fn upgrade(old: &str) -> AppData {
        let dir = tmp();
        std::fs::write(dir.join("dialedin.json"), old).unwrap();
        let s = Store::load(&dir, false);
        s.save().unwrap();
        assert_eq!(Store::load(&dir, false).data, s.data);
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
    fn tokens_are_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp();
        assert!(load_tokens(&dir).is_none());
        // A temp file a crash left behind, open to everyone, changes nothing.
        std::fs::write(dir.join("auth.tmp"), "old").unwrap();
        std::fs::set_permissions(dir.join("auth.tmp"), std::fs::Permissions::from_mode(0o644)).unwrap();
        let t = Tokens { access_token: "a".into(), refresh_token: Some("r".into()), expires_at_ms: 5 };
        save_tokens(&dir, &t).unwrap();
        assert_eq!(load_tokens(&dir), Some(t));
        let mode = std::fs::metadata(dir.join("auth.json")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        clear_tokens(&dir);
        assert!(load_tokens(&dir).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_renewal_that_comes_back_after_signing_out_signs_nobody_in() {
        let dir = tmp();
        let token = |a: &str| Tokens { access_token: a.into(), refresh_token: None, expires_at_ms: 5 };
        renew_tokens(&dir, &token("late")).unwrap();
        assert!(load_tokens(&dir).is_none());
        save_tokens(&dir, &token("first")).unwrap();
        renew_tokens(&dir, &token("renewed")).unwrap();
        assert_eq!(load_tokens(&dir), Some(token("renewed")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_the_demo_shares_with_the_persons_own_data_has_one_home() {
        let dir = tmp();
        let mut own = Store::load(&dir, false);
        own.data.client_id = Some("mine".into());
        own.data.schedules.push(Schedule { id: "own".into(), ..Default::default() });
        own.save().unwrap();

        // The demo starts with the person's settings and Client ID, and none of their schedules.
        let mut demo = Store::load(&dir, true);
        assert_eq!((demo.data.client_id.as_deref(), demo.data.schedules.len()), (Some("mine"), 0));
        // What is set in the demo is the person's own afterwards, and their schedules stay theirs.
        demo.data.settings.bell = false;
        demo.data.client_id = Some("changed".into());
        demo.data.schedules.push(Schedule { id: "demo".into(), ..Default::default() });
        demo.save().unwrap();
        let ids = |s: Store| s.data.schedules.iter().map(|x| x.id.clone()).collect::<Vec<_>>();
        let own = Store::load(&dir, false);
        assert_eq!((own.data.settings.bell, own.data.client_id.as_deref()), (false, Some("changed")));
        assert_eq!((ids(own), ids(Store::load(&dir, true))), (vec!["own".to_string()], vec!["demo".to_string()]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
