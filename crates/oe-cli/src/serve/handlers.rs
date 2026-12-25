//! API route handlers and database worker state.

use super::auth::{app_link, Config};
use super::fundsjson::{
    company_moves_json, compare_json, compare_query, managers_json, managers_query, moves_query,
    position_moves_json,
};
use super::http::{is_date, query_params, Request, Response};
use super::json::*;
use super::{CACHE_FOR, LOOKUP_LIMIT, MAX_CACHE_BYTES, MAX_CACHE_ENTRIES, MAX_NAME};
use oe_alerts::render::{json_number, json_string};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;
struct CompanyVotesQuery {
    cik: i64,
    season: Option<i32>,
    meeting: Option<String>,
}

const COMPANY_VOTES_USAGE: &str =
    "expected ?cik=<the company's CIK>[&season=<year>|&meeting=<YYYY-MM-DD>]";

/// `2026-12-25T14:08:15.123456Z`, exactly as `read_at` is written.
fn is_read_at(s: &str) -> bool {
    let b = s.as_bytes();
    let below = |at: usize, max: u32| {
        s.get(at..at + 2)
            .filter(|t| t.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|t| t.parse::<u32>().ok())
            .is_some_and(|n| n < max)
    };
    s.is_ascii()
        && b.len() == 27
        && is_date(&s[..10])
        && (b[10], b[13], b[16], b[19], b[26]) == (b'T', b':', b':', b'.', b'Z')
        && below(11, 24)
        && below(14, 60)
        && below(17, 60)
        && b[20..26].iter().all(u8::is_ascii_digit)
}

const WATCH_USAGE: &str = "expected {\"items\": [{\"key\", \"kind\": \"company\", \"cik\"} or {\"key\", \"kind\": \"investor\", \"id\"}, ...], each with optional \"since\" and \"seen\"}";

/// The pins of a `POST /v1/watchlist/new` body.
pub fn watch_pins(body: &oe_edgar::json::Json) -> Result<Vec<oe_store::Pin>, &'static str> {
    use oe_edgar::json::Json;
    let items = body
        .get("items")
        .and_then(Json::as_array)
        .ok_or(WATCH_USAGE)?;
    if items.is_empty() || items.len() > oe_store::MAX_PINS {
        return Err("items must hold 1 to 8 pins");
    }
    let present = |i: &Json, k: &str| i.get(k).is_some_and(|v| !matches!(v, Json::Null));
    let text = |i: &Json, k: &str| -> Option<String> {
        i.get(k)
            .and_then(Json::as_str)
            .filter(|v| {
                !v.is_empty() && v.chars().count() <= MAX_NAME && !v.chars().any(char::is_control)
            })
            .map(str::to_string)
    };
    let mut pins = Vec::with_capacity(items.len());
    for i in items {
        let key = text(i, "key").ok_or(WATCH_USAGE)?;
        let id = match i.get("kind").and_then(Json::as_str) {
            Some("company") => i
                .get("cik")
                .and_then(Json::as_f64)
                .filter(|c| c.fract() == 0.0 && (1.0..1e10).contains(c))
                .map(|c| oe_store::PinId::Company(c as i64)),
            Some("investor") => text(i, "id").map(oe_store::PinId::Investor),
            _ => None,
        }
        .ok_or(WATCH_USAGE)?;
        let since = if present(i, "since") {
            Some(
                text(i, "since")
                    .filter(|s| is_read_at(s))
                    .ok_or("since must be a read_at this endpoint gave")?,
            )
        } else {
            None
        };
        let seen: Vec<String> = if present(i, "seen") {
            i.get("seen")
                .and_then(Json::as_str_vec)
                .filter(|v| {
                    v.len() <= oe_store::MAX_ROWS
                        && v.iter().all(|s| {
                            !s.is_empty()
                                && s.len() <= 40
                                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        })
                })
                .ok_or("seen must be a list of at most 300 filing numbers")?
                .into_iter()
                .map(str::to_string)
                .collect()
        } else {
            Vec::new()
        };
        pins.push(oe_store::Pin {
            key,
            id,
            since,
            seen,
        });
    }
    Ok(pins)
}

fn positive_id(v: Option<&String>) -> Option<i64> {
    v.and_then(|c| c.trim().parse::<i64>().ok())
        .filter(|c| *c > 0)
}

fn season_param(v: Option<&String>) -> Result<Option<i32>, ()> {
    v.map(|s| {
        s.trim()
            .parse::<i32>()
            .ok()
            .filter(|y| (2000..2100).contains(y))
            .ok_or(())
    })
    .transpose()
}

fn company_votes_query(query: &str) -> Result<CompanyVotesQuery, &'static str> {
    let p = query_params(query)?;
    let known = p
        .keys()
        .all(|k| matches!(k.as_str(), "cik" | "season" | "meeting"));
    let meeting = p.get("meeting").map(|d| d.trim().to_string());
    let season = season_param(p.get("season")).map_err(|_| COMPANY_VOTES_USAGE)?;
    let cik = positive_id(p.get("cik")).filter(|_| known);
    let Some(cik) = cik else {
        return Err(COMPANY_VOTES_USAGE);
    };
    if meeting.as_deref().is_some_and(|d| !is_date(d)) || (meeting.is_some() && season.is_some()) {
        return Err(COMPANY_VOTES_USAGE);
    }
    Ok(CompanyVotesQuery {
        cik,
        season,
        meeting,
    })
}

/// The matter and whether only votes against management are wanted.
fn matter_query(query: &str) -> Result<(i32, bool), &'static str> {
    const USAGE: &str = "expected ?id=<matter_id>[&side=all|against_management]";
    let p = query_params(query)?;
    let known = p.keys().all(|k| matches!(k.as_str(), "id" | "side"));
    let id = positive_id(p.get("id"))
        .and_then(|i| i32::try_from(i).ok())
        .filter(|_| known)
        .ok_or(USAGE)?;
    match p.get("side").map(String::as_str) {
        None | Some("all") => Ok((id, false)),
        Some("against_management") => Ok((id, true)),
        Some(_) => Err(USAGE),
    }
}

struct FundVotesQuery {
    of: oe_store::VotesOf,
    season: Option<i32>,
    company: Option<i64>,
    offset: i64,
}

fn fund_votes_query(query: &str) -> Result<FundVotesQuery, &'static str> {
    const USAGE: &str = "expected ?series=<S000000000> or ?cik=<filer CIK>, with optional season, company and offset";
    let p = query_params(query)?;
    let known = p.keys().all(|k| {
        matches!(
            k.as_str(),
            "series" | "cik" | "season" | "company" | "offset"
        )
    });
    let series = p.get("series").map(|s| s.trim().to_string());
    let of = match (series, p.get("cik")) {
        (Some(s), None)
            if s.len() == 10
                && s.starts_with('S')
                && s[1..].bytes().all(|b| b.is_ascii_digit()) =>
        {
            oe_store::VotesOf::Series(s)
        }
        (None, Some(c)) => oe_store::VotesOf::Filer(positive_id(Some(c)).ok_or(USAGE)?),
        _ => return Err(USAGE),
    };
    let season = season_param(p.get("season")).map_err(|_| USAGE)?;
    let company = match p.get("company") {
        Some(c) => Some(positive_id(Some(c)).ok_or(USAGE)?),
        None => None,
    };
    let offset = match p.get("offset") {
        Some(o) => o
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|o| (0..=100_000).contains(o))
            .ok_or(USAGE)?,
        None => 0,
    };
    if !known {
        return Err(USAGE);
    }
    Ok(FundVotesQuery {
        of,
        season,
        company,
        offset,
    })
}

/// The `/v1/events` filter from the query string, checked.
pub fn event_filter(query: &str) -> Result<oe_store::EventFilter, String> {
    let params = query_params(query)?;
    let mut f = oe_store::EventFilter {
        limit: 50,
        ..Default::default()
    };
    for (k, v) in &params {
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        match k.as_str() {
            "since" | "until" => {
                if !is_date(v) {
                    return Err(format!("{k} must be a date YYYY-MM-DD"));
                }
                if k == "since" {
                    f.since = Some(v.to_string());
                } else {
                    f.until = Some(v.to_string());
                }
            }
            "rule" => {
                if v.len() > 60
                    || !v.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b"._@".contains(&b)
                    })
                {
                    return Err(
                        "rule must look like insider.cluster_buy or insider.cluster_buy@1".into(),
                    );
                }
                f.rule = Some(v.to_string());
            }
            "ticker" => {
                if v.len() > 12
                    || !v
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                {
                    return Err("ticker must be letters, digits, '.' or '-'".into());
                }
                f.ticker = Some(v.to_string());
            }
            "cik" => f.issuer_cik = Some(v.parse().map_err(|_| "cik must be a number")?),
            "investor" => {
                if v.len() > 200 || v.chars().any(char::is_control) {
                    return Err(
                        "investor must be a valid registry id such as inv:cik:1067983".into(),
                    );
                }
                f.investor_id = Some(v.to_string());
            }
            "min_amount" => {
                let m: f64 = v.parse().map_err(|_| "min_amount must be a number")?;
                if !m.is_finite() {
                    return Err("min_amount must be a number".into());
                }
                f.min_amount = Some(m);
            }
            "q" => {
                if v.chars().count() > 100 {
                    return Err("q must be at most 100 characters".into());
                }
                f.text = Some(v.to_string());
            }
            "limit" => {
                f.limit = v
                    .parse()
                    .ok()
                    .filter(|n| (1..=500).contains(n))
                    .ok_or("limit must be 1 to 500")?
            }
            "offset" => {
                f.offset = v
                    .parse()
                    .ok()
                    .filter(|n| (0..=1_000_000).contains(n))
                    .ok_or("offset must be 0 to 1000000")?
            }
            "sort" => {
                f.largest_first = match v {
                    "newest" => false,
                    "largest" => true,
                    _ => return Err("sort must be newest or largest".into()),
                }
            }
            other => return Err(format!("unknown parameter {other:?}")),
        }
    }
    Ok(f)
}

