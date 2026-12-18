//! Signing in: OAuth 2.0 Authorization Code with PKCE.
//!
//! dialedin is a public client, so there is no client secret anywhere. The flow:
//! 1. Open the system browser at Spotify's authorize page.
//! 2. Spotify redirects to `http://127.0.0.1:<port>/callback` where a
//!    one-shot listener inside the app picks up the code.
//! 3. The code plus the PKCE verifier are exchanged for tokens.
//!
//! Spotify requires loopback redirects to use the IP literal (not
//! `localhost`), and with PKCE it accepts any port as long as the path matches
//! a registered loopback URI. So if the preferred port is busy, any free port
//! works.

use super::SpotifyError;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const AUTHORIZE_URL: &str = "https://accounts.spotify.com/authorize";
pub const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
pub const DEFAULT_PORT: u16 = 8888;
pub const CALLBACK_PATH: &str = "/callback";

/// Only what the app uses: read and control playback, read the library.
pub const SCOPES: &[&str] = &[
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-currently-playing",
    "playlist-read-private",
    "playlist-read-collaborative",
    "user-library-read",
    "user-follow-read",
];

pub fn redirect_uri(port: u16) -> String {
    format!("http://127.0.0.1:{port}{CALLBACK_PATH}")
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum AuthError {
    #[error("Could not listen for the sign-in callback: {0}")]
    Bind(String),
    #[error("Spotify sign-in was cancelled or denied: {0}")]
    Denied(String),
    #[error("Timed out waiting for the Spotify sign-in.")]
    Timeout,
    #[error("The sign-in response did not match this request.")]
    StateMismatch,
    #[error("Spotify rejected the sign-in: {0}")]
    Rejected(String),
    #[error("Could not reach Spotify: {0}")]
    Network(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    pub expires_at_ms: i64,
    #[serde(default)]
    pub scope: String,
}

#[derive(Clone, Debug)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

impl Pkce {
    pub fn generate() -> Self {
        let verifier = URL_SAFE_NO_PAD.encode(crate::util::secure_bytes(64));
        let state = URL_SAFE_NO_PAD.encode(crate::util::secure_bytes(16));
        Pkce { challenge: challenge_for(&verifier), verifier, state }
    }
}

/// `BASE64URL(SHA256(verifier))`, per RFC 7636.
pub fn challenge_for(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub fn authorize_url(client_id: &str, redirect: &str, pkce: &Pkce) -> String {
    let mut url = url::Url::parse(AUTHORIZE_URL).expect("static url");
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", redirect)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("state", &pkce.state)
        .append_pair("scope", &SCOPES.join(" "));
    url.to_string()
}

/// A sign-in in progress: the listener is bound and the URL is ready to open.
pub struct Login {
    pub url: String,
    pub redirect: String,
    client_id: String,
    pkce: Pkce,
    listener: TcpListener,
}

pub async fn begin_login(client_id: &str, preferred_port: u16) -> Result<Login, AuthError> {
    let listener = match TcpListener::bind(("127.0.0.1", preferred_port)).await {
        Ok(l) => l,
        Err(_) => TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| AuthError::Bind(e.to_string()))?,
    };
    let port = listener.local_addr().map_err(|e| AuthError::Bind(e.to_string()))?.port();
    let redirect = redirect_uri(port);
    let pkce = Pkce::generate();
    Ok(Login {
        url: authorize_url(client_id, &redirect, &pkce),
        redirect,
        client_id: client_id.to_string(),
        pkce,
        listener,
    })
}

impl Login {
    /// Wait for the browser to come back, then trade the code for tokens.
    pub async fn finish(self, http: &reqwest::Client, timeout: Duration, now_ms: i64) -> Result<Tokens, AuthError> {
        let code = tokio::time::timeout(timeout, wait_for_code(&self.listener, &self.pkce.state))
            .await
            .map_err(|_| AuthError::Timeout)??;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", self.redirect.as_str()),
            ("client_id", self.client_id.as_str()),
            ("code_verifier", self.pkce.verifier.as_str()),
        ];
        token_request(http, &form, None, now_ms).await
    }
}

pub async fn refresh(
    http: &reqwest::Client,
    client_id: &str,
    refresh_token: &str,
    now_ms: i64,
) -> Result<Tokens, AuthError> {
    let form = [("grant_type", "refresh_token"), ("refresh_token", refresh_token), ("client_id", client_id)];
    token_request(http, &form, Some(refresh_token), now_ms).await
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    scope: Option<String>,
}

async fn token_request(
    http: &reqwest::Client,
    form: &[(&str, &str)],
    old_refresh: Option<&str>,
    now_ms: i64,
) -> Result<Tokens, AuthError> {
    let resp = http.post(TOKEN_URL).form(form).send().await.map_err(|e| AuthError::Network(e.to_string()))?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| AuthError::Network(e.to_string()))?;
    if !status.is_success() {
        return Err(refusal(status.as_u16(), &body));
    }
    parse_tokens(&body, old_refresh, now_ms)
}

