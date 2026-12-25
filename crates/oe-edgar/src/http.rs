//! Shared transport for downloads and webhook delivery (net feature only).

use crate::ratelimit::RateLimiter;
use std::cell::Cell;
use std::io::ErrorKind;
use std::time::{Duration, Instant};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{ConnectionDetails, Connector, DefaultConnector};
pub use ureq::Agent;
use ureq::Error;
use url::Url;

pub type Response = ureq::http::Response<ureq::Body>;

/// A total budget for normal requests. Bulk downloads have no overall deadline.
pub fn agent(user_agent: &str, total: Option<Duration>) -> Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(rustls::crypto::aws_lc_rs::default_provider().into())
        .build();
    let connect_secs = if total.is_some() { 30 } else { 15 };
    let config = Agent::config_builder()
        .tls_config(tls)
        .proxy(None) // ureq 2 was built without proxy-from-env
        .user_agent(user_agent)
        .http_status_as_error(false) // keep Retry-After and the status together
        .max_redirects(0) // handled below, including POST 307/308
        .max_idle_connections(100)
        .max_idle_connections_per_host(1)
        .max_idle_age(Duration::MAX)
        .timeout_global(total)
        .timeout_connect(Some(Duration::from_secs(connect_secs)))
        .timeout_per_read(total.is_none().then_some(Duration::from_secs(60)))
        .build();
    Agent::with_parts(config, TrackConnect::default(), DefaultResolver::default())
}

// ureq 2 retried a GET once if the server closed a recycled socket before
// sending headers. In ureq 3 only a fresh connection invokes the connector.
// Each blocking call stays on the caller's thread, even with a shared agent.
thread_local! {
    static CONNECTED: Cell<bool> = const { Cell::new(false) };
}

#[derive(Debug, Default)]
struct TrackConnect(DefaultConnector);

impl Connector for TrackConnect {
    type Out = <DefaultConnector as Connector>::Out;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, Error> {
        CONNECTED.set(true);
        self.0.connect(details, chained)
    }
}

pub fn retry_after(response: &Response) -> Option<&str> {
    response.headers().get("Retry-After")?.to_str().ok()
}

#[derive(Clone, Copy)]
pub enum Request<'a> {
    Download,
    ApiGet(Option<&'a str>),
    ApiPost(&'a str),
    Webhook(&'a str),
}

pub fn send(
    agent: &Agent,
    url: &str,
    request: Request<'_>,
    limiter: Option<&RateLimiter>,
) -> Result<Response, Error> {
    let mut url = Url::parse(url).map_err(|_| Error::BadUri("invalid URL".into()))?;
    let mut body = match request {
        Request::ApiPost(s) | Request::Webhook(s) => Some(s),
        _ => None,
    };
    let mut token = match request {
        Request::ApiGet(t) => t,
        _ => None,
    };
    let json = matches!(request, Request::ApiGet(_) | Request::ApiPost(_));
    let mut redirects = 0;
    let mut retried = false;
    let mut start = None;
    loop {
        if let Some(limiter) = limiter {
            limiter.acquire();
        }
        let started = start.get_or_insert_with(Instant::now);
        let remaining = agent
            .config()
            .timeouts()
            .global
            .map(|t| t.saturating_sub(started.elapsed()));
        if remaining == Some(Duration::ZERO) {
            return Err(Error::Timeout(ureq::Timeout::Global));
        }
        url.set_fragment(None);
        CONNECTED.set(false);
        let result = if let Some(payload) = body {
            let mut req = agent
                .post(url.as_str())
                .header("Content-Type", "application/json");
            if json {
                req = req.header("Accept", "application/json");
            }
            req.config().timeout_global(remaining).build().send(payload)
        } else {
            let mut req = agent.get(url.as_str());
            if json {
                req = req.header("Accept", "application/json");
            }
            if matches!(request, Request::ApiPost(_) | Request::Webhook(_)) {
                req = req.header("Content-Type", "application/json");
            }
            if let Some(t) = token {
                req = req.header("Authorization", format!("Token {t}"));
            }
            req.config().timeout_global(remaining).build().call()
        };
        let response = match result {
            Err(Error::Io(e))
                if body.is_none()
                    && !retried
                    && !CONNECTED.get()
                    && matches!(
                        e.kind(),
                        ErrorKind::UnexpectedEof
                            | ErrorKind::ConnectionReset
                            | ErrorKind::ConnectionAborted
                            | ErrorKind::BrokenPipe
                    ) =>
            {
                retried = true;
                continue;
            }
            result => result?,
        };

        // ureq 2 counted the first response against its limit of five.
        let status = response.status().as_u16();
        if !(300..399).contains(&status) {
            return Ok(response);
        }
        if redirects == 4 {
            return Err(Error::TooManyRedirects);
        }
        let Some(location) = response.headers().get("Location") else {
            return Ok(response);
        };
        match status {
            301..=303 => body = None,
            307 | 308 if body.is_none() => {}
            _ => return Ok(response), // never replay a POST on 307/308
        }
        url = url
            .join(location.to_str().map_err(|_| Error::RedirectFailed)?)
            .map_err(|_| Error::RedirectFailed)?;
        token = None;
        redirects += 1;
        retried = false;
    }
}

pub fn error_kind(e: &Error) -> &'static str {
    match e {
        Error::Timeout(_) => "timeout",
        Error::HostNotFound => "DNS",
        Error::TooManyRedirects | Error::RedirectFailed => "redirect",
        Error::Rustls(_) | Error::Tls(_) => "TLS",
        Error::BadUri(_) | Error::Http(_) => "invalid request",
        _ => "connection",
    }
}
