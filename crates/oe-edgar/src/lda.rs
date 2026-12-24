//! Lobbying reports from the Lobbying Disclosure Act API (`lda.gov`,
//! ADR 0020): parse a page of `/api/v1/filings/`, reduce each report to what
//! is kept, and write and read it back as one JSON line.
//!
//! **Not kept**, on purpose: every address, phone number and contact, who
//! posted a report, lobbyists' names, convictions and foreign entities.
//! Only the number of lobbyists, and how many of them state a former
//! government position, survive.

use crate::json::{self, Json};
use oe_core::text::decode_entities_lenient;
use std::collections::BTreeSet;

/// The API's page size limit.
pub const PAGE_SIZE: usize = 25;
pub const BASE_URL: &str = "https://lda.gov/api/v1/filings/";
/// The quarterly periods, in order.
pub const QUARTERS: [&str; 4] = [
    "first_quarter",
    "second_quarter",
    "third_quarter",
    "fourth_quarter",
];

/// One activity (issue) of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub issue_code: String,
    pub issue_name: String,
    pub description: String,
    /// Government bodies contacted.
    pub government_entities: Vec<String>,
}

/// A report, reduced.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub uuid: String,
    /// `Q1`, `2A`, `3T`, `RR`, ...
    pub filing_type: String,
    pub year: i32,
    /// `first_quarter`, ...
    pub period: String,
    /// The service's `dt_posted`, with its offset.
    pub posted_at: String,
    pub client_id: i64,
    pub client_name: String,
    pub registrant_id: i64,
    pub registrant_name: String,
    /// What an outside firm received; `None` = less than $5,000 or none reported.
    pub income: Option<f64>,
    /// What an organisation spent on its own lobbying; `None` as above.
    pub expenses: Option<f64>,
    /// Distinct lobbyists named.
    pub lobbyists: u32,
    /// Of those, how many state a former government position.
    pub covered_positions: u32,
    pub document_url: String,
    pub activities: Vec<Activity>,
}

/// One page of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Reports the service states match the query.
    pub count: u64,
    pub has_next: bool,
    pub reports: Vec<Report>,
}

/// What to ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// Every report of one year and period.
    Period { year: i32, period: String },
    /// Every report posted after a day (`yyyy-mm-dd`).
    PostedAfter(String),
}

impl Query {
    /// The URL of page `page` (from 1), oldest posting first.
    pub fn url(&self, page: usize) -> String {
        let filter = match self {
            Query::Period { year, period } => {
                format!("filing_year={year}&filing_period={period}")
            }
            Query::PostedAfter(day) => format!("filing_dt_posted_after={day}"),
        };
        format!("{BASE_URL}?{filter}&ordering=dt_posted&page_size={PAGE_SIZE}&page={page}")
    }
}

fn text(v: Option<&Json>) -> String {
    v.and_then(Json::as_str)
        .map(|s| decode_entities_lenient(s).trim().to_string())
        .unwrap_or_default()
}

fn int(v: Option<&Json>) -> Option<i64> {
    let n = v?.as_f64()?;
    (n.fract() == 0.0 && n.abs() < 9e15).then_some(n as i64)
}

