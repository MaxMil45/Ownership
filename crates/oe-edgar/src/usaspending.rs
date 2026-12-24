//! Federal contract figures from `api.usaspending.gov` (ADR 0020): the list of
//! recipients, obligations by fiscal year and by awarding agency.
//!
//! **Not kept**, on purpose: DUNS numbers (the field `duns`, and `code` in
//! recipient category answers), which are Dun & Bradstreet's identifiers.

use crate::json::{self, Json};
use oe_core::text::decode_entities_lenient;

pub const RECIPIENT_URL: &str = "https://api.usaspending.gov/api/v2/recipient/";
pub const OVER_TIME_URL: &str = "https://api.usaspending.gov/api/v2/search/spending_over_time/";
pub const AGENCY_URL: &str =
    "https://api.usaspending.gov/api/v2/search/spending_by_category/awarding_agency/";
/// Recipients asked for on a page.
pub const RECIPIENT_PAGE: usize = 1000;
/// The earliest day the search data holds (start of FY2008).
pub const FIRST_DAY: &str = "2007-10-01";
/// Agencies kept per recipient.
pub const TOP_AGENCIES: usize = 10;

/// One contract recipient as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipient {
    /// Hash and level, such as `...-P`.
    pub id: String,
    pub uei: String,
    pub name: String,
    /// `P` parent, `C` child (inside its parent), `R` neither.
    pub level: String,
    /// Contract obligations of the last 12 months.
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecipientPage {
    pub total: u64,
    pub has_next: bool,
    pub recipients: Vec<Recipient>,
}

fn text(v: Option<&Json>) -> String {
    v.and_then(Json::as_str)
        .map(|s| decode_entities_lenient(s).trim().to_string())
        .unwrap_or_default()
}

pub fn parse_recipient_page(body: &str) -> Result<RecipientPage, String> {
    let v = json::parse(body).map_err(|e| e.to_string())?;
    let meta = v.get("page_metadata").ok_or("no page_metadata")?;
    let total = meta.get("total").and_then(Json::as_f64).ok_or("no total")? as u64;
    let has_next = matches!(meta.get("hasNext"), Some(Json::Bool(true)));
    let recipients = v
        .get("results")
        .and_then(Json::as_array)
        .ok_or("no results")?
        .iter()
        .map(|r| Recipient {
            id: text(r.get("id")),
            uei: text(r.get("uei")),
            name: text(r.get("name")),
            level: text(r.get("recipient_level")),
            amount: r.get("amount").and_then(Json::as_f64).unwrap_or(0.0),
        })
        .filter(|r| !r.id.is_empty() && !r.name.is_empty())
        .collect();
    Ok(RecipientPage {
        total,
        has_next,
        recipients,
    })
}

/// `(fiscal year, obligations)`, oldest first; years with nothing are absent
/// or zero as the service writes them.
pub fn parse_over_time(body: &str) -> Result<Vec<(i32, f64)>, String> {
    let v = json::parse(body).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in v
        .get("results")
        .and_then(Json::as_array)
        .ok_or("no results")?
    {
        let year = r
            .get("time_period")
            .and_then(|t| t.get("fiscal_year"))
            .and_then(Json::as_str)
            .and_then(|s| s.parse::<i32>().ok())
            .ok_or("a row without a fiscal year")?;
        let amount = r
            .get("aggregated_amount")
            .and_then(Json::as_f64)
            .unwrap_or(0.0);
        out.push((year, amount));
    }
    out.sort_by_key(|(y, _)| *y);
    Ok(out)
}

/// `(awarding agency, obligations)`, largest first.
pub fn parse_agencies(body: &str) -> Result<Vec<(String, f64)>, String> {
    let v = json::parse(body).map_err(|e| e.to_string())?;
    Ok(v.get("results")
        .and_then(Json::as_array)
        .ok_or("no results")?
        .iter()
        .filter_map(|r| {
            let name = text(r.get("name"));
            let amount = r.get("amount").and_then(Json::as_f64)?;
            (!name.is_empty()).then_some((name, amount))
        })
        .collect())
}

/// The request for one page of contract recipients, largest first.
pub fn recipient_request(page: usize) -> String {
    format!(
        "{{\"order\":\"desc\",\"sort\":\"amount\",\"page\":{page},\"limit\":{RECIPIENT_PAGE},\"award_type\":\"contracts\"}}"
    )
}

/// Contract awards (types A, B, C, D; not grants, loans or the empty IDV
/// umbrella vehicles) from FY2008 to `today`, for one recipient, or for
/// everyone when `recipient_id` is `None`.
fn filters(recipient_id: Option<&str>, today: &str) -> String {
    let who = recipient_id.map_or_else(String::new, |id| {
        let safe: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        format!("\"recipient_id\":\"{safe}\",")
    });
    format!(
        "{{{who}\"award_type_codes\":[\"A\",\"B\",\"C\",\"D\"],\"time_period\":[{{\"start_date\":\"{FIRST_DAY}\",\"end_date\":\"{today}\"}}]}}"
    )
}

pub fn over_time_request(recipient_id: Option<&str>, today: &str) -> String {
    format!(
        "{{\"group\":\"fiscal_year\",\"filters\":{}}}",
        filters(recipient_id, today)
    )
}

pub fn agency_request(recipient_id: Option<&str>, today: &str) -> String {
    format!(
        "{{\"filters\":{},\"limit\":{TOP_AGENCIES},\"page\":1}}",
        filters(recipient_id, today)
    )
}

