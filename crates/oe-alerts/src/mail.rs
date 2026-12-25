//! Email delivery over SMTP (ADR 0006 addendum). One message carries every
//! alert chosen in one pass, so a busy day is a few emails, not hundreds.
//!
//! Settings come from the environment, never from files or arguments:
//!
//! * `OE_SMTP_URL`: `smtps://user:password@host:465` (TLS from the first
//!   byte) or `smtp://user:password@host:587` (STARTTLS). User name and
//!   password are percent-encoded (`@` is `%40`). Plain SMTP without TLS is
//!   allowed only to this machine, for tests and local relays.
//! * `OE_ALERT_EMAIL_FROM`: the sender address.
//! * `OE_ALERT_EMAIL_TO`: one or more recipient addresses, comma separated.
//!
//! The password is never printed, logged or put in an error message, and is
//! never sent over an unencrypted connection to another computer.
//!
//! The TLS code is behind the `net` feature (it uses `rustls`, already in the
//! build through `ureq`); the rest, including the SMTP conversation, is plain
//! `std` and is tested against a stand-in server.

use crate::render;
use crate::Alert;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub const SMTP_ENV: &str = "OE_SMTP_URL";
pub const FROM_ENV: &str = "OE_ALERT_EMAIL_FROM";
pub const TO_ENV: &str = "OE_ALERT_EMAIL_TO";
/// The name recorded in the sent log.
pub const DESTINATION: &str = "email";
/// Most alerts in one message; a longer list goes in the next one.
pub const MAX_PER_EMAIL: usize = 50;

const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// `smtps://`: TLS from the first byte (port 465).
    Implicit,
    /// `smtp://` to another computer: STARTTLS is required (port 587).
    StartTls,
    /// `smtp://` to this machine: no TLS.
    Plain,
}

#[derive(Clone)]
pub struct MailConfig {
    pub host: String,
    pub port: u16,
    pub security: Security,
    user: Option<String>,
    password: Option<String>,
    pub from: String,
    pub to: Vec<String>,
}

// Hand-written so the password cannot leak through `{:?}`.
impl std::fmt::Debug for MailConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "MailConfig({}:{} {:?}, {} recipient(s))",
            self.host,
            self.port,
            self.security,
            self.to.len()
        )
    }
}

fn is_local(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

fn percent_decode(s: &str) -> Result<String, String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3).ok_or("a bad %-escape")?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| "a bad %-escape")?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "not UTF-8".to_string())
}

/// An address that cannot smuggle a header or a command: one `@`, text on
/// both sides, no spaces, angle brackets, commas or control characters.
pub fn valid_address(a: &str) -> bool {
    let a = a.trim();
    let bad = |c: char| c.is_control() || c.is_whitespace() || "<>,;()\"\\".contains(c);
    match a.split_once('@') {
        Some((l, d)) => {
            !l.is_empty()
                && d.contains('.')
                && !d.contains('@')
                && !a.chars().any(bad)
                && a.len() <= 254
        }
        None => false,
    }
}

impl MailConfig {
    /// Reads the three environment variables. `Ok(None)` when no SMTP URL is
    /// set; an error (that never shows the URL) when the settings are wrong.
    pub fn from_env() -> Result<Option<MailConfig>, String> {
        let url = match std::env::var(SMTP_ENV) {
            Ok(u) if !u.trim().is_empty() => u,
            _ => return Ok(None),
        };
        let from = std::env::var(FROM_ENV).unwrap_or_default();
        let to = std::env::var(TO_ENV).unwrap_or_default();
        MailConfig::parse(&url, &from, &to)
            .map(Some)
            .map_err(|e| format!("{SMTP_ENV}, {FROM_ENV} or {TO_ENV}: {e}"))
    }