/// The `/v1/insider-trades` filter from the query string, checked. `csv`
/// raises the row cap from 200 (a page) to 10,000 (a download).
pub fn insider_trade_filter(
    query: &str,
    csv: bool,
) -> Result<oe_store::InsiderTradeFilter, String> {
    let params = query_params(query)?;
    let cap = if csv {
        oe_store::INSIDER_CSV_MAX_ROWS
    } else {
        oe_store::INSIDER_PAGE_MAX
    };
    let mut f = oe_store::InsiderTradeFilter {
        limit: if csv { cap } else { 50 },
        ..Default::default()
    };
    for (k, v) in &params {
        let v = v.trim();
        if v.is_empty() {
            continue;
        }
        match k.as_str() {
            "since" | "until" => {
                if !is_date(v) {
                    return Err(format!("{k} must be a date YYYY-MM-DD"));
                }
                if k == "since" {
                    f.since = Some(v.to_string());
                } else {
                    f.until = Some(v.to_string());
                }
            }
            "side" => {
                f.side = oe_store::TradeSide::parse(v).ok_or("side must be buy, sell or both")?
            }
            "role" => {
                let mut roles = Vec::new();
                for word in v.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                    let g = oe_store::RoleGroup::parse(word).ok_or(
                        "role must be a comma-separated list of ceo, cfo, officer, director, ten_percent",
                    )?;
                    if !roles.contains(&g) {
                        roles.push(g);
                    }
                }
                f.roles = roles;
            }
            "min_value" | "max_value" => {
                let m: f64 = v.parse().map_err(|_| format!("{k} must be a number"))?;
                if !m.is_finite() || m < 0.0 {
                    return Err(format!("{k} must be a number of 0 or more"));
                }
                if k == "min_value" {
                    f.min_value = Some(m);
                } else {
                    f.max_value = Some(m);
                }
            }
            "ticker" => {
                if v.len() > 12
                    || !v
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                {
                    return Err("ticker must be letters, digits, '.' or '-'".into());
                }
                f.ticker = Some(v.to_string());
            }
            "cik" => {
                f.issuer_cik = Some(
                    v.parse::<i64>()
                        .ok()
                        .filter(|c| *c > 0)
                        .ok_or("cik must be a positive number")?,
                )
            }
            "exclude_plan" => {
                f.exclude_plan = match v {
                    "1" | "true" => true,
                    "0" | "false" => false,
                    _ => return Err("exclude_plan must be 1 or 0".into()),
                }
            }
            "sort" => {
                f.sort = oe_store::TradeSort::parse(v)
                    .ok_or("sort must be value, filed or pct_change")?
            }
            "limit" => {
                f.limit = v
                    .parse()
                    .ok()
                    .filter(|n| (1..=cap).contains(n))
                    .ok_or_else(|| format!("limit must be 1 to {cap}"))?
            }
            "offset" => {
                f.offset = v
                    .parse()
                    .ok()
                    .filter(|n| (0..=1_000_000).contains(n))
                    .ok_or("offset must be 0 to 1000000")?
            }
            other => return Err(format!("unknown parameter {other:?}")),
        }
    }
    Ok(f)
}

/// Every frozen `/v1` route `(method, path)` served by `oe serve`.
/// Used for `405 Method Not Allowed` checks and verified against
/// `docs/api-v1.md` by `api_docs_tests`.
pub(crate) const V1_ROUTES: &[(&str, &str)] = &[
    ("GET", "/v1/health"),
    ("POST", "/v1/lookup"),
    ("POST", "/v1/match"),
    ("POST", "/v1/watchlist/new"),
    ("GET", "/v1/app-link"),
    ("GET", "/v1/status"),
    ("GET", "/v1/sources"),
    ("GET", "/v1/flow"),
    ("GET", "/v1/events"),
    ("GET", "/v1/events/counts"),
    ("GET", "/v1/insider-trades"),
    ("GET", "/v1/insider-trades.csv"),
    ("GET", "/v1/company"),
    ("GET", "/v1/company/as-of"),
    ("GET", "/v1/company/private-raises"),
    ("GET", "/v1/company/context"),
    ("GET", "/v1/company/washington"),
    ("GET", "/v1/companies"),
    ("GET", "/v1/votes/company"),
    ("GET", "/v1/votes/matter"),
    ("GET", "/v1/votes/fund"),
    ("GET", "/v1/filing"),
    ("GET", "/v1/trades"),
    ("GET", "/v1/history"),
    ("GET", "/v1/history/insiders"),
    ("GET", "/v1/history/extremes"),
    ("GET", "/v1/history/outcomes"),
    ("GET", "/v1/prices"),
    ("GET", "/v1/holdings/fund"),
    ("GET", "/v1/holdings/company"),
    ("GET", "/v1/holdings/periods"),
    ("GET", "/v1/holdings/profile"),
    ("GET", "/v1/holdings/family"),
    ("GET", "/v1/holdings/changes"),
    ("GET", "/v1/holdings/managers"),
    ("GET", "/v1/holdings/compare"),
    ("GET", "/v1/holdings/compare.csv"),
    ("GET", "/v1/holdings/moves"),
    ("GET", "/v1/holdings/moves/positions"),
    ("GET", "/v1/holders"),
    ("GET", "/v1/network"),
    ("GET", "/v1/network/interlocks"),
    ("GET", "/v1/network/leaders"),
    ("GET", "/v1/funds/company"),
    ("GET", "/v1/funds/series"),
    ("GET", "/v1/funds/search"),
    ("GET", "/v1/investor"),
    ("GET", "/v1/investor/card"),
    ("GET", "/v1/investor/notices"),
    ("GET", "/v1/investor/form-d"),
    ("GET", "/v1/review"),
    ("GET", "/v1/officials/trades"),
    ("GET", "/v1/officials/active"),
    ("GET", "/v1/officials/rankings"),
    ("GET", "/v1/officials/committees"),
    ("GET", "/v1/studies"),
    ("GET", "/v1/studies/cases"),
    ("GET", "/v1/studies/figures.csv"),
    ("GET", "/v1/studies/cases.csv"),
    ("GET", "/v1/models"),
    ("GET", "/v1/models/run"),
    ("GET", "/v1/models/score"),
    ("GET", "/v1/research"),
    ("GET", "/v1/lab"),
    ("GET", "/v1/lab/strategy"),
    ("GET", "/v1/lab/recommendations"),
];

/// `owner` (self, spouse, joint, child) and `committee` (an id such as HSAG)
/// of a query; a plain 400 when either is not valid.
fn owner_and_committee(
    p: &std::collections::HashMap<String, String>,
) -> Result<(Option<String>, Option<String>), Response> {
    let owner = match p.get("owner").map(|v| v.trim()) {
        None | Some("") => None,
        Some(v) if oe_store::house_rankings::owner_clause(v).is_some() => Some(v.to_string()),
        Some(_) => {
            return Err(Response::error(
                400,
                "owner must be self, spouse, joint or child",
            ))
        }
    };
    let committee = match p.get("committee").map(|v| v.trim()) {
        None | Some("") => None,
        Some(v) if v.len() <= 10 && v.bytes().all(|c| c.is_ascii_alphanumeric()) => {
            Some(v.to_string())
        }
        Some(_) => return Err(Response::error(400, "committee must look like HSAG")),
    };
    Ok((owner, committee))
}

/// Today's date in New York, from the database's clock.
fn eastern_today(client: &mut oe_store::Client) -> Result<String, oe_store::StoreError> {
    Ok(client
        .query_one(
            "SELECT (now() AT TIME ZONE 'America/New_York')::date::text",
            &[],
        )?
        .get(0))
}

pub(crate) struct Shared {
    pub(crate) cfg: Config,
    pub(crate) database_url: Option<String>,
    pub(crate) cache: Mutex<HashMap<String, (Instant, String)>>,
    pub(crate) login_codes: Mutex<Vec<String>>,
}

pub(crate) struct Worker {
    pub(crate) shared: Arc<Shared>,
    pub(crate) client: Option<oe_store::Client>,
}

impl Worker {
    fn db(&mut self) -> Result<&mut oe_store::Client, Response> {
        if self.client.as_mut().is_some_and(|c| c.is_closed()) {
            self.client = None;
        }
        if self.client.is_none() {
            let url = self
                .shared
                .database_url
                .as_deref()
                .ok_or_else(|| Response::error(503, "DATABASE_URL is not set"))?;
            self.client = Some(
                oe_store::connect(url)
                    .map_err(|_| Response::error(503, "the database is not reachable"))?,
            );
        }
        Ok(self.client.as_mut().expect("connected above"))
    }

