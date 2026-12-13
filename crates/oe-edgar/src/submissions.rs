//! The SEC submissions API (`data.sec.gov/submissions/CIK##########.json`)
//! and the ticker list (`www.sec.gov/files/company_tickers.json`).
//!
//! Both are free and need no API key, only the declared User-Agent.

use crate::json::{self, Json};
use oe_core::{us_eastern_date, Date};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmissionsError {
    Json(json::JsonError),
    Shape(String),
}

impl fmt::Display for SubmissionsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SubmissionsError::Json(e) => write!(f, "{e}"),
            SubmissionsError::Shape(m) => write!(f, "unexpected SEC JSON layout: {m}"),
        }
    }
}

impl std::error::Error for SubmissionsError {}

impl From<json::JsonError> for SubmissionsError {
    fn from(e: json::JsonError) -> Self {
        SubmissionsError::Json(e)
    }
}

fn shape(m: impl Into<String>) -> SubmissionsError {
    SubmissionsError::Shape(m.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormerName {
    pub name: String,
    pub from: String,
    pub to: String,
}

/// One row of the submissions API's `filings.recent` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilingRef {
    pub accession: String,
    pub form: String,
    pub filing_date: String,
    pub report_date: String,
    /// When the SEC accepted the filing, e.g. `2026-11-18T16:05:12.000Z`.
    pub acceptance_date_time: String,
    pub primary_document: String,
    /// Form 8-K item numbers as the SEC lists them (`"1.03,9.01"`); empty for
    /// other forms or when the table has no `items` column.
    pub items: String,
}

impl FilingRef {
    /// The primary document's file name with any rendering-stylesheet folder
    /// (such as `xslF345X05/`) removed: the raw XML rather than the web page.
    pub fn raw_document(&self) -> &str {
        match self.primary_document.split_once('/') {
            Some((folder, rest)) if folder.starts_with("xsl") => rest,
            _ => &self.primary_document,
        }
    }

    pub fn accession_compact(&self) -> String {
        self.accession.replace('-', "")
    }

    /// Full URL of the raw primary document in the EDGAR archive.
    pub fn raw_document_url(&self, cik: u64) -> String {
        format!(
            "https://www.sec.gov/Archives/edgar/data/{cik}/{}/{}",
            self.accession_compact(),
            self.raw_document()
        )
    }

    /// The US Eastern date the SEC accepted the filing: the day the public
    /// could first know. `acceptanceDateTime` is UTC, so its first ten
    /// characters would be a day late for filings accepted after about 8 pm
    /// in New York; this converts first. Falls back to `filingDate` (already
    /// an Eastern date) if the timestamp is missing.
    pub fn known_on(&self) -> Option<Date> {
        us_eastern_date(&self.acceptance_date_time).or_else(|| self.filing_date.parse().ok())
    }

    /// The 8-K item numbers, trimmed (`["1.03", "9.01"]`).
    pub fn item_list(&self) -> Vec<&str> {
        self.items
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn is_insider_form(&self) -> bool {
        matches!(self.form.as_str(), "3" | "3/A" | "4" | "4/A" | "5" | "5/A")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submissions {
    pub cik: u64,
    pub name: String,
    pub tickers: Vec<String>,
    /// Standard industry classification code (`3571`) and its words, as the
    /// SEC states them; empty when it has none.
    pub sic: String,
    pub sic_description: String,
    pub former_names: Vec<FormerName>,
    /// Newest first, as the SEC returns them.
    pub recent: Vec<FilingRef>,
    /// Extra history pages (older filings) listed under `filings.files`.
    pub older_files: Vec<HistoryFileRef>,
}

/// One entry of `filings.files`: an older page of the filing list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryFileRef {
    /// File name, e.g. `CIK0001318605-submissions-001.json`.
    pub name: String,
    /// `YYYY-MM-DD` of the oldest and newest filing on the page; empty if absent.
    pub filing_from: String,
    pub filing_to: String,
}

fn str_field(v: &Json, key: &str) -> String {
    v.get(key)
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Parses only the top-level `"formerNames"` array of a submissions API JSON
/// response without parsing the large `"filings"` tables that follow it.
/// Matches [`parse_submissions`] on every valid submissions document.
pub fn parse_former_names(text: &str) -> Result<Vec<FormerName>, SubmissionsError> {
    if let Some(slice) = find_top_level_array(text, "formerNames") {
        let arr = json::parse(slice)?;
        return Ok(arr
            .as_array()
            .unwrap_or_default()
            .iter()
            .map(|f| FormerName {
                name: str_field(f, "name"),
                from: str_field(f, "from"),
                to: str_field(f, "to"),
            })
            .collect());
    }
    Ok(parse_submissions(text)?.former_names)
}

/// Returns the raw `[...]` JSON slice for top-level object `key` if found
/// before the large `"filings"` key, respecting JSON strings and escapes.
fn find_top_level_array<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let skip_ws = |p: &mut usize| {
        while *p < len && matches!(bytes[*p], b' ' | b'\t' | b'\r' | b'\n') {
            *p += 1;
        }
    };
    let skip_str = |p: &mut usize| -> Option<(usize, usize)> {
        if *p >= len || bytes[*p] != b'"' {
            return None;
        }
        *p += 1;
        let start = *p;
        while *p < len {
            match bytes[*p] {
                b'\\' => *p += 2,
                b'"' => {
                    let end = *p;
                    *p += 1;
                    return Some((start, end));
                }
                _ => *p += 1,
            }
        }
        None
    };
    let skip_val = |p: &mut usize| -> Option<(usize, usize)> {
        skip_ws(p);
        if *p >= len {
            return None;
        }
        let start = *p;
        match bytes[*p] {
            b'"' => {
                skip_str(p)?;
                Some((start, *p))
            }
            b'{' | b'[' => {
                let mut depth = 0usize;
                while *p < len {
                    match bytes[*p] {
                        b'"' => {
                            skip_str(p)?;
                        }
                        b'{' | b'[' => {
                            depth += 1;
                            *p += 1;
                        }
                        b'}' | b']' => {
                            depth = depth.checked_sub(1)?;
                            *p += 1;
                            if depth == 0 {
                                return Some((start, *p));
                            }
                        }
                        _ => *p += 1,
                    }
                }
                None
            }
            _ => {
                while *p < len
                    && !matches!(bytes[*p], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n')
                {
                    *p += 1;
                }
                Some((start, *p))
            }
        }
    };

    skip_ws(&mut i);
    if i >= len || bytes[i] != b'{' {
        return None;
    }
    i += 1;
    loop {
        skip_ws(&mut i);
        if i >= len || bytes[i] == b'}' {
            return None;
        }
        let (ks, ke) = skip_str(&mut i)?;
        let k = &text[ks..ke];
        skip_ws(&mut i);
        if i >= len || bytes[i] != b':' {
            return None;
        }
        i += 1;
        skip_ws(&mut i);
        if k == key {
            if i < len && bytes[i] == b'[' {
                let (vs, ve) = skip_val(&mut i)?;
                return Some(&text[vs..ve]);
            }
            return None;
        }
        if k == "filings" {
            return None;
        }
        skip_val(&mut i)?;
        skip_ws(&mut i);
        if i < len && bytes[i] == b',' {
            i += 1;
        }
    }
}

/// Parses a submissions API response.
pub fn parse_submissions(text: &str) -> Result<Submissions, SubmissionsError> {
    let root = json::parse(text)?;

    let cik = match root.get("cik") {
        Some(Json::String(s)) => s.trim().parse::<u64>().ok(),
        Some(Json::Number(n)) => Some(*n as u64),
        _ => None,
    }
    .ok_or_else(|| shape("missing cik"))?;

    let tickers = root
        .get("tickers")
        .and_then(Json::as_str_vec)
        .unwrap_or_default()
        .into_iter()
        .map(str::to_string)
        .collect();

    let former_names = root
        .get("formerNames")
        .and_then(Json::as_array)
        .unwrap_or_default()
        .iter()
        .map(|f| FormerName {
            name: str_field(f, "name"),
            from: str_field(f, "from"),
            to: str_field(f, "to"),
        })
        .collect();

    let filings = root
        .get("filings")
        .ok_or_else(|| shape("missing filings"))?;
    let recent = filings
        .get("recent")
        .ok_or_else(|| shape("missing filings.recent"))?;
    let recent = parse_filing_table(recent, "filings.recent")?;

    let older_files = filings
        .get("files")
        .and_then(Json::as_array)
        .unwrap_or_default()
        .iter()
        .map(|f| HistoryFileRef {
            name: str_field(f, "name"),
            filing_from: str_field(f, "filingFrom"),
            filing_to: str_field(f, "filingTo"),
        })
        .filter(|f| !f.name.is_empty())
        .collect();

    Ok(Submissions {
        cik,
        name: str_field(&root, "name"),
        tickers,
        sic: str_field(&root, "sic"),
        sic_description: str_field(&root, "sicDescription"),
        former_names,
        recent,
        older_files,
    })
}

/// Reads the column-by-column filing table that `filings.recent` and every
/// older history page share. `place` names the table in error messages.
fn parse_filing_table(table: &Json, place: &str) -> Result<Vec<FilingRef>, SubmissionsError> {
    let column = |key: &str| -> Result<Vec<&str>, SubmissionsError> {
        table
            .get(key)
            .and_then(Json::as_str_vec)
            .ok_or_else(|| shape(format!("{place}.{key} is missing or not a string array")))
    };
    let accession = column("accessionNumber")?;
    let form = column("form")?;
    let filing_date = column("filingDate")?;
    let report_date = column("reportDate")?;
    let acceptance = column("acceptanceDateTime")?;
    let primary = column("primaryDocument")?;
    // Optional: older pages and stand-ins may lack it.
    let items = table.get("items").and_then(Json::as_str_vec);

    let n = accession.len();
    for (name, len) in [
        ("form", form.len()),
        ("filingDate", filing_date.len()),
        ("reportDate", report_date.len()),
        ("acceptanceDateTime", acceptance.len()),
        ("primaryDocument", primary.len()),
    ] {
        if len != n {
            return Err(shape(format!(
                "column {name} has {len} rows, accessionNumber has {n}"
            )));
        }
    }

    Ok((0..n)
        .map(|i| FilingRef {
            accession: accession[i].to_string(),
            form: form[i].to_string(),
            filing_date: filing_date[i].to_string(),
            report_date: report_date[i].to_string(),
            acceptance_date_time: acceptance[i].to_string(),
            primary_document: primary[i].to_string(),
            items: items
                .as_ref()
                .and_then(|v| v.get(i))
                .map_or_else(String::new, |s| s.to_string()),
        })
        .collect())
}

/// Parses one older history page named in `Submissions::older_files`
/// (`data.sec.gov/submissions/CIK##########-submissions-001.json`). It holds
/// the same table as `filings.recent`, but at the top level of the JSON.
/// Newest first, like the recent table.
pub fn parse_history_page(text: &str) -> Result<Vec<FilingRef>, SubmissionsError> {
    let root = json::parse(text)?;
    parse_filing_table(&root, "history page")
}

/// URL of an older history page, given its `name` from `older_files`.
pub fn history_page_url(name: &str) -> String {
    format!("https://data.sec.gov/submissions/{name}")
}

/// The SEC's nightly bulk copy of every company's submissions list (`filings.recent`
/// and the older history pages), one JSON file per CIK and page.
pub const SUBMISSIONS_ZIP_URL: &str =
    "https://www.sec.gov/Archives/edgar/daily-index/bulkdata/submissions.zip";

/// URL of the SEC's ticker-to-CIK list.
pub const COMPANY_TICKERS_URL: &str = "https://www.sec.gov/files/company_tickers.json";

/// URL of the SEC's list of mutual fund and ETF share classes: CIK of the
/// trust, series id (one fund), class id, ticker.
pub const FUND_TICKERS_URL: &str = "https://www.sec.gov/files/company_tickers_mf.json";

/// Reads `company_tickers_mf.json` (`{"fields": ["cik", "seriesId",
/// "classId", "symbol"], "data": [[...], ...]}`): how many funds (series)
/// each trust CIK has. A CIK with two or more runs several funds and is not
/// one company.
pub fn parse_fund_series(
    text: &str,
) -> Result<std::collections::HashMap<u64, usize>, SubmissionsError> {
    let root = json::parse(text)?;
    let fields: Vec<&str> = root
        .get("fields")
        .and_then(Json::as_array)
        .ok_or_else(|| shape("fund list without fields"))?
        .iter()
        .map(|f| f.as_str().unwrap_or(""))
        .collect();
    let at = |name: &str| fields.iter().position(|f| f.eq_ignore_ascii_case(name));
    let (Some(ci), Some(si)) = (at("cik"), at("seriesId")) else {
        return Err(shape("fund list without cik and seriesId fields"));
    };
    let data = root
        .get("data")
        .and_then(Json::as_array)
        .ok_or_else(|| shape("fund list without data"))?;
    let mut series: std::collections::HashMap<u64, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for row in data {
        let Some(cells) = row.as_array() else {
            continue;
        };
        let cik = match cells.get(ci) {
            Some(Json::Number(n)) => *n as u64,
            Some(Json::String(s)) => s.parse().unwrap_or(0),
            _ => 0,
        };
        let sid = cells.get(si).and_then(Json::as_str).unwrap_or("");
        if cik > 0 && !sid.is_empty() {
            series.entry(cik).or_default().insert(sid.to_string());
        }
    }
    Ok(series.into_iter().map(|(c, s)| (c, s.len())).collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickerEntry {
    pub cik: u64,
    pub ticker: String,
    pub title: String,
}

/// Parses `company_tickers.json`: `{"0": {"cik_str": 320193, "ticker": "AAPL", "title": "Apple Inc."}, ...}`.
pub fn parse_company_tickers(text: &str) -> Result<Vec<TickerEntry>, SubmissionsError> {
    let root = json::parse(text)?;
    let pairs = root
        .as_object()
        .ok_or_else(|| shape("ticker list is not an object"))?;
    pairs
        .iter()
        .map(|(_, v)| {
            let cik = match v.get("cik_str") {
                Some(Json::Number(n)) => Some(*n as u64),
                Some(Json::String(s)) => s.parse().ok(),
                _ => None,
            }
            .ok_or_else(|| shape("ticker entry without cik_str"))?;
            Ok(TickerEntry {
                cik,
                ticker: str_field(v, "ticker"),
                title: str_field(v, "title"),
            })
        })
        .collect()
}

/// Finds a CIK by ticker, ignoring case.
pub fn find_ticker<'a>(entries: &'a [TickerEntry], ticker: &str) -> Option<&'a TickerEntry> {
    entries
        .iter()
        .find(|e| e.ticker.eq_ignore_ascii_case(ticker.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path = format!("{}/../../fixtures/edgar/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    #[test]
    fn counts_the_funds_of_each_trust() {
        let text = r#"{"fields":["cik","seriesId","classId","symbol"],"data":[
            [1100663,"S000004310","C000012040","IVV"],[1100663,"S000004311","C000012041","IJH"],
            [1100663,"S000004311","C000099999","IJHX"],[884394,"S000001111","C000001111","SPY"]]}"#;
        let s = parse_fund_series(text).unwrap();
        assert_eq!(s.get(&1100663), Some(&2));
        assert_eq!(s.get(&884394), Some(&1));
        assert!(parse_fund_series("{}").is_err());
    }

    #[test]
    fn parses_submissions_sample() {
        let s = parse_submissions(&fixture("submissions_synthetic.json")).unwrap();
        assert_eq!(s.cik, 9_999_901);
        assert_eq!(s.name, "Synthetic Widgets Inc");
        assert_eq!(s.tickers, vec!["SYNW"]);
        assert_eq!(s.former_names[0].name, "Synthetic Gadgets Corp");
        assert_eq!(s.recent.len(), 4);
        assert_eq!(
            s.older_files,
            vec![HistoryFileRef {
                name: "CIK0009999901-submissions-001.json".into(),
                filing_from: "2003-01-02".into(),
                filing_to: "2024-12-31".into(),
            }]
        );

        let form4s: Vec<&FilingRef> = s.recent.iter().filter(|f| f.is_insider_form()).collect();
        assert_eq!(form4s.len(), 3);
        let first = form4s[0];
        assert_eq!(first.raw_document(), "wk-form4_1773100000.xml");
        assert_eq!(
            first.raw_document_url(s.cik),
            "https://www.sec.gov/Archives/edgar/data/9999901/000999990126000003/wk-form4_1773100000.xml"
        );
        assert_eq!(first.known_on(), Date::from_ymd(2026, 3, 11));
    }

    #[test]
    fn known_on_uses_the_eastern_date_not_the_utc_date() {
        // Accepted 02:09 UTC on 1 January = 21:09 in New York on 31 December.
        let late = FilingRef {
            accession: "0000000000-25-000001".into(),
            form: "4".into(),
            filing_date: "2024-12-31".into(),
            report_date: String::new(),
            acceptance_date_time: "2025-01-01T02:09:16.000Z".into(),
            primary_document: "x.xml".into(),
            items: String::new(),
        };
        assert_eq!(late.known_on(), Date::from_ymd(2024, 12, 31));
        // A bad timestamp falls back to the filing date.
        let broken = FilingRef {
            acceptance_date_time: "garbage".into(),
            ..late
        };
        assert_eq!(broken.known_on(), Date::from_ymd(2024, 12, 31));
    }

    #[test]
    fn reads_8k_items_when_the_table_has_them() {
        let page = r#"{"accessionNumber":["0009999901-24-000010","0009999901-24-000011"],
            "form":["8-K","10-Q"],"filingDate":["2024-05-01","2024-05-02"],
            "reportDate":["",""],"acceptanceDateTime":["2024-05-01T20:01:00.000Z","2024-05-02T12:00:00.000Z"],
            "primaryDocument":["a.htm","b.htm"],"items":["1.03, 9.01",""]}"#;
        let rows = parse_history_page(page).unwrap();
        assert_eq!(rows[0].item_list(), vec!["1.03", "9.01"]);
        assert!(rows[1].item_list().is_empty());
        // A table without the column still parses, with no items.
        let rows = parse_history_page(&fixture("history_page_synthetic.json")).unwrap();
        assert!(rows.iter().all(|r| r.items.is_empty()));
    }

    #[test]
    fn parses_an_older_history_page() {
        let rows = parse_history_page(&fixture("history_page_synthetic.json")).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].accession, "0009999901-24-000009");
        assert_eq!(rows[0].known_on(), Date::from_ymd(2024, 12, 31));
        assert_eq!(rows[1].form, "5");
        assert!(rows[1].is_insider_form());
        assert_eq!(
            history_page_url("CIK0009999901-submissions-001.json"),
            "https://data.sec.gov/submissions/CIK0009999901-submissions-001.json"
        );
        // A recent-style document is not a history page.
        assert!(parse_history_page(&fixture("submissions_synthetic.json")).is_err());
    }

    #[test]
    fn raw_document_keeps_plain_names() {
        let f = FilingRef {
            accession: "0000000000-26-000001".into(),
            form: "10-K".into(),
            filing_date: "2026-02-01".into(),
            report_date: String::new(),
            acceptance_date_time: String::new(),
            primary_document: "report/main.htm".into(),
            items: String::new(),
        };
        assert_eq!(f.raw_document(), "report/main.htm");
        assert_eq!(f.known_on(), Date::from_ymd(2026, 2, 1));
    }

    #[test]
    fn rejects_ragged_columns() {
        let bad = r#"{"cik":"1","filings":{"recent":{"accessionNumber":["a","b"],"form":["4"],
            "filingDate":["x","y"],"reportDate":["x","y"],"acceptanceDateTime":["x","y"],"primaryDocument":["x","y"]}}}"#;
        assert!(matches!(
            parse_submissions(bad),
            Err(SubmissionsError::Shape(_))
        ));
    }

    #[test]
    fn looks_up_tickers() {
        let entries = parse_company_tickers(&fixture("company_tickers_synthetic.json")).unwrap();
        assert_eq!(entries.len(), 2);
        let e = find_ticker(&entries, "synw").unwrap();
        assert_eq!(e.cik, 9_999_901);
        assert!(find_ticker(&entries, "NOPE").is_none());
    }

    #[test]
    fn parse_former_names_matches_full_submissions() {
        let sample = r#"{"cik":"320193","name":"Apple Inc.","formerNames":[{"name":"APPLE COMPUTER INC","from":"1994-01-26T00:00:00.000Z","to":"2007-01-09T00:00:00.000Z"},{"name":"\"QUOTED\" [CO]","from":"1990-01-01T00:00:00.000Z","to":"1994-01-25T00:00:00.000Z"}],"filings":{"recent":{"accessionNumber":[],"form":[],"filingDate":[],"reportDate":[],"acceptanceDateTime":[],"primaryDocument":[]}}}"#;
        let fast = parse_former_names(sample).unwrap();
        let full = parse_submissions(sample).unwrap().former_names;
        assert_eq!(fast, full);
        assert_eq!(fast.len(), 2);
        assert_eq!(fast[1].name, "\"QUOTED\" [CO]");

        let syn = fixture("submissions_synthetic.json");
        assert_eq!(
            parse_former_names(&syn).unwrap(),
            parse_submissions(&syn).unwrap().former_names
        );
    }
}
