//! `oe serve`: the ledger as a small JSON API on this computer only, for the
//! browser extension and the local app (ADR 0010, 1, option A).
//!
//! * Bound to 127.0.0.1, never another address. The one exception is
//!   `--container`, which works only inside a Docker or Podman container: it
//!   listens on the container's own network so the published port can reach
//!   it, and `docker/compose.yaml` publishes that port on the host's 127.0.0.1
//!   alone. The `Host` check below still applies.
//! * Every endpoint except `GET /v1/health` needs `Authorization: Bearer
//!   <token>`. The token is made once, kept in `data/serve/token.txt` and
//!   printed at start; `--new-token` replaces it.
//! * The `Host` header must name 127.0.0.1 or localhost with the port (a web
//!   page cannot reach the server through a DNS name that points here).
//! * A request with an `Origin` header is refused unless the origin is a
//!   browser extension (`chrome-extension://...`) or was given with
//!   `--allow-origin` (for the local app's development server). Only those
//!   get CORS headers.
//! * Names to look up travel in a POST body, never in the URL, and are never
//!   printed or logged: the log has the method, path, status and time only.
//! * The built web app (`web/dist`) is served from the same address. Its
//!   pages hold no secret: the browser signs in by opening the login link
//!   printed at start (`/login?code=`, a code made fresh for each run), which
//!   sets an `HttpOnly`, `SameSite=Strict` session cookie, new each run and never the token. The cookie is
//!   accepted only on requests from the app's own origin, never from another
//!   site or an extension. Pages get a strict Content-Security-Policy.
//!
//! Plain HTTP/1.1 on `std::net`, one connection per request, a few worker
//! threads (answers over 1 KB are gzipped when the browser accepts it) each with its own database connection (ADR 0001: no new
//! dependency).

use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 8730;
/// Where `npm run build` puts the web app.
const DEFAULT_APP: &str = "web/dist";
const TOKEN_FILE: &str = "data/serve/token.txt";
/// A company page asks for about eight things at once; each worker keeps its
/// own (lazy) database connection.
const WORKERS: usize = 8;
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 4 * 1024;
/// `POST /v1/match` carries the names found on a page, `POST /v1/watchlist/new`
/// the filings each pin has already seen.
const MAX_MATCH_BODY: usize = 64 * 1024;
const MAX_NAME: usize = 200;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
/// Whole-ledger answers (status, daily flow) take seconds; they are kept
/// this long.
const CACHE_FOR: Duration = Duration::from_secs(600);
const MAX_CACHE_ENTRIES: usize = 256;
/// Upper bound on total cached JSON bytes so multi-MB responses cannot grow RAM unboundedly.
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;
const MAX_LOGIN_CODES: usize = 16;
const LOOKUP_LIMIT: usize = 10;

#[cfg(test)]
mod api_docs_tests;
pub(crate) mod auth;
pub(crate) mod contextjson;
pub(crate) mod fundsjson;
pub(crate) mod handlers;
pub(crate) mod http;
pub(crate) mod json;
pub(crate) mod labjson;
pub(crate) mod networkjson;
pub(crate) mod rankingsjson;
pub(crate) mod votesjson;
pub(crate) mod washingtonjson;

use auth::{app_response, check, load_or_make_token, new_token, Config, Decision};
#[cfg(test)]
use auth::{is_token, origin_allowed};
#[cfg(test)]
use handlers::{event_filter, insider_trade_filter};
use handlers::{Shared, Worker};
#[cfg(test)]
use http::{app_file, parse_head, percent_decode, Request};
use http::{compress_for, read_request, write_response, Response};
#[cfg(test)]
use json::lookup_json;
use json::{data_health_json, flow_json, status_json};

const COOKIE: &str = "oe_session";
const MAX_FILE: u64 = 25 * 1024 * 1024;
const APP_CSP: &str =
    "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