/// `"10000.00"`, `null`, or a number.
fn money(v: Option<&Json>) -> Option<f64> {
    let n = match v? {
        Json::String(s) => s.trim().parse::<f64>().ok()?,
        Json::Number(n) => *n,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then_some(n)
}

/// Words filers write for "no former government position".
fn states_position(s: &str) -> bool {
    let t = s.trim().trim_end_matches('.').to_ascii_lowercase();
    !(t.is_empty()
        || t.starts_with("n/a")
        || matches!(
            t.as_str(),
            "na" | "n.a" | "none" | "no" | "-" | "--" | "not applicable" | "nil" | "0"
        ))
}

fn entity_names(v: Option<&Json>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in v.and_then(Json::as_array).unwrap_or(&[]) {
        let name = text(e.get("name"));
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn report(r: &Json) -> Result<Report, String> {
    let uuid = text(r.get("filing_uuid"));
    let posted_at = text(r.get("dt_posted"));
    let filing_type = text(r.get("filing_type"));
    let period = text(r.get("filing_period"));
    let year = int(r.get("filing_year")).ok_or("a report without filing_year")?;
    let client = r.get("client").ok_or("a report without a client")?;
    let registrant = r.get("registrant").ok_or("a report without a registrant")?;
    let client_name = text(client.get("name"));
    let registrant_name = text(registrant.get("name"));
    let (Some(client_id), Some(registrant_id)) = (int(client.get("id")), int(registrant.get("id")))
    else {
        return Err("a client or registrant without an id".into());
    };
    if uuid.is_empty() || posted_at.len() < 19 || filing_type.is_empty() || period.is_empty() {
        return Err("a report without uuid, type, period or posting time".into());
    }
    let mut lobbyists: BTreeSet<i64> = BTreeSet::new();
    let mut covered: BTreeSet<i64> = BTreeSet::new();
    let mut activities = Vec::new();
    for a in r
        .get("lobbying_activities")
        .and_then(Json::as_array)
        .unwrap_or(&[])
    {
        for l in a.get("lobbyists").and_then(Json::as_array).unwrap_or(&[]) {
            if let Some(id) = int(l.get("lobbyist").and_then(|p| p.get("id"))) {
                lobbyists.insert(id);
                if states_position(&text(l.get("covered_position"))) {
                    covered.insert(id);
                }
            }
        }
        activities.push(Activity {
            issue_code: text(a.get("general_issue_code")),
            issue_name: text(a.get("general_issue_code_display")),
            description: text(a.get("description")),
            government_entities: entity_names(a.get("government_entities")),
        });
    }
    Ok(Report {
        uuid,
        filing_type,
        year: i32::try_from(year).map_err(|_| "a filing year out of range")?,
        period,
        posted_at,
        client_id,
        client_name,
        registrant_id,
        registrant_name,
        income: money(r.get("income")),
        expenses: money(r.get("expenses")),
        lobbyists: lobbyists.len() as u32,
        covered_positions: covered.len() as u32,
        document_url: text(r.get("filing_document_url")),
        activities,
    })
}

/// Parses one page of `/api/v1/filings/`.
pub fn parse_page(body: &str) -> Result<Page, String> {
    let v = json::parse(body).map_err(|e| e.to_string())?;
    let count = int(v.get("count"))
        .and_then(|n| u64::try_from(n).ok())
        .ok_or("no count in the answer")?;
    let has_next = v.get("next").and_then(Json::as_str).is_some();
    let results = v
        .get("results")
        .and_then(Json::as_array)
        .ok_or("no results in the answer")?;
    let reports = results.iter().map(report).collect::<Result<Vec<_>, _>>()?;
    Ok(Page {
        count,
        has_next,
        reports,
    })
}

// ---------------------------------------------------------------------------
// The cache: one reduced report per line.

fn quote(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn field(out: &mut String, key: &str, value: &str) {
    if !out.ends_with('{') {
        out.push(',');
    }
    quote(out, key);
    out.push(':');
    out.push_str(value);
}

fn string(s: &str) -> String {
    let mut out = String::new();
    quote(&mut out, s);
    out
}

fn list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| string(s)).collect();
    format!("[{}]", inner.join(","))
}

fn number(v: Option<f64>) -> String {
    v.map_or_else(|| "null".to_string(), |n| n.to_string())
}

/// One report as a JSON line (no newline). Only the kept fields.
pub fn to_line(r: &Report) -> String {
    let activities: Vec<String> = r
        .activities
        .iter()
        .map(|a| {
            let mut o = String::from("{");
            field(&mut o, "code", &string(&a.issue_code));
            field(&mut o, "issue", &string(&a.issue_name));
            field(&mut o, "text", &string(&a.description));
            field(&mut o, "entities", &list(&a.government_entities));
            o.push('}');
            o
        })
        .collect();
    let mut o = String::from("{");
    field(&mut o, "uuid", &string(&r.uuid));
    field(&mut o, "type", &string(&r.filing_type));
    field(&mut o, "year", &r.year.to_string());
    field(&mut o, "period", &string(&r.period));
    field(&mut o, "posted", &string(&r.posted_at));
    field(&mut o, "client_id", &r.client_id.to_string());
    field(&mut o, "client", &string(&r.client_name));
    field(&mut o, "registrant_id", &r.registrant_id.to_string());
    field(&mut o, "registrant", &string(&r.registrant_name));
    field(&mut o, "income", &number(r.income));
    field(&mut o, "expenses", &number(r.expenses));
    field(&mut o, "lobbyists", &r.lobbyists.to_string());
    field(&mut o, "covered", &r.covered_positions.to_string());
    field(&mut o, "url", &string(&r.document_url));
    field(&mut o, "activities", &format!("[{}]", activities.join(",")));
    o.push('}');
    o
}

/// Reads a line written by [`to_line`].
pub fn from_line(line: &str) -> Result<Report, String> {
    let v = json::parse(line).map_err(|e| e.to_string())?;
    let s = |k: &str| v.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let n = |k: &str| int(v.get(k)).ok_or_else(|| format!("cache line without {k}"));
    let strings = |j: Option<&Json>| -> Vec<String> {
        j.and_then(Json::as_str_vec)
            .map(|x| x.into_iter().map(str::to_string).collect())
            .unwrap_or_default()
    };
    let activities = v
        .get("activities")
        .and_then(Json::as_array)
        .unwrap_or(&[])
        .iter()
        .map(|a| Activity {
            issue_code: a
                .get("code")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string(),
            issue_name: a
                .get("issue")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string(),
            description: a
                .get("text")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string(),
            government_entities: strings(a.get("entities")),
        })
        .collect();
    if s("uuid").is_empty() {
        return Err("cache line without uuid".into());
    }
    Ok(Report {
        uuid: s("uuid"),
        filing_type: s("type"),
        year: n("year")? as i32,
        period: s("period"),
        posted_at: s("posted"),
        client_id: n("client_id")?,
        client_name: s("client"),
        registrant_id: n("registrant_id")?,
        registrant_name: s("registrant"),
        income: money(v.get("income")),
        expenses: money(v.get("expenses")),
        lobbyists: n("lobbyists")? as u32,
        covered_positions: n("covered")? as u32,
        document_url: s("url"),
        activities,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Invented: an example firm, client and person.
    const PAGE: &str = r#"{"count":2,"next":null,"previous":null,"results":[
      {"filing_uuid":"11111111-1111-1111-1111-111111111111","filing_type":"Q3","filing_year":2026,
       "filing_period":"third_quarter","income":"25000.00","expenses":null,
       "dt_posted":"2026-10-15T09:30:00-04:00",
       "filing_document_url":"https://lda.gov/filings/public/filing/11111111-1111-1111-1111-111111111111/print/",
       "posted_by_name":"Pat Poster","registrant_address_1":"1 Nowhere Road",
       "registrant":{"id":10,"name":"EXAMPLE FIRM LLC","address_1":"1 Nowhere Road","contact_telephone":"+1 000"},
       "client":{"id":20,"name":"EXAMPLE CORP &amp; CO","state":"XX"},
       "lobbying_activities":[
         {"general_issue_code":"TAX","general_issue_code_display":"Taxation","description":"Rules\nfor widgets",
          "government_entities":[{"id":1,"name":"SENATE"},{"id":2,"name":"SENATE"}],
          "lobbyists":[
            {"lobbyist":{"id":1,"first_name":"ALEX","last_name":"ANYONE"},"covered_position":"Former staff"},
            {"lobbyist":{"id":2,"first_name":"SAM","last_name":"SOMEONE"},"covered_position":"N/A"}]},
         {"general_issue_code":"TRD","general_issue_code_display":"Trade","description":"",
          "government_entities":[],
          "lobbyists":[{"lobbyist":{"id":1},"covered_position":"Former staff"}]}]},
      {"filing_uuid":"22222222-2222-2222-2222-222222222222","filing_type":"RR","filing_year":2026,
       "filing_period":"third_quarter","income":null,"expenses":null,
       "dt_posted":"2026-07-01T00:00:00-04:00","filing_document_url":"",
       "registrant":{"id":10,"name":"EXAMPLE FIRM LLC"},"client":{"id":20,"name":"EXAMPLE CORP"},
       "lobbying_activities":[]}]}"#;

    #[test]
    fn reads_a_page_and_keeps_only_what_is_listed() {
        let p = parse_page(PAGE).unwrap();
        assert_eq!((p.count, p.has_next, p.reports.len()), (2, false, 2));
        let r = &p.reports[0];
        assert_eq!(r.client_name, "EXAMPLE CORP & CO");
        assert_eq!((r.income, r.expenses), (Some(25000.0), None));
        // Two lobbyists, counted once each, one with a former position.
        assert_eq!((r.lobbyists, r.covered_positions), (2, 1));
        assert_eq!(r.activities[0].government_entities, ["SENATE"]);
        // Nothing personal or an address reaches the cache line.
        let line = to_line(r);
        for private in [
            "ALEX",
            "ANYONE",
            "Nowhere",
            "+1 000",
            "Pat Poster",
            "Former staff",
        ] {
            assert!(!line.contains(private), "{private} leaked");
        }
        assert_eq!(from_line(&line).unwrap(), *r);
        assert_eq!(p.reports[1].income, None, "no amount is not zero");
    }

    #[test]
    fn a_broken_answer_is_an_error() {
        assert!(parse_page(r#"{"detail":"Request was throttled."}"#).is_err());
        assert!(parse_page("<html>").is_err());
        assert!(from_line("{}").is_err());
    }

    #[test]
    fn urls_page_oldest_first() {
        let q = Query::Period {
            year: 2026,
            period: "third_quarter".into(),
        };
        assert_eq!(
            q.url(2),
            "https://lda.gov/api/v1/filings/?filing_year=2026&filing_period=third_quarter&ordering=dt_posted&page_size=25&page=2"
        );
        assert!(Query::PostedAfter("2026-12-01".into())
            .url(1)
            .contains("filing_dt_posted_after=2026-12-01&"));
    }

    #[test]
    fn former_position_words() {
        assert!(states_position("Legislative Director, Sen. Example"));
        for none in ["", " N/A ", "None.", "NA", "not applicable", "-"] {
            assert!(!states_position(none), "{none:?}");
        }
    }
}
