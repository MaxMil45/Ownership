//! Local-only authentication, Host/Origin checks, OS-random tokens, and single-use login codes.

use super::handlers::Shared;
use super::http::{app_file, content_type, has_control_byte, query_params, Request, Response};
use super::{APP_CSP, COOKIE, MAX_FILE, MAX_LOGIN_CODES};
use oe_alerts::render::json_string;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub port: u16,
    pub token: String,
    /// Web origins allowed besides browser extensions, exactly as sent.
    pub allowed_origins: Vec<String>,
    /// The built web app to serve, if any.
    pub app_dir: Option<PathBuf>,
    /// Opens `/login` for this run (32 hex characters).
    pub login_code: String,
    /// The cookie value `/login` sets, for this run only (64 hex
    /// characters). Never the token: browsers send a 127.0.0.1 cookie to
    /// every port on this computer, so another local web server could see
    /// it, and it must be worthless once this run of `oe serve` stops.
    pub session: String,
}

/// What to do with a request before routing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// A CORS preflight from an allowed origin.
    Preflight(String),
    /// Route it; CORS headers for this origin, if it sent one.
    Handle(Option<String>),
    /// A page or file of the web app, or the login link: no token needed.
    App,
    Reject(u16, &'static str),
}

/// Equal in time whatever the content (the token compare).
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// The app's own origins (the pages `oe serve` serves itself).
fn own_origin(origin: &str, cfg: &Config) -> bool {
    origin == format!("http://127.0.0.1:{}", cfg.port)
        || origin == format!("http://localhost:{}", cfg.port)
}

/// The session value from the `oe_session` cookie, if the request sent one.
fn cookie_token(req: &Request) -> Option<&str> {
    req.header("cookie")?
        .split(';')
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.trim())
}

fn is_chrome_ext_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

fn is_moz_ext_id(id: &str) -> bool {
    let b = id.as_bytes();
    b.len() == 36
        && b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, &c)| matches!(i, 8 | 13 | 18 | 23) || matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn origin_allowed(origin: &str, cfg: &Config) -> bool {
    if has_control_byte(origin) {
        return false;
    }
    let is_extension = origin
        .strip_prefix("chrome-extension://")
        .is_some_and(is_chrome_ext_id)
        || origin
            .strip_prefix("moz-extension://")
            .is_some_and(is_moz_ext_id);
    is_extension || cfg.allowed_origins.iter().any(|o| o == origin)
}

