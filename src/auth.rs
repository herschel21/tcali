//! OAuth credential handling for the Google Calendar API.
//!
//! All token-file and OAuth side effects are isolated here. `token.json` uses
//! the same layout as Python's google-auth (`token`, `refresh_token`,
//! `expiry`, …), so a token written by the old Python TCALI keeps working.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration as StdDuration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Duration, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Only what TCALI uses, not full control of your calendars (`…/calendar`
/// can also change who a calendar is shared with and delete whole
/// calendars):
/// * `calendar.events`: see, create, change and delete events on your
///   calendars (RSVPs, quick add and search included);
/// * `calendar.calendarlist.readonly`: list your calendars;
/// * `calendar.freebusy`, `calendar.events.freebusy`: when you, and the
///   people and rooms whose calendars you can see, are busy (free time).
///
/// A token from before this (full `…/calendar`) keeps working; signing in
/// again asks only for these.
pub const SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/calendar.events",
    "https://www.googleapis.com/auth/calendar.calendarlist.readonly",
    "https://www.googleapis.com/auth/calendar.freebusy",
    "https://www.googleapis.com/auth/calendar.events.freebusy",
];
const DEFAULT_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
const DEFAULT_AUTH_URI: &str = "https://accounts.google.com/o/oauth2/auth";
/// The only sign-in pages TCALI opens: Google's. `credentials.json` and
/// `token.json` name their own, and the token server receives the sign-in
/// code and the refresh token, so a file pointing elsewhere could hand them
/// to someone else.
const GOOGLE_AUTH_URIS: &[&str] = &[
    DEFAULT_AUTH_URI,
    "https://accounts.google.com/o/oauth2/v2/auth",
];
/// The only token servers TCALI talks to (current and older Google names).
const GOOGLE_TOKEN_URIS: &[&str] = &[
    DEFAULT_TOKEN_URI,
    "https://www.googleapis.com/oauth2/v4/token",
    "https://accounts.google.com/o/oauth2/token",
];
/// How long the browser sign-in may take before giving up.
const LOGIN_TIMEOUT: StdDuration = StdDuration::from_secs(300);
/// Treat a token as expired this long before it really is.
const EXPIRY_SKEW_SECS: i64 = 60;
/// A token server's answer is a few hundred bytes; anything past this is
/// refused rather than read.
const MAX_TOKEN_REPLY_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthError(pub String);

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AuthError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthState {
    Connected,
    Disconnected,
}

/// Where `credentials.json`, `token.json` and the rest live: the app folder.
///
/// `$TCALI_DIR` if set, else the usual place for app settings
/// (`~/.config/tcali`; Windows `%APPDATA%\tcali`). See [`choose_dir`].
#[derive(Debug, Clone)]
pub struct Paths {
    /// The app folder itself.
    pub dir: PathBuf,
    pub credentials: PathBuf,
    pub token: PathBuf,
    /// Which calendars are shown (choices made with `c`).
    pub calendar_prefs: PathBuf,
    /// Hand-edited settings.
    pub settings: PathBuf,
    /// The saved copy of the last-loaded events.
    pub cache: PathBuf,
}

impl Paths {
    pub fn in_dir(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref();
        Paths {
            dir: dir.to_path_buf(),
            credentials: dir.join("credentials.json"),
            token: dir.join("token.json"),
            calendar_prefs: dir.join("calendars.json"),
            settings: dir.join("settings.toml"),
            cache: dir.join("cache.json"),
        }
    }

