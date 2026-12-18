//! The Spotify app on this Mac, driven by AppleScript.
//!
//! Every call runs one small script with `osascript`. Values that change (a
//! URI, a volume) are handed to the script as arguments and never written
//! into its text. The app is named by its bundle id, so macOS never asks
//! where "Spotify" is, and every script first checks that the app is open:
//! talking to a closed app would start it, in front of everything.
//!
//! The first script that talks to Spotify makes macOS ask the person once
//! whether dialedin may control it (System Settings, Privacy & Security,
//! Automation). A "no" comes back as error -1743.

use super::*;
use std::sync::Mutex;
use std::time::Duration;

/// A script gets this long. The first one waits for the person to answer
/// macOS's question, and is asked again after that.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(10);

/// What the Spotify app is doing, as one line of fields with `character id 31`
/// between them: state, position in ms, volume, shuffle, repeat, and when a
/// song is loaded its URI, length in ms, cover, name, artist and album.
///
/// Spotify's dictionary says a song's `duration` is in seconds. The app gives
/// milliseconds.
const STATE: &str = r#"on run
	if not (application id "com.spotify.client" is running) then return "closed"
	tell application id "com.spotify.client"
		set sep to character id 31
		set theState to player state as text
		set pos to 0
		try
			set pos to (player position * 1000) as integer
		end try
		set vol to 0
		try
			set vol to sound volume as integer
		end try
		set shuf to false
		try
			set shuf to shuffling as boolean
		end try
		set rep to false
		try
			set rep to repeating as boolean
		end try
		set out to theState & sep & pos & sep & vol & sep & shuf & sep & rep
		try
			set t to current track
			set head to (id of t as text) & sep & (duration of t as integer)
			set more to {"", "", "", ""}
			try
				set item 1 of more to (artwork url of t) as text
			end try
			try
				set item 2 of more to (name of t) as text
			end try
			try
				set item 3 of more to (artist of t) as text
			end try
			try
				set item 4 of more to (album of t) as text
			end try
			set out to out & sep & head & sep & (item 1 of more) & sep & (item 2 of more) & sep & (item 3 of more) & sep & (item 4 of more)
		end try
		return out
	end tell
end run"#;

/// Arguments: URI, context ("" for none), "after" to start with the song
/// after that one ("" to start with it), shuffle and repeat ("on", "off", or
/// "" to leave it).
///
/// Shuffle is set before the music starts so the first song is a shuffled
/// one. To start with the song after `URI`, the script waits until Spotify
/// has `URI` playing (two seconds at most) and goes on to the next song.
const PLAY: &str = r#"on run argv
	if not (application id "com.spotify.client" is running) then error "Spotify is not running." number -600
	set theUri to item 1 of argv
	set theContext to item 2 of argv
	set skipIt to ((item 3 of argv) is "after")
	set theShuffle to item 4 of argv
	set theRepeat to item 5 of argv
	tell application id "com.spotify.client"
		if theShuffle is not "" then
			try
				set shuffling to (theShuffle is "on")
			end try
		end if
		if theContext is "" then
			play track theUri
		else
			play track theUri in context theContext
		end if
		if theRepeat is not "" then
			try
				set repeating to (theRepeat is "on")
			end try
		end if
		if skipIt then
			repeat 40 times
				try
					if player state is playing and (id of current track) is theUri then exit repeat
				end try
				delay 0.05
			end repeat
			next track
		end if
	end tell
end run"#;

/// Arguments: what to do, and a number for the ones that take one.
const DO: &str = r#"on run argv
	if not (application id "com.spotify.client" is running) then error "Spotify is not running." number -600
	set what to item 1 of argv
	set n to 0
	if (count of argv) > 1 then set n to (item 2 of argv) as integer
	tell application id "com.spotify.client"
		if what is "resume" then
			play
		else if what is "pause" then
			pause
		else if what is "next" then
			next track
		else if what is "previous" then
			previous track
		else if what is "seek" then
			set player position to (n / 1000)
		else if what is "volume" then
			set sound volume to n
		else if what is "shuffle" then
			set shuffling to (n is 1)
		else if what is "repeat" then
			set repeating to (n is 1)
		end if
	end tell
