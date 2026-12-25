//! HTTP/1.1 request parsing, response writing, and static web-app file serving.

use super::{MAX_BODY, MAX_HEAD, MAX_MATCH_BODY};
use oe_alerts::render::json_string;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// The path without its query string.
    pub path: String,
    /// The query string, undecoded (never logged).
    pub query: String,
    /// Header names in lower case, in order.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

pub(crate) fn has_control_byte(s: &str) -> bool {
    s.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f)
}

/// Headers the checks and the body reader rely on: each may appear once.
const SINGLE_HEADERS: [&str; 7] = [
    "host",
    "origin",
    "authorization",
    "cookie",
    "content-length",
    "content-type",
    "sec-fetch-site",
];

/// Reads the request line and headers (`head` ends before the blank line).
pub fn parse_head(head: &str) -> Result<Request, &'static str> {
    let mut lines = head.split("\r\n");
    let first = lines.next().ok_or("empty request")?;
    if has_control_byte(first) {
        return Err("control byte in request line");
    }
    let mut parts = first.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("malformed request line");
    };
    if !version.starts_with("HTTP/1.") {
        return Err("only HTTP/1.x");
    }
    if !target.starts_with('/') {
        return Err("only origin-form request targets");
    }
    let target = target.split('#').next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (path, query) = (path.to_string(), query.to_string());
    let mut headers = Vec::new();
    for line in lines {
        if has_control_byte(line) {
            return Err("control byte in header");
        }
        let (name, value) = line.split_once(':').ok_or("malformed header")?;
        if name.is_empty() || name.contains([' ', '\t']) {
            return Err("malformed header");
        }
        let name = name.to_ascii_lowercase();
        // A header the checks read must be there once: with two, `header()`
        // would see one and a proxy-less peer another.
        if SINGLE_HEADERS.contains(&name.as_str()) && headers.iter().any(|(n, _)| *n == name) {
            return Err("a header is repeated");
        }
        headers.push((name, value.trim().to_string()));
    }
    Ok(Request {
        method: method.to_string(),
        path,
        query,
        headers,
        body: Vec::new(),
    })
}

/// `%41` -> `A`, `+` -> space. `None` for a bad escape or text that is not
/// UTF-8.
pub fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = s.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// The query string's parameters, decoded. A name given twice keeps its
/// last value.
pub fn query_params(query: &str) -> Result<HashMap<String, String>, &'static str> {
    let mut out = HashMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let k = percent_decode(k).ok_or("bad escape in the query string")?;
        let v = percent_decode(v).ok_or("bad escape in the query string")?;
        out.insert(k, v);
    }
    Ok(out)
}

pub(crate) fn is_date(s: &str) -> bool {
    s.len() == 10 && s.parse::<oe_core::Date>().is_ok()
}

// Responses

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    /// Extra headers; `Cache-Control: no-store` unless one is given here.
    pub headers: Vec<(&'static str, String)>,
}

impl Response {
    pub(crate) fn json(status: u16, body: String) -> Response {
        Response {
            status,
            content_type: "application/json; charset=utf-8",
            body: body.into_bytes(),
            headers: Vec::new(),
        }
    }
    pub(crate) fn error(status: u16, message: &str) -> Response {
        Response::json(status, format!("{{\"error\":{}}}", json_string(message)))
    }
    pub(crate) fn text(status: u16, message: &str) -> Response {
        Response {
            status,
            content_type: "text/plain; charset=utf-8",
            body: message.as_bytes().to_vec(),
            headers: Vec::new(),
        }
    }
    pub(crate) fn with(mut self, name: &'static str, value: String) -> Response {
        self.headers.push((name, value));
        self
    }
}