/// Spotify says no to a sign-in with 400 or 401 (RFC 6749, section 5.2).
/// Any other status is Spotify in trouble, and the sign-in still stands.
fn refusal(status: u16, body: &str) -> AuthError {
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error_description").or_else(|| v.get("error")).and_then(|d| d.as_str()).map(str::to_string)
        })
        .unwrap_or_else(|| format!("HTTP {status}"));
    match status {
        400 | 401 => AuthError::Rejected(detail),
        _ => AuthError::Network(detail),
    }
}

pub fn parse_tokens(body: &str, old_refresh: Option<&str>, now_ms: i64) -> Result<Tokens, AuthError> {
    let t: TokenResponse = serde_json::from_str(body).map_err(|e| AuthError::Network(e.to_string()))?;
    Ok(Tokens {
        access_token: t.access_token,
        // Spotify only sometimes rotates the refresh token.
        refresh_token: t.refresh_token.or_else(|| old_refresh.map(str::to_string)),
        expires_at_ms: now_ms + t.expires_in.unwrap_or(3600) * 1000,
        scope: t.scope.unwrap_or_default(),
    })
}

/// Serve the loopback callback until a request with the right state arrives.
/// Each connection is handled on its own task, so a browser's idle
/// speculative connection cannot hold up the real redirect.
async fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String, AuthError> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<String, AuthError>>(4);
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (sock, _) = accepted.map_err(|e| AuthError::Bind(e.to_string()))?;
                let tx = tx.clone();
                let state = state.to_string();
                tokio::spawn(async move {
                    if let Some(outcome) = serve_one(sock, &state).await {
                        let _ = tx.send(outcome).await;
                    }
                });
            }
            Some(outcome) = rx.recv() => return outcome,
        }
    }
}

/// Answer one HTTP request. Returns the sign-in outcome if this was the
/// callback (and its state matched), `None` for anything else.
async fn serve_one(mut sock: tokio::net::TcpStream, state: &str) -> Option<Result<String, AuthError>> {
    let mut buf = vec![0u8; 8192];
    let n = match tokio::time::timeout(Duration::from_secs(10), sock.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => n,
        _ => return None,
    };
    let head = String::from_utf8_lossy(&buf[..n]);
    let target = head.split_whitespace().nth(1).unwrap_or("/").to_string();
    let outcome = parse_callback(&target, state);
    let (status, title, text) = match &outcome {
        None => ("404 Not Found", "dialedin", "Nothing here."),
        Some(Ok(_)) => ("200 OK", "dialedin is connected", "You can close this tab and go back to dialedin."),
        Some(Err(AuthError::StateMismatch)) => {
            ("400 Bad Request", "Sign-in did not match", "Start the sign-in again from dialedin.")
        }
        Some(Err(_)) => ("200 OK", "Sign-in cancelled", "Nothing was connected. You can close this tab."),
    };
    let html = page(title, text);
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{html}",
        html.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
    match outcome {
        Some(Err(AuthError::StateMismatch)) | None => None,
        other => other,
    }
}

/// `None` when the request is not the callback at all (favicon and friends).
pub fn parse_callback(target: &str, state: &str) -> Option<Result<String, AuthError>> {
    let url = url::Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    if url.path() != CALLBACK_PATH {
        return None;
    }
    let get = |k: &str| url.query_pairs().find(|(q, _)| q == k).map(|(_, v)| v.into_owned());
    if get("state").as_deref() != Some(state) {
        return Some(Err(AuthError::StateMismatch));
    }
    if let Some(err) = get("error") {
        return Some(Err(AuthError::Denied(err)));
    }
    match get("code") {
        Some(code) if !code.is_empty() => Some(Ok(code)),
        _ => Some(Err(AuthError::Denied("no code in the response".into()))),
    }
}