    /// The app folder, and the folder TCALI was built in if your files are
    /// still there (older versions kept them there; they are no longer
    /// read, so the secrets don't live in a source tree). `None` without a
    /// home folder or `$TCALI_DIR`.
    pub fn locate() -> Option<(Self, Option<PathBuf>)> {
        let set = std::env::var_os("TCALI_DIR")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from);
        let (dir, left_behind) =
            choose_dir(set, standard_dir(), Path::new(env!("CARGO_MANIFEST_DIR")))?;
        Some((Self::in_dir(dir), left_behind))
    }

    /// Create the app folder if it is missing (private to you).
    pub fn create_dir(&self) -> std::io::Result<()> {
        let mut b = fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            b.mode(0o700);
        }
        b.create(&self.dir)
    }

    /// Make the private files owner-only (0600) if they aren't, and say if
    /// the folder itself is open to other users (it is yours to change:
    /// `$TCALI_DIR` may be shared on purpose). Unix only; `None` if all is
    /// well.
    #[cfg(unix)]
    pub fn tighten(&self) -> Option<String> {
        use std::os::unix::fs::PermissionsExt;
        let mut problems = Vec::new();
        for file in [
            &self.credentials,
            &self.token,
            &self.cache,
            &self.calendar_prefs,
            &self.settings,
        ] {
            let Ok(meta) = fs::symlink_metadata(file) else {
                continue;
            };
            if meta.is_file()
                && meta.permissions().mode() & 0o077 != 0
                && restrict_permissions(file).is_err()
            {
                problems.push(format!("{} can be read by other users", file.display()));
            }
        }
        if let Ok(meta) = fs::metadata(&self.dir)
            && meta.permissions().mode() & 0o077 != 0
        {
            problems.push(format!(
                "the app folder {} is open to other users (chmod 700 it)",
                self.dir.display()
            ));
        }
        (!problems.is_empty()).then(|| problems.join("; "))
    }

    #[cfg(not(unix))]
    pub fn tighten(&self) -> Option<String> {
        None
    }
}

/// The usual folder for this app's settings on this system.
pub fn standard_dir() -> Option<PathBuf> {
    let home = || {
        std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("tcali"));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home().map(|h| h.join(".config")))
        .map(|c| c.join("tcali"))
}

/// Pick the app folder: `set` (`$TCALI_DIR`) wins, else the standard folder
/// (`None` if there is neither). The build folder `old`, where older
/// versions kept the files, is never used; it is returned too if your files
/// are still there and not yet in the standard folder, so TCALI can say
/// where to move them.
pub fn choose_dir(
    set: Option<PathBuf>,
    standard: Option<PathBuf>,
    old: &Path,
) -> Option<(PathBuf, Option<PathBuf>)> {
    let has_files =
        |d: &Path| d.join("credentials.json").is_file() || d.join("token.json").is_file();
    if let Some(dir) = set {
        return Some((dir, None));
    }
    let std = standard?;
    let left_behind = (std != old && !has_files(&std) && has_files(old)).then(|| old.to_path_buf());
    Some((std, left_behind))
}

/// What to tell someone whose files are still in the build folder `old`.
pub fn left_behind_notice(old: &Path, dir: &Path) -> String {
    format!(
        "Your TCALI files are in {}, which TCALI no longer reads. Move them to {} \
         (or set TCALI_DIR) to stay signed in.",
        old.display(),
        dir.display()
    )
}

/// Shown / hidden calendar choices (`{"calendar id": true|false}`); empty
/// if the file is missing or unreadable.
pub fn load_calendar_prefs(path: &Path) -> std::collections::BTreeMap<String, bool> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Save the choices atomically and owner-only (they name calendars,
/// often by email address).
pub fn save_calendar_prefs(
    path: &Path,
    prefs: &std::collections::BTreeMap<String, bool>,
) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(prefs).map_err(std::io::Error::other)?;
    write_private(path, (json + "\n").as_bytes())
}

/// google-auth compatible `token.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Token {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default = "default_token_uri")]
    pub token_uri: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    /// UTC, `YYYY-MM-DDTHH:MM:SS[.ffffff]Z`.
    #[serde(default)]
    pub expiry: Option<String>,
    /// Fields we don't use (`account`, `universe_domain`, …), kept on rewrite.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn default_token_uri() -> String {
    DEFAULT_TOKEN_URI.to_string()
}

impl Token {
    pub fn expiry_time(&self) -> Option<NaiveDateTime> {
        parse_expiry(self.expiry.as_deref()?)
    }

    /// No access token, or it expires within the skew window.
    /// A token without an expiry is treated as valid (as google-auth does).
    pub fn is_expired(&self) -> bool {
        if self.token.is_none() {
            return true;
        }
        match self.expiry_time() {
            Some(exp) => exp - Duration::seconds(EXPIRY_SKEW_SECS) <= Utc::now().naive_utc(),
            None => false,
        }
    }

    fn set_expires_in(&mut self, secs: i64) {
        let exp = Utc::now().naive_utc() + Duration::seconds(secs);
        self.expiry = Some(exp.format("%Y-%m-%dT%H:%M:%SZ").to_string());
    }
}

pub fn parse_expiry(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim_end_matches('Z');
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok()
}