end run"#;

/// How running a script failed.
#[derive(Clone, Debug, PartialEq)]
pub enum RunError {
    /// The script ran and reported an error: what it wrote.
    Script(String),
    /// It did not come back in time.
    Timeout,
    /// There is nothing here that runs AppleScript.
    NoAppleScript,
}

/// Runs one AppleScript with arguments and gives back what it printed.
#[async_trait]
pub trait Runner: Send + Sync {
    async fn run(&self, script: &str, args: &[String]) -> std::result::Result<String, RunError>;
}

/// The real thing: `/usr/bin/osascript`.
pub struct Osascript;

#[async_trait]
impl Runner for Osascript {
    async fn run(&self, script: &str, args: &[String]) -> std::result::Result<String, RunError> {
        if !cfg!(target_os = "macos") {
            return Err(RunError::NoAppleScript);
        }
        let mut cmd = tokio::process::Command::new("/usr/bin/osascript");
        cmd.arg("-e").arg(script).args(args).stdin(std::process::Stdio::null()).kill_on_drop(true);
        match tokio::time::timeout(SCRIPT_TIMEOUT, cmd.output()).await {
            Err(_) => Err(RunError::Timeout),
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Err(RunError::NoAppleScript),
            Ok(Err(e)) => Err(RunError::Script(e.to_string())),
            Ok(Ok(out)) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
            Ok(Ok(out)) => Err(RunError::Script(String::from_utf8_lossy(&out.stderr).trim().to_string())),
        }
    }
}

/// Whether the Spotify app is in one of the two places apps are installed.
fn spotify_is_installed() -> bool {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    std::path::Path::new("/Applications/Spotify.app").exists() || home.join("Applications/Spotify.app").exists()
}

pub struct ScriptPlayer {
    runner: Box<dyn Runner>,
    installed: fn() -> bool,
    /// The volume dialedin last set. Spotify stores a volume of N as N - 1,
    /// so without this a fade that puts the old volume back would leave the
    /// music one step quieter every time.
    volume_set: Mutex<Option<u8>>,
}

impl Default for ScriptPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptPlayer {
    pub fn new() -> Self {
        Self::with(Box::new(Osascript), spotify_is_installed)
    }

    pub fn with(runner: Box<dyn Runner>, installed: fn() -> bool) -> Self {
        ScriptPlayer { runner, installed, volume_set: Mutex::new(None) }
    }

    async fn run(&self, script: &str, args: &[&str]) -> Result<String> {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        self.runner.run(script, &args).await.map_err(|e| match e {
            RunError::Timeout => SpotifyError::Timeout,
            RunError::NoAppleScript => SpotifyError::Unsupported,
            RunError::Script(text) => match classify(&text) {
                // A script that fails for no reason of Spotify's may fail
                // because there is no Spotify.
                SpotifyError::Failed(_) if !(self.installed)() => SpotifyError::NotInstalled,
                other => other,
            },
        })
    }

    async fn act(&self, what: &str, n: Option<i64>) -> Result<()> {
        match n {
            Some(n) => self.run(DO, &[what, &n.to_string()]).await.map(drop),
            None => self.run(DO, &[what]).await.map(drop),
        }
    }
}