fn page(title: &str, text: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title><style>\
         html,body{{height:100%;margin:0}}body{{display:grid;place-items:center;background:#141413;color:#faf9f5;\
         font:16px -apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif}}main{{text-align:center}}\
         h1{{font-weight:500;font-size:22px;margin:0 0 8px}}p{{color:#9c9a92;margin:0}}</style></head>\
         <body><main><h1>{title}</h1><p>{text}</p></main></body></html>"
    )
}

/// Holds the tokens and refreshes them shortly before they expire.
pub struct TokenSource {
    client_id: String,
    http: reqwest::Client,
    tokens: tokio::sync::Mutex<Tokens>,
    on_change: Box<dyn Fn(&Tokens) + Send + Sync>,
}

impl TokenSource {
    pub fn new(
        client_id: String,
        http: reqwest::Client,
        tokens: Tokens,
        on_change: impl Fn(&Tokens) + Send + Sync + 'static,
    ) -> Self {
        TokenSource { client_id, http, tokens: tokio::sync::Mutex::new(tokens), on_change: Box::new(on_change) }
    }

    pub async fn access_token(&self) -> Result<String, SpotifyError> {
        let mut t = self.tokens.lock().await;
        if t.expires_at_ms - crate::clock::wall_ms() < 60_000 {
            self.refresh_locked(&mut t).await?;
        }
        Ok(t.access_token.clone())
    }

    /// Called after a 401: the token was revoked or expired early.
    pub async fn force_refresh(&self) -> Result<(), SpotifyError> {
        let mut t = self.tokens.lock().await;
        self.refresh_locked(&mut t).await
    }

    async fn refresh_locked(&self, t: &mut Tokens) -> Result<(), SpotifyError> {
        let Some(rt) = t.refresh_token.clone() else { return Err(SpotifyError::Unauthorized) };
        match refresh(&self.http, &self.client_id, &rt, crate::clock::wall_ms()).await {
            Ok(new) => {
                *t = new;
                (self.on_change)(t);
                Ok(())
            }
            Err(AuthError::Network(e)) => Err(SpotifyError::Network(e)),
            Err(_) => Err(SpotifyError::Unauthorized),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_the_rfc_7636_example() {
        // Appendix B of RFC 7636.
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let p = Pkce::generate();
        assert!(p.verifier.len() >= 43 && p.verifier.len() <= 128);
        assert_ne!(p.verifier, Pkce::generate().verifier);
    }

    #[test]
    fn authorize_url_carries_every_parameter() {
        let p = Pkce { verifier: "v".into(), challenge: "ch".into(), state: "st".into() };
        let u = url::Url::parse(&authorize_url("abc", &redirect_uri(8888), &p)).unwrap();
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], "abc");
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:8888/callback");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], "ch");
        assert_eq!(q["state"], "st");
        assert!(q["scope"].contains("user-modify-playback-state"));
        assert!(!q["scope"].contains("streaming"));
    }

    #[test]
    fn callback_parsing_checks_state_and_errors() {
        assert_eq!(parse_callback("/favicon.ico", "s"), None);
        assert_eq!(parse_callback("/callback?code=abc&state=s", "s"), Some(Ok("abc".into())));
        assert_eq!(parse_callback("/callback?code=abc&state=x", "s"), Some(Err(AuthError::StateMismatch)));
        assert_eq!(
            parse_callback("/callback?error=access_denied&state=s", "s"),
            Some(Err(AuthError::Denied("access_denied".into())))
        );
    }

    #[test]
    fn refresh_keeps_the_old_refresh_token_when_none_is_returned() {
        let t = parse_tokens(
            r#"{"access_token":"a","token_type":"Bearer","expires_in":3600,"scope":"x"}"#,
            Some("old"),
            1000,
        )
        .unwrap();
        assert_eq!(t.refresh_token.as_deref(), Some("old"));
        assert_eq!(t.expires_at_ms, 3_601_000);
        let t = parse_tokens(r#"{"access_token":"a","expires_in":10,"refresh_token":"new"}"#, Some("old"), 0).unwrap();
        assert_eq!(t.refresh_token.as_deref(), Some("new"));
    }

    #[test]
    fn only_a_plain_no_from_spotify_ends_the_sign_in() {
        let no = r#"{"error":"invalid_grant","error_description":"Refresh token revoked"}"#;
        assert_eq!(refusal(400, no), AuthError::Rejected("Refresh token revoked".into()));
        assert_eq!(refusal(401, r#"{"error":"invalid_client"}"#), AuthError::Rejected("invalid_client".into()));
        assert_eq!(refusal(503, "<html>Service Unavailable</html>"), AuthError::Network("HTTP 503".into()));
        assert_eq!(refusal(429, ""), AuthError::Network("HTTP 429".into()));
        assert!(matches!(parse_tokens("<html>", Some("old"), 0), Err(AuthError::Network(_))));
    }

    #[tokio::test]
    async fn loopback_listener_returns_the_code() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move { wait_for_code(&listener, "st8").await });
        for path in ["/favicon.ico", "/callback?code=zzz&state=wrong", "/callback?code=the-code&state=st8"] {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            assert!(out.starts_with("HTTP/1.1 "));
        }
        assert_eq!(server.await.unwrap(), Ok("the-code".to_string()));
    }
}