connect-src 'self'; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; \
frame-ancestors 'none'";
fn handle(worker: &mut Worker, mut stream: TcpStream) {
    let started = Instant::now();
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let req = match read_request(&mut stream) {
        Ok(r) => r,
        Err((status, msg)) => {
            let _ = write_response(&mut stream, &Response::error(status, msg), None, false);
            log("?", "?", status, started);
            return;
        }
    };
    let status = match check(&req, &worker.shared.cfg) {
        Decision::Reject(status, msg) => {
            let _ = write_response(&mut stream, &Response::error(status, msg), None, false);
            status
        }
        Decision::Preflight(o) => {
            let _ = write_response(&mut stream, &Response::text(204, ""), Some(&o), true);
            204
        }
        Decision::App => {
            let r = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                app_response(&req, &worker.shared.cfg, &worker.shared.login_codes)
            })) {
                Ok(r) => r,
                Err(_) => {
                    worker.client = None;
                    eprintln!("worker panic on {} {}", req.method, req.path);
                    Response::error(500, "internal server error")
                }
            };
            let r = compress_for(&req, r);
            let _ = write_response(&mut stream, &r, None, false);
            r.status
        }
        Decision::Handle(origin) => {
            let r =
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.route(&req)))
                {
                    Ok(r) => r,
                    Err(_) => {
                        worker.client = None;
                        eprintln!("worker panic on {} {}", req.method, req.path);
                        Response::error(500, "internal server error")
                    }
                };
            let r = compress_for(&req, r);
            let _ = write_response(&mut stream, &r, origin.as_deref(), false);
            r.status
        }
    };
    log(&req.method, &req.path, status, started);
}

/// Method, path, status and time only: never a body or a query string.
fn log(method: &str, path: &str, status: u16, started: Instant) {
    let path: String = path.chars().take(40).collect();
    let t = oe_alerts::select::now_unix().rem_euclid(86_400);
    eprintln!(
        "{:02}:{:02}:{:02} UTC {method} {path} {status} {} ms",
        t / 3600,
        t / 60 % 60,
        t % 60,
        started.elapsed().as_millis()
    );
}

/// Accepts connections on `listener` until the process ends.
fn run(listener: TcpListener, shared: Arc<Shared>) {
    let (tx, rx) = mpsc::channel::<TcpStream>();
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..WORKERS {
        let rx = Arc::clone(&rx);
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            let mut worker = Worker {
                shared,
                client: None,
            };
            loop {
                let next = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                match next {
                    Ok(stream) => {
                        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            handle(&mut worker, stream);
                        }))
                        .is_err()
                        {
                            worker.client = None;
                            eprintln!("worker caught panic while handling connection");
                        }
                    }
                    Err(_) => return,
                }
            }
        });
    }
    for stream in listener.incoming().flatten() {
        if tx.send(stream).is_err() {
            return;
        }
    }
}