pub fn load_token(path: &Path) -> Option<Token> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Write the token atomically, readable by the owner only (0600).
pub fn save_token(path: &Path, token: &Token) -> Result<(), AuthError> {
    let json = serde_json::to_string(token).map_err(|e| AuthError(e.to_string()))?;
    write_private(path, json.as_bytes())
        .map_err(|e| AuthError(format!("could not write {}: {e}", path.display())))
}

/// Write a file only its owner can read (0600), atomically: a new temp
/// file next to it, then a rename.
///
/// The temp file has a random name and is created fresh (`O_EXCL`), so a
/// file or symlink someone planted in the folder is never opened or
/// followed; the rename replaces a symlink at `path` itself, not its target.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut suffix = [0u8; 8];
    getrandom::fill(&mut suffix).map_err(|e| std::io::Error::other(e.to_string()))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(
        ".{name}.{}.tmp",
        suffix
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    let written = f
        .write_all(bytes)
        .and_then(|()| f.sync_all())
        .and_then(|()| restrict_permissions(&tmp))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Cheap auth status for the UI. Never performs network I/O.
///
/// "Connected" means a usable local token exists: an unexpired access token,
/// or a refresh token. A revoked refresh token still reads as connected until
/// the first API call surfaces the real failure.
pub fn auth_state(paths: &Paths) -> AuthState {
    match load_token(&paths.token) {
        Some(t) if !t.is_expired() || t.refresh_token.is_some() => AuthState::Connected,
        _ => AuthState::Disconnected,
    }
}

// -- OAuth client config (credentials.json) ---------------------------------

#[derive(Debug, Clone, Deserialize)]
struct ClientConfig {
    client_id: String,
    #[serde(default)]
    client_secret: String,
    #[serde(default = "default_auth_uri")]
    auth_uri: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
}

fn default_auth_uri() -> String {
    DEFAULT_AUTH_URI.to_string()
}

fn load_client_config(path: &Path) -> Result<ClientConfig, AuthError> {
    let missing = || {
        AuthError(format!(
            "credentials.json not found.\nExpected at: {}\n\
             Download Google OAuth Desktop credentials and place them there, then restart TCALI.",
            path.display()
        ))
    };
    let text = fs::read_to_string(path).map_err(|_| missing())?;
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| AuthError(format!("credentials.json is not valid JSON: {e}")))?;
    let section = root
        .get("installed")
        .or_else(|| root.get("web"))
        .cloned()
        .unwrap_or(root);
    let cfg: ClientConfig = serde_json::from_value(section)
        .map_err(|e| AuthError(format!("credentials.json is not an OAuth client file: {e}")))?;
    if !is_one_of(&cfg.auth_uri, GOOGLE_AUTH_URIS) {
        return Err(AuthError(format!(
            "credentials.json names a sign-in page that isn't Google's ({}). \
             Download the file again from Google Cloud Console.",
            cfg.auth_uri
        )));
    }
    if !is_one_of(&cfg.token_uri, GOOGLE_TOKEN_URIS) {
        return Err(AuthError(format!(
            "credentials.json names a token server that isn't Google's ({}). \
             Download the file again from Google Cloud Console.",
            cfg.token_uri
        )));
    }
    Ok(cfg)
}

/// Is `uri` exactly one of `allowed` (after URL normalization, so case in
/// the host or a default port can't sneak past, and nothing else can)?
fn is_one_of(uri: &str, allowed: &[&str]) -> bool {
    url::Url::parse(uri).is_ok_and(|u| allowed.iter().any(|a| u.as_str() == *a))
}

// -- token acquisition -------------------------------------------------------

/// Outcome of a refresh attempt.
enum RefreshError {
    /// The refresh token is no longer accepted (revoked/expired): sign in again.
    Rejected,
    /// Network or server trouble: report it, keep the token.
    Other(String),
}