pub(crate) fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// `%41` -> `A` (RFC 3986 path segment: `+` stays literal `+`).
pub fn percent_decode_path(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 2;
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// The file under `root` that `path` names, or `None` if it would leave the
/// folder or does not exist. `/` is `index.html`.
pub fn app_file(root: &Path, path: &str) -> Option<PathBuf> {
    let decoded = percent_decode_path(path)?;
    let rel = decoded.strip_prefix('/')?;
    let rel = if rel.is_empty() { "index.html" } else { rel };
    let bad = rel.contains(['\\', '\0', ':'])
        || rel
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..");
    if bad {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let file = root.join(rel).canonicalize().ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        303 => "See Other",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

/// Answers of at least this many bytes are gzipped.
const GZIP_FROM: usize = 1024;

/// Whether an `Accept-Encoding` value allows gzip (`gzip;q=0` does not).
fn accepts_gzip(value: &str) -> bool {
    value.split(',').any(|part| {
        let mut it = part.split(';');
        let coding = it.next().unwrap_or("").trim();
        if !coding.eq_ignore_ascii_case("gzip") && coding != "*" {
            return false;
        }
        it.all(|p| {
            let p = p.trim();
            match p.strip_prefix("q=").or_else(|| p.strip_prefix("Q=")) {
                Some(q) => q.trim().parse::<f32>().map_or(true, |q| q > 0.0),
                None => true,
            }
        })
    })
}

/// Gzips a successful text answer (JSON, CSV, the web app's scripts, styles
/// and pages) when the browser accepts it: the larger answers, such as a big
/// company's trades, shrink about sevenfold.
pub(crate) fn compress_for(req: &Request, mut r: Response) -> Response {
    let text = r.content_type.starts_with("application/json")
        || r.content_type.starts_with("text/")
        || r.content_type.starts_with("application/javascript")
        || r.content_type.starts_with("image/svg");
    if r.status == 200
        && text
        && r.body.len() >= GZIP_FROM
        && req.header("accept-encoding").is_some_and(accepts_gzip)
        && !r.headers.iter().any(|(n, _)| *n == "Content-Encoding")
    {
        r.body = oe_bulk::gzip::gzip(&r.body);
        r.headers.push(("Content-Encoding", "gzip".into()));
        r.headers.push(("Vary", "Accept-Encoding".into()));
    }
    r
}

pub(crate) fn write_response(
    stream: &mut TcpStream,
    r: &Response,
    origin: Option<&str>,
    preflight: bool,
) -> std::io::Result<()> {
    let status = r.status;
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n",
        reason(status)
    );
    if !r.headers.iter().any(|(n, _)| *n == "Cache-Control") {
        head.push_str("Cache-Control: no-store\r\n");
    }
    for (name, value) in &r.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if !preflight {
        head.push_str(&format!(
            "Content-Type: {}\r\nContent-Length: {}\r\n",
            r.content_type,
            r.body.len()
        ));
    } else {
        head.push_str("Content-Length: 0\r\n");
    }
    if let Some(o) = origin {
        head.push_str(&format!(
            "Access-Control-Allow-Origin: {o}\r\nVary: Origin\r\n"
        ));
        if preflight {
            head.push_str(
                "Access-Control-Allow-Methods: GET, POST\r\n\
                 Access-Control-Allow-Headers: Authorization, Content-Type\r\n\
                 Access-Control-Max-Age: 600\r\n",
            );
        }
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if !preflight {
        stream.write_all(&r.body)?;
    }
    stream.flush()
}

/// The whole request must arrive within this time: the per-read timeout
/// alone lets a client that sends one byte every few seconds hold a worker.
const REQUEST_DEADLINE: Duration = Duration::from_secs(15);

/// Sets the read timeout to what is left of the deadline.
fn read_within(stream: &mut TcpStream, deadline: Instant, chunk: &mut [u8]) -> Result<usize, ()> {
    let left = deadline.checked_duration_since(Instant::now()).ok_or(())?;
    if left.is_zero() {
        return Err(());
    }
    stream.set_read_timeout(Some(left)).map_err(|_| ())?;
    stream.read(chunk).map_err(|_| ())
}

pub(crate) fn read_request(stream: &mut TcpStream) -> Result<Request, (u16, &'static str)> {
    let deadline = Instant::now() + REQUEST_DEADLINE;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD {
            return Err((400, "headers too large"));
        }
        let n = read_within(stream, deadline, &mut chunk)
            .map_err(|_| (400, "could not read the request in time"))?;
        if n == 0 {
            return Err((400, "incomplete request"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = std::str::from_utf8(&buf[..head_end]).map_err(|_| (400, "headers not UTF-8"))?;
    let mut req = parse_head(head).map_err(|m| (400, m))?;
    let length: usize = match req.header("content-length") {
        Some(v) => v.parse().map_err(|_| (400, "bad Content-Length"))?,
        None => 0,
    };
    if req.header("transfer-encoding").is_some() {
        return Err((400, "send a Content-Length, not chunked"));
    }
    let limit =
        if req.method == "POST" && matches!(req.path.as_str(), "/v1/match" | "/v1/watchlist/new") {
            MAX_MATCH_BODY
        } else {
            MAX_BODY
        };
    if length > limit {
        return Err((413, "body too large"));
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < length {
        let n = read_within(stream, deadline, &mut chunk)
            .map_err(|_| (400, "could not read the body in time"))?;
        if n == 0 {
            return Err((400, "incomplete body"));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);
    req.body = body;
    Ok(req)
}

#[cfg(test)]
mod gzip_tests {
    use super::*;

    fn req(accept: Option<&str>) -> Request {
        Request {
            method: "GET".into(),
            path: "/v1/trades".into(),
            query: String::new(),
            headers: accept
                .map(|a| vec![("accept-encoding".to_string(), a.to_string())])
                .unwrap_or_default(),
            body: Vec::new(),
        }
    }

    #[test]
    fn accept_encoding_is_read_with_its_weights() {
        assert!(accepts_gzip("gzip, deflate, br"));
        assert!(accepts_gzip("br;q=1.0, gzip;q=0.5"));
        assert!(accepts_gzip("*"));
        assert!(!accepts_gzip("gzip;q=0"));
        assert!(!accepts_gzip("identity"));
        assert!(!accepts_gzip(""));
    }

    #[test]
    fn large_json_is_gzipped_only_when_asked_for_and_small_or_failed_answers_are_not() {
        let big = Response::json(200, "{\"a\":1},".repeat(400));
        let n = big.body.len();
        let z = compress_for(&req(Some("gzip")), big);
        assert!(z.body.len() < n / 4);
        assert!(z
            .headers
            .contains(&("Content-Encoding", "gzip".to_string())));
        assert!(z.headers.contains(&("Vary", "Accept-Encoding".to_string())));

        let plain = compress_for(&req(None), Response::json(200, "{\"a\":1},".repeat(400)));
        assert_eq!(plain.body.len(), n);
        assert!(plain.headers.is_empty());

        let small = compress_for(&req(Some("gzip")), Response::json(200, "{}".into()));
        assert_eq!(small.body, b"{}");
        let err = compress_for(&req(Some("gzip")), Response::error(404, &"x".repeat(2000)));
        assert!(err.headers.is_empty());
    }

    #[test]
    fn parse_head_rejects_tab_in_header_name_and_path_decode_keeps_plus() {
        assert!(parse_head("GET /v1/health HTTP/1.1\r\nHost\t: localhost\r\n\r\n").is_err());
        assert_eq!(
            percent_decode_path("/assets/a+b%20c.js").as_deref(),
            Some("/assets/a+b c.js")
        );
    }
}