pub fn serve(argv: &[String]) -> Result<(), String> {
    let mut port = DEFAULT_PORT;
    let mut allowed_origins = Vec::new();
    let mut renew = false;
    let mut token_file = PathBuf::from(TOKEN_FILE);
    let mut app_dir: Option<PathBuf> =
        Some(PathBuf::from(DEFAULT_APP)).filter(|d| d.join("index.html").is_file());
    let mut open = false;
    let mut container = false;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--port" => {
                port = it
                    .next()
                    .and_then(|p| p.parse().ok())
                    .filter(|p| *p > 0)
                    .ok_or("--port needs a number from 1 to 65535")?
            }
            "--allow-origin" => {
                let o = it.next().ok_or("--allow-origin needs an origin")?;
                let local = ["http://localhost:", "http://127.0.0.1:"]
                    .iter()
                    .any(|p| o.starts_with(p) && o[p.len()..].parse::<u16>().is_ok());
                if !local {
                    return Err(format!(
                        "--allow-origin takes a local development origin such as http://localhost:5173, not {o:?}"
                    ));
                }
                allowed_origins.push(o.clone());
            }
            "--new-token" => renew = true,
            "--app" => {
                let d = super::args::folder(&mut it, "--app")?;
                if !d.join("index.html").is_file() {
                    return Err(format!(
                        "{} has no index.html (build the app: cd web; npm run build)",
                        d.display()
                    ));
                }
                app_dir = Some(d);
            }
            "--no-app" => app_dir = None,
            "--open" => open = true,
            "--container" => container = true,
            "--token-file" => token_file = super::args::folder(&mut it, "--token-file")?,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let database_url = std::env::var("DATABASE_URL").ok();
    if database_url.is_none() {
        return Err("DATABASE_URL is not set (see `oe db-status`)".into());
    }
    let token = load_or_make_token(&token_file, renew)?;
    let bind = if container {
        if !in_container() {
            return Err(
                "--container is only for the Docker image (docker/compose.yaml, profile app); on this computer oe serve listens on 127.0.0.1"
                    .into(),
            );
        }
        if open {
            return Err("--open cannot open a browser from inside a container".into());
        }
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    let listener = TcpListener::bind((bind, port))
        .map_err(|e| format!("cannot listen on {bind}:{port}: {e}"))?;
    let login_code = new_token()[..32].to_string();
    let login = format!("http://127.0.0.1:{port}/login?code={login_code}");
    if container {
        println!(
            "oe serve: in a container; reach it on the host at http://127.0.0.1:{port}/v1/ (compose publishes the port on 127.0.0.1 only)"
        );
    } else {
        println!("oe serve: http://127.0.0.1:{port}/v1/ (this computer only)");
    }
    match &app_dir {
        Some(d) => println!(
            "web app ({}): open {login} (signs this browser in until oe serve stops)",
            d.display()
        ),
        None => println!("no web app found (build it: cd web; npm run build)"),
    }
    println!(
        "token (kept in {}; paste it into the extension's options): {token}",
        token_file.display()
    );
    println!(
        "endpoints: GET /v1/health, POST /v1/lookup {{\"name\": ...}}, POST /v1/watchlist/new, GET /v1/app-link, GET /v1/status, GET /v1/flow, GET /v1/events, GET /v1/events/counts, GET /v1/insider-trades{{,.csv}}, GET /v1/company?cik=, GET /v1/company/context?cik=, GET /v1/company/washington?cik=, GET /v1/companies?q=, GET /v1/trades?cik=|owner=, GET /v1/history, GET /v1/history/insiders, GET /v1/history/extremes?family=, GET /v1/history/outcomes?owner=|cik=, GET /v1/prices?cik=, GET /v1/holdings/{{fund,company,periods,profile,family,changes}}, GET /v1/holders?cik=, GET /v1/network{{,/interlocks,/leaders}}, GET /v1/funds/{{company,series,search}}, GET /v1/investor{{/card,/notices}}?id=, GET /v1/review, GET /v1/officials/{{trades,active,rankings,committees}}, GET /v1/studies{{/cases,/figures.csv,/cases.csv}}, GET /v1/models{{/run,/score}}, GET /v1/research, GET /v1/lab{{,/strategy,/recommendations}}"
    );
    println!("Ctrl+C stops it. Looked-up names are never logged.");
    if open && app_dir.is_some() {
        open_browser(&login);
    }
    let initial_codes = vec![login_code.clone()];
    let shared = Arc::new(Shared {
        cfg: Config {
            port,
            token,
            allowed_origins,
            app_dir,
            login_code,
            session: new_token(),
        },
        database_url,
        cache: Mutex::new(HashMap::new()),
        login_codes: Mutex::new(initial_codes),
    });
    warm_up(Arc::clone(&shared));
    run(listener, shared);
    Ok(())
}

/// Whether this process runs inside a Docker (`/.dockerenv`) or Podman
/// (`/run/.containerenv`) container.
fn in_container() -> bool {
    std::path::Path::new("/.dockerenv").exists()
        || std::path::Path::new("/run/.containerenv").exists()
}

/// Works out the whole-ledger answers (status, daily flow, data health) once in the
/// background, so the app's first page does not wait seconds for them.
fn warm_up(shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let mut w = Worker {
            shared,
            client: None,
        };
        let started = Instant::now();
        let a = w.cached("status", |c| oe_store::status(c).map(status_json));
        let b = w.cached("flow", |c| {
            oe_store::flow_by_day(c).map(|(days, left)| flow_json(&days, left))
        });
        let c = w.cached("sources", |c| {
            oe_store::data_health(c).map(|h| data_health_json(&h))
        });
        if a.status == 200 && b.status == 200 && c.status == 200 {
            eprintln!(
                "ready: status, flow and data health worked out in {:.1} s",
                started.elapsed().as_secs_f64()
            );
        }
    });
}