/// The error number at the end of what `osascript` writes, as in
/// "execution error: Not authorized to send Apple events to Spotify. (-1743)".
fn error_number(text: &str) -> Option<i64> {
    let open = text.rfind("(-")?;
    let digits: String = text[open + 2..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().ok().map(|n| -n)
}

/// What an error from `osascript` means.
fn classify(text: &str) -> SpotifyError {
    match error_number(text) {
        // Not running, or it quit while it was being talked to.
        Some(-600 | -609 | -10810) => SpotifyError::NotRunning,
        Some(-1743) => SpotifyError::NotAllowed,
        Some(-1712) => SpotifyError::Timeout,
        // No app with Spotify's id is known to macOS.
        Some(-1728 | -10814) if text.contains("application id") => SpotifyError::NotInstalled,
        _ => SpotifyError::Failed(text.lines().last().unwrap_or(text).trim().to_string()),
    }
}

/// Read the line the `STATE` script prints.
fn parse_state(out: &str) -> Result<Option<Playback>> {
    let line = out.trim_end_matches(['\n', '\r']);
    if line == "closed" {
        return Ok(None);
    }
    let f: Vec<&str> = line.split('\u{1f}').collect();
    let bad = || SpotifyError::Failed(format!("unexpected answer: {}", line.replace('\u{1f}', " | ")));
    if f.len() < 5 {
        return Err(bad());
    }
    let item = match f.get(5..) {
        Some([uri, duration, art, name, artist, album, ..]) if !uri.is_empty() => Some(Track {
            uri: uri.to_string(),
            name: name.to_string(),
            artist: artist.to_string(),
            album: album.to_string(),
            duration_ms: duration.trim().parse().map_err(|_| bad())?,
            image_url: Some(art.to_string()).filter(|a| a.starts_with("http")),
        }),
        _ => None,
    };
    Ok(Some(Playback {
        is_playing: f[0].trim() == "playing",
        progress_ms: f[1].trim().parse().map_err(|_| bad())?,
        volume_percent: f[2].trim().parse::<i64>().map_err(|_| bad())?.clamp(0, 100) as u8,
        shuffle: f[3].trim() == "true",
        repeat: f[4].trim() == "true",
        item,
        fetched_at_ms: 0,
    }))
}

#[async_trait]
impl Player for ScriptPlayer {
    async fn state(&self) -> Result<Option<Playback>> {
        let mut state = parse_state(&self.run(STATE, &[]).await?)?;
        if let Some(pb) = &mut state {
            let mut set = self.volume_set.lock().unwrap();
            match *set {
                Some(asked) if pb.volume_percent == asked || pb.volume_percent + 1 == asked => {
                    pb.volume_percent = asked
                }
                // Changed in Spotify itself since.
                _ => *set = None,
            }
        }
        Ok(state)
    }

    async fn play(&self, req: PlayRequest) -> Result<()> {
        let is_uri = |u: &str| u.starts_with("spotify:") && !u.chars().any(char::is_control);
        if !is_uri(&req.uri) || req.context.as_deref().is_some_and(|c| !is_uri(c)) {
            return Err(SpotifyError::Failed("that is not something Spotify can play".into()));
        }
        let flag = |on: Option<bool>| match on {
            Some(true) => "on",
            Some(false) => "off",
            None => "",
        };
        let args = [
            req.uri.as_str(),
            req.context.as_deref().unwrap_or(""),
            if req.after { "after" } else { "" },
            flag(req.shuffle),
            flag(req.repeat),
        ];
        self.run(PLAY, &args).await.map(drop)
    }

    async fn resume(&self) -> Result<()> {
        self.act("resume", None).await
    }

    async fn pause(&self) -> Result<()> {
        self.act("pause", None).await
    }

    async fn next(&self) -> Result<()> {
        self.act("next", None).await
    }

    async fn previous(&self) -> Result<()> {
        self.act("previous", None).await
    }

    async fn seek(&self, position_ms: i64) -> Result<()> {
        self.act("seek", Some(position_ms.max(0))).await
    }

    async fn set_volume(&self, percent: u8) -> Result<()> {
        let percent = percent.min(100);
        self.act("volume", Some(percent as i64)).await?;
        *self.volume_set.lock().unwrap() = Some(percent);
        Ok(())
    }

    async fn set_shuffle(&self, on: bool) -> Result<()> {
        self.act("shuffle", Some(on as i64)).await
    }

    async fn set_repeat(&self, on: bool) -> Result<()> {
        self.act("repeat", Some(on as i64)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Arc;

    /// Answers scripts from a list, and remembers what it was asked to run.
    #[derive(Default)]
    struct Fake {
        answers: Mutex<VecDeque<std::result::Result<String, RunError>>>,
        ran: Mutex<Vec<(&'static str, Vec<String>)>>,
    }

    struct FakeRunner(Arc<Fake>);

    #[async_trait]
    impl Runner for FakeRunner {
        async fn run(&self, script: &str, args: &[String]) -> std::result::Result<String, RunError> {
            let which = if script == STATE {
                "state"
            } else if script == PLAY {
                "play"
            } else {
                "do"
            };
            self.0.ran.lock().unwrap().push((which, args.to_vec()));
            self.0.answers.lock().unwrap().pop_front().unwrap_or(Ok(String::new()))
        }
    }

    fn player(answers: Vec<std::result::Result<String, RunError>>) -> (ScriptPlayer, Arc<Fake>) {
        let fake = Arc::new(Fake { answers: Mutex::new(answers.into()), ran: Mutex::default() });
        (ScriptPlayer::with(Box::new(FakeRunner(fake.clone())), || true), fake)
    }

    fn line(fields: &[&str]) -> std::result::Result<String, RunError> {
        Ok(fields.join("\u{1f}") + "\n")
    }

    fn script_error(text: &str) -> std::result::Result<String, RunError> {
        Err(RunError::Script(text.into()))
    }

    #[tokio::test]
    async fn reads_what_spotify_is_doing() {
        let song = [
            "playing",
            "83250",
            "70",
            "true",
            "false",
            "spotify:track:4uLU6hMCjMI75M1A2tKUQC",
            "212000",
            "https://i.scdn.co/image/abc",
            "Never, Ever: a \"song\"",
            "Some Artist",
            "An Album",
        ];
        let (p, _) = player(vec![line(&song), line(&["paused", "0", "55", "false", "true"]), Ok("closed\n".into())]);
        let pb = p.state().await.unwrap().unwrap();
        assert!(pb.is_playing && pb.shuffle && !pb.repeat);
        assert_eq!((pb.progress_ms, pb.volume_percent), (83_250, 70));
        let t = pb.item.unwrap();
        assert_eq!(t.uri, "spotify:track:4uLU6hMCjMI75M1A2tKUQC");
        assert_eq!(
            (t.name.as_str(), t.artist.as_str(), t.album.as_str()),
            ("Never, Ever: a \"song\"", "Some Artist", "An Album")
        );
        assert_eq!((t.duration_ms, t.image_url.as_deref()), (212_000, Some("https://i.scdn.co/image/abc")));

        // Open with nothing loaded, and not open at all.
        let pb = p.state().await.unwrap().unwrap();
        assert!(!pb.is_playing && pb.repeat && pb.item.is_none());
        assert_eq!(p.state().await.unwrap(), None);
    }

    #[tokio::test]
    async fn an_answer_that_makes_no_sense_is_an_error() {
        let (p, _) = player(vec![Ok("playing\n".into()), line(&["playing", "soon", "70", "true", "false"])]);
        assert!(matches!(p.state().await, Err(SpotifyError::Failed(_))));
        assert!(matches!(p.state().await, Err(SpotifyError::Failed(_))));
    }

    #[tokio::test]
    async fn errors_say_what_is_wrong() {
        let (p, _) = player(vec![
            script_error("36:48: execution error: Not authorized to send Apple events to Spotify. (-1743)"),
            script_error("execution error: Spotify is not running. (-600)"),
            script_error("execution error: Spotify got an error: Connection is invalid. (-609)"),
            script_error("execution error: Spotify got an error: AppleEvent timed out. (-1712)"),
            script_error("0:39: execution error: Can\u{2019}t get application id \"com.spotify.client\". (-1728)"),
            script_error("execution error: Spotify got an error: Can\u{2019}t get current track. (-1728)"),
            Err(RunError::Timeout),
            Err(RunError::NoAppleScript),
        ]);
        assert_eq!(p.state().await, Err(SpotifyError::NotAllowed));
        assert_eq!(p.pause().await, Err(SpotifyError::NotRunning));
        assert_eq!(p.next().await, Err(SpotifyError::NotRunning));
        assert_eq!(p.resume().await, Err(SpotifyError::Timeout));
        assert_eq!(p.state().await, Err(SpotifyError::NotInstalled));
        assert_eq!(
            p.previous().await,
            Err(SpotifyError::Failed(
                "execution error: Spotify got an error: Can\u{2019}t get current track. (-1728)".into()
            ))
        );
        assert_eq!(p.state().await, Err(SpotifyError::Timeout));
        assert_eq!(p.state().await, Err(SpotifyError::Unsupported));
    }

    #[tokio::test]
    async fn a_script_that_fails_without_spotify_installed_says_so() {
        let fake = Arc::new(Fake::default());
        fake.answers.lock().unwrap().push_back(script_error("syntax error: Expected end of line. (-2741)"));
        let p = ScriptPlayer::with(Box::new(FakeRunner(fake)), || false);
        assert_eq!(p.state().await, Err(SpotifyError::NotInstalled));
    }

    #[tokio::test]
    async fn values_go_to_the_scripts_as_arguments() {
        let (p, fake) = player(vec![]);
        p.play(PlayRequest { shuffle: Some(true), repeat: Some(true), ..PlayRequest::of("spotify:playlist:abc") })
            .await
            .unwrap();
        p.play(PlayRequest {
            uri: "spotify:track:t1".into(),
            context: Some("spotify:album:xyz".into()),
            after: true,
            shuffle: Some(false),
            repeat: None,
        })
        .await
        .unwrap();
        p.seek(1_500).await.unwrap();
        p.set_volume(140).await.unwrap();
        p.set_shuffle(true).await.unwrap();
        p.set_repeat(false).await.unwrap();
        p.pause().await.unwrap();
        let ran = fake.ran.lock().unwrap().clone();
        let args = |i: usize| ran[i].1.iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!((ran[0].0, args(0)), ("play", vec!["spotify:playlist:abc", "", "", "on", "on"]));
        assert_eq!((ran[1].0, args(1)), ("play", vec!["spotify:track:t1", "spotify:album:xyz", "after", "off", ""]));
        assert_eq!(args(2), ["seek", "1500"]);
        assert_eq!(args(3), ["volume", "100"]);
        assert_eq!(args(4), ["shuffle", "1"]);
        assert_eq!(args(5), ["repeat", "0"]);
        assert_eq!((ran[6].0, args(6)), ("do", vec!["pause"]));

        // Nothing that is not a Spotify URI reaches a script.
        for bad in ["", "https://example.com", "spotify:track:a\nb"] {
            assert!(p.play(PlayRequest::of(bad)).await.is_err());
        }
        assert_eq!(fake.ran.lock().unwrap().len(), 7);
    }

    #[tokio::test]
    async fn the_volume_that_was_set_is_the_volume_that_is_read() {
        let state = |vol: &str| line(&["paused", "0", vol, "false", "false"]);
        let (p, _) = player(vec![Ok(String::new()), state("69"), state("69"), state("40"), state("69")]);
        p.set_volume(70).await.unwrap();
        // Spotify keeps 70 as 69.
        assert_eq!(p.state().await.unwrap().unwrap().volume_percent, 70);
        assert_eq!(p.state().await.unwrap().unwrap().volume_percent, 70);
        // Changed in Spotify: what it says counts again, also at 69.
        assert_eq!(p.state().await.unwrap().unwrap().volume_percent, 40);
        assert_eq!(p.state().await.unwrap().unwrap().volume_percent, 69);
    }

    #[test]
    fn the_scripts_never_talk_to_a_closed_app() {
        for script in [STATE, PLAY, DO] {
            let check = script.find("is running").expect("checks that Spotify is open");
            let tell = script.find("tell application").expect("talks to Spotify");
            assert!(check < tell);
            assert_eq!(script.matches("tell application").count(), 1);
            assert_eq!(script.matches("end tell").count(), 1);
            assert!(!script.contains("application \"Spotify\""), "the app is named by its id");
        }
    }
}