// ---------------------------------------------------------------------------
// The cache: reduced JSON, without DUNS numbers.

/// One recipient's figures as fetched.
#[derive(Debug, Clone, PartialEq)]
pub struct Figures {
    /// `yyyy-mm-dd`.
    pub fetched_on: String,
    pub years: Vec<(i32, f64)>,
    pub agencies: Vec<(String, f64)>,
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One recipient as a cache line (no newline).
pub fn recipient_line(r: &Recipient) -> String {
    format!(
        "{{\"id\":{},\"uei\":{},\"name\":{},\"level\":{},\"amount\":{}}}",
        quote(&r.id),
        quote(&r.uei),
        quote(&r.name),
        quote(&r.level),
        r.amount
    )
}

pub fn recipient_from_line(line: &str) -> Result<Recipient, String> {
    let v = json::parse(line).map_err(|e| e.to_string())?;
    let s = |k: &str| v.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let r = Recipient {
        id: s("id"),
        uei: s("uei"),
        name: s("name"),
        level: s("level"),
        amount: v.get("amount").and_then(Json::as_f64).unwrap_or(0.0),
    };
    if r.id.is_empty() {
        return Err("cache line without an id".into());
    }
    Ok(r)
}

pub fn figures_line(f: &Figures) -> String {
    let years: Vec<String> = f.years.iter().map(|(y, a)| format!("[{y},{a}]")).collect();
    let agencies: Vec<String> = f
        .agencies
        .iter()
        .map(|(n, a)| format!("[{},{a}]", quote(n)))
        .collect();
    format!(
        "{{\"fetched_on\":{},\"years\":[{}],\"agencies\":[{}]}}",
        quote(&f.fetched_on),
        years.join(","),
        agencies.join(",")
    )
}

pub fn figures_from_line(line: &str) -> Result<Figures, String> {
    let v = json::parse(line).map_err(|e| e.to_string())?;
    let pairs = |k: &str| v.get(k).and_then(Json::as_array).unwrap_or(&[]);
    let years = pairs("years")
        .iter()
        .filter_map(|p| {
            let p = p.as_array()?;
            Some((p.first()?.as_f64()? as i32, p.get(1)?.as_f64()?))
        })
        .collect();
    let agencies = pairs("agencies")
        .iter()
        .filter_map(|p| {
            let p = p.as_array()?;
            Some((p.first()?.as_str()?.to_string(), p.get(1)?.as_f64()?))
        })
        .collect();
    let fetched_on = v
        .get("fetched_on")
        .and_then(Json::as_str)
        .ok_or("cache line without fetched_on")?
        .to_string();
    Ok(Figures {
        fetched_on,
        years,
        agencies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_recipients_without_duns() {
        let body = r#"{"page_metadata":{"page":1,"total":3,"hasNext":true},"results":[
          {"id":"aaa-P","duns":"000000000","uei":"EXAMPLEUEI01","name":"EXAMPLE CORP","recipient_level":"P","amount":12.5},
          {"id":"bbb-C","duns":null,"uei":null,"name":"EXAMPLE &amp; SONS","recipient_level":"C","amount":0},
          {"id":"","name":"NO ID","recipient_level":"R","amount":1}]}"#;
        let p = parse_recipient_page(body).unwrap();
        assert_eq!((p.total, p.has_next, p.recipients.len()), (3, true, 2));
        assert_eq!(p.recipients[0].uei, "EXAMPLEUEI01");
        assert_eq!(p.recipients[1].name, "EXAMPLE & SONS");
        assert!(!format!("{p:?}").contains("000000000"));
    }

    #[test]
    fn reads_years_and_agencies() {
        let t = parse_over_time(
            r#"{"results":[{"time_period":{"fiscal_year":"2010"},"aggregated_amount":5},
                {"time_period":{"fiscal_year":"2009"},"aggregated_amount":-2.5}]}"#,
        )
        .unwrap();
        assert_eq!(t, [(2009, -2.5), (2010, 5.0)]);
        let a = parse_agencies(
            r#"{"results":[{"id":1,"code":"DOD","name":"Department of Defense","amount":7}]}"#,
        )
        .unwrap();
        assert_eq!(a, [("Department of Defense".to_string(), 7.0)]);
        assert!(parse_over_time("{}").is_err());
    }

    #[test]
    fn the_cache_reads_back_what_it_wrote() {
        let r = Recipient {
            id: "x-R".into(),
            uei: "U".into(),
            name: "A \"B\" \\ C".into(),
            level: "R".into(),
            amount: 1.5,
        };
        assert_eq!(recipient_from_line(&recipient_line(&r)).unwrap(), r);
        let f = Figures {
            fetched_on: "2026-12-21".into(),
            years: vec![(2025, -1.0), (2026, 2.25)],
            agencies: vec![("Department of Things".into(), 3.0)],
        };
        assert_eq!(figures_from_line(&figures_line(&f)).unwrap(), f);
        assert!(figures_from_line("{}").is_err());
    }

    #[test]
    fn a_filtered_request_names_the_recipient() {
        assert!(over_time_request(Some("abc-1-P"), "2026-12-21")
            .contains("\"recipient_id\":\"abc-1-P\""));
        assert!(!agency_request(None, "2026-12-21").contains("recipient_id"));
        assert!(!over_time_request(Some("a\"b"), "x").contains("a\"b"));
    }
}