/// Opens `url` in the default browser; prints a note if it cannot.
fn open_browser(url: &str) {
    #[cfg(windows)]
    let r = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    if r.is_err() {
        println!("could not open a browser; open the link above yourself");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oe_store::Lookup;
    use std::io::{Read, Write};

    fn cfg() -> Config {
        Config {
            port: 8730,
            token: "a".repeat(64),
            allowed_origins: vec!["http://localhost:5173".into()],
            app_dir: None,
            login_code: "b".repeat(32),
            session: "f".repeat(64),
        }
    }

    fn req(head: &str) -> Request {
        parse_head(head).unwrap()
    }

    const AUTH: &str =
        "Authorization: Bearer aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn parses_the_request_line_and_headers_without_the_query() {
        let r = req("POST /v1/lookup?x=secret HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nContent-Type: application/json");
        assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/v1/lookup"));
        assert_eq!(r.header("content-type"), Some("application/json"));
        assert!(parse_head("GET http://evil/ HTTP/1.1").is_err());
        assert!(parse_head("GET / HTTP/2").is_err());
        assert!(parse_head("GET / HTTP/1.1\r\nno colon").is_err());
        assert!(parse_head("GET /  HTTP/1.1").is_err());
    }

    #[test]
    fn insider_trade_filters_are_checked() {
        use oe_store::{RoleGroup, TradeSide, TradeSort};
        let f = insider_trade_filter(
            "since=2026-11-01&until=2026-11-30&side=buy&role=ceo,cfo,ceo&min_value=1e5&max_value=5e6&ticker=BRK.B&cik=5&exclude_plan=1&sort=pct_change&limit=20&offset=40",
            false,
        )
        .unwrap();
        assert_eq!(f.since.as_deref(), Some("2026-11-01"));
        assert_eq!(f.side, TradeSide::Buy);
        assert_eq!(f.roles, vec![RoleGroup::Ceo, RoleGroup::Cfo]);
        assert_eq!((f.min_value, f.max_value), (Some(1e5), Some(5e6)));
        assert_eq!(f.issuer_cik, Some(5));
        assert!(f.exclude_plan);
        assert_eq!(f.sort, TradeSort::PctChange);
        assert_eq!((f.limit, f.offset), (20, 40));
        let d = insider_trade_filter("", false).unwrap();
        assert_eq!((d.limit, d.since, d.side), (50, None, TradeSide::Both));
        assert_eq!(insider_trade_filter("", true).unwrap().limit, 10_000);
        assert!(insider_trade_filter("limit=201", false).is_err());
        assert!(insider_trade_filter("limit=10000", true).is_ok());
        assert!(insider_trade_filter("limit=10001", true).is_err());
        for bad in [
            "since=yesterday",
            "side=hold",
            "role=boss",
            "min_value=-1",
            "min_value=NaN",
            "ticker=A%27B",
            "cik=0",
            "exclude_plan=maybe",
            "sort=size",
            "colour=red",
            "limit=0",
            "offset=-1",
        ] {
            assert!(insider_trade_filter(bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn query_strings_are_decoded_and_event_filters_checked() {
        assert_eq!(
            percent_decode("a%20b+c%C3%A9").as_deref(),
            Some("a b c\u{e9}")
        );
        assert_eq!(percent_decode("%zz"), None);
        assert_eq!(percent_decode("%4"), None);
        let f = event_filter("since=2026-11-01&rule=insider.cluster_buy&ticker=BRK.B&min_amount=1e6&q=elliott+mgmt&limit=10&offset=20").unwrap();
        assert_eq!(f.since.as_deref(), Some("2026-11-01"));
        assert_eq!(f.rule.as_deref(), Some("insider.cluster_buy"));
        assert_eq!(f.ticker.as_deref(), Some("BRK.B"));
        assert_eq!(f.min_amount, Some(1e6));
        assert_eq!(f.text.as_deref(), Some("elliott mgmt"));
        assert_eq!((f.limit, f.offset), (10, 20));
        assert_eq!(event_filter("").unwrap().limit, 50);
        assert!(event_filter("sort=largest").unwrap().largest_first);
        assert!(!event_filter("sort=newest").unwrap().largest_first);
        assert!(!event_filter("").unwrap().largest_first);
        assert!(event_filter("sort=biggest").is_err());
        assert_eq!(event_filter("since=").unwrap().since, None);
        for bad in [
            "since=2026-13-01",
            "since=yesterday",
            "rule=Insider;DROP",
            "ticker=A%27B",
            "limit=0",
            "limit=501",
            "offset=-1",
            "cik=abc",
            "min_amount=NaN",
            "colour=red",
        ] {
            assert!(event_filter(bad).is_err(), "{bad}");
        }
        let r = req("GET /v1/events?since=2026-11-01 HTTP/1.1\r\nHost: 127.0.0.1:8730");
        assert_eq!(
            (r.path.as_str(), r.query.as_str()),
            ("/v1/events", "since=2026-11-01")
        );
    }

    #[test]
    fn health_needs_no_token_everything_else_does() {
        let c = cfg();
        assert_eq!(
            check(&req("GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:8730"), &c),
            Decision::Handle(None)
        );
        assert_eq!(
            check(&req("GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730"), &c),
            Decision::Reject(401, "missing or wrong token (see `oe serve`)")
        );
        let wrong = format!(
            "GET /v1/status HTTP/1.1\r\nHost: localhost:8730\r\nAuthorization: Bearer {}",
            "b".repeat(64)
        );
        assert!(matches!(check(&req(&wrong), &c), Decision::Reject(401, _)));
        let right = format!("GET /v1/status HTTP/1.1\r\nHost: localhost:8730\r\n{AUTH}");
        assert_eq!(check(&req(&right), &c), Decision::Handle(None));
    }

    #[test]
    fn other_hosts_and_web_origins_are_refused() {
        let c = cfg();
        for host in ["evil.example:8730", "127.0.0.1:9999", "127.0.0.1"] {
            let r = format!("GET /v1/health HTTP/1.1\r\nHost: {host}");
            assert!(
                matches!(check(&req(&r), &c), Decision::Reject(403, _)),
                "{host}"
            );
        }
        let no_host = req("GET /v1/health HTTP/1.1");
        assert!(matches!(check(&no_host, &c), Decision::Reject(403, _)));
        let web = format!("POST /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nOrigin: https://news.example\r\n{AUTH}");
        assert!(matches!(check(&req(&web), &c), Decision::Reject(403, _)));
        let chrome_id = "a".repeat(32);
        let ext = format!("POST /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nOrigin: chrome-extension://{chrome_id}\r\n{AUTH}");
        assert_eq!(
            check(&req(&ext), &c),
            Decision::Handle(Some(format!("chrome-extension://{chrome_id}")))
        );
        assert!(!origin_allowed("chrome-extension://", &c));
        assert!(!origin_allowed("chrome-extension://abcdef", &c));
        assert!(!origin_allowed(
            "chrome-extension://zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
            &c
        ));
        assert!(origin_allowed(
            "moz-extension://01234567-89ab-cdef-0123-456789abcdef",
            &c
        ));
        assert!(!origin_allowed("moz-extension://not-a-uuid", &c));
        assert!(parse_head("OPTIONS /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nOrigin: chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\nX-Injected: 1").is_err());
        assert!(origin_allowed("http://localhost:5173", &c));
        assert!(!origin_allowed("http://localhost:5174", &c));
    }

    #[test]
    fn preflights_are_answered_only_for_allowed_origins() {
        let c = cfg();
        let ok = req(
            "OPTIONS /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nOrigin: http://localhost:5173",
        );
        assert_eq!(
            check(&ok, &c),
            Decision::Preflight("http://localhost:5173".into())
        );
        let bad = req(
            "OPTIONS /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nOrigin: https://evil.example",
        );
        assert!(matches!(check(&bad, &c), Decision::Reject(403, _)));
    }

    #[test]
    fn tokens_are_64_hex_characters_and_differ() {
        let (a, b) = (new_token(), new_token());
        assert!(is_token(&a) && is_token(&b));
        assert_ne!(a, b);
        let dir = std::env::temp_dir().join(format!("oe-serve-token-{}", std::process::id()));
        let path = dir.join("token.txt");
        let first = load_or_make_token(&path, false).unwrap();
        assert_eq!(load_or_make_token(&path, false).unwrap(), first, "kept");
        assert_ne!(load_or_make_token(&path, true).unwrap(), first, "renewed");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn lookup_json_says_what_kind_of_answer_it_is() {
        assert!(lookup_json(&Lookup::NeedsAName).contains("\"needs_a_name\""));
        let many = lookup_json(&Lookup::Many {
            total: 43,
            cards: Vec::new(),
        });
        assert!(many.contains("\"count\":43") && many.contains("\"result\":\"found\""));
        let related = lookup_json(&Lookup::Related {
            word: "HUANG".into(),
            cards: Vec::new(),
        });
        assert!(related.contains("people named HUANG"));
        assert!(oe_edgar::json::parse(&related).is_ok());
        let empty = lookup_json(&Lookup::Found(Vec::new()));
        assert!(empty.contains("\"count\":0") && empty.contains("No public ownership role"));
        let parsed = oe_edgar::json::parse(&empty).unwrap();
        assert_eq!(parsed.get("result").and_then(|r| r.as_str()), Some("found"));
    }

    /// The real server on a free port, without a database: what a browser
    /// or another program would get.
    #[test]
    fn the_server_answers_health_and_refuses_without_a_token() {
        let app = std::env::temp_dir().join(format!("oe-serve-app-{}", std::process::id()));
        std::fs::create_dir_all(app.join("assets")).unwrap();
        std::fs::write(app.join("index.html"), "<!doctype html><title>t</title>").unwrap();
        std::fs::write(app.join("assets/app-1.js"), "console.log(1)").unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            cfg: Config {
                port,
                token: "c".repeat(64),
                allowed_origins: Vec::new(),
                app_dir: Some(app.clone()),
                login_code: "d".repeat(32),
                session: "9".repeat(64),
            },
            database_url: None,
            cache: Mutex::new(HashMap::new()),
            login_codes: Mutex::new(vec!["d".repeat(32)]),
        });
        std::thread::spawn(move || run(listener, shared));
        let ask = |raw: String| -> String {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(raw.as_bytes()).unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let health = ask(format!(
            "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
        ));
        assert!(health.starts_with("HTTP/1.1 200 OK"), "{health}");
        assert!(health.ends_with("}") && health.contains("\"ok\":true"));
        let body = r#"{"name":"x y"}"#;
        let no_token = ask(format!(
            "POST /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ));
        assert!(no_token.starts_with("HTTP/1.1 401"), "{no_token}");
        let no_db = ask(format!(
            "POST /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            "c".repeat(64),
            body.len()
        ));
        assert!(no_db.starts_with("HTTP/1.1 503"), "{no_db}");
        let wrong_type = ask(format!(
            "POST /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Length: 0\r\n\r\n",
            "c".repeat(64)
        ));
        assert!(wrong_type.starts_with("HTTP/1.1 415"), "{wrong_type}");
        let ext_origin = format!("chrome-extension://{}", "a".repeat(32));
        let preflight = ask(format!(
            "OPTIONS /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {ext_origin}\r\n\r\n"
        ));
        assert!(preflight.starts_with("HTTP/1.1 204"), "{preflight}");
        assert!(preflight.contains(&format!("Access-Control-Allow-Origin: {ext_origin}")));
        let too_big = ask(format!(
            "POST /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 99999\r\n\r\n"
        ));
        assert!(too_big.starts_with("HTTP/1.1 413"), "{too_big}");

        // The app's page: no token needed, strict headers, no secret in it.
        let page = ask(format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(page.contains("Content-Type: text/html"));
        assert!(page.contains("Content-Security-Policy: default-src 'self'"));
        assert!(page.contains("X-Frame-Options: DENY"));
        assert!(
            !page.contains(&"c".repeat(64)),
            "the token is never in a page"
        );
        let asset = ask(format!(
            "GET /assets/app-1.js HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
        ));
        assert!(asset.contains("Content-Type: text/javascript"), "{asset}");
        assert!(asset.contains("immutable"));
        for bad in [
            "/../Cargo.toml",
            "/assets/../../x",
            "/%2e%2e/x",
            "/assets\\x.js",
            "/nope.js",
        ] {
            let r = ask(format!(
                "GET {bad} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
            ));
            assert!(r.starts_with("HTTP/1.1 404"), "{bad}: {r}");
        }

        // The extension, holding the token, gets a fresh single-use login link.
        let link = ask(format!(
            "GET /v1/app-link HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {ext_origin}\r\nAuthorization: Bearer {}\r\n\r\n",
            "c".repeat(64)
        ));
        assert!(link.starts_with("HTTP/1.1 200"), "{link}");
        assert!(link.contains("{\"login\":\"/login?code="), "{link}");
        let no_link = ask(format!(
            "GET /v1/app-link HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {ext_origin}\r\n\r\n"
        ));
        assert!(no_link.starts_with("HTTP/1.1 401"), "{no_link}");

        // The login link sets the cookie once; a wrong code or replay does not.
        let wrong = ask(format!(
            "GET /login?code={} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
            "e".repeat(32)
        ));
        assert!(
            wrong.starts_with("HTTP/1.1 403") && !wrong.contains("Set-Cookie"),
            "{wrong}"
        );
        let login = ask(format!(
            "GET /login?code={} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
            "d".repeat(32)
        ));
        assert!(login.starts_with("HTTP/1.1 303"), "{login}");
        let replay = ask(format!(
            "GET /login?code={} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
            "d".repeat(32)
        ));
        assert!(replay.starts_with("HTTP/1.1 403"), "{replay}");
        assert!(login.contains(&format!(
            "Set-Cookie: oe_session={}; HttpOnly; SameSite=Strict; Path=/",
            "9".repeat(64)
        )));
        assert!(login.contains("Location: /"));

        // With the cookie, the app's own requests work; from elsewhere they do not.
        let cookie = format!("Cookie: theme=x; oe_session={}", "9".repeat(64));
        let own = ask(format!(
            "POST /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n{cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ));
        assert!(
            own.starts_with("HTTP/1.1 503"),
            "authorised, then no database: {own}"
        );
        let ext = ask(format!(
            "POST /v1/lookup HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {ext_origin}\r\n{cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ));
        assert!(
            ext.starts_with("HTTP/1.1 401"),
            "an extension needs the token itself: {ext}"
        );
        let _ = std::fs::remove_dir_all(&app);
    }

    #[test]
    fn the_cookie_is_refused_when_the_browser_says_the_request_is_from_another_port_or_site() {
        let c = cfg();
        let with = |site: &str| {
            req(&format!(
                "GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nSec-Fetch-Site: {site}\r\nCookie: oe_session={}",
                "f".repeat(64)
            ))
        };
        for ok in ["same-origin", "none"] {
            assert_eq!(check(&with(ok), &c), Decision::Handle(None), "{ok}");
        }
        for bad in ["same-site", "cross-site", ""] {
            assert!(
                matches!(check(&with(bad), &c), Decision::Reject(401, _)),
                "{bad}"
            );
        }
        // The bearer token is not a cookie: it never rode along by itself.
        let bearer = req(&format!(
            "GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nSec-Fetch-Site: same-site\r\n{AUTH}"
        ));
        assert_eq!(check(&bearer, &c), Decision::Handle(None));
    }

    #[test]
    fn a_repeated_security_header_is_refused_but_other_repeats_are_kept() {
        for name in [
            "Host",
            "Origin",
            "Authorization",
            "Cookie",
            "Content-Length",
        ] {
            let head = format!(
                "GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730\r\n{name}: a\r\n{name}: b"
            );
            let head = if name == "Host" {
                "GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nHost: evil.example".to_string()
            } else {
                head
            };
            assert!(parse_head(&head).is_err(), "{name}");
        }
        assert!(
            parse_head("GET / HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nAccept: a\r\nAccept: b").is_ok()
        );
    }

    #[test]
    fn a_client_that_drips_bytes_cannot_hold_a_worker_past_the_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let slow = std::thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            // One byte every second, never finishing the head.
            for _ in 0..40 {
                if s.write_all(b"G").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        let (mut conn, _) = listener.accept().unwrap();
        let started = Instant::now();
        let r = http::read_request(&mut conn);
        assert!(r.is_err());
        assert!(
            started.elapsed() < Duration::from_secs(25),
            "took {:?}",
            started.elapsed()
        );
        drop(conn);
        let _ = slow.join();
    }

    #[test]
    fn the_cookie_counts_only_for_the_apps_own_origin() {
        let c = cfg();
        let with = |origin: &str| {
            let o = if origin.is_empty() {
                String::new()
            } else {
                format!("\r\nOrigin: {origin}")
            };
            req(&format!(
                "GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730{o}\r\nCookie: oe_session={}",
                "f".repeat(64)
            ))
        };
        assert_eq!(check(&with(""), &c), Decision::Handle(None));
        assert_eq!(
            check(&with("http://127.0.0.1:8730"), &c),
            Decision::Handle(None)
        );
        assert_eq!(
            check(&with("http://localhost:8730"), &c),
            Decision::Handle(None)
        );
        assert!(matches!(
            check(&with(&format!("chrome-extension://{}", "a".repeat(32))), &c),
            Decision::Reject(401, _)
        ));
        assert!(matches!(
            check(&with("http://localhost:5173"), &c),
            Decision::Reject(401, _)
        ));
        assert!(matches!(
            check(&with("https://evil.example"), &c),
            Decision::Reject(403, _)
        ));
        let wrong = req("GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nCookie: oe_session=zz");
        assert!(matches!(check(&wrong, &c), Decision::Reject(401, _)));
    }

    #[test]
    fn pages_need_no_token_but_still_the_right_host() {
        let mut c = cfg();
        let page = req("GET / HTTP/1.1\r\nHost: 127.0.0.1:8730");
        assert!(
            matches!(check(&page, &c), Decision::Reject(404, _)),
            "no app built"
        );
        assert_eq!(
            check(
                &req("GET /login?code=x HTTP/1.1\r\nHost: 127.0.0.1:8730"),
                &c
            ),
            Decision::App
        );
        c.app_dir = Some(PathBuf::from("web/dist"));
        assert_eq!(check(&page, &c), Decision::App);
        let post = req("POST / HTTP/1.1\r\nHost: 127.0.0.1:8730");
        assert!(matches!(check(&post, &c), Decision::Reject(405, _)));
        let rebound = req("GET / HTTP/1.1\r\nHost: evil.example:8730");
        assert!(matches!(check(&rebound, &c), Decision::Reject(403, _)));
    }

    #[test]
    fn app_files_stay_inside_the_folder() {
        let root = std::env::temp_dir().join(format!("oe-serve-files-{}", std::process::id()));
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("index.html"), "x").unwrap();
        std::fs::write(root.join("assets/a.css"), "x").unwrap();
        assert!(app_file(&root, "/").is_some_and(|p| p.ends_with("index.html")));
        assert!(app_file(&root, "/assets/a.css").is_some());
        assert!(
            app_file(&root, "/assets/a%2ecss").is_some(),
            "escapes are decoded first"
        );
        for bad in [
            "/../x",
            "/assets/../../x",
            "/%2e%2e/x",
            "/a\\b",
            "//x",
            "/assets/",
            "/c:/x",
            "/missing",
            "relative",
        ] {
            assert!(app_file(&root, bad).is_none(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_session_cookie_is_not_the_token_and_the_token_is_not_a_session() {
        let c = cfg();
        let codes = Mutex::new(vec!["b".repeat(32)]);
        let login_req = req(&format!(
            "GET /login?code={} HTTP/1.1\r\nHost: 127.0.0.1:8730",
            "b".repeat(32)
        ));
        let login = app_response(&login_req, &c, &codes);
        assert_eq!(login.status, 303);
        // Login codes are single-use: a replay is rejected.
        let replay = app_response(&login_req, &c, &codes);
        assert_eq!(replay.status, 403);
        let cookie = login
            .headers
            .iter()
            .find(|(n, _)| *n == "Set-Cookie")
            .map(|(_, v)| v.clone())
            .unwrap();
        assert!(
            cookie.contains(&c.session) && !cookie.contains(&c.token),
            "{cookie}"
        );
        assert!(!cookie.contains("Max-Age"), "a browser-session cookie");
        let token_as_cookie = req(&format!(
            "GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730\r\nCookie: oe_session={}",
            c.token
        ));
        assert!(matches!(
            check(&token_as_cookie, &c),
            Decision::Reject(401, _)
        ));
    }
}
