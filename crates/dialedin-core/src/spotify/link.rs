//! Naming music without an account: Spotify links and `spotify:` URIs.
//!
//! The Spotify app cannot be asked what is in a library. A person copies a
//! link in Spotify (Share, Copy link) and pastes it into dialedin. The link
//! says what it is and gives its id; that makes the URI the app plays. The
//! name and the cover come from Spotify's public oEmbed address, which needs
//! no sign-in. Without a connection the music still plays; it only has a
//! plain name until it is added again.

use crate::model::{Source, SourceKind};
use serde::Deserialize;

/// A playlist, an album or an artist on Spotify.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: SourceKind,
    pub id: String,
}

impl Link {
    fn word(&self) -> &'static str {
        match self.kind {
            SourceKind::Album => "album",
            SourceKind::Artist => "artist",
            _ => "playlist",
        }
    }

    /// What the Spotify app is told to play, and what opens it there.
    pub fn uri(&self) -> String {
        format!("spotify:{}:{}", self.word(), self.id)
    }

    /// The same thing on the web.
    pub fn url(&self) -> String {
        format!("https://open.spotify.com/{}/{}", self.word(), self.id)
    }

    /// What it is called until Spotify has told its name.
    pub fn plain_source(&self) -> Source {
        let (name, subtitle) = match self.kind {
            SourceKind::Album => ("Spotify album", "Album"),
            SourceKind::Artist => ("Spotify artist", "Artist"),
            _ => ("Spotify playlist", "Playlist"),
        };
        Source { uri: self.uri(), kind: self.kind, name: name.into(), image_url: None, subtitle: Some(subtitle.into()) }
    }
}

const NOT_A_LINK: &str = "That is not a Spotify link. In Spotify, choose Share, then Copy link, and paste it here.";
const NOT_MUSIC_FOR_A_BLOCK: &str = "A block plays a playlist, an album or an artist. Paste a link to one of those.";
const SHORT_LINK: &str =
    "Short links cannot be read here. Copy the link in the Spotify app on this Mac: Share, then Copy link.";

/// Find the Spotify link or URI in `text`.
pub fn parse(text: &str) -> Result<Link, String> {
    let mut problem = NOT_A_LINK;
    for word in text.split(|c: char| c.is_whitespace() || c == '<' || c == '>' || c == '"') {
        match parse_one(word) {
            Ok(link) => return Ok(link),
            Err(Some(why)) => problem = why,
            Err(None) => {}
        }
    }
    Err(problem.into())
}

/// `Err(None)`: not Spotify's at all. `Err(Some(why))`: Spotify's, and not usable.
fn parse_one(word: &str) -> Result<Link, Option<&'static str>> {
    let word = word.trim_matches(|c: char| matches!(c, ',' | ';' | '.' | ')' | '(' | '\''));
    let parts: Vec<&str> = if let Some(rest) = word.strip_prefix("spotify:") {
        rest.split(':').collect()
    } else {
        let rest = word.strip_prefix("https://").or_else(|| word.strip_prefix("http://")).unwrap_or(word);
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        match host.to_ascii_lowercase().as_str() {
            "open.spotify.com" | "play.spotify.com" => {}
            "spotify.link" | "spotify.app.link" => return Err(Some(SHORT_LINK)),
            _ => return Err(None),
        }
        let path = path.split(['?', '#']).next().unwrap_or("");
        path.split('/').filter(|p| !p.is_empty()).collect()
    };
    // In front of the kind there can be a language ("intl-de"), "embed", or
    // an owner ("user", name).
    let kinds = ["playlist", "album", "artist", "track", "episode", "show", "collection"];
    let Some(at) = parts.iter().position(|p| kinds.contains(p)) else { return Err(Some(NOT_A_LINK)) };
    let kind = match parts[at] {
        "playlist" => SourceKind::Playlist,
        "album" => SourceKind::Album,
        "artist" => SourceKind::Artist,
        _ => return Err(Some(NOT_MUSIC_FOR_A_BLOCK)),
    };
    match parts.get(at + 1) {
        Some(id) if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) => {
            Ok(Link { kind, id: id.to_string() })
        }
        _ => Err(Some(NOT_A_LINK)),
    }
}

/// The link for a URI dialedin holds, if it is one that can be opened on the web.
pub fn of_uri(uri: &str) -> Option<Link> {
    uri.starts_with("spotify:").then(|| parse_one(uri).ok()).flatten()
}

/// What oEmbed tells about a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    pub name: String,
    pub image_url: Option<String>,
}

/// Read an oEmbed answer.
pub fn parse_oembed(body: &str) -> Option<Meta> {
    #[derive(Deserialize)]
    struct Answer {
        title: Option<String>,
        thumbnail_url: Option<String>,
    }
    let a: Answer = serde_json::from_str(body).ok()?;
    let name = a.title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())?;
    Some(Meta { name, image_url: a.thumbnail_url.filter(|u| u.starts_with("https://")) })
}

