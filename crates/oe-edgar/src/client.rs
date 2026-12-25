//! Blocking HTTP client for EDGAR (built with the `net` feature).

use crate::http::{self, Request};
use crate::ratelimit::RateLimiter;
use crate::{validate_user_agent, UserAgentError, REQUESTS_PER_SECOND};
use std::fmt;
use std::io::Read;
use std::time::Duration;

#[derive(Debug)]
pub enum EdgarError {
    UserAgent(UserAgentError),
    /// The server answered with an error status (403 often means a missing
    /// or rejected User-Agent; 429 means too many requests).
    Status {
        url: String,
        code: u16,
    },
    Transport {
        url: String,
        message: String,
    },
    Body {
        url: String,
        message: String,
    },
}

impl fmt::Display for EdgarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EdgarError::UserAgent(e) => write!(f, "{e}"),
            EdgarError::Status { url, code } => write!(f, "HTTP {code} from {url}"),
            EdgarError::Transport { url, message } => {
                write!(f, "request to {url} failed: {message}")
            }
            EdgarError::Body { url, message } => write!(f, "could not read {url}: {message}"),
        }
    }
}

impl std::error::Error for EdgarError {}

pub struct EdgarClient {
    agent: ureq::Agent,
    /// Separate agent for streamed bulk downloads (`save_to_file`): connect
    /// and per-read timeouts, with no overall request deadline that would cut
    /// off multi-hundred-megabyte zips on slower links.
    stream_agent: ureq::Agent,
    limiter: RateLimiter,
}

impl EdgarClient {
    /// `user_agent` must name you and give an email, as the SEC requires.
    pub fn new(user_agent: &str) -> Result<Self, EdgarError> {
        let ua = validate_user_agent(user_agent).map_err(EdgarError::UserAgent)?;
        // ureq 3 assumes a configured header is valid and unwraps it on send.
        ureq::http::HeaderValue::from_str(&ua).map_err(|_| {
            EdgarError::UserAgent(UserAgentError("invalid HTTP header value".into()))
        })?;
        let agent = http::agent(&ua, Some(Duration::from_secs(30)));
        let stream_agent = http::agent(&ua, None);
        Ok(EdgarClient {
            agent,
            stream_agent,
            limiter: RateLimiter::per_second(REQUESTS_PER_SECOND),
        })
    }

    /// A client for a public site other than the SEC (the House Clerk's
    /// disclosures): its own rate limit, and a plain product name as the
    /// User-Agent, with no personal details (those are for the SEC only).
    pub fn other_site(requests_per_second: u32) -> Self {
        let ua = concat!(
            "OwnershipEngine/",
            env!("CARGO_PKG_VERSION"),
            " (open-source research tool)"
        );
        let agent = http::agent(ua, Some(Duration::from_secs(60)));
        let stream_agent = http::agent(ua, None);
        EdgarClient {
            agent,
            stream_agent,
            limiter: RateLimiter::per_second(requests_per_second.max(1)),
        }
    }

    /// Like [`EdgarClient::other_site`] for a service limited per minute.
    pub fn other_site_per_minute(requests_per_minute: u32) -> Self {
        let mut c = Self::other_site(1);
        c.limiter = RateLimiter::per_minute(requests_per_minute);
        c
    }

    /// `GET` from a JSON API, optionally with `Authorization: Token <key>`
    /// (the key is never part of a URL or an error). A 429 waits for
    /// `Retry-After`; server errors and dropped connections are tried again.
    pub fn api_get(&self, url: &str, token: Option<&str>) -> Result<Vec<u8>, EdgarError> {
        self.api_call(url, Request::ApiGet(token))
    }

    /// `POST` a JSON body to a JSON API, with the same patience as
    /// [`EdgarClient::api_get`].
    pub fn api_post_json(&self, url: &str, body: &str) -> Result<Vec<u8>, EdgarError> {
        self.api_call(url, Request::ApiPost(body))
    }