    pub fn parse(url: &str, from: &str, to: &str) -> Result<MailConfig, String> {
        let url = url.trim();
        let (security_hint, rest) = if let Some(r) = url.strip_prefix("smtps://") {
            (Some(Security::Implicit), r)
        } else if let Some(r) = url.strip_prefix("smtp://") {
            (None, r)
        } else {
            return Err("the URL must start with smtps:// or smtp://".into());
        };
        let rest = rest.trim_end_matches('/');
        let (userinfo, hostport) = match rest.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, rest),
        };
        let (host, port) = if let Some(b) = hostport.strip_prefix('[') {
            let (h, p) = b.split_once(']').ok_or("a bad host")?;
            (h.to_string(), p.strip_prefix(':'))
        } else {
            match hostport.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), Some(p)),
                None => (hostport.to_string(), None),
            }
        };
        if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c == '/') {
            return Err("a bad host".into());
        }
        let security = match security_hint {
            Some(s) => s,
            None if is_local(&host) => Security::Plain,
            None => Security::StartTls,
        };
        let port = match port {
            Some(p) => p.parse::<u16>().map_err(|_| "a bad port")?,
            None => match security {
                Security::Implicit => 465,
                Security::StartTls => 587,
                Security::Plain => 25,
            },
        };
        let (user, password) = match userinfo {
            Some(u) => {
                let (n, p) = u
                    .split_once(':')
                    .ok_or("user and password must be user:password")?;
                (Some(percent_decode(n)?), Some(percent_decode(p)?))
            }
            None => (None, None),
        };
        if let Some(u) = &user {
            if u.is_empty() || u.chars().any(char::is_control) {
                return Err("a bad user name".into());
            }
        }
        if password
            .as_deref()
            .is_some_and(|p| p.chars().any(char::is_control))
        {
            return Err("a bad password".into());
        }
        if !valid_address(from) {
            return Err("the sender address is missing or not an address".into());
        }
        let to: Vec<String> = to
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if to.is_empty() {
            return Err("no recipient address".into());
        }
        if to.len() > 20 {
            return Err("at most 20 recipients".into());
        }
        if to.iter().any(|a| !valid_address(a)) {
            return Err("a recipient is not an address".into());
        }
        Ok(MailConfig {
            host,
            port,
            security,
            user,
            password,
            from: from.trim().to_string(),
            to,
        })
    }
}