    pub(crate) fn cached(
        &mut self,
        key: &str,
        make: impl FnOnce(&mut oe_store::Client) -> Result<String, oe_store::StoreError>,
    ) -> Response {
        {
            let guard = self.shared.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, body)) = guard.get(key) {
                if at.elapsed() < CACHE_FOR {
                    return Response::json(200, body.clone());
                }
            }
        }
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match make(client) {
            Ok(body) => {
                let mut guard = self.shared.cache.lock().unwrap_or_else(|e| e.into_inner());
                guard.retain(|_, (at, _)| at.elapsed() < CACHE_FOR);
                if body.len() <= MAX_CACHE_BYTES {
                    let mut total_bytes: usize =
                        guard.values().map(|(_, v)| v.len()).sum::<usize>();
                    if let Some((_, old)) = guard.get(key) {
                        total_bytes = total_bytes.saturating_sub(old.len());
                    }
                    while (guard.len() >= MAX_CACHE_ENTRIES && !guard.contains_key(key))
                        || total_bytes.saturating_add(body.len()) > MAX_CACHE_BYTES
                    {
                        let Some(oldest_key) = guard
                            .iter()
                            .min_by_key(|(_, (at, _))| *at)
                            .map(|(k, _)| k.clone())
                        else {
                            break;
                        };
                        if let Some((_, removed)) = guard.remove(&oldest_key) {
                            total_bytes = total_bytes.saturating_sub(removed.len());
                        }
                    }
                    guard.insert(key.to_string(), (Instant::now(), body.clone()));
                }
                Response::json(200, body)
            }
            Err(e) => self.store_error(e),
        }
    }

    fn store_error(&mut self, e: oe_store::StoreError) -> Response {
        // A broken connection is made again on the next request.
        self.client = None;
        eprintln!("database error: {e}");
        Response::error(500, "database error (see the oe serve window)")
    }

    pub(crate) fn route(&mut self, req: &Request) -> Response {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/v1/health") => Response::json(
                200,
                format!(
                    "{{\"ok\":true,\"service\":\"ownership-engine\",\"version\":{}}}",
                    json_string(env!("CARGO_PKG_VERSION"))
                ),
            ),
            ("POST", "/v1/lookup") => self.lookup(req),
            ("POST", "/v1/match") => self.match_page(req),
            ("POST", "/v1/watchlist/new") => self.watchlist_new(req),
            ("GET", "/v1/app-link") => app_link(&self.shared),
            ("GET", "/v1/status") => {
                self.cached("status", |c| oe_store::status(c).map(status_json))
            }
            ("GET", "/v1/sources") => self.cached("sources", |c| {
                oe_store::data_health(c).map(|h| data_health_json(&h))
            }),
            ("GET", "/v1/flow") => self.cached("flow", |c| {
                oe_store::flow_by_day(c).map(|(days, left)| flow_json(&days, left))
            }),
            ("GET", "/v1/events") => self.events(req),
            ("GET", "/v1/insider-trades") => self.insider_trades(req),
            ("GET", "/v1/insider-trades.csv") => self.insider_trades_csv(req),
            ("GET", "/v1/company") => self.company(req),
            ("GET", "/v1/company/as-of") => self.company_as_of(req),
            ("GET", "/v1/company/private-raises") => self.company_private_raises(req),
            ("GET", "/v1/company/context") => self.company_context(req),
            ("GET", "/v1/company/washington") => self.company_washington(req),
            ("GET", "/v1/companies") => self.companies(req),
            ("GET", "/v1/votes/company") => self.votes_company(req),
            ("GET", "/v1/votes/matter") => self.votes_matter(req),
            ("GET", "/v1/votes/fund") => self.votes_fund(req),
            ("GET", "/v1/filing") => self.filing(req),
            ("GET", "/v1/trades") => self.trades(req),
            ("GET", "/v1/history") => self.cached("history", |c| {
                let st = oe_store::price_status(c)?;
                let groups = oe_store::outcome_summary(c)?;
                Ok(history_json(&st, &groups))
            }),
            ("GET", "/v1/history/insiders") => self.history_insiders(req),
            ("GET", "/v1/history/extremes") => self.history_extremes(req),
            ("GET", "/v1/history/outcomes") => self.history_outcomes(req),
            ("GET", "/v1/prices") => self.prices(req),
            ("GET", "/v1/holdings/fund") => self.holdings_fund(req),
            ("GET", "/v1/holdings/company") => self.holdings_company(req),
            ("GET", "/v1/holdings/periods") => self.holdings_periods(),
            ("GET", "/v1/holders") => self.holders(req),
            ("GET", "/v1/network") => self.network(req),
            ("GET", "/v1/network/interlocks") => self.network_interlocks(req),
            ("GET", "/v1/network/leaders") => self.network_leaders(req),
            ("GET", "/v1/investor") => self.investor(req),
            ("GET", "/v1/investor/card") => self.investor_card(req),
            ("GET", "/v1/investor/notices") => self.investor_notices(req),
            ("GET", "/v1/investor/form-d") => self.investor_form_d(req),
            ("GET", "/v1/review") => self.review(req),
            ("GET", "/v1/holdings/profile") => self.holdings_profile(req),
            ("GET", "/v1/holdings/family") => self.holdings_family(req),
            ("GET", "/v1/funds/company") => self.funds_company(req),
            ("GET", "/v1/funds/series") => self.funds_series(req),
            ("GET", "/v1/funds/search") => self.funds_search(req),
            ("GET", "/v1/holdings/changes") => self.holdings_changes(req),
            ("GET", "/v1/holdings/managers") => self.holdings_managers(req),
            ("GET", "/v1/holdings/compare") => self.holdings_compare(req),
            ("GET", "/v1/holdings/compare.csv") => self.holdings_compare_csv(req),
            ("GET", "/v1/holdings/moves") => self.holdings_moves(req),
            ("GET", "/v1/holdings/moves/positions") => self.holdings_move_positions(req),
            ("GET", "/v1/officials/trades") => self.official_trades(req),
            ("GET", "/v1/officials/active") => self.officials_active(req),
            ("GET", "/v1/officials/rankings") => self.officials_rankings(req),
            ("GET", "/v1/officials/committees") => self.officials_committees(req),
            ("GET", "/v1/studies") => {
                let client = match self.db() {
                    Ok(c) => c,
                    Err(r) => return r,
                };
                match crate::studyjson::studies_json(client) {
                    Ok(body) => Response::json(200, body),
                    Err(e) => self.store_error(e),
                }
            }
            ("GET", "/v1/studies/cases") => self.study_cases(req),
            ("GET", "/v1/studies/figures.csv") => self.study_csv(req, false),
            ("GET", "/v1/studies/cases.csv") => self.study_csv(req, true),
            ("GET", "/v1/models") => self.models_list(),
            ("GET", "/v1/models/run") => self.model_run(req),
            ("GET", "/v1/models/score") => self.model_scores(req),
            ("GET", "/v1/research") => Response::json(200, research_from_files()),
            ("GET", "/v1/lab") => self.lab_overview(),
            ("GET", "/v1/lab/strategy") => self.lab_strategy(req),
            ("GET", "/v1/lab/recommendations") => self.lab_recommendations(req),
            ("GET", "/v1/events/counts") => self.cached("events_counts", |c| {
                oe_store::event_counts(c).map(|rows| counts_json(&rows))
            }),
            (_, path) if V1_ROUTES.iter().any(|(_, p)| *p == path) => {
                Response::error(405, "method not allowed")
            }
            _ => Response::error(404, "no such endpoint"),
        }
    }

    fn events(&mut self, req: &Request) -> Response {
        let mut filter = match event_filter(&req.query) {
            Ok(f) => f,
            Err(m) => return Response::error(400, &m),
        };
        let key = format!("events:{}", req.query);
        self.cached(&key, |client| {
            if let Some(raw) = filter.investor_id.clone() {
                if let Some((canonical, _)) = oe_store::resolve_investor(client, &raw)? {
                    filter.investor_id = Some(canonical);
                }
            }
            let page = oe_store::query_events(client, &filter)?;
            Ok(format!(
                "{{\"total\":{},\"limit\":{},\"offset\":{},\"built_at\":{},\"events\":[{}]}}",
                page.total,
                filter.limit,
                filter.offset,
                opt_str(page.built_at.as_deref()),
                page.events.join(",")
            ))
        })
    }

    fn insider_trades(&mut self, req: &Request) -> Response {
        let filter = match insider_trade_filter(&req.query, false) {
            Ok(f) => f,
            Err(m) => return Response::error(400, &m),
        };
        let key = format!("insider-trades:{}", req.query);
        self.cached(&key, |client| {
            let page = oe_store::insider_trades(client, &filter)?;
            Ok(insider_trades_json(&page, filter.limit, filter.offset))
        })
    }

    fn insider_trades_csv(&mut self, req: &Request) -> Response {
        let filter = match insider_trade_filter(&req.query, true) {
            Ok(f) => f,
            Err(m) => return Response::error(400, &m),
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::insider_trades(client, &filter) {
            Ok(page) => Response {
                status: 200,
                content_type: "text/csv; charset=utf-8",
                body: oe_store::insider_trades_csv(&page.rows).into_bytes(),
                headers: Vec::new(),
            }
            .with(
                "Content-Disposition",
                "attachment; filename=\"insider-trades.csv\"".to_string(),
            ),
            Err(e) => self.store_error(e),
        }
    }

    fn company(&mut self, req: &Request) -> Response {
        let cik = match query_params(&req.query) {
            Ok(p) => p.get("cik").and_then(|c| c.trim().parse::<i64>().ok()),
            Err(_) => None,
        };
        let Some(cik) = cik.filter(|c| *c > 0) else {
            return Response::error(400, "expected ?cik=<the company's CIK>");
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::company(client, cik) {
            Ok(Some(c)) => Response::json(200, company_json(&c)),
            Ok(None) => Response::error(404, "no Form 3/4/5 filing names this company"),
            Err(e) => self.store_error(e),
        }
    }

    fn company_context(&mut self, req: &Request) -> Response {
        let cik = match query_params(&req.query) {
            Ok(p) => p.get("cik").and_then(|c| c.trim().parse::<i64>().ok()),
            Err(_) => None,
        };
        let Some(cik) = cik.filter(|c| *c > 0) else {
            return Response::error(400, "expected ?cik=<the company's CIK>");
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::company_context(client, cik) {
            Ok(c) => Response::json(200, super::contextjson::context_json(&c)),
            Err(e) => self.store_error(e),
        }
    }

    /// `?cik=` the company: its lobbying reports and federal contracts
    /// (ADR 0020), as separate facts.
    fn company_washington(&mut self, req: &Request) -> Response {
        let params = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let cik = params
            .get("cik")
            .and_then(|c| c.trim().parse::<i64>().ok())
            .filter(|c| *c > 0);
        let Some(cik) = cik.filter(|_| params.len() == 1) else {
            return Response::error(400, "expected ?cik=<the company's CIK>");
        };
        self.cached(&format!("washington:{cik}"), |c| {
            oe_store::company_washington(c, cik, None)
                .map(|w| super::washingtonjson::washington_json(&w))
        })
    }

    /// `?cik=[&season=|&meeting=]`: how funds and managers voted at one
    /// company's meetings (Form N-PX, ADR 0021).
    fn votes_company(&mut self, req: &Request) -> Response {
        let q = match company_votes_query(&req.query) {
            Ok(q) => q,
            Err(m) => return Response::error(400, m),
        };
        self.cached(&format!("votes:{}", req.query), |c| {
            let v = oe_store::company_votes(c, q.cik, q.season, q.meeting.as_deref(), 25)?;
            let coverage = oe_store::npx_coverage(c)?;
            Ok(super::votesjson::company_votes_json(&v, &coverage))
        })
    }

    /// `?id=[&side=against_management]`: who voted how on one matter.
    fn votes_matter(&mut self, req: &Request) -> Response {
        let (id, against) = match matter_query(&req.query) {
            Ok(q) => q,
            Err(m) => return Response::error(400, m),
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::matter_votes(client, id, against, 100) {
            Ok(Some(m)) => Response::json(200, super::votesjson::matter_votes_json(&m)),
            Ok(None) => Response::error(404, "no such matter"),
            Err(e) => self.store_error(e),
        }
    }

    /// `?series=|cik=[&season=&company=&offset=]`: how one fund series or
    /// manager voted in a season.
    fn votes_fund(&mut self, req: &Request) -> Response {
        let q = match fund_votes_query(&req.query) {
            Ok(q) => q,
            Err(m) => return Response::error(400, m),
        };
        self.cached(&format!("votesfund:{}", req.query), |c| {
            let v = oe_store::filer_votes(c, &q.of, q.season, q.company, q.offset, 25)?;
            Ok(match v {
                Some(v) => format!("{{\"votes\":{}}}", super::votesjson::filer_votes_json(&v)),
                None => "{\"votes\":null}".to_string(),
            })
        })
    }

    fn filing(&mut self, req: &Request) -> Response {
        let params = query_params(&req.query).unwrap_or_default();
        let Some(acc) = params
            .get("accession")
            .map(|a| a.trim().to_string())
            .filter(|a| oe_store::is_accession(a))
        else {
            return Response::error(400, "expected ?accession=<0000000000-00-000000>");
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::filing_view(client, &acc) {
            Ok(Some(v)) => Response::json(200, filing_json(&v)),
            Ok(None) => Response::error(404, "this filing is not in the database (not loaded yet, or a form the engine does not read); look it up on sec.gov"),
            Err(e) => self.store_error(e),
        }
    }

    fn company_as_of(&mut self, req: &Request) -> Response {
        let params = query_params(&req.query).unwrap_or_default();
        let cik = params
            .get("cik")
            .and_then(|c| c.trim().parse::<i64>().ok())
            .filter(|c| *c > 0);
        let date = params.get("date").map(|d| d.trim().to_string());
        let (Some(cik), Some(date)) = (
            cik,
            date.filter(|d| is_date(d) && d.as_str() >= "2001-01-01"),
        ) else {
            return Response::error(
                400,
                "expected ?cik=<the company's CIK>&date=<YYYY-MM-DD, 2001-01-01 or later>",
            );
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::company_as_of(client, cik, &date) {
            Ok(Some(v)) => Response::json(200, as_of_json(&v)),
            Ok(None) => Response::error(400, "the date is after today (US Eastern)"),
            Err(e) => self.store_error(e),
        }
    }

    /// `?cik=` the company (as issuer), optional `&as_of=YYYY-MM-DD`: its private
    /// offerings from Form D filings (ADR 0019).
    fn company_private_raises(&mut self, req: &Request) -> Response {
        let params = query_params(&req.query).unwrap_or_default();
        let cik = params
            .get("cik")
            .and_then(|c| c.trim().parse::<i64>().ok())
            .filter(|c| *c > 0);
        let as_of = params.get("as_of").map(|d| d.trim().to_string());
        let (Some(cik), true) = (
            cik,
            as_of
                .as_deref()
                .is_none_or(|d| is_date(d) && d >= "2008-01-01"),
        ) else {
            return Response::error(
                400,
                "expected ?cik=<the company's CIK> and, optionally, &as_of=<YYYY-MM-DD, 2008-01-01 or later>",
            );
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::company_private_raises(client, cik, as_of.as_deref()) {
            Ok(p) => Response::json(200, private_raises_json(&p)),
            Err(e) => self.store_error(e),
        }
    }

    /// `?id=` an investor id or an identity key: the private offerings that
    /// name them as officer, director or promoter.
    fn investor_form_d(&mut self, req: &Request) -> Response {
        let id = query_params(&req.query)
            .ok()
            .and_then(|p| p.get("id").map(|v| v.trim().to_string()))
            .filter(|v| !v.is_empty() && v.len() <= 200);
        let Some(id) = id else {
            return Response::error(400, "expected ?id=<investor id or identity key>");
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::investor_form_d(client, &id) {
            Ok(f) => Response::json(200, investor_form_d_json(&f)),
            Err(e) => self.store_error(e),
        }
    }

    fn trades(&mut self, req: &Request) -> Response {
        let params = query_params(&req.query).unwrap_or_default();
        let num = |k: &str| {
            params
                .get(k)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|c| *c > 0)
        };
        let of = match (num("cik"), num("owner")) {
            (Some(c), None) => oe_store::TradesOf::Issuer(c),
            (None, Some(o)) => oe_store::TradesOf::Owner(o),
            _ => {
                return Response::error(400, "expected ?cik=<company CIK> or ?owner=<insider CIK>")
            }
        };
        let key = match of {
            oe_store::TradesOf::Issuer(c) => format!("trades:cik:{c}"),
            oe_store::TradesOf::Owner(o) => format!("trades:owner:{o}"),
        };
        self.cached(&key, |client| {
            oe_store::trade_marks(client, of).map(|marks| marks_json(&marks))
        })
    }

    /// The study id of `?id=`, only one `oe study --list` knows.
    fn study_id(req: &Request) -> Result<String, Response> {
        let p = query_params(&req.query).unwrap_or_default();
        p.get("id")
            .and_then(|id| oe_store::STUDIES.iter().find(|d| d.id() == *id))
            .map(|d| d.id())
            .ok_or_else(|| Response::error(400, "expected ?id=<study id> (see /v1/studies)"))
    }

    fn study_cases(&mut self, req: &Request) -> Response {
        let id = match Self::study_id(req) {
            Ok(id) => id,
            Err(r) => return r,
        };
        let p = query_params(&req.query).unwrap_or_default();
        let word = |k: &str| {
            p.get(k).filter(|v| {
                !v.is_empty()
                    && v.len() <= 40
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
        };
        let num = |k: &str, default: i64, max: i64| {
            p.get(k)
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(default)
                .clamp(0, max)
        };
        let (limit, offset) = (num("limit", 50, 200).max(1), num("offset", 0, 10_000_000));
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match crate::studyjson::cases_json(
            client,
            &id,
            word("group").map(String::as_str),
            word("status").map(String::as_str),
            limit,
            offset,
        ) {
            Ok(body) => Response::json(200, body),
            Err(e) => self.store_error(e),
        }
    }

    fn study_csv(&mut self, req: &Request, cases: bool) -> Response {
        let id = match Self::study_id(req) {
            Ok(id) => id,
            Err(r) => return r,
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match crate::studyjson::csv(client, &id, cases) {
            Ok(Some(text)) => Response {
                status: 200,
                content_type: "text/csv; charset=utf-8",
                body: text.into_bytes(),
                headers: Vec::new(),
            }
            .with(
                "Content-Disposition",
                format!(
                    "attachment; filename=\"{}-{}.csv\"",
                    id.replace('@', ".v"),
                    if cases { "cases" } else { "figures" }
                ),
            ),
            Ok(None) => Response::error(404, "this study has not been run (oe study <name>)"),
            Err(e) => self.store_error(e),
        }
    }

    fn history_insiders(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let best = p.get("best").map(|v| v != "0").unwrap_or(true);
        // Require at least 10 measured buys (and >= 6 distinct months inside
        // `insider_records`) to avoid winner's-curse micro-samples.
        let min = p
            .get("min")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(10)
            .clamp(10, 100);
        let limit = p
            .get("limit")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(25)
            .clamp(1, 200);
        let key = format!("insiders|{best}|{min}|{limit}");
        self.cached(&key, |c| {
            oe_store::insider_records(c, min, limit, best).map(|r| records_json(&r))
        })
    }

    fn history_extremes(&mut self, req: &Request) -> Response {
        let p = query_params(&req.query).unwrap_or_default();
        let family = p.get("family").cloned().unwrap_or_default();
        let ok = !family.is_empty()
            && family.len() <= 60
            && family
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b"._".contains(&b));
        if !ok {
            return Response::error(
                400,
                "expected ?family=insider.cluster_buy (or insider.buy, ...)",
            );
        }
        let best = p.get("best").map(|v| v != "0").unwrap_or(true);
        let limit = p
            .get("limit")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(10)
            .clamp(1, 100);
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        let of = oe_store::OutcomesOf::Extremes {
            family,
            best,
            limit,
        };
        match oe_store::outcomes(client, &of) {
            Ok(rows) => Response::json(200, outcomes_json(&rows)),
            Err(e) => self.store_error(e),
        }
    }

    fn history_outcomes(&mut self, req: &Request) -> Response {
        let p = query_params(&req.query).unwrap_or_default();
        let num = |k: &str| {
            p.get(k)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|c| *c > 0)
        };
        let of = match (num("owner"), num("cik")) {
            (Some(o), None) => oe_store::OutcomesOf::Owner(o),
            (None, Some(c)) => oe_store::OutcomesOf::Issuer(c),
            _ => {
                return Response::error(400, "expected ?owner=<insider CIK> or ?cik=<company CIK>")
            }
        };
        let key = format!("outcomes|{of:?}");
        self.cached(&key, |c| {
            oe_store::outcomes(c, &of).map(|rows| outcomes_json(&rows))
        })
    }

    fn official_trades(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let bioguide = p
            .get("bioguide")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        if bioguide
            .as_ref()
            .is_some_and(|b| b.len() > 10 || !b.bytes().all(|c| c.is_ascii_alphanumeric()))
        {
            return Response::error(400, "bioguide must look like P000197");
        }
        let ticker = p
            .get("ticker")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        if ticker.as_ref().is_some_and(|t| {
            t.len() > 12
                || !t
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
        }) {
            return Response::error(400, "ticker must be letters, digits, '.' or '-'");
        }
        let side = match p.get("side").map(String::as_str) {
            None | Some("") => None,
            Some(s @ ("buy" | "sale")) => Some(s.to_string()),
            Some(_) => return Response::error(400, "side must be buy or sale"),
        };
        let since = p
            .get("since")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        if since.as_ref().is_some_and(|d| !is_date(d)) {
            return Response::error(400, "since must be a date YYYY-MM-DD");
        }
        let (owner, committee) = match owner_and_committee(&p) {
            Ok(x) => x,
            Err(r) => return r,
        };
        let f = oe_store::OfficialTradeFilter {
            bioguide,
            ticker,
            issuer_cik: p.get("cik").and_then(|v| v.parse().ok()),
            side,
            since,
            owner,
            committee,
            limit: p
                .get("limit")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(50)
                .clamp(1, 500),
            offset: p
                .get("offset")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0)
                .clamp(0, 1_000_000),
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::official_trades(client, &f) {
            Ok((total, rows)) => Response::json(200, official_trades_json(total, &f, &rows)),
            Err(e) => self.store_error(e),
        }
    }

    fn officials_active(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let since = p
            .get("since")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        if since.as_ref().is_some_and(|d| !is_date(d)) {
            return Response::error(400, "since must be a date YYYY-MM-DD");
        }
        let limit = p
            .get("limit")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(25)
            .clamp(1, 200);
        let (owner, committee) = match owner_and_committee(&p) {
            Ok(x) => x,
            Err(r) => return r,
        };
        let key = format!(
            "active|{}|{limit}|{}|{}",
            since.as_deref().unwrap_or(""),
            owner.as_deref().unwrap_or(""),
            committee.as_deref().unwrap_or("")
        );
        self.cached(&key, |c| {
            oe_store::member_activity_for(
                c,
                since.as_deref(),
                owner.as_deref(),
                committee.as_deref(),
                limit,
            )
            .map(|rows| activity_json(&rows))
        })
    }

    /// `side=buy|sale` (default buy), `order=members|trades|value` (default
    /// members), `since`, `until`, `owner`, `committee`, `sector`, `limit`.
    fn officials_rankings(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let side = match p.get("side").map(String::as_str) {
            None | Some("") | Some("buy") => oe_store::RankSide::Buy,
            Some("sale") => oe_store::RankSide::Sale,
            Some(_) => return Response::error(400, "side must be buy or sale"),
        };
        let order = match p.get("order").map(String::as_str) {
            None | Some("") | Some("members") => oe_store::RankOrder::Members,
            Some("trades") => oe_store::RankOrder::Trades,
            Some("value") => oe_store::RankOrder::Value,
            Some(_) => return Response::error(400, "order must be members, trades or value"),
        };
        let mut dates = Vec::new();
        for k in ["since", "until"] {
            let v = p
                .get(k)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
            if v.as_ref().is_some_and(|d| !is_date(d)) {
                return Response::error(400, &format!("{k} must be a date YYYY-MM-DD"));
            }
            dates.push(v);
        }
        let until = dates.pop().flatten();
        let since = dates.pop().flatten();
        if let (Some(a), Some(b)) = (&since, &until) {
            if a > b {
                return Response::error(400, "since must not be after until");
            }
        }
        let (owner, committee) = match owner_and_committee(&p) {
            Ok(x) => x,
            Err(r) => return r,
        };
        let sector = match p.get("sector").map(|v| v.trim()) {
            None | Some("") => None,
            Some(v) if v.len() == 1 && (v == "?" || matches!(v.as_bytes()[0], b'A'..=b'J')) => {
                Some(v.to_string())
            }
            Some(_) => return Response::error(400, "sector must be a letter A to J or ?"),
        };
        let limit = match p.get("limit") {
            None => 25,
            Some(v) => match v.trim().parse::<usize>() {
                Ok(n) if (1..=oe_store::MAX_RANK_LIMIT).contains(&n) => n,
                _ => return Response::error(400, "limit must be 1 to 100"),
            },
        };
        let f = oe_store::RankingFilter {
            since,
            until,
            side,
            order,
            owner,
            committee,
            sector,
            limit,
        };
        let key = format!(
            "rankings|{}|{}|{}|{}|{}|{}|{}|{}",
            super::rankingsjson::side_word(f.side),
            super::rankingsjson::order_word(f.order),
            f.since.as_deref().unwrap_or(""),
            f.until.as_deref().unwrap_or(""),
            f.owner.as_deref().unwrap_or(""),
            f.committee.as_deref().unwrap_or(""),
            f.sector.as_deref().unwrap_or(""),
            f.limit
        );
        self.cached(&key, |c| {
            oe_store::house_ranking(c, &f).map(|r| super::rankingsjson::ranking_json(&r))
        })
    }

    /// Without `bioguide`: the House and joint committees to choose from.
    /// With it: that member's committees at the snapshot.
    fn officials_committees(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let bioguide = p
            .get("bioguide")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        if bioguide
            .as_ref()
            .is_some_and(|b| b.len() > 10 || !b.bytes().all(|c| c.is_ascii_alphanumeric()))
        {
            return Response::error(400, "bioguide must look like P000197");
        }
        match bioguide {
            None => self.cached("committees|", |c| {
                oe_store::house_committee_choices(c)
                    .map(|x| super::rankingsjson::committee_choices_json(&x))
            }),
            Some(b) => self.cached(&format!("committees|{b}"), |c| {
                oe_store::member_committees(c, &b)
                    .map(|x| super::rankingsjson::member_committees_json(&x))
            }),
        }
    }

    fn prices(&mut self, req: &Request) -> Response {
        let cik = query_params(&req.query)
            .ok()
            .and_then(|p| p.get("cik").and_then(|v| v.trim().parse::<i64>().ok()))
            .filter(|c| *c > 0);
        let Some(cik) = cik else {
            return Response::error(400, "expected ?cik=<company CIK>");
        };
        let key = format!("prices:{cik}");
        self.cached(&key, |client| match oe_store::prices_for(client, cik)? {
            Some((symbol, days)) => {
                let items: Vec<String> = days
                    .iter()
                    .map(|(d, c)| format!("[{},{}]", json_string(d), json_number(Some(*c))))
                    .collect();
                Ok(format!(
                    "{{\"symbol\":{},\"source\":\"stooq\",\"adjusted\":true,\"days\":[{}]}}",
                    json_string(&symbol),
                    items.join(",")
                ))
            }
            None => Ok("{\"symbol\":null,\"days\":[]}".into()),
        })
    }

    /// `?cik=` (required), `period=YYYY-MM-DD`, `limit=1..500` (default 100).
    fn holdings_args(req: &Request) -> Result<(i64, Option<String>, i64), Response> {
        let p = query_params(&req.query).map_err(|m| Response::error(400, m))?;
        let cik = p
            .get("cik")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|c| *c > 0)
            .ok_or_else(|| Response::error(400, "expected ?cik=<CIK>"))?;
        let period = match p.get("period").map(|v| v.trim()) {
            None | Some("") => None,
            Some(v) if is_date(v) => Some(v.to_string()),
            Some(_) => return Err(Response::error(400, "period must be YYYY-MM-DD")),
        };
        let limit = match p.get("limit") {
            None => 100,
            Some(v) => match v.trim().parse::<i64>() {
                Ok(n) if (1..=500).contains(&n) => n,
                _ => return Err(Response::error(400, "limit must be 1 to 500")),
            },
        };
        Ok((cik, period, limit))
    }

    fn holdings_fund(&mut self, req: &Request) -> Response {
        let (cik, period, limit) = match Self::holdings_args(req) {
            Ok(a) => a,
            Err(r) => return r,
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::manager_holdings(client, cik, period.as_deref(), limit) {
            Ok(Some(m)) => Response::json(200, manager_holdings_json(&m)),
            Ok(None) => Response::json(200, "{\"fund\":null}".into()),
            Err(e) => self.store_error(e),
        }
    }

    fn holdings_company(&mut self, req: &Request) -> Response {
        let (cik, period, limit) = match Self::holdings_args(req) {
            Ok(a) => a,
            Err(r) => return r,
        };
        let key = format!(
            "holdings_company:{cik}:{}:{limit}",
            period.as_deref().unwrap_or("")
        );
        self.cached(&key, |client| {
            match oe_store::company_holders(client, cik, period.as_deref(), limit)? {
                Some(h) => Ok(company_holders_json(&h)),
                None => Ok("{\"holders\":null}".into()),
            }
        })
    }

    /// The 13F managers, largest first, or those a name search finds.
    fn holdings_managers(&mut self, req: &Request) -> Response {
        let f = match managers_query(&req.query) {
            Ok(f) => f,
            Err(m) => return Response::error(400, &m),
        };
        let key = format!("managers:{}", req.query);
        self.cached(&key, |client| {
            oe_store::manager_list(client, f.text.as_deref(), f.sort, f.limit, f.offset)
                .map(|l| managers_json(&l))
        })
    }

    /// One manager's two quarters side by side.
    fn holdings_compare(&mut self, req: &Request) -> Response {
        let f = match compare_query(&req.query, false) {
            Ok(f) => f,
            Err(m) => return Response::error(400, &m),
        };
        let key = format!("compare:{}", req.query);
        self.cached(&key, |client| {
            let Some(c) =
                oe_store::manager_compare(client, f.cik, f.from.as_deref(), f.to.as_deref())?
            else {
                return Ok("{\"compare\":null}".into());
            };
            let found = oe_store::select_rows(&c.rows, &f.view);
            let mut page: Vec<oe_store::CompareRow> = found
                .iter()
                .skip(f.offset)
                .take(f.limit)
                .map(|r| (*r).clone())
                .collect();
            oe_store::add_tickers(client, &mut page)?;
            Ok(compare_json(&c, found.len(), &page))
        })
    }

    fn holdings_compare_csv(&mut self, req: &Request) -> Response {
        let f = match compare_query(&req.query, true) {
            Ok(f) => f,
            Err(m) => return Response::error(400, &m),
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        let found = oe_store::manager_compare(client, f.cik, f.from.as_deref(), f.to.as_deref())
            .and_then(|c| match c {
                Some(mut c) if c.problem.is_none() => {
                    oe_store::add_tickers(client, &mut c.rows)?;
                    Ok(Some(c))
                }
                _ => Ok(None),
            });
        match found {
            Ok(Some(c)) => Response {
                status: 200,
                content_type: "text/csv; charset=utf-8",
                body: oe_store::compare_csv(&c, &oe_store::select_rows(&c.rows, &f.view))
                    .into_bytes(),
                headers: Vec::new(),
            }
            .with(
                "Content-Disposition",
                "attachment; filename=\"fund-compare.csv\"".to_string(),
            ),
            Ok(None) => Response::error(404, "these two quarters cannot be compared"),
            Err(e) => self.store_error(e),
        }
    }

    /// Companies by how many managers opened, added, trimmed or closed them.
    fn holdings_moves(&mut self, req: &Request) -> Response {
        let f = match moves_query(&req.query, false) {
            Ok(f) => f,
            Err(m) => return Response::error(400, &m),
        };
        let key = format!("moves:{}", req.query);
        self.cached(&key, |client| {
            oe_store::company_moves(client, &f).map(|p| company_moves_json(&p))
        })
    }

    /// The largest single new positions and additions.
    fn holdings_move_positions(&mut self, req: &Request) -> Response {
        let f = match moves_query(&req.query, true) {
            Ok(f) => f,
            Err(m) => return Response::error(400, &m),
        };
        let key = format!("move-positions:{}", req.query);
        self.cached(&key, |client| {
            oe_store::position_moves(client, &f).map(|p| position_moves_json(&p))
        })
    }

    /// `?cik=` (the company): its ownership changes, quarter by quarter.
    fn holdings_changes(&mut self, req: &Request) -> Response {
        let (cik, _, _) = match Self::holdings_args(req) {
            Ok(a) => a,
            Err(r) => return r,
        };
        let families = match query_params(&req.query) {
            Ok(p) => match p.get("families").map(|v| v.trim()) {
                None | Some("") | Some("0") => false,
                Some("1") => true,
                Some(_) => return Response::error(400, "families must be 0 or 1"),
            },
            Err(m) => return Response::error(400, m),
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::company_changes_with(client, cik, 500, oe_store::TOP_MOVERS, families) {
            Ok(q) if q.is_empty() => Response::json(200, "{\"changes\":null}".into()),
            Ok(q) => Response::json(200, changes_json(cik, &q)),
            Err(e) => self.store_error(e),
        }
    }

    /// `?cik=` (the manager), optional `period=YYYY-MM-DD`.
    /// The review queue: `?rule=` (optional), `limit` (1 to 50, default 20), `offset`.
    /// Read only: decisions are lines the maintainer writes in
    /// `registry/corrections.tsv`.
    fn review(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let rule = match p.get("rule").map(|v| v.trim()) {
            None | Some("") => None,
            Some(v) if v.len() <= 60 && v.starts_with("registry.") => Some(v.to_string()),
            Some(_) => return Response::error(400, "rule must be a registry rule id"),
        };
        let number = |name: &str, default: i64, max: i64| -> Result<i64, Response> {
            match p.get(name) {
                None => Ok(default),
                Some(v) => match v.trim().parse::<i64>() {
                    Ok(n) if (0..=max).contains(&n) => Ok(n),
                    _ => Err(Response::error(400, "limit or offset out of range")),
                },
            }
        };
        let limit = match number("limit", 20, oe_store::REVIEW_PAGE) {
            Ok(n) if n >= 1 => n,
            Ok(_) => return Response::error(400, "limit must be 1 to 50"),
            Err(r) => return r,
        };
        let offset = match number("offset", 0, 10_000_000) {
            Ok(n) => n,
            Err(r) => return r,
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::review_queue(client, rule.as_deref(), limit, offset) {
            Ok(page) => Response::json(200, review_json(&page)),
            Err(e) => self.store_error(e),
        }
    }

    /// `?id=` an investor id or an identity key: their Form 144 notices and
    /// trading plans.
    fn investor_notices(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let Some(id) = p
            .get("id")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty() && v.len() <= 200)
        else {
            return Response::error(400, "expected ?id=<investor id or identity key>");
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::investor_notices(client, &id) {
            Ok(n) => Response::json(200, notices_json(&n)),
            Err(e) => self.store_error(e),
        }
    }

    /// `?id=` an investor id (`inv:...`, including redirected ids) or an
    /// identity key (`cik:...`, `bioguide:...`, `holder:...`): full profile card.
    fn investor_card(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let Some(id) = p.get("id").map(|v| v.trim().to_string()).filter(|v| {
            !v.is_empty()
                && v.len() <= 200
                && (v.starts_with("inv:")
                    || v.starts_with("cik:")
                    || v.starts_with("bioguide:")
                    || v.starts_with("holder:"))
        }) else {
            return Response::error(
                400,
                "expected ?id= starting with inv:, cik:, bioguide:, or holder:",
            );
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::lookup_by_id(client, &id) {
            Ok(Some(c)) => Response::json(200, format!("{{\"card\":{}}}", card_json(&c))),
            Ok(None) => Response::json(200, "{\"card\":null}".into()),
            Err(e) => self.store_error(e),
        }
    }

    /// `?id=` an investor id, an old id or an identity key.
    fn investor(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let Some(id) = p
            .get("id")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty() && v.len() <= 200)
        else {
            return Response::error(400, "expected ?id=<investor id or identity key>");
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::investor_view(client, &id) {
            Ok(Some(v)) => Response::json(200, investor_json(&v)),
            Ok(None) => Response::json(200, "{\"investor\":null}".into()),
            Err(e) => self.store_error(e),
        }
    }

    fn holdings_profile(&mut self, req: &Request) -> Response {
        let (cik, period, _) = match Self::holdings_args(req) {
            Ok(a) => a,
            Err(r) => return r,
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::manager_profile(client, cik, period.as_deref()) {
            Ok(Some(p)) => Response::json(200, manager_profile_json(&p)),
            Ok(None) => Response::json(200, "{\"profile\":null}".into()),
            Err(e) => self.store_error(e),
        }
    }

    /// `?cik=` (the manager), optional `period=` and `issuer=` (one company):
    /// the manager's report split by whose accounts each line is.
    fn holdings_family(&mut self, req: &Request) -> Response {
        let (cik, period, _) = match Self::holdings_args(req) {
            Ok(a) => a,
            Err(r) => return r,
        };
        let issuer = match query_params(&req.query)
            .ok()
            .and_then(|p| p.get("issuer").cloned())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        {
            None => None,
            Some(v) => match v.parse::<i64>() {
                Ok(n) if n > 0 => Some(n),
                _ => return Response::error(400, "issuer must be a company's CIK"),
            },
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::family_view(client, cik, period.as_deref(), issuer) {
            Ok(Some(v)) => Response::json(200, family_json(&v)),
            Ok(None) => Response::json(200, "{\"family\":null}".into()),
            Err(e) => self.store_error(e),
        }
    }

    /// `?cik=` (the company), `limit=1..500` (default 100): the mutual funds
    /// and ETFs whose latest N-PORT holds its stock.
    fn funds_company(&mut self, req: &Request) -> Response {
        let (cik, _, limit) = match Self::holdings_args(req) {
            Ok(a) => a,
            Err(r) => return r,
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::company_funds(client, cik, limit) {
            Ok(Some(v)) => Response::json(200, company_funds_json(&v)),
            Ok(None) => Response::json(200, "{\"funds\":null}".into()),
            Err(e) => self.store_error(e),
        }
    }

    /// `?id=` (a series id such as S000004310, or the key the API gave),
    /// `limit=1..500` (default 100): one fund's latest stock holdings.
    fn funds_series(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let Some(id) = p
            .get("id")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty() && v.chars().count() <= 300)
        else {
            return Response::error(400, "expected ?id=<series id>");
        };
        let limit = match p.get("limit") {
            None => 100,
            Some(v) => match v.trim().parse::<i64>() {
                Ok(n) if (1..=500).contains(&n) => n,
                _ => return Response::error(400, "limit must be 1 to 500"),
            },
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::fund_series(client, &id, limit) {
            Ok(Some(v)) => Response::json(200, fund_series_json(&v)),
            Ok(None) => Response::json(200, "{\"fund\":null}".into()),
            Err(e) => self.store_error(e),
        }
    }

    /// `?q=` (3 to 100 characters): funds whose name contains it.
    fn funds_search(&mut self, req: &Request) -> Response {
        let q = query_params(&req.query)
            .ok()
            .and_then(|p| p.get("q").cloned())
            .unwrap_or_default();
        if q.trim().chars().count() < 3 || q.chars().count() > 100 {
            return Response::error(400, "expected ?q= with 3 to 100 characters");
        }
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::find_funds(client, &q, 20) {
            Ok(rows) => {
                let items: Vec<String> = rows
                    .iter()
                    .map(|(k, n, r, d)| {
                        format!(
                            "{{\"id\":{},\"name\":{},\"registrant\":{},\"report_date\":{}}}",
                            json_string(k),
                            json_string(n),
                            json_string(r),
                            json_string(d)
                        )
                    })
                    .collect();
                Response::json(200, format!("{{\"funds\":[{}]}}", items.join(",")))
            }
            Err(e) => self.store_error(e),
        }
    }

    /// `?cik=` (the company), `limit=1..100` (default 30).
    fn holders(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let Some(cik) = p
            .get("cik")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|c| *c > 0)
        else {
            return Response::error(400, "expected ?cik=<the company's CIK>");
        };
        let limit = match p.get("limit") {
            None => 30,
            Some(v) => match v.trim().parse::<usize>() {
                Ok(n) if (1..=100).contains(&n) => n,
                _ => return Response::error(400, "limit must be 1 to 100"),
            },
        };
        let key = format!("holders:{cik}:{limit}");
        self.cached(&key, |client| {
            match oe_store::holder_view(client, cik, limit)? {
                Some(v) => Ok(holder_view_json(&v)),
                None => Ok("{\"holders\":null}".into()),
            }
        })
    }

    /// `?id=` (investor id or identity key) or `?cik=` (company), `depth=1|2`
    /// (default 1), `all_time=0|1`.
    fn network(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let center = match (p.get("id"), p.get("cik")) {
            (Some(id), None) => {
                let id = id.trim().to_string();
                if id.is_empty() || id.len() > 200 {
                    return Response::error(400, "id must be 1 to 200 characters");
                }
                oe_store::Center::Investor(id)
            }
            (None, Some(c)) => match c.trim().parse::<i64>() {
                Ok(c) if c > 0 => oe_store::Center::Company(c),
                _ => return Response::error(400, "cik must be a positive integer"),
            },
            _ => return Response::error(400, "expected exactly one of ?id= or ?cik="),
        };
        let depth: u8 = match p.get("depth").map(|v| v.trim()) {
            None | Some("1") => 1,
            Some("2") => 2,
            _ => return Response::error(400, "depth must be 1 or 2"),
        };
        let all_time = match p.get("all_time").map(|v| v.trim()) {
            None | Some("0") => false,
            Some("1") => true,
            _ => return Response::error(400, "all_time must be 0 or 1"),
        };
        let key = match &center {
            oe_store::Center::Investor(id) => format!("network:id:{id}:{depth}:{all_time}"),
            oe_store::Center::Company(c) => format!("network:cik:{c}:{depth}:{all_time}"),
        };
        self.cached(&key, |client| {
            let as_of = eastern_today(client)?;
            let limits = oe_store::Limits::for_depth(depth);
            match oe_store::neighbourhood(client, &center, depth, all_time, &as_of, &limits)? {
                Some(n) => Ok(super::networkjson::network_json(&n)),
                None => Ok("{\"network\":null}".into()),
            }
        })
    }

    /// `?cik=` (the company).
    fn network_interlocks(&mut self, req: &Request) -> Response {
        let Some(cik) = query_params(&req.query)
            .ok()
            .and_then(|p| p.get("cik").and_then(|c| c.trim().parse::<i64>().ok()))
            .filter(|c| *c > 0)
        else {
            return Response::error(400, "expected ?cik=<the company's CIK>");
        };
        self.cached(&format!("interlocks:{cik}"), |client| {
            let as_of = eastern_today(client)?;
            match oe_store::board_interlocks(client, cik, &as_of)? {
                Some(i) => Ok(super::networkjson::interlocks_json(&i)),
                None => Ok("{\"interlocks\":null}".into()),
            }
        })
    }

    /// `limit=1..=100` (default 25).
    fn network_leaders(&mut self, req: &Request) -> Response {
        let p = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let limit = match p.get("limit") {
            None => 25,
            Some(v) => match v.trim().parse::<usize>() {
                Ok(n) if (1..=100).contains(&n) => n,
                _ => return Response::error(400, "limit must be 1 to 100"),
            },
        };
        self.cached(&format!("leaders:{limit}"), |client| {
            let as_of = eastern_today(client)?;
            let l = oe_store::interlock_leaders(client, limit, &as_of)?;
            Ok(super::networkjson::leaders_json(&l))
        })
    }

    fn holdings_periods(&mut self) -> Response {
        // Changes only when a 13F data set is loaded: kept like status and flow.
        self.cached("holdings_periods", |client| {
            let periods = oe_store::f13_periods(client)?;
            let latest = oe_store::latest_complete_period(client)?;
            let items: Vec<String> = periods
                .iter()
                .map(|(p, m, n, v)| {
                    format!(
                        "{{\"period\":{},\"managers\":{m},\"positions\":{n},\"value_usd\":{}}}",
                        json_string(p),
                        json_number(Some(*v))
                    )
                })
                .collect();
            Ok(format!(
                "{{\"latest_complete\":{},\"periods\":[{}]}}",
                opt_str(latest.as_deref()),
                items.join(",")
            ))
        })
    }

    fn companies(&mut self, req: &Request) -> Response {
        let q = query_params(&req.query)
            .ok()
            .and_then(|p| p.get("q").cloned())
            .unwrap_or_default();
        if q.trim().is_empty() || q.chars().count() > 100 {
            return Response::error(400, "expected ?q= with 1 to 100 characters");
        }
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        let rows = match oe_store::find_companies(client, &q, 10) {
            Ok(r) => r,
            Err(e) => return self.store_error(e),
        };
        // Then companies found by a name they once had.
        let seen: std::collections::HashSet<i64> = rows.iter().map(|r| r.0).collect();
        let former = match oe_store::find_companies_by_former_name(client, &q, 10) {
            Ok(r) => r,
            Err(e) => return self.store_error(e),
        };
        // Up to three places in the ten are kept for companies found by an
        // old name: a common word would otherwise fill the list (Square).
        let reserved = former
            .iter()
            .filter(|f| !seen.contains(&f.0))
            .count()
            .min(3);
        let mut items: Vec<String> = rows
            .iter()
            .take(10 - reserved)
            .map(|(cik, name, ticker)| {
                format!(
                    "{{\"cik\":{cik},\"name\":{},\"ticker\":{},\"former_name\":null}}",
                    json_string(name),
                    opt_str(ticker.as_deref())
                )
            })
            .collect();
        for (cik, name, ticker, old) in former.iter().filter(|f| !seen.contains(&f.0)) {
            if items.len() >= 10 {
                break;
            }
            items.push(format!(
                "{{\"cik\":{cik},\"name\":{},\"ticker\":{},\"former_name\":{}}}",
                json_string(name),
                opt_str(ticker.as_deref()),
                json_string(old)
            ));
        }
        Response::json(200, format!("{{\"companies\":[{}]}}", items.join(",")))
    }

    fn lookup(&mut self, req: &Request) -> Response {
        let json_type = req
            .header("content-type")
            .is_some_and(|t| t.split(';').next().unwrap_or("").trim() == "application/json");
        if !json_type {
            return Response::error(415, "send Content-Type: application/json");
        }
        let Ok(text) = std::str::from_utf8(&req.body) else {
            return Response::error(400, "body not UTF-8");
        };
        let Ok(body) = oe_edgar::json::parse(text) else {
            return Response::error(400, "body is not JSON");
        };
        let Some(name) = body.get("name").and_then(|n| n.as_str()) else {
            return Response::error(400, "expected {\"name\": \"...\"}");
        };
        if name.trim().is_empty() || name.chars().count() > MAX_NAME {
            return Response::error(400, "the name must be 1 to 200 characters");
        }
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::lookup(client, name, LOOKUP_LIMIT) {
            Ok(l) => Response::json(200, lookup_json(&l)),
            Err(e) => self.store_error(e),
        }
    }

    /// The names and tickers found on a page; only clear matches come back.
    fn match_page(&mut self, req: &Request) -> Response {
        let json_type = req
            .header("content-type")
            .is_some_and(|t| t.split(';').next().unwrap_or("").trim() == "application/json");
        if !json_type {
            return Response::error(415, "send Content-Type: application/json");
        }
        let Ok(text) = std::str::from_utf8(&req.body) else {
            return Response::error(400, "body not UTF-8");
        };
        let Ok(body) = oe_edgar::json::parse(text) else {
            return Response::error(400, "body is not JSON");
        };
        let list = |key: &str| -> Result<Vec<String>, Response> {
            let Some(v) = body.get(key) else {
                return Ok(Vec::new());
            };
            let Some(items) = v.as_str_vec() else {
                return Err(Response::error(
                    400,
                    "names and tickers must be lists of text",
                ));
            };
            if items.len() > oe_store::MAX_CANDIDATES {
                return Err(Response::error(400, "at most 300 names and 300 tickers"));
            }
            if items.iter().any(|s| s.chars().count() > MAX_NAME) {
                return Err(Response::error(
                    400,
                    "each name must be at most 200 characters",
                ));
            }
            Ok(items.into_iter().map(str::to_string).collect())
        };
        let names = match list("names") {
            Ok(v) => v,
            Err(r) => return r,
        };
        let tickers = match list("tickers") {
            Ok(v) => v,
            Err(r) => return r,
        };
        if names.is_empty() && tickers.is_empty() {
            return Response::error(400, "expected {\"names\": [...], \"tickers\": [...]}");
        }
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::match_page(client, &names, &tickers) {
            Ok(m) => Response::json(200, match_json(&m)),
            Err(e) => self.store_error(e),
        }
    }

    /// What was loaded for each pin since it was last marked as seen. Not
    /// cached: an old answer must never look like "nothing new".
    fn watchlist_new(&mut self, req: &Request) -> Response {
        let json_type = req
            .header("content-type")
            .is_some_and(|t| t.split(';').next().unwrap_or("").trim() == "application/json");
        if !json_type {
            return Response::error(415, "send Content-Type: application/json");
        }
        let Ok(text) = std::str::from_utf8(&req.body) else {
            return Response::error(400, "body not UTF-8");
        };
        let Ok(body) = oe_edgar::json::parse(text) else {
            return Response::error(400, "body is not JSON");
        };
        let pins = match watch_pins(&body) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::watch_news(client, &pins) {
            Ok(n) => Response::json(200, watch_news_json(&n)),
            Err(e) => self.store_error(e),
        }
    }

    fn lab_error(&mut self, e: oe_store::lab::LabError) -> Response {
        match e {
            oe_store::lab::LabError::Refused(m) => Response::error(409, &m),
            oe_store::lab::LabError::Store(e) => self.store_error(e),
        }
    }

    fn lab_overview(&mut self) -> Response {
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        let built = (|| -> Result<String, oe_store::lab::LabError> {
            let end = oe_store::lab::price_end(client)?.map(|d| d.to_string());
            let trials = oe_store::lab::trial_count(client)?;
            let (looks, _) = oe_store::lab::holdout_looks(client, "")?;
            let overviews = oe_store::lab::list_strategy_overviews(client)?;
            let mut meta = Vec::with_capacity(overviews.len());
            for ov in &overviews {
                let tier = oe_store::lab::tier_from_overview(client, ov)?;
                let family = oe_lab::Strategy::from_json(&ov.row.json)
                    .map(|s| s.family)
                    .unwrap_or_default();
                meta.push((tier.code(), family));
            }
            let lines: Vec<super::labjson::StrategyLine> = overviews
                .iter()
                .zip(meta)
                .map(|(ov, (tier, family))| super::labjson::StrategyLine {
                    row: &ov.row,
                    tier,
                    family,
                    dev: ov.dev.as_ref(),
                })
                .collect();
            Ok(super::labjson::lab_json(
                end.as_deref(),
                trials,
                looks,
                oe_store::lab::WORN_AFTER_LOOKS,
                &lines,
            ))
        })();
        match built {
            Ok(body) => Response::json(200, body),
            Err(e) => self.lab_error(e),
        }
    }

    fn lab_strategy(&mut self, req: &Request) -> Response {
        let key = match query_params(&req.query) {
            Ok(p) => p.get("hash").map(|h| h.trim().to_string()),
            Err(_) => None,
        };
        let Some(key) = key.filter(|k| !k.is_empty() && k.len() <= 64) else {
            return Response::error(
                400,
                "expected ?hash=<strategy hash, 8+ characters, or name>",
            );
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        let built = (|| -> Result<Option<String>, oe_store::lab::LabError> {
            let Some(row) = oe_store::lab::find_strategy(client, &key)? else {
                return Ok(None);
            };
            let tier = oe_store::lab::tier_of(client, &row.hash)?;
            let dev = oe_store::lab::latest_run(client, &row.hash, false)?;
            let hold = oe_store::lab::latest_run(client, &row.hash, true)?;
            let paper = oe_store::lab::paper_book(client, &row.hash)?.len();
            let problems = oe_store::lab::verify_paper_chain(client, &row.hash)?;
            Ok(Some(super::labjson::strategy_json(
                &row,
                tier.code(),
                &dev,
                &hold,
                paper,
                &problems,
            )))
        })();
        match built {
            Ok(Some(body)) => Response::json(200, body),
            Ok(None) => Response::error(404, "strategy not found"),
            Err(e) => self.lab_error(e),
        }
    }

    fn lab_recommendations(&mut self, req: &Request) -> Response {
        let params = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        for k in params.keys() {
            if !matches!(k.as_str(), "as_of" | "scope") {
                return Response::error(400, "unknown parameter (expected as_of or scope)");
            }
        }
        let as_of = match params.get("as_of") {
            None => None,
            Some(v) if is_date(v) => v.parse::<oe_core::Date>().ok(),
            Some(_) => return Response::error(400, "as_of must be a date like 2026-12-11"),
        };
        let scope = match params.get("scope").map(String::as_str) {
            None | Some("frozen") => oe_store::lab_recommend::Scope::Frozen,
            Some("tested") => oe_store::lab_recommend::Scope::Tested,
            Some(_) => return Response::error(400, "scope must be frozen or tested"),
        };
        let today = crate::labbook::today();
        let scope_name = match scope {
            oe_store::lab_recommend::Scope::Frozen => "frozen",
            oe_store::lab_recommend::Scope::Tested => "tested",
        };
        let key = format!(
            "lab_recs:{}:{}:{today}",
            scope_name,
            as_of.map_or_else(String::new, |d| d.to_string())
        );
        {
            let guard = self.shared.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((at, body)) = guard.get(&key) {
                if at.elapsed() < CACHE_FOR {
                    return Response::json(200, body.clone());
                }
            }
        }
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::lab_recommend::recommendations_in(client, as_of, today, scope) {
            Ok(r) => {
                let body = super::labjson::recommendations_json(&r);
                let mut guard = self.shared.cache.lock().unwrap_or_else(|e| e.into_inner());
                guard.retain(|_, (at, _)| at.elapsed() < CACHE_FOR);
                if body.len() <= MAX_CACHE_BYTES {
                    let mut total_bytes: usize =
                        guard.values().map(|(_, v)| v.len()).sum::<usize>();
                    if let Some((_, old)) = guard.get(&key) {
                        total_bytes = total_bytes.saturating_sub(old.len());
                    }
                    while (guard.len() >= MAX_CACHE_ENTRIES && !guard.contains_key(&key))
                        || total_bytes.saturating_add(body.len()) > MAX_CACHE_BYTES
                    {
                        let Some(oldest_key) = guard
                            .iter()
                            .min_by_key(|(_, (at, _))| *at)
                            .map(|(k, _)| k.clone())
                        else {
                            break;
                        };
                        if let Some((_, removed)) = guard.remove(&oldest_key) {
                            total_bytes = total_bytes.saturating_sub(removed.len());
                        }
                    }
                    guard.insert(key, (Instant::now(), body.clone()));
                }
                Response::json(200, body)
            }
            Err(e) => self.lab_error(e),
        }
    }

    fn models_list(&mut self) -> Response {
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::latest_model_runs(client) {
            Ok(runs) => Response::json(200, models_list_json(&runs)),
            Err(e) => self.store_error(e),
        }
    }

    fn model_run(&mut self, req: &Request) -> Response {
        let id = match query_params(&req.query) {
            Ok(p) => p.get("id").and_then(|v| v.trim().parse::<i64>().ok()),
            Err(_) => None,
        };
        let Some(id) = id.filter(|&v| v > 0) else {
            return Response::error(400, "expected ?id=<model run id>");
        };
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::model_run_detail(client, id) {
            Ok(Some(run)) => Response::json(200, model_run_json(&run)),
            Ok(None) => Response::error(404, "model run not found"),
            Err(e) => self.store_error(e),
        }
    }

    fn model_scores(&mut self, req: &Request) -> Response {
        let params = match query_params(&req.query) {
            Ok(p) => p,
            Err(m) => return Response::error(400, m),
        };
        let Some(cik) = params
            .get("cik")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|&c| c > 0)
        else {
            return Response::error(400, "expected ?cik=<company CIK>");
        };
        let limit = params
            .get("limit")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(10)
            .clamp(1, 50);
        let client = match self.db() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match oe_store::local_scores_for_issuer(client, cik, limit) {
            Ok(scores) => Response::json(200, model_scores_json(&scores)),
            Err(e) => self.store_error(e),
        }
    }
}

/// Where `python -m oe_research ui-summary` writes the Round 2 summary.
const RESEARCH_SUMMARY: &str = "data/research/ui/research.json";

/// The Research page's data: the saved Round 2 summary and each frozen model's
/// forward readiness file (`oe model-scorecard` writes `status.json`). Files that
/// are missing, unreadable or of another schema are left out; nothing here reads
/// the database, a label or a score.
fn research_from_files() -> String {
    let study = read_schema_file(std::path::Path::new(RESEARCH_SUMMARY), "oe.research_ui.v1");
    let forward: Vec<String> = oe_store::FROZEN_MODELS
        .iter()
        .filter(|m| m.retired.is_none())
        .filter_map(|m| {
            let path = std::path::PathBuf::from(format!(
                "data/models/scorecards/{}.v{}/status.json",
                m.name, m.version
            ));
            read_schema_file(&path, "oe.forward_status.v1")
        })
        .collect();
    research_json(study.as_deref(), &forward)
}

/// The file's text when it is JSON whose `schema` is `schema` (at most 4 MB).
fn read_schema_file(path: &std::path::Path, schema: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let parsed = oe_edgar::json::parse(text.trim()).ok()?;
    (parsed.get("schema").and_then(|v| v.as_str()) == Some(schema)).then(|| text.trim().to_string())
}