pub fn check(req: &Request, cfg: &Config) -> Decision {
    let host_ok = req.header("host").is_some_and(|h| {
        h.eq_ignore_ascii_case(&format!("127.0.0.1:{}", cfg.port))
            || h.eq_ignore_ascii_case(&format!("localhost:{}", cfg.port))
    });
    if !host_ok {
        return Decision::Reject(403, "the Host header must be 127.0.0.1:<port>");
    }
    // The app's own pages send their origin on POST; they need no CORS.
    let same_origin = match req.header("origin") {
        None => true,
        Some(o) => own_origin(o, cfg),
    };
    let origin = match req.header("origin") {
        Some(o) if own_origin(o, cfg) => None,
        Some(o) if origin_allowed(o, cfg) => Some(o.to_string()),
        Some(_) => return Decision::Reject(403, "this origin may not use the API"),
        None => None,
    };
    if !req.path.starts_with("/v1/") && req.method != "OPTIONS" {
        if req.method != "GET" {
            return Decision::Reject(405, "method not allowed");
        }
        if cfg.app_dir.is_none() && req.path != "/login" {
            return Decision::Reject(
                404,
                "no web app is served (build it in web/ and start oe serve again)",
            );
        }
        return Decision::App;
    }
    if req.method == "OPTIONS" {
        return match origin {
            Some(o) => Decision::Preflight(o),
            None => Decision::Reject(400, "a preflight needs an Origin"),
        };
    }
    if req.method == "GET" && req.path == "/v1/health" {
        return Decision::Handle(origin);
    }
    let bearer_ok = req
        .header("authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| same(t.trim(), &cfg.token));
    // The cookie counts only for the app's own pages (SameSite=Strict keeps
    // other sites from sending it; this keeps extensions from using it).
    // A browser says how a request came about: "same-origin" (the app's own
    // page) or "none" (typed in the address bar). "same-site" is another port
    // on 127.0.0.1 (a local dev server or page) and "cross-site" another site;
    // the cookie is not theirs to use even though SameSite=Strict sends it.
    let fetch_ok = req
        .header("sec-fetch-site")
        .is_none_or(|s| s == "same-origin" || s == "none");
    let cookie_ok =
        same_origin && fetch_ok && cookie_token(req).is_some_and(|t| same(t, &cfg.session));
    let token_ok = bearer_ok || cookie_ok;
    if !token_ok {
        return Decision::Reject(401, "missing or wrong token (see `oe serve`)");
    }
    Decision::Handle(origin)
}

/// A 64-character hex token from the operating system CSPRNG (`getrandom`).
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("OS CSPRNG unavailable");
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub(crate) fn is_token(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn load_or_make_token(path: &Path, renew: bool) -> Result<String, String> {
    if !renew {
        if let Ok(t) = std::fs::read_to_string(path) {
            if is_token(t.trim()) {
                return Ok(t.trim().to_string());
            }
        }
    }
    let t = new_token();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        f.write_all(format!("{t}\n").as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, format!("{t}\n")).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(t)
}

/// the caller adds after it (`#/search?q=...`) survives the redirect.
pub(crate) fn app_link(shared: &Shared) -> Response {
    if shared.cfg.app_dir.is_none() {
        return Response::error(404, "no web app is served");
    }
    let code = new_token()[..32].to_string();
    let mut codes = shared.login_codes.lock().unwrap_or_else(|e| e.into_inner());
    while codes.len() >= MAX_LOGIN_CODES {
        codes.remove(0);
    }
    codes.push(code.clone());
    Response::json(
        200,
        format!(
            "{{\"login\":{}}}",
            json_string(&format!("/login?code={code}"))
        ),
    )
}

/// Consumes a single-use login code if it matches one of the active codes.
fn consume_login_code(codes: &Mutex<Vec<String>>, candidate: &str) -> bool {
    let mut guard = codes.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = guard.iter().position(|c| same(candidate, c)) {
        guard.swap_remove(pos);
        true
    } else {
        false
    }
}

/// A page or file of the web app, or the login link.
pub(crate) fn app_response(
    req: &Request,
    cfg: &Config,
    login_codes: &Mutex<Vec<String>>,
) -> Response {
    if req.path == "/login" {
        let code = query_params(&req.query)
            .ok()
            .and_then(|p| p.get("code").cloned())
            .unwrap_or_default();
        if !consume_login_code(login_codes, &code) {
            return Response::text(
                403,
                "This login link is old, already used, or wrong. Use the one the oe serve window printed.",
            );
        }
        return Response::text(303, "signed in")
            .with("Location", "/".into())
            .with(
                "Set-Cookie",
                format!(
                    "{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/",
                    cfg.session
                ),
            );
    }
    let Some(root) = &cfg.app_dir else {
        return Response::text(404, "no web app is served");
    };
    let Some(file) = app_file(root, &req.path) else {
        return Response::text(404, "not found");
    };
    match std::fs::metadata(&file) {
        Ok(m) if m.len() <= MAX_FILE => {}
        _ => return Response::text(404, "not found"),
    }
    let Ok(body) = std::fs::read(&file) else {
        return Response::text(404, "not found");
    };
    let ct = content_type(&file);
    let mut r = Response {
        status: 200,
        content_type: ct,
        body,
        headers: Vec::new(),
    };
    if req.path.starts_with("/assets/") {
        // Vite names these by their content: a new build gets new names.
        r = r.with(
            "Cache-Control",
            "public, max-age=31536000, immutable".into(),
        );
    }
    if ct.starts_with("text/html") {
        r = r
            .with("Content-Security-Policy", APP_CSP.into())
            .with("X-Frame-Options", "DENY".into())
            .with("Referrer-Policy", "no-referrer".into());
    }
    r
}