// ---- the message ------------------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// A header value that is plain ASCII stays as it is (one line); anything
/// else becomes RFC 2047 encoded words of at most 45 bytes each.
fn header_value(s: &str) -> String {
    let one_line: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if one_line.is_ascii() && one_line.len() <= 900 {
        return one_line;
    }
    let mut words = Vec::new();
    let mut cur = String::new();
    for ch in one_line.chars() {
        if cur.len() + ch.len_utf8() > 45 {
            words.push(std::mem::take(&mut cur));
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
        .iter()
        .map(|w| format!("=?UTF-8?B?{}?=", base64(w.as_bytes())))
        .collect::<Vec<_>>()
        .join("\r\n ")
}

/// `Thu, 11 Dec 2026 15:04:05 +0000` from seconds since 1970 (UTC).
pub fn rfc2822(secs: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = (secs / 86_400) as i32;
    let rest = secs % 86_400;
    let date = oe_core::Date::from_ymd(1970, 1, 1)
        .expect("valid")
        .add_days(days);
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} +0000",
        DAYS[(days % 7) as usize],
        date.day(),
        MONTHS[date.month() as usize - 1],
        date.year(),
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The complete message (headers and body), lines ending in CRLF, the body in
/// base64 so no character set or line length can break it.
pub fn build_message(
    from: &str,
    to: &[String],
    subject: &str,
    body: &str,
    now_unix: u64,
    nonce: u64,
) -> String {
    let domain = from.rsplit('@').next().unwrap_or("localhost");
    let mut m = String::new();
    m.push_str(&format!("From: {from}\r\n"));
    m.push_str(&format!("To: {}\r\n", to.join(", ")));
    m.push_str(&format!("Subject: {}\r\n", header_value(subject)));
    m.push_str(&format!("Date: {}\r\n", rfc2822(now_unix)));
    m.push_str(&format!("Message-ID: <oe.{now_unix}.{nonce}@{domain}>\r\n"));
    m.push_str("MIME-Version: 1.0\r\n");
    m.push_str("Content-Type: text/plain; charset=utf-8\r\n");
    m.push_str("Content-Transfer-Encoding: base64\r\n");
    m.push_str("X-Mailer: ownership-engine\r\n\r\n");
    let encoded = base64(body.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
    for chunk in encoded.as_bytes().chunks(76) {
        m.push_str(std::str::from_utf8(chunk).expect("ascii"));
        m.push_str("\r\n");
    }
    m
}

/// The subject and the text of one email for these alerts (never empty).
pub fn compose(alerts: &[&Alert], part: usize, parts: usize) -> (String, String) {
    let first = alerts.first().map_or("", |a| a.headline.as_str());
    let mut subject = if alerts.len() == 1 {
        first.to_string()
    } else {
        format!("{} new ownership alerts: {first}", alerts.len())
    };
    if parts > 1 {
        subject.push_str(&format!(" ({part} of {parts})"));
    }
    let mut body = String::new();
    for (i, a) in alerts.iter().enumerate() {
        if i > 0 {
            body.push_str("\n----------------------------------------\n\n");
        }
        body.push_str(render::text(a).trim_end());
        body.push('\n');
    }
    body.push_str("\nSent by Ownership Engine. Each alert lists the SEC filings it rests on.\n");
    (subject, body)
}

// ---- the conversation --------------------------------------------------------

#[derive(Debug)]
struct Reply {
    code: u16,
    lines: Vec<String>,
}

fn read_reply<R: BufRead>(r: &mut R) -> Result<Reply, String> {
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        let n = r
            .read_line(&mut line)
            .map_err(|e| format!("reading from the mail server: {}", e.kind()))?;
        if n == 0 {
            return Err("the mail server closed the connection".into());
        }
        if line.len() > 2000 {
            return Err("a reply from the mail server was too long".into());
        }
        let line = line.trim_end().to_string();
        let code: u16 = line
            .get(..3)
            .and_then(|c| c.parse().ok())
            .ok_or("an unexpected reply from the mail server")?;
        let more = line.as_bytes().get(3) == Some(&b'-');
        lines.push(line.get(4..).unwrap_or("").to_string());
        if !more {
            return Ok(Reply { code, lines });
        }
    }
}

fn send_raw<W: Write>(w: &mut W, bytes: &[u8]) -> Result<(), String> {
    w.write_all(bytes)
        .and_then(|()| w.flush())
        .map_err(|e| format!("writing to the mail server: {}", e.kind()))
}

fn command<S: Read + Write>(r: &mut BufReader<S>, line: &str) -> Result<Reply, String> {
    send_raw(r.get_mut(), format!("{line}\r\n").as_bytes())?;
    read_reply(r)
}

fn expect(reply: &Reply, ok: &[u16], what: &str) -> Result<(), String> {
    if ok.contains(&reply.code) {
        Ok(())
    } else {
        // The server's words are kept out: they can echo what was sent.
        Err(format!(
            "the mail server refused {what} (code {})",
            reply.code
        ))
    }
}

fn ehlo<S: Read + Write>(r: &mut BufReader<S>) -> Result<Vec<String>, String> {
    let reply = command(r, "EHLO oe.localhost")?;
    expect(&reply, &[250], "the greeting")?;
    Ok(reply.lines.iter().map(|l| l.to_ascii_uppercase()).collect())
}

fn auth_mechs(ehlo_lines: &[String]) -> Vec<String> {
    ehlo_lines
        .iter()
        .filter_map(|l| l.strip_prefix("AUTH ").or_else(|| l.strip_prefix("AUTH=")))
        .flat_map(|l| l.split([' ', '=']).map(str::to_string))
        .collect()
}

/// Everything after the greeting and (when used) STARTTLS: log in, then send.
fn finish<S: Read + Write>(
    r: &mut BufReader<S>,
    cfg: &MailConfig,
    ehlo_lines: &[String],
    message: &str,
) -> Result<(), String> {
    if let (Some(user), Some(password)) = (&cfg.user, &cfg.password) {
        let mechs = auth_mechs(ehlo_lines);
        if mechs.iter().any(|m| m == "PLAIN") {
            let token = base64(format!("\0{user}\0{password}").as_bytes());
            expect(
                &command(r, &format!("AUTH PLAIN {token}"))?,
                &[235],
                "the login",
            )?;
        } else if mechs.iter().any(|m| m == "LOGIN") {
            expect(&command(r, "AUTH LOGIN")?, &[334], "the login")?;
            expect(&command(r, &base64(user.as_bytes()))?, &[334], "the login")?;
            expect(
                &command(r, &base64(password.as_bytes()))?,
                &[235],
                "the login",
            )?;
        } else {
            return Err(
                "the mail server offers no login method this program can use (PLAIN or LOGIN)"
                    .into(),
            );
        }
    }
    expect(
        &command(r, &format!("MAIL FROM:<{}>", cfg.from))?,
        &[250],
        "the sender",
    )?;
    let mut accepted = 0;
    for to in &cfg.to {
        let reply = command(r, &format!("RCPT TO:<{to}>"))?;
        if [250, 251].contains(&reply.code) {
            accepted += 1;
        }
    }
    if accepted == 0 {
        return Err("the mail server accepted no recipient".into());
    }
    expect(&command(r, "DATA")?, &[354], "the message")?;
    let mut data = String::with_capacity(message.len() + 8);
    for line in message.split("\r\n") {
        if line.starts_with('.') {
            data.push('.');
        }
        data.push_str(line);
        data.push_str("\r\n");
    }
    data.push_str(".\r\n");
    send_raw(r.get_mut(), data.as_bytes())?;
    expect(&read_reply(r)?, &[250], "the message")?;
    // Best effort: the message is already accepted.
    let _ = command(r, "QUIT");
    if accepted < cfg.to.len() {
        return Err(format!(
            "sent, but the mail server rejected {} of {} recipients",
            cfg.to.len() - accepted,
            cfg.to.len()
        ));
    }
    Ok(())
}

trait Io: Read + Write {}
impl<T: Read + Write> Io for T {}

fn connect_tcp(cfg: &MailConfig) -> Result<TcpStream, String> {
    let addr = (cfg.host.as_str(), cfg.port)
        .to_socket_addrs()
        .map_err(|_| "the mail server's name could not be found".to_string())?
        .next()
        .ok_or("the mail server's name could not be found")?;
    let tcp = TcpStream::connect_timeout(&addr, TIMEOUT)
        .map_err(|e| format!("the mail server could not be reached ({})", e.kind()))?;
    tcp.set_read_timeout(Some(TIMEOUT)).ok();
    tcp.set_write_timeout(Some(TIMEOUT)).ok();
    Ok(tcp)
}

#[cfg(feature = "net")]
fn tls(host: &str, tcp: TcpStream) -> Result<Box<dyn Io>, String> {
    use std::sync::Arc;
    // Other dependencies may also enable ring. Never infer the SMTP provider from features.
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| "TLS could not be set up".to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| "the mail server's name is not valid for TLS".to_string())?;
    let conn = rustls::ClientConnection::new(Arc::new(config), name)
        .map_err(|_| "TLS could not be set up".to_string())?;
    Ok(Box::new(rustls::StreamOwned::new(conn, tcp)))
}

#[cfg(not(feature = "net"))]
fn tls(_host: &str, _tcp: TcpStream) -> Result<Box<dyn Io>, String> {
    Err("this build has no TLS support (built without the net feature)".into())
}

/// Delivers one message to every recipient of `cfg`.
pub fn send_message(cfg: &MailConfig, message: &str) -> Result<(), String> {
    let tcp = connect_tcp(cfg)?;
    match cfg.security {
        Security::Plain => {
            let mut r = BufReader::new(tcp);
            expect(&read_reply(&mut r)?, &[220], "the connection")?;
            let lines = ehlo(&mut r)?;
            finish(&mut r, cfg, &lines, message)
        }
        Security::Implicit => {
            let mut r = BufReader::new(tls(&cfg.host, tcp)?);
            expect(&read_reply(&mut r)?, &[220], "the connection")?;
            let lines = ehlo(&mut r)?;
            finish(&mut r, cfg, &lines, message)
        }
        Security::StartTls => {
            let mut plain = BufReader::new(tcp);
            expect(&read_reply(&mut plain)?, &[220], "the connection")?;
            let lines = ehlo(&mut plain)?;
            if !lines.iter().any(|l| l == "STARTTLS") {
                // The password is never sent in the clear.
                return Err("the mail server does not offer STARTTLS, so nothing was sent".into());
            }
            expect(&command(&mut plain, "STARTTLS")?, &[220], "STARTTLS")?;
            // The server sends nothing more until we start the handshake.
            let tcp = plain.into_inner();
            let mut r = BufReader::new(tls(&cfg.host, tcp)?);
            let lines = ehlo(&mut r)?;
            finish(&mut r, cfg, &lines, message)
        }
    }
}

/// Sends `alerts` to the configured recipients, at most [`MAX_PER_EMAIL`] to
/// a message. Returns how many alerts were delivered (in order) and the
/// error that stopped the rest, so the caller records only those delivered.
pub fn send_alerts(cfg: &MailConfig, alerts: &[&Alert], now_unix: u64) -> (usize, Option<String>) {
    let parts = alerts.len().div_ceil(MAX_PER_EMAIL);
    let mut done = 0;
    for (i, chunk) in alerts.chunks(MAX_PER_EMAIL).enumerate() {
        let (subject, body) = compose(chunk, i + 1, parts);
        let message = build_message(&cfg.from, &cfg.to, &subject, &body, now_unix, i as u64);
        match send_message(cfg, &message) {
            Ok(()) => done += chunk.len(),
            // Delivered to some recipients: the alerts count as sent.
            Err(e) if e.starts_with("sent, but") => {
                done += chunk.len();
                return (done, Some(format!("email: {e}")));
            }
            Err(e) => return (done, Some(format!("email: {e}"))),
        }
    }
    (done, None)
}

/// Sends a ready-made text (the daily digest).
pub fn send_text(cfg: &MailConfig, subject: &str, body: &str, now_unix: u64) -> Result<(), String> {
    let message = build_message(&cfg.from, &cfg.to, subject, body, now_unix, 0);
    send_message(cfg, &message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[cfg(feature = "net")]
    #[test]
    fn smtp_tls_builds_with_an_explicit_provider() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        // Construct the real TLS client without contacting a mail server.
        assert!(tls("mail.example.org", tcp).is_ok());
    }

    #[test]
    fn urls_are_read_without_ever_showing_the_password() {
        let c = MailConfig::parse(
            "smtps://me%40example.com:p%40ss%3Aword@smtp.example.com",
            "alerts@example.com",
            "a@example.com, b@example.org",
        )
        .unwrap();
        assert_eq!(
            (c.host.as_str(), c.port, c.security),
            ("smtp.example.com", 465, Security::Implicit)
        );
        assert_eq!(c.user.as_deref(), Some("me@example.com"));
        assert_eq!(c.password.as_deref(), Some("p@ss:word"));
        assert_eq!(c.to.len(), 2);
        assert!(!format!("{c:?}").contains("ss:word"));

        let c = MailConfig::parse("smtp://u:p@mail.example.com:2525", "a@b.co", "c@d.co").unwrap();
        assert_eq!((c.port, c.security), (2525, Security::StartTls));
        let c = MailConfig::parse("smtp://mail.example.com", "a@b.co", "c@d.co").unwrap();
        assert_eq!((c.port, c.security), (587, Security::StartTls));
        let c = MailConfig::parse("smtp://127.0.0.1:2525", "a@b.co", "c@d.co").unwrap();
        assert_eq!(c.security, Security::Plain);
    }

    #[test]
    fn bad_settings_are_refused_with_messages_that_hold_no_secret() {
        for (url, from, to) in [
            ("http://x.com", "a@b.co", "c@d.co"),
            ("smtp://u:p@x.com", "not an address", "c@d.co"),
            ("smtp://u:p@x.com", "a@b.co", ""),
            ("smtp://u:p@x.com", "a@b.co", "c@d.co\r\nBcc: z@z.co"),
            ("smtp://upass@x.com", "a@b.co", "c@d.co"),
        ] {
            let e = MailConfig::parse(url, from, to).unwrap_err();
            assert!(!e.contains("upass") && !e.contains("p@x"), "{e}");
        }
    }

    #[test]
    fn addresses_cannot_carry_headers_or_commands() {
        assert!(valid_address("a.b+c@example.co.uk"));
        for bad in [
            "a@b",
            "a b@c.co",
            "a@b.co>",
            "<a@b.co>",
            "a@@b.co",
            "a@b.co\r\nX: y",
            "",
        ] {
            assert!(!valid_address(bad), "{bad:?}");
        }
    }

    #[test]
    fn base64_and_dates_are_right() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(rfc2822(0), "Thu, 01 Jan 1970 00:00:00 +0000");
        let days = oe_core::Date::from_ymd(1970, 1, 1)
            .unwrap()
            .days_until(oe_core::Date::from_ymd(2026, 12, 11).unwrap());
        let secs = days as u64 * 86_400 + 15 * 3600 + 4 * 60 + 5;
        assert_eq!(rfc2822(secs), "Fri, 11 Dec 2026 15:04:05 +0000");
    }

    #[test]
    fn a_message_has_crlf_lines_an_encoded_subject_and_a_base64_body() {
        let to = vec!["c@d.co".to_string()];
        let m = build_message(
            "a@b.co",
            &to,
            "Käufe at ACME\r\nBcc: x@y.co",
            "line one\nline two\n.dot",
            0,
            7,
        );
        assert!(m.contains("Subject: =?UTF-8?B?"));
        assert!(!m.contains("Bcc:"));
        assert!(m.contains("Message-ID: <oe.0.7@b.co>\r\n"));
        let (head, body) = m.split_once("\r\n\r\n").unwrap();
        assert!(head.lines().all(|l| !l.is_empty()));
        assert!(body.lines().all(|l| l.len() <= 76));
        assert!(
            !m.contains("\n.dot"),
            "the body is encoded, so no line can start a command"
        );
    }

    /// A stand-in SMTP server on this machine. `offer` is its EHLO lines;
    /// returns everything the client sent (the DATA text included).
    fn server(
        offer: &'static [&'static str],
        reject_rcpt: bool,
    ) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut r = BufReader::new(stream);
            let mut got = Vec::new();
            let say = |r: &mut BufReader<TcpStream>, s: &str| {
                r.get_mut()
                    .write_all(format!("{s}\r\n").as_bytes())
                    .unwrap();
            };
            say(&mut r, "220 stand-in ready");
            let mut in_data = false;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let line = line.trim_end().to_string();
                got.push(line.clone());
                if in_data {
                    if line == "." {
                        in_data = false;
                        say(&mut r, "250 queued");
                    }
                    continue;
                }
                let up = line.to_ascii_uppercase();
                if up.starts_with("EHLO") {
                    for (i, o) in offer.iter().enumerate() {
                        let sep = if i + 1 == offer.len() { ' ' } else { '-' };
                        say(&mut r, &format!("250{sep}{o}"));
                    }
                } else if up.starts_with("AUTH PLAIN") {
                    say(&mut r, "235 ok");
                } else if up.starts_with("MAIL FROM") {
                    say(&mut r, "250 ok");
                } else if up.starts_with("RCPT TO") {
                    say(&mut r, if reject_rcpt { "550 no" } else { "250 ok" });
                } else if up == "DATA" {
                    say(&mut r, "354 go");
                    in_data = true;
                } else if up == "QUIT" {
                    say(&mut r, "221 bye");
                    break;
                } else {
                    say(&mut r, "500 what");
                }
            }
            got
        });
        (port, handle)
    }

    fn local(port: u16, security: Security) -> MailConfig {
        let mut c = MailConfig::parse(
            &format!("smtp://me:secret@127.0.0.1:{port}"),
            "alerts@example.com",
            "a@example.com,b@example.com",
        )
        .unwrap();
        c.security = security;
        c
    }

    #[test]
    fn a_message_goes_through_the_whole_conversation() {
        let (port, h) = server(&["stand-in", "AUTH PLAIN LOGIN", "8BITMIME"], false);
        let cfg = local(port, Security::Plain);
        let message = build_message(&cfg.from, &cfg.to, "Test", "hello\n.dots\n", 0, 0);
        send_message(&cfg, &message).unwrap();
        let got = h.join().unwrap();
        assert!(got[0].starts_with("EHLO "));
        let token = base64(b"\0me\0secret");
        assert_eq!(got[1], format!("AUTH PLAIN {token}"));
        assert_eq!(got[2], "MAIL FROM:<alerts@example.com>");
        assert_eq!(got[3], "RCPT TO:<a@example.com>");
        assert_eq!(got[4], "RCPT TO:<b@example.com>");
        assert_eq!(got[5], "DATA");
        assert!(got.contains(&"Subject: Test".to_string()));
        assert!(got.contains(&".".to_string()));
        assert_eq!(got.last().unwrap(), "QUIT");
    }

    #[test]
    fn no_password_goes_out_without_starttls() {
        let (port, h) = server(&["stand-in", "AUTH PLAIN"], false);
        let err = send_message(&local(port, Security::StartTls), "x").unwrap_err();
        assert!(err.contains("STARTTLS"), "{err}");
        assert!(!err.contains("secret"));
        let got = h.join().unwrap();
        assert!(
            got.iter()
                .all(|l| !l.to_ascii_uppercase().starts_with("AUTH")),
            "{got:?}"
        );
    }

    #[test]
    fn a_login_is_refused_when_the_server_offers_no_method_we_know() {
        let (port, h) = server(&["stand-in", "AUTH XOAUTH2"], false);
        let err = send_message(&local(port, Security::Plain), "x").unwrap_err();
        assert!(err.contains("login method"), "{err}");
        drop(h);
    }

    /// Checks the TLS code against a real public mail server, with no login
    /// and no message: connects, reads the greeting, says EHLO, quits. Run by
    /// hand: `OE_TEST_SMTP_HOST=smtp.gmail.com cargo test -p oe-alerts
    /// real_server -- --ignored --nocapture`.
    #[cfg(feature = "net")]
    #[test]
    #[ignore]
    fn real_server_greets_over_implicit_tls_and_starttls() {
        let host = std::env::var("OE_TEST_SMTP_HOST").expect("set OE_TEST_SMTP_HOST");
        // Implicit TLS on 465.
        let mut cfg =
            MailConfig::parse(&format!("smtps://{host}:465"), "a@b.co", "c@d.co").unwrap();
        let tcp = connect_tcp(&cfg).unwrap();
        let mut r = BufReader::new(tls(&cfg.host, tcp).unwrap());
        expect(&read_reply(&mut r).unwrap(), &[220], "greeting").unwrap();
        let lines = ehlo(&mut r).unwrap();
        println!("implicit TLS ok; AUTH offered: {:?}", auth_mechs(&lines));
        let _ = command(&mut r, "QUIT");
        // STARTTLS on 587.
        cfg.port = 587;
        cfg.security = Security::StartTls;
        let tcp = connect_tcp(&cfg).unwrap();
        let mut plain = BufReader::new(tcp);
        expect(&read_reply(&mut plain).unwrap(), &[220], "greeting").unwrap();
        let lines = ehlo(&mut plain).unwrap();
        assert!(lines.iter().any(|l| l == "STARTTLS"), "{lines:?}");
        expect(
            &command(&mut plain, "STARTTLS").unwrap(),
            &[220],
            "starttls",
        )
        .unwrap();
        let mut r = BufReader::new(tls(&cfg.host, plain.into_inner()).unwrap());
        let lines = ehlo(&mut r).unwrap();
        println!("STARTTLS ok; AUTH offered: {:?}", auth_mechs(&lines));
        let _ = command(&mut r, "QUIT");
    }

    #[test]
    fn no_accepted_recipient_is_an_error() {
        let (port, h) = server(&["stand-in", "AUTH PLAIN"], true);
        let err = send_message(&local(port, Security::Plain), "x").unwrap_err();
        assert!(err.contains("no recipient"), "{err}");
        drop(h);
    }
}