    fn api_call(&self, url: &str, request: Request<'_>) -> Result<Vec<u8>, EdgarError> {
        const SERVER_WAITS: [u64; 3] = [5, 30, 120];
        let (mut throttled, mut failures) = (0u32, 0usize);
        loop {
            let error = match http::send(&self.agent, url, request, Some(&self.limiter)) {
                Ok(response) if response.status() == 429 => {
                    throttled += 1;
                    if throttled > 10 {
                        return Err(EdgarError::Status {
                            url: url.to_string(),
                            code: 429,
                        });
                    }
                    let secs = retry_after_seconds(http::retry_after(&response));
                    eprintln!("the service asked to slow down: waiting {secs} s");
                    std::thread::sleep(Duration::from_secs(secs));
                    continue;
                }
                Ok(response) if response.status().as_u16() >= 400 => {
                    let code = response.status().as_u16();
                    let e = EdgarError::Status {
                        url: url.to_string(),
                        code,
                    };
                    if code < 500 {
                        return Err(e);
                    }
                    e
                }
                Ok(response) => {
                    let mut bytes = Vec::new();
                    match response.into_body().into_reader().read_to_end(&mut bytes) {
                        Ok(_) => return Ok(bytes),
                        Err(e) => EdgarError::Body {
                            url: url.to_string(),
                            message: e.to_string(),
                        },
                    }
                }
                Err(other) => EdgarError::Transport {
                    url: url.to_string(),
                    message: other.to_string(),
                },
            };
            let Some(wait) = SERVER_WAITS.get(failures) else {
                return Err(error);
            };
            failures += 1;
            eprintln!("{error}; trying again in {wait} s");
            std::thread::sleep(Duration::from_secs(*wait));
        }
    }

    pub fn from_env() -> Result<Self, EdgarError> {
        let ua = crate::user_agent_from_env().map_err(EdgarError::UserAgent)?;
        Self::new(&ua)
    }

    /// Fetches a URL as text, waiting for a rate-limit slot first.
    pub fn get_text(&self, url: &str) -> Result<String, EdgarError> {
        Ok(crate::decode_body(self.get_bytes(url)?))
    }

    /// Fetches a URL as raw bytes (zip files, PDFs), waiting for a
    /// rate-limit slot first.
    pub fn get_bytes(&self, url: &str) -> Result<Vec<u8>, EdgarError> {
        let mut bytes = Vec::new();
        self.open(url)?
            .read_to_end(&mut bytes)
            .map_err(|e| EdgarError::Body {
                url: url.to_string(),
                message: e.to_string(),
            })?;
        Ok(bytes)
    }

    /// Streams a URL into `path` without holding it in memory. The body goes
    /// to `<path>.part` first and is renamed when complete, so an interrupted
    /// download never leaves a truncated file under the final name. Returns
    /// the number of bytes written.
    pub fn save_to_file(&self, url: &str, path: &std::path::Path) -> Result<u64, EdgarError> {
        let body_err = |message: String| EdgarError::Body {
            url: url.to_string(),
            message,
        };
        let mut reader = self.open_with(&self.stream_agent, url)?;
        let part = path.with_extension(match path.extension() {
            Some(e) => format!("{}.part", e.to_string_lossy()),
            None => "part".to_string(),
        });
        let mut file = std::fs::File::create(&part)
            .map_err(|e| body_err(format!("{}: {e}", part.display())))?;
        let n = std::io::copy(&mut reader, &mut file).map_err(|e| body_err(e.to_string()))?;
        drop(file);
        std::fs::rename(&part, path).map_err(|e| body_err(format!("{}: {e}", path.display())))?;
        Ok(n)
    }

    fn open(&self, url: &str) -> Result<ureq::BodyReader<'static>, EdgarError> {
        self.open_with(&self.agent, url)
    }

    fn open_with(
        &self,
        agent: &ureq::Agent,
        url: &str,
    ) -> Result<ureq::BodyReader<'static>, EdgarError> {
        let response =
            http::send(agent, url, Request::Download, Some(&self.limiter)).map_err(|e| {
                EdgarError::Transport {
                    url: url.to_string(),
                    message: e.to_string(),
                }
            })?;
        let code = response.status().as_u16();
        if code >= 400 {
            return Err(EdgarError::Status {
                url: url.to_string(),
                code,
            });
        }
        // The convenience readers impose a 10 MiB cap. Filings and archives
        // can be larger, so keep the unlimited streaming reader.
        Ok(response.into_body().into_reader())
    }
}

/// `Retry-After` in seconds; a minute when absent or unreadable, never more
/// than a quarter of an hour.
fn retry_after_seconds(header: Option<&str>) -> u64 {
    header
        .and_then(|h| h.trim().parse::<u64>().ok())
        .unwrap_or(60)
        .clamp(1, 900)
}

#[cfg(test)]
mod tests;