/// Ask Spotify what a link is called and what its cover is. `None` when it
/// does not say (no connection, or a link to nothing).
pub async fn describe(http: &reqwest::Client, link: &Link) -> Option<Meta> {
    let res = http
        .get("https://open.spotify.com/oembed")
        .query(&[("url", link.url())])
        .send()
        .await
        .inspect_err(|e| tracing::debug!("oEmbed: {e}"))
        .ok()?;
    if !res.status().is_success() {
        tracing::debug!("oEmbed answered {}", res.status());
        return None;
    }
    parse_oembed(&res.text().await.ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "37i9dQZF1DX8NTLI2TtZa6";

    #[test]
    fn links_and_uris_are_read_however_they_are_written() {
        let playlist = Link { kind: SourceKind::Playlist, id: ID.into() };
        for text in [
            format!("https://open.spotify.com/playlist/{ID}"),
            format!("https://open.spotify.com/playlist/{ID}?si=0a1b2c3d4e5f"),
            format!("https://open.spotify.com/intl-de/playlist/{ID}?si=abc&pt=x#top"),
            format!("https://open.spotify.com/embed/playlist/{ID}"),
            format!("http://open.spotify.com/user/someone/playlist/{ID}"),
            format!("open.spotify.com/playlist/{ID}/"),
            format!("spotify:playlist:{ID}"),
            format!("spotify:user:someone:playlist:{ID}"),
            format!("  Deep Focus\n https://open.spotify.com/playlist/{ID}?si=abc \n"),
            format!("<https://open.spotify.com/playlist/{ID}>,"),
        ] {
            assert_eq!(parse(&text), Ok(playlist.clone()), "{text}");
        }
        assert_eq!(parse("spotify:album:abc123").unwrap().kind, SourceKind::Album);
        assert_eq!(parse("https://open.spotify.com/artist/0abc").unwrap().kind, SourceKind::Artist);
        assert_eq!(playlist.uri(), format!("spotify:playlist:{ID}"));
        assert_eq!(playlist.url(), format!("https://open.spotify.com/playlist/{ID}"));
        assert_eq!(of_uri(&playlist.uri()), Some(playlist));
        assert_eq!(of_uri("dialedin:liked"), None);
    }

    #[test]
    fn what_cannot_be_a_blocks_music_is_turned_down_in_plain_words() {
        for text in ["", "focus music", "https://example.com/playlist/abc", "https://open.spotify.com/", "spotify:"] {
            assert_eq!(parse(text), Err(NOT_A_LINK.into()), "{text}");
        }
        // A link with no id, or with something in it that is not an id.
        for text in ["https://open.spotify.com/playlist/", "spotify:playlist:a/b", "spotify:album:"] {
            assert_eq!(parse(text), Err(NOT_A_LINK.into()), "{text}");
        }
        for text in [
            "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC?si=abc",
            "spotify:track:4uLU6hMCjMI75M1A2tKUQC",
            "https://open.spotify.com/episode/abc",
            "https://open.spotify.com/collection/tracks",
        ] {
            assert_eq!(parse(text), Err(NOT_MUSIC_FOR_A_BLOCK.into()), "{text}");
        }
        assert_eq!(parse("https://spotify.link/AbCdEf"), Err(SHORT_LINK.into()));
    }

    #[test]
    fn oembed_gives_the_name_and_the_cover() {
        let body = r#"{"html":"<iframe></iframe>","width":456,"height":352,"version":"1.0",
            "provider_name":"Spotify","provider_url":"https://spotify.com","type":"rich",
            "title":" Peaceful Piano ","thumbnail_url":"https://image-cdn-ak.spotifycdn.com/image/ab67","thumbnail_width":300}"#;
        let meta = parse_oembed(body).unwrap();
        assert_eq!(meta.name, "Peaceful Piano");
        assert_eq!(meta.image_url.as_deref(), Some("https://image-cdn-ak.spotifycdn.com/image/ab67"));
        // No cover, or one that is not a web address.
        assert_eq!(parse_oembed(r#"{"title":"X"}"#), Some(Meta { name: "X".into(), image_url: None }));
        assert_eq!(parse_oembed(r#"{"title":"X","thumbnail_url":"javascript:1"}"#).unwrap().image_url, None);
        for body in ["", "not json", "{}", r#"{"title":"  "}"#, r#"{"error":"not found"}"#] {
            assert_eq!(parse_oembed(body), None, "{body}");
        }
    }

    #[test]
    fn a_link_has_a_plain_name_until_spotify_tells_its_own() {
        let s = parse("spotify:album:abc").unwrap().plain_source();
        assert_eq!(
            (s.uri.as_str(), s.name.as_str(), s.subtitle.as_deref()),
            ("spotify:album:abc", "Spotify album", Some("Album"))
        );
    }
}