/// Return a valid access token, refreshing or running the browser sign-in
/// if needed. Blocking: call from the worker thread, never the UI thread.
///
/// `notify` receives user-facing progress lines (e.g. "open your browser").
/// `token_server` replaces Google's token endpoint (the tests' mock server);
/// `None` in the app, where only Google's are used.
pub fn get_access_token(
    paths: &Paths,
    http: &reqwest::blocking::Client,
    notify: &dyn Fn(&str),
    token_server: Option<&str>,
) -> Result<String, AuthError> {
    if let Some(mut tok) = load_token(&paths.token) {
        if !tok.is_expired()
            && let Some(t) = tok.token.clone()
        {
            return Ok(t);
        }
        if tok.refresh_token.is_some() {
            match refresh(http, &mut tok, token_server) {
                Ok(()) => {
                    save_token(&paths.token, &tok)?;
                    return Ok(tok.token.clone().unwrap_or_default());
                }
                Err(RefreshError::Other(msg)) => {
                    return Err(AuthError(format!("token refresh failed: {msg}")));
                }
                Err(RefreshError::Rejected) => {} // fall through: sign in again
            }
        }
    }
    let cfg = load_client_config(&paths.credentials)?;
    let tok = browser_flow(&cfg, http, notify)?;
    save_token(&paths.token, &tok)?;
    Ok(tok.token.clone().unwrap_or_default())
}

/// Force the next `get_access_token` to refresh (e.g. after an HTTP 401).
pub fn invalidate_access_token(paths: &Paths) {
    if let Some(mut tok) = load_token(&paths.token) {
        tok.expiry = Some("1970-01-01T00:00:00Z".into());
        let _ = save_token(&paths.token, &tok);
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    refresh_token: Option<String>,
    /// What was granted, space-separated (people can untick some).
    #[serde(default)]
    scope: Option<String>,
}

/// The scopes Google granted, or the ones asked for if it doesn't say.
fn granted_scopes(scope: Option<&str>) -> Vec<String> {
    match scope {
        Some(s) if !s.trim().is_empty() => s.split_whitespace().map(str::to_string).collect(),
        _ => SCOPES.iter().map(|s| s.to_string()).collect(),
    }
}

fn refresh(
    http: &reqwest::blocking::Client,
    tok: &mut Token,
    token_server: Option<&str>,
) -> Result<(), RefreshError> {
    let endpoint = match token_server {
        Some(server) => server.to_string(),
        None if is_one_of(&tok.token_uri, GOOGLE_TOKEN_URIS) => tok.token_uri.clone(),
        // Never send the refresh token anywhere else.
        None => {
            return Err(RefreshError::Other(format!(
                "token.json names a token server that isn't Google's ({}); \
                 delete token.json and sign in again",
                tok.token_uri
            )));
        }
    };
    let refresh_token = tok.refresh_token.clone().unwrap_or_default();
    let resp = http
        .post(&endpoint)
        .form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.as_str()),
            ("client_id", tok.client_id.as_str()),
            ("client_secret", tok.client_secret.as_str()),
        ])
        .send()
        .map_err(|e| RefreshError::Other(e.to_string()))?;
    let status = resp.status();
    let body = read_body(resp, MAX_TOKEN_REPLY_BYTES)
        .map_err(|e| RefreshError::Other(format!("token server: {e}")))?;
    if !status.is_success() {
        let err: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        let code = err.get("error").and_then(Value::as_str).unwrap_or("");
        let msg = format!(
            "HTTP {}: {}",
            status.as_u16(),
            if code.is_empty() { &body } else { code }
        );
        return Err(
            if code == "invalid_grant" || code == "unauthorized_client" {
                RefreshError::Rejected
            } else {
                RefreshError::Other(msg)
            },
        );
    }
    let parsed: TokenResponse =
        serde_json::from_str(&body).map_err(|e| RefreshError::Other(e.to_string()))?;
    tok.token = Some(parsed.access_token);
    tok.set_expires_in(parsed.expires_in.unwrap_or(3600));
    if let Some(rt) = parsed.refresh_token {
        tok.refresh_token = Some(rt);
    }
    Ok(())
}

fn random_b64(bytes: usize) -> Result<String, AuthError> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| AuthError(format!("no randomness: {e}")))?;
    Ok(URL_SAFE_NO_PAD.encode(&buf))
}

/// Installed-app OAuth: loopback redirect + PKCE.
fn browser_flow(
    cfg: &ClientConfig,
    http: &reqwest::blocking::Client,
    notify: &dyn Fn(&str),
) -> Result<Token, AuthError> {
    let err = |m: String| AuthError(m);
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| err(format!("cannot listen for OAuth: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| err(e.to_string()))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/");

    let verifier = random_b64(48)?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_b64(16)?;
    let scope = SCOPES.join(" ");
    let auth_url = url::Url::parse_with_params(
        &cfg.auth_uri,
        &[
            ("client_id", cfg.client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", scope.as_str()),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("state", state.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ],
    )
    .map_err(|e| err(format!("bad auth_uri in credentials.json: {e}")))?;

    let opened = crate::system::open_url(auth_url.as_str());
    notify(if opened {
        "Sign in to Google in the browser window that just opened…"
    } else {
        "Could not open a browser for Google sign-in."
    });
    if !opened {
        return Err(err(format!(
            "could not open a browser; visit this URL to sign in: {auth_url}"
        )));
    }

    let code = wait_for_code(&listener, &state)?;

    let resp = http
        .post(&cfg.token_uri)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("client_id", cfg.client_id.as_str()),
            ("client_secret", cfg.client_secret.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .map_err(|e| err(format!("token exchange failed: {e}")))?;
    let status = resp.status();
    let body = read_body(resp, MAX_TOKEN_REPLY_BYTES)
        .map_err(|e| err(format!("token exchange failed: {e}")))?;
    if !status.is_success() {
        return Err(err(format!(
            "token exchange failed: HTTP {}: {body}",
            status.as_u16()
        )));
    }
    let parsed: TokenResponse =
        serde_json::from_str(&body).map_err(|e| err(format!("bad token response: {e}")))?;
    let mut tok = Token {
        token: Some(parsed.access_token),
        refresh_token: parsed.refresh_token,
        token_uri: cfg.token_uri.clone(),
        client_id: cfg.client_id.clone(),
        client_secret: cfg.client_secret.clone(),
        scopes: granted_scopes(parsed.scope.as_deref()),
        expiry: None,
        extra: Map::new(),
    };
    tok.set_expires_in(parsed.expires_in.unwrap_or(3600));
    Ok(tok)
}

/// Accept connections on the loopback listener until the OAuth redirect
/// (`?code=…&state=…`) arrives, or the timeout passes.
fn wait_for_code(listener: &TcpListener, expected_state: &str) -> Result<String, AuthError> {
    listener
        .set_nonblocking(true)
        .map_err(|e| AuthError(e.to_string()))?;
    let deadline = Instant::now() + LOGIN_TIMEOUT;
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(result) = handle_redirect(stream, expected_state) {
                    return result;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(StdDuration::from_millis(100));
            }
            Err(e) => return Err(AuthError(format!("OAuth callback failed: {e}"))),
        }
    }
    Err(AuthError(
        "Google sign-in timed out (no response from the browser).".into(),
    ))
}

/// `None` if this connection was not the redirect (e.g. a favicon request
/// or an empty pre-connect); keep waiting in that case.
fn handle_redirect(
    mut stream: TcpStream,
    expected_state: &str,
) -> Option<Result<String, AuthError>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(StdDuration::from_secs(5)));
    let mut buf = [0u8; 8192];
    let mut req = Vec::new();
    while !req.windows(4).any(|w| w == b"\r\n\r\n") && req.len() < buf.len() {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
    }
    let req = String::from_utf8_lossy(&req);
    let target = req.lines().next()?.split_whitespace().nth(1)?.to_string();
    let parsed = url::Url::parse(&format!("http://localhost{target}")).ok()?;
    let get = |k: &str| {
        parsed
            .query_pairs()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.into_owned())
    };
    let (code, state, error) = (get("code"), get("state"), get("error"));
    // Only Google's redirect carries our `state`. Anything else (a favicon
    // request, another program on this machine guessing the port, a stray
    // `?error=`) is turned away without ending the sign-in.
    let ours = state.is_some_and(|s| same_secret(&s, expected_state));
    if !ours || (code.is_none() && error.is_none()) {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let (page, result) = if let Some(e) = error {
        (
            "Sign-in was cancelled or failed. You can close this window.",
            Err(AuthError(format!("Google sign-in failed: {e}"))),
        )
    } else {
        (
            "TCALI is signed in to Google. You can close this window.",
            Ok(code.unwrap_or_default()),
        )
    };
    let html = format!("<!DOCTYPE html><html><body><p>{page}</p></body></html>");
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    Some(result)
}

/// A reply's body as text, refused if it is over `limit` bytes: by its
/// `Content-Length` before reading, else as soon as the read passes the
/// limit (so an oversized reply is never held in memory whole).
pub fn read_body(resp: reqwest::blocking::Response, limit: u64) -> Result<String, String> {
    let too_large = || {
        format!(
            "the answer was too large (over {} MB)",
            limit.div_ceil(1024 * 1024)
        )
    };
    if resp.content_length().is_some_and(|n| n > limit) {
        return Err(too_large());
    }
    let mut buf = Vec::new();
    resp.take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > limit {
        return Err(too_large());
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Compare secrets in time that doesn't depend on where they differ.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tcali-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn app_folder() {
        let root = temp_dir("app-folder");
        let (std, old, set) = (root.join("std"), root.join("old"), root.join("set"));
        fs::create_dir_all(&old).unwrap();
        let pick = |set: Option<&PathBuf>| choose_dir(set.cloned(), Some(std.clone()), &old);

        // A fresh install: the standard folder (TCALI_DIR still wins).
        assert_eq!(pick(None), Some((std.clone(), None)));
        assert_eq!(pick(Some(&set)), Some((set.clone(), None)));
        // Files in the build folder from an older version: never used (the
        // secrets would live in a source tree), only pointed out.
        fs::write(old.join("token.json"), "{}").unwrap();
        assert_eq!(pick(None), Some((std.clone(), Some(old.clone()))));
        assert_eq!(pick(Some(&set)), Some((set.clone(), None)));
        // Once they're moved, nothing to say.
        fs::create_dir_all(&std).unwrap();
        fs::write(std.join("credentials.json"), "{}").unwrap();
        assert_eq!(pick(None), Some((std.clone(), None)));
        // No home folder and no TCALI_DIR: no folder (not the build folder).
        assert_eq!(choose_dir(None, None, &old), None);
        assert_eq!(
            choose_dir(Some(set.clone()), None, &old),
            Some((set.clone(), None))
        );

        let paths = Paths::in_dir(root.join("new/tcali"));
        paths.create_dir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&paths.dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_python_google_auth_token() {
        let json = r#"{"token":"at","refresh_token":"rt","token_uri":"https://oauth2.googleapis.com/token",
            "client_id":"cid","client_secret":"cs","scopes":["https://www.googleapis.com/auth/calendar"],
            "universe_domain":"googleapis.com","account":"","expiry":"2026-10-17T17:25:05Z"}"#;
        let t: Token = serde_json::from_str(json).unwrap();
        assert_eq!(t.refresh_token.as_deref(), Some("rt"));
        assert!(t.is_expired());
        // Unknown fields survive a rewrite.
        let back: Value = serde_json::to_value(&t).unwrap();
        assert_eq!(back["universe_domain"], "googleapis.com");
        assert_eq!(back["expiry"], "2026-10-17T17:25:05Z");
    }

    #[test]
    fn expiry_formats() {
        assert!(parse_expiry("2026-10-17T17:25:05Z").is_some());
        assert!(parse_expiry("2026-10-17T17:25:05.123456Z").is_some());
        assert!(parse_expiry("nope").is_none());
        let mut t = Token {
            token: Some("x".into()),
            ..Default::default()
        };
        t.set_expires_in(3600);
        assert!(!t.is_expired());
        t.set_expires_in(30); // inside the skew window
        assert!(t.is_expired());
    }

    #[test]
    fn auth_state_is_file_based() {
        let dir = temp_dir("state");
        let paths = Paths::in_dir(&dir);
        assert_eq!(auth_state(&paths), AuthState::Disconnected);
        fs::write(&paths.token, "not json").unwrap();
        assert_eq!(auth_state(&paths), AuthState::Disconnected);
        // Expired access token but a refresh token: connected (no network check).
        let t = Token {
            token: Some("a".into()),
            refresh_token: Some("r".into()),
            expiry: Some("2000-01-01T00:00:00Z".into()),
            ..Default::default()
        };
        save_token(&paths.token, &t).unwrap();
        assert_eq!(auth_state(&paths), AuthState::Connected);
        let t = Token {
            refresh_token: None,
            ..t
        };
        save_token(&paths.token, &t).unwrap();
        assert_eq!(auth_state(&paths), AuthState::Disconnected);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn calendar_prefs_round_trip() {
        let dir = temp_dir("prefs");
        let paths = Paths::in_dir(&dir);
        assert!(
            load_calendar_prefs(&paths.calendar_prefs).is_empty(),
            "missing file"
        );
        let mut prefs = std::collections::BTreeMap::new();
        prefs.insert("team#x@group.calendar.google.com".to_string(), false);
        prefs.insert("me@example.com".to_string(), true);
        save_calendar_prefs(&paths.calendar_prefs, &prefs).unwrap();
        assert_eq!(load_calendar_prefs(&paths.calendar_prefs), prefs);
        std::fs::write(&paths.calendar_prefs, "not json").unwrap();
        assert!(
            load_calendar_prefs(&paths.calendar_prefs).is_empty(),
            "corrupt file"
        );
    }

    #[test]
    fn token_saved_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("perms");
        let path = dir.join("token.json");
        fs::write(&path, "{}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o664)).unwrap();
        save_token(&path, &Token::default()).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_writes_never_follow_planted_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("planted");
        let path = dir.join("token.json");
        // The temp names older versions used, planted as symlinks to a file
        // someone else could read: never opened.
        let bait = dir.join("bait");
        fs::write(&bait, "").unwrap();
        for old_tmp in ["token.json.tmp", "token.json.json.tmp"] {
            std::os::unix::fs::symlink(&bait, dir.join(old_tmp)).unwrap();
        }
        // A symlink at the file itself is replaced, not written through.
        std::os::unix::fs::symlink(&bait, &path).unwrap();
        write_private(&path, b"secret").unwrap();
        assert_eq!(fs::read_to_string(&bait).unwrap(), "", "bait untouched");
        let meta = fs::symlink_metadata(&path).unwrap();
        assert!(meta.is_file(), "a real file now");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&path).unwrap(), "secret");
        // No temp files left behind.
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(".token.json"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn settings_files_are_written_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("owner-only");
        let paths = Paths::in_dir(&dir);
        save_calendar_prefs(&paths.calendar_prefs, &Default::default()).unwrap();
        crate::settings::save_group(&paths.settings, "team", &["a@example.com".into()]).unwrap();
        for file in [&paths.calendar_prefs, &paths.settings] {
            let mode = fs::metadata(file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{}", file.display());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn tighten_fixes_files_and_names_an_open_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("tighten");
        let paths = Paths::in_dir(&dir);
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(paths.tighten(), None, "an empty private folder is fine");
        // Loose files, as a downloaded credentials.json often is.
        fs::write(&paths.credentials, "{}").unwrap();
        fs::write(&paths.token, "{}").unwrap();
        fs::set_permissions(&paths.credentials, fs::Permissions::from_mode(0o664)).unwrap();
        fs::set_permissions(&paths.token, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(paths.tighten(), None, "fixed quietly");
        assert_eq!(mode(&paths.credentials), 0o600);
        assert_eq!(mode(&paths.token), 0o600);
        // An open folder is yours to change: named, left alone.
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o775)).unwrap();
        let warning = paths.tighten().unwrap();
        assert!(warning.contains("open to other users"), "{warning}");
        assert_eq!(mode(&dir), 0o775);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_google_oauth_servers() {
        let dir = temp_dir("pinned");
        let path = dir.join("credentials.json");
        let load = |auth: &str, token: &str| {
            let cfg = json_cfg(auth, token);
            fs::write(&path, cfg).unwrap();
            load_client_config(&path)
        };
        fn json_cfg(auth: &str, token: &str) -> String {
            serde_json::json!({"installed": {"client_id": "c", "client_secret": "s",
                "auth_uri": auth, "token_uri": token}})
            .to_string()
        }
        let g_auth = "https://accounts.google.com/o/oauth2/auth";
        let g_token = "https://oauth2.googleapis.com/token";
        assert!(load(g_auth, g_token).is_ok());
        assert!(load("https://accounts.google.com/o/oauth2/v2/auth", g_token).is_ok());
        assert!(load(g_auth, "https://www.googleapis.com/oauth2/v4/token").is_ok());
        assert!(load("https://ACCOUNTS.google.com:443/o/oauth2/auth", g_token).is_ok());
        for token in [
            "https://attacker.example/token",
            "http://oauth2.googleapis.com/token",
            "https://oauth2.googleapis.com.attacker.example/token",
            "https://oauth2.googleapis.com/token?x=1",
            "https://user@oauth2.googleapis.com/token",
            "https://oauth2.googleapis.com:8443/token",
        ] {
            let e = load(g_auth, token).unwrap_err();
            assert!(
                e.0.contains("token server that isn't Google's"),
                "{token}: {e}"
            );
        }
        let e = load("https://attacker.example/auth", g_token).unwrap_err();
        assert!(e.0.contains("sign-in page that isn't Google's"), "{e}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refresh_token_is_never_sent_to_another_server() {
        // A listener standing in for the attacker: it must never be called.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut tok = Token {
            refresh_token: Some("rt".into()),
            token_uri: format!("http://{}/token", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let http = reqwest::blocking::Client::new();
        match refresh(&http, &mut tok, None) {
            Err(RefreshError::Other(m)) => assert!(m.contains("isn't Google's"), "{m}"),
            _ => panic!("refused"),
        }
        assert!(listener.accept().is_err(), "nothing connected");
    }

    #[test]
    fn asks_only_for_what_tcali_uses() {
        // Never full control (sharing, deleting calendars) again.
        assert!(!SCOPES.contains(&"https://www.googleapis.com/auth/calendar"));
        for s in SCOPES {
            assert!(
                s.starts_with("https://www.googleapis.com/auth/calendar."),
                "{s}"
            );
            assert!(!s.contains("acls") && !s.ends_with(".calendars"), "{s}");
        }
        // What Google says it granted is what is saved.
        assert_eq!(
            granted_scopes(Some("https://www.googleapis.com/auth/calendar.events  x")),
            ["https://www.googleapis.com/auth/calendar.events", "x"]
        );
        assert_eq!(granted_scopes(None).len(), SCOPES.len());
        assert_eq!(granted_scopes(Some(" ")).len(), SCOPES.len());
    }

    #[test]
    fn oversized_replies_are_refused_while_reading() {
        // A server that sends no Content-Length, so the limit has to hold
        // while reading, then one that announces its size up front.
        fn serve(head: &'static str, body_len: usize) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                let (mut s, _) = listener.accept().unwrap();
                let mut req = [0u8; 1024];
                let _ = s.read(&mut req);
                let head = head.replace("{len}", &body_len.to_string());
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&vec![b'x'; body_len]);
            });
            format!("http://{addr}/")
        }
        let http = reqwest::blocking::Client::new();
        let get = |url: String, limit| read_body(http.get(url).send().unwrap(), limit);
        let streamed = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
        let sized = "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n";
        assert_eq!(get(serve(streamed, 500), 1000).unwrap().len(), 500);
        assert_eq!(get(serve(streamed, 1000), 1000).unwrap().len(), 1000);
        let e = get(serve(streamed, 5000), 1000).unwrap_err();
        assert!(e.contains("too large"), "{e}");
        let e = get(serve(sized, 5000), 1000).unwrap_err();
        assert!(e.contains("too large"), "{e}");
    }

    #[test]
    fn missing_credentials_message() {
        let dir = temp_dir("creds");
        let e = load_client_config(&dir.join("credentials.json")).unwrap_err();
        assert!(e.0.starts_with("credentials.json not found"));
        fs::write(
            dir.join("credentials.json"),
            r#"{"installed":{"client_id":"c","client_secret":"s"}}"#,
        )
        .unwrap();
        let cfg = load_client_config(&dir.join("credentials.json")).unwrap();
        assert_eq!(cfg.client_id, "c");
        assert_eq!(cfg.token_uri, DEFAULT_TOKEN_URI);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn redirect_parsing() {
        use std::net::TcpStream;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            // A stray favicon request; another program on this machine
            // trying to end the sign-in or slip in its own code (no or the
            // wrong state); then the real redirect.
            for path in [
                "/favicon.ico",
                "/?error=access_denied",
                "/?state=WRONG&error=access_denied",
                "/?state=WRONG&code=EVIL",
                "/?code=EVIL",
                "/?state=S&code=C0DE",
            ] {
                let mut s = TcpStream::connect(addr).unwrap();
                write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut out = String::new();
                let _ = s.read_to_string(&mut out);
            }
        });
        assert_eq!(wait_for_code(&listener, "S").unwrap(), "C0DE");
        client.join().unwrap();
    }

    #[test]
    fn google_error_with_our_state_ends_the_sign_in() {
        use std::net::TcpStream;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            write!(s, "GET /?state=S&error=access_denied HTTP/1.1\r\n\r\n").unwrap();
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
        });
        let e = wait_for_code(&listener, "S").unwrap_err();
        assert_eq!(e.0, "Google sign-in failed: access_denied");
        client.join().unwrap();
        assert!(same_secret("abc", "abc"));
        assert!(!same_secret("abc", "abd") && !same_secret("abc", "ab"));
    }
}
