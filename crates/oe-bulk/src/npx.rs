//! Form N-PX, the proxy voting record of funds and 13F managers, structured
//! since the filings of July 2024 (ADR 0021). One complete submission text
//! file in, one [`NpxFiling`] out, with its vote rows summed per company
//! (CUSIP and name), meeting, matter wording, fund series and proposer.
//!
//! Addresses, phones, signatures, signers, contacts and free-text notes are
//! never read. The CUSIP is kept only to link a company (in memory and in the
//! local cache file); it is never stored in the database.

use crate::BulkError;
use oe_core::xml::{tokenize, Token};
use oe_core::Date;
use std::collections::HashMap;

/// The first quarterly full index whose N-PX filings are structured XML.
pub const FIRST_QUARTER: (i32, u32) = (2024, 3);

/// The form's vote categories, in the order of the bits of
/// [`VoteRow::categories`] (the filer chooses them).
pub const CATEGORIES: [&str; 14] = [
    "DIRECTOR ELECTIONS",
    "SECTION 14A SAY-ON-PAY VOTES",
    "AUDIT-RELATED",
    "INVESTMENT COMPANY MATTERS",
    "SHAREHOLDER RIGHTS AND DEFENSES",
    "EXTRAORDINARY TRANSACTIONS",
    "CAPITAL STRUCTURE",
    "COMPENSATION",
    "CORPORATE GOVERNANCE",
    "ENVIRONMENT OR CLIMATE",
    "HUMAN RIGHTS OR HUMAN CAPITAL/WORKFORCE",
    "DIVERSITY, EQUITY, AND INCLUSION",
    "OTHER SOCIAL ISSUES",
    "OTHER",
];

pub const CAT_DIRECTORS: u16 = 1;
pub const CAT_SAY_ON_PAY: u16 = 1 << 1;

/// The longest wording kept (the key is made from the whole of it).
pub const MAX_WORDING: usize = 600;

/// A filing is flagged when at least this many director votes "against" or
/// "withheld" and more than 80% of them are marked as with management: it
/// writes management's recommendation, not whether it was followed.
pub const SUSPECT_MIN_ROWS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilerKind {
    /// A registered management investment company: all its votes.
    Fund,
    /// A 13F institutional manager: its say-on-pay votes only.
    Manager,
}

impl FilerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FilerKind::Fund => "fund",
            FilerKind::Manager => "manager",
        }
    }
}

/// Shares by how they were voted. `for_` to `other` add up to the shares of
/// the vote records; `with_mgmt`, `against_mgmt` and `no_rec` split the same
/// shares by management's recommendation.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shares {
    pub for_: f64,
    pub against: f64,
    pub abstain: f64,
    pub withhold: f64,
    /// Anything else: "1 YEAR" on a say-on-pay frequency, "Take no action".
    pub other: f64,
    pub with_mgmt: f64,
    pub against_mgmt: f64,
    pub no_rec: f64,
    pub on_loan: f64,
}

impl Shares {
    pub fn add(&mut self, o: &Shares) {
        self.for_ += o.for_;
        self.against += o.against;
        self.abstain += o.abstain;
        self.withhold += o.withhold;
        self.other += o.other;
        self.with_mgmt += o.with_mgmt;
        self.against_mgmt += o.against_mgmt;
        self.no_rec += o.no_rec;
        self.on_loan += o.on_loan;
    }

    fn values(&self) -> [f64; 9] {
        [
            self.for_,
            self.against,
            self.abstain,
            self.withhold,
            self.other,
            self.with_mgmt,
            self.against_mgmt,
            self.no_rec,
            self.on_loan,
        ]
    }

    fn from_values(v: [f64; 9]) -> Shares {
        Shares {
            for_: v[0],
            against: v[1],
            abstain: v[2],
            withhold: v[3],
            other: v[4],
            with_mgmt: v[5],
            against_mgmt: v[6],
            no_rec: v[7],
            on_loan: v[8],
        }
    }
}

/// The votes of one filing on one matter.
#[derive(Debug, Clone, PartialEq)]
pub struct VoteRow {
    /// Upper case, empty when the filer gave none. Never stored.
    pub cusip: String,
    pub issuer_name: String,
    pub meeting: Date,
    /// The matter as the filer wrote it, at most [`MAX_WORDING`] characters.
    pub wording: String,
    /// 32 hex characters naming the wording (see [`matter_key`]).
    pub key: String,
    /// Bits of [`CATEGORIES`].
    pub categories: u16,
    /// Proposed by a security holder (funds only; `None` when not said).
    pub by_holder: Option<bool>,
    /// The fund series that voted (`S000002839`).
    pub series: Option<String>,
    pub shares: Shares,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpxFiling {
    pub accession: String,
    pub form: String,
    pub cik: u64,
    pub filer_name: String,
    pub kind: FilerKind,
    pub report_type: Option<String>,
    /// Last day of the 12 months reported (30 June).
    pub period: Date,
    pub filed_on: Date,
    /// US Eastern acceptance time, `2026-08-27T07:19:48`.
    pub accepted: String,
    /// `RESTATEMENT` or `NEW PROXY` on an N-PX/A.
    pub amendment_type: Option<String>,
    pub amendment_no: Option<u32>,
    /// Series reported: (id, name).
    pub series: Vec<(String, String)>,
    pub rows: Vec<VoteRow>,
    /// Vote rows in the tables, and those that could not be read.
    pub table_rows: u64,
    pub bad_rows: u64,
    /// See [`SUSPECT_MIN_ROWS`].
    pub mgmt_suspect: bool,
}

fn bad(m: impl Into<String>) -> BulkError {
    BulkError(m.into())
}

// ---------------------------------------------------------------------------
// The matter key

/// A matter's wording reduced to what tells it apart: upper case, letters and
/// digits only, without a leading item number ("1.", "1A)", "Proposal 2:").
pub fn matter_key(wording: &str) -> String {
    let mut words: Vec<String> = wording
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_uppercase())
        .collect();
    loop {
        let skip = match words.first().map(String::as_str) {
            Some("PROPOSAL" | "ITEM" | "RESOLUTION" | "NO" | "NUMBER") => {
                words.get(1).is_some_and(|w| is_item_number(w))
            }
            Some(w) => is_item_number(w),
            None => false,
        };
        if !skip {
            break;
        }
        words.remove(0);
    }
    words.join(" ")
}

/// `1`, `12`, `1A`: a number of at most three characters starting with a digit.
fn is_item_number(w: &str) -> bool {
    w.len() <= 3
        && w.starts_with(|c: char| c.is_ascii_digit())
        && w.chars().filter(|c| c.is_ascii_alphabetic()).count() <= 1
}

/// The key stored with a matter: the first half of the SHA-256 of
/// [`matter_key`].
pub fn matter_hash(wording: &str) -> String {
    let mut h = oe_core::sha256_hex(matter_key(wording).as_bytes());
    h.truncate(32);
    h
}

fn squash(s: &str, max: usize) -> String {
    let mut out = String::new();
    for w in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
        if out.len() > max * 4 {
            break;
        }
    }
    if out.chars().count() > max {
        out = out.chars().take(max - 1).collect();
        out.push('…');
    }
    out
}

// ---------------------------------------------------------------------------
// Reading the submission

/// `MM/DD/YYYY`, `YYYY-MM-DD` or `YYYYMMDD`, years 2000 to 2100.
fn date(s: &str) -> Option<Date> {
    let s = s.trim();
    let slashed: Vec<&str> = s.split('/').collect();
    let (y, m, d) = if let [m, d, y] = slashed[..] {
        // Month and day are written with or without a leading zero.
        if y.len() != 4 || m.len() > 2 || d.len() > 2 {
            return None;
        }
        (y, m, d)
    } else if s.len() == 10 && s.as_bytes().get(4) == Some(&b'-') {
        (s.get(..4)?, s.get(5..7)?, s.get(8..10)?)
    } else if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        (s.get(..4)?, s.get(4..6)?, s.get(6..8)?)
    } else {
        return None;
    };
    let y: i32 = y.parse().ok()?;
    if !(2000..=2100).contains(&y) {
        return None;
    }
    Date::from_ymd(y, m.parse().ok()?, d.parse().ok()?)
}

fn stamp(s: &str) -> Option<String> {
    if s.len() != 14 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let d = date(&s[..8])?;
    let (h, m, sec): (u32, u32, u32) = (
        s[8..10].parse().ok()?,
        s[10..12].parse().ok()?,
        s[12..].parse().ok()?,
    );
    (h < 24 && m < 60 && sec < 60).then(|| format!("{d}T{h:02}:{m:02}:{sec:02}"))
}

#[derive(Default)]
struct Header {
    accession: Option<String>,
    accepted: Option<String>,
    form: Option<String>,
    period: Option<Date>,
    filed_on: Option<Date>,
    name: Option<String>,
    cik: Option<u64>,
}

fn header(text: &str) -> Header {
    let mut h = Header::default();
    let end = text.find("<DOCUMENT>").unwrap_or(text.len());
    let mut series_name_seen = false;
    for line in text[..end].lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("<ACCEPTANCE-DATETIME>") {
            h.accepted = stamp(v.trim());
            continue;
        }
        if line.starts_with("<SERIES") {
            series_name_seen = true;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "ACCESSION NUMBER" => h.accession = Some(value.to_string()),
            "CONFORMED SUBMISSION TYPE" => h.form = Some(value.to_string()),
            "CONFORMED PERIOD OF REPORT" => h.period = date(value),
            "FILED AS OF DATE" => h.filed_on = date(value),
            "COMPANY CONFORMED NAME" if h.name.is_none() && !series_name_seen => {
                h.name = Some(value.to_string())
            }
            "CENTRAL INDEX KEY" if h.cik.is_none() => h.cik = value.parse().ok(),
            _ => {}
        }
    }
    h
}

/// The XML of each document of a submission: (type, xml).
fn documents(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<DOCUMENT>") {
        let after = &rest[start + "<DOCUMENT>".len()..];
        let end = after.find("</DOCUMENT>").unwrap_or(after.len());
        let doc = &after[..end];
        let kind = doc
            .find("<TYPE>")
            .map(|at| {
                doc[at + "<TYPE>".len()..]
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
            })
            .unwrap_or("");
        if let (Some(a), Some(b)) = (doc.find("<XML>"), doc.rfind("</XML>")) {
            if a < b {
                out.push((kind, doc[a + "<XML>".len()..b].trim()));
            }
        }
        rest = &after[end..];
    }
    out
}

#[derive(Default)]
struct Cover {
    registrant_type: String,
    period: Option<Date>,
    report_type: Option<String>,
    amendment_type: Option<String>,
    amendment_no: Option<u32>,
    name: Option<String>,
    series: Vec<(String, String)>,
}

fn cover(xml: &str) -> Result<Cover, BulkError> {
    let tokens = tokenize(xml).map_err(|e| bad(format!("cover page: {e}")))?;
    let mut c = Cover::default();
    let mut stack: Vec<&str> = Vec::new();
    for t in &tokens {
        match t {
            Token::Start(n) => {
                if *n == "seriesReports" {
                    c.series.push((String::new(), String::new()));
                }
                stack.push(n);
            }
            Token::End(_) => {
                stack.pop();
            }
            Token::Empty(_) => {}
            Token::Text(v) => {
                let leaf = stack.last().copied().unwrap_or("");
                let parent = stack
                    .len()
                    .checked_sub(2)
                    .map(|i| stack[i])
                    .unwrap_or_default();
                match leaf {
                    "registrantType" => c.registrant_type = v.trim().to_ascii_uppercase(),
                    "periodOfReport" => c.period = date(v),
                    "reportType" => c.report_type = Some(squash(v, 80).to_uppercase()),
                    "amendmentType" => c.amendment_type = Some(squash(v, 40).to_uppercase()),
                    "amendmentNo" => c.amendment_no = v.trim().parse().ok(),
                    "name" if parent == "reportingPerson" => c.name = Some(squash(v, 200)),
                    "idOfSeries" => {
                        if let Some(s) = c.series.last_mut() {
                            s.0 = v.trim().to_ascii_uppercase();
                        }
                    }
                    "nameOfSeries" => {
                        if let Some(s) = c.series.last_mut() {
                            s.1 = squash(v, 200);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    c.series.retain(|(id, _)| is_series_id(id));
    Ok(c)
}

pub fn is_series_id(id: &str) -> bool {
    id.len() == 10 && id.starts_with('S') && id[1..].bytes().all(|b| b.is_ascii_digit())
}

/// The `<proxyTable>` blocks of a vote table, whatever their namespace prefix.
fn blocks(xml: &str) -> impl Iterator<Item = &str> {
    let mut rest = xml;
    std::iter::from_fn(move || loop {
        let at = rest.find("proxyTable")?;
        let before = &rest[..at];
        let lt = before.rfind('<')?;
        let prefix = &before[lt + 1..];
        let is_start = (prefix.is_empty() || prefix.ends_with(':')) && !prefix.starts_with('/');
        let after = &rest[at + "proxyTable".len()..];
        if !is_start || !after.starts_with(['>', ' ', '\r', '\n', '\t']) {
            rest = after;
            continue;
        }
        // The matching end tag: `</prefix:proxyTable>`.
        let end_tag = format!("</{prefix}proxyTable>");
        let Some(end) = rest[lt..].find(&end_tag) else {
            rest = "";
            return None;
        };
        let block = &rest[lt..lt + end + end_tag.len()];
        rest = &rest[lt + end + end_tag.len()..];
        return Some(block);
    })
}

struct RawRow {
    cusip: String,
    isin: String,
    issuer: String,
    meeting: Option<Date>,
    wording: String,
    categories: u16,
    by_holder: Option<bool>,
    series: Option<String>,
    on_loan: f64,
    shares_voted: f64,
    /// (how, shares, recommendation)
    records: Vec<(String, f64, String)>,
}

fn number(s: &str) -> f64 {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite() && *x >= 0.0)
        .unwrap_or(0.0)
}

fn raw_row(block: &str) -> Option<RawRow> {
    let tokens = tokenize(block).ok()?;
    let mut r = RawRow {
        cusip: String::new(),
        isin: String::new(),
        issuer: String::new(),
        meeting: None,
        wording: String::new(),
        categories: 0,
        by_holder: None,
        series: None,
        on_loan: 0.0,
        shares_voted: 0.0,
        records: Vec::new(),
    };
    let mut stack: Vec<&str> = Vec::new();
    for t in &tokens {
        match t {
            Token::Start(n) => {
                if *n == "voteRecord" {
                    r.records.push((String::new(), 0.0, String::new()));
                }
                stack.push(n);
            }
            Token::End(_) => {
                stack.pop();
            }
            Token::Empty(_) => {}
            Token::Text(v) => {
                let leaf = stack.last().copied().unwrap_or("");
                let in_record = stack.contains(&"voteRecord");
                match leaf {
                    "issuerName" => r.issuer = squash(v, 200),
                    "cusip" => r.cusip = v.trim().to_ascii_uppercase(),
                    "isin" => r.isin = v.trim().to_ascii_uppercase(),
                    "meetingDate" => r.meeting = date(v),
                    "voteDescription" => r.wording = v.clone(),
                    "categoryType" => {
                        let v = squash(v, 80).to_uppercase();
                        if let Some(i) = CATEGORIES.iter().position(|c| *c == v) {
                            r.categories |= 1 << i;
                        } else {
                            r.categories |= 1 << (CATEGORIES.len() - 1);
                        }
                    }
                    "voteSource" => {
                        r.by_holder = match v.trim().to_ascii_uppercase().as_str() {
                            "SECURITY HOLDER" => Some(true),
                            "ISSUER" => Some(false),
                            _ => None,
                        }
                    }
                    "voteSeries" => {
                        let s = v.trim().to_ascii_uppercase();
                        r.series = is_series_id(&s).then_some(s);
                    }
                    "sharesOnLoan" => r.on_loan = number(v),
                    "sharesVoted" if !in_record => r.shares_voted = number(v),
                    "sharesVoted" => {
                        if let Some(x) = r.records.last_mut() {
                            x.1 = number(v);
                        }
                    }
                    "howVoted" => {
                        if let Some(x) = r.records.last_mut() {
                            x.0 = squash(v, 40).to_uppercase();
                        }
                    }
                    "managementRecommendation" => {
                        if let Some(x) = r.records.last_mut() {
                            x.2 = v.trim().to_ascii_uppercase();
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Some(r)
}

/// The CUSIP a row names: the CUSIP when it looks like one, else the one
/// inside a US or Canadian ISIN, else nothing.
fn usable_cusip(cusip: &str, isin: &str) -> String {
    let ok = |c: &str| {
        c.len() == 9
            && c.bytes().all(|b| b.is_ascii_alphanumeric())
            && !c.bytes().all(|b| b == b'0')
            && !c.chars().all(|x| x == c.chars().next().unwrap_or('0'))
    };
    if ok(cusip) {
        return cusip.to_string();
    }
    if isin.len() == 12 && (isin.starts_with("US") || isin.starts_with("CA")) {
        if let Some(c) = isin.get(2..11) {
            if ok(c) {
                return c.to_string();
            }
        }
    }
    String::new()
}

fn record_shares(records: &[(String, f64, String)], shares_voted: f64, on_loan: f64) -> Shares {
    let mut s = Shares {
        on_loan,
        ..Shares::default()
    };
    if records.is_empty() {
        s.other = shares_voted;
        s.no_rec = shares_voted;
        return s;
    }
    for (how, shares, rec) in records {
        match how.as_str() {
            "FOR" => s.for_ += shares,
            "AGAINST" => s.against += shares,
            "ABSTAIN" => s.abstain += shares,
            "WITHHOLD" => s.withhold += shares,
            _ => s.other += shares,
        }
        match rec.as_str() {
            "FOR" => s.with_mgmt += shares,
            "AGAINST" => s.against_mgmt += shares,
            _ => s.no_rec += shares,
        }
    }
    s
}

type GroupKey = (String, String, Date, String, Option<String>, Option<bool>);

/// Reads one complete submission text file.
pub fn parse_submission(text: &str) -> Result<NpxFiling, BulkError> {
    let h = header(text);
    let docs = documents(text);
    let primary = docs
        .iter()
        .find(|(_, x)| x.contains("edgarSubmission"))
        .ok_or_else(|| bad("no cover page XML"))?;
    let c = cover(primary.1)?;
    let form = h
        .form
        .clone()
        .filter(|f| f == "N-PX" || f == "N-PX/A")
        .ok_or_else(|| bad("not an N-PX submission"))?;
    let accession = h.accession.clone().ok_or_else(|| bad("no accession"))?;
    let kind = match c.registrant_type.as_str() {
        "IM" => FilerKind::Manager,
        "RMIC" => FilerKind::Fund,
        _ if c
            .report_type
            .as_deref()
            .is_some_and(|r| r.starts_with("INSTITUTIONAL")) =>
        {
            FilerKind::Manager
        }
        _ => FilerKind::Fund,
    };
    let mut table_rows = 0u64;
    let mut bad_rows = 0u64;
    let mut order: Vec<GroupKey> = Vec::new();
    let mut groups: HashMap<GroupKey, VoteRow> = HashMap::new();
    // Director votes against or withheld: (marked with management, against it).
    let mut director_opposed = (0usize, 0usize);
    for (_, xml) in docs.iter().filter(|(_, x)| x.contains("proxyVoteTable")) {
        for block in blocks(xml) {
            table_rows += 1;
            let Some(r) = raw_row(block) else {
                bad_rows += 1;
                continue;
            };
            let Some(meeting) = r.meeting else {
                bad_rows += 1;
                continue;
            };
            if r.issuer.is_empty() || r.wording.trim().is_empty() {
                bad_rows += 1;
                continue;
            }
            if r.categories & CAT_DIRECTORS != 0 && r.by_holder != Some(true) {
                for (how, _, rec) in &r.records {
                    if how == "AGAINST" || how == "WITHHOLD" {
                        match rec.as_str() {
                            "FOR" => director_opposed.0 += 1,
                            "AGAINST" => director_opposed.1 += 1,
                            _ => {}
                        }
                    }
                }
            }
            let key = matter_hash(&r.wording);
            let cusip = usable_cusip(&r.cusip, &r.isin);
            let group: GroupKey = (
                cusip.clone(),
                r.issuer.clone(),
                meeting,
                key.clone(),
                r.series.clone(),
                r.by_holder,
            );
            let shares = record_shares(&r.records, r.shares_voted, r.on_loan);
            match groups.get_mut(&group) {
                Some(v) => {
                    v.categories |= r.categories;
                    v.shares.add(&shares);
                }
                None => {
                    order.push(group.clone());
                    groups.insert(
                        group,
                        VoteRow {
                            cusip,
                            issuer_name: r.issuer,
                            meeting,
                            wording: squash(&r.wording, MAX_WORDING),
                            key,
                            categories: r.categories,
                            by_holder: r.by_holder,
                            series: r.series,
                            shares,
                        },
                    );
                }
            }
        }
    }
    let (with, against) = director_opposed;
    let opposed = with + against;
    let mut series = c.series;
    series.sort();
    series.dedup();
    Ok(NpxFiling {
        accession,
        form,
        cik: h.cik.ok_or_else(|| bad("no filer CIK"))?,
        filer_name: c.name.or(h.name).ok_or_else(|| bad("no filer name"))?,
        kind,
        report_type: c.report_type,
        period: h
            .period
            .or(c.period)
            .ok_or_else(|| bad("no period of report"))?,
        filed_on: h.filed_on.ok_or_else(|| bad("no filing date"))?,
        accepted: h.accepted.ok_or_else(|| bad("no acceptance time"))?,
        amendment_type: c.amendment_type,
        amendment_no: c.amendment_no,
        series,
        rows: order.iter().filter_map(|k| groups.remove(k)).collect(),
        table_rows,
        bad_rows,
        mgmt_suspect: opposed >= SUSPECT_MIN_ROWS && with * 10 > opposed * 8,
    })
}

// ---------------------------------------------------------------------------
// The cache file (tab-separated; kept compressed in data/npx/)

const CACHE_VERSION: &str = "npx1";

fn field(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

fn opt_field(s: Option<&str>) -> String {
    s.map(field).unwrap_or_default()
}

/// The reduced filing as text: one `H` line, `S` lines, `R` lines.
pub fn to_cache(f: &NpxFiling) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "H\t{CACHE_VERSION}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        field(&f.accession),
        field(&f.form),
        f.cik,
        field(&f.filer_name),
        f.kind.as_str(),
        opt_field(f.report_type.as_deref()),
        f.period,
        f.filed_on,
        field(&f.accepted),
        opt_field(f.amendment_type.as_deref()),
        f.amendment_no.map(|n| n.to_string()).unwrap_or_default(),
        f.table_rows,
        f.bad_rows,
        u8::from(f.mgmt_suspect),
    );
    for (id, name) in &f.series {
        let _ = writeln!(out, "S\t{}\t{}", field(id), field(name));
    }
    for r in &f.rows {
        let _ = write!(
            out,
            "R\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            r.cusip,
            field(&r.issuer_name),
            r.meeting,
            r.key,
            field(&r.wording),
            r.categories,
            match r.by_holder {
                Some(true) => "1",
                Some(false) => "0",
                None => "",
            },
            r.series.as_deref().unwrap_or(""),
        );
        for v in r.shares.values() {
            out.push('\t');
            if v != 0.0 {
                let _ = write!(out, "{v}");
            }
        }
        out.push('\n');
    }
    out
}

/// Reads [`to_cache`]'s text back.
pub fn from_cache(text: &str) -> Result<NpxFiling, BulkError> {
    let mut filing: Option<NpxFiling> = None;
    for line in text.lines() {
        let p: Vec<&str> = line.split('\t').collect();
        match p.first().copied() {
            Some("H") if p.len() == 16 && p[1] == CACHE_VERSION => {
                filing = Some(NpxFiling {
                    accession: p[2].to_string(),
                    form: p[3].to_string(),
                    cik: p[4].parse().map_err(|_| bad("cache: cik"))?,
                    filer_name: p[5].to_string(),
                    kind: if p[6] == "manager" {
                        FilerKind::Manager
                    } else {
                        FilerKind::Fund
                    },
                    report_type: (!p[7].is_empty()).then(|| p[7].to_string()),
                    period: date(p[8]).ok_or_else(|| bad("cache: period"))?,
                    filed_on: date(p[9]).ok_or_else(|| bad("cache: filed"))?,
                    accepted: p[10].to_string(),
                    amendment_type: (!p[11].is_empty()).then(|| p[11].to_string()),
                    amendment_no: p[12].parse().ok(),
                    series: Vec::new(),
                    rows: Vec::new(),
                    table_rows: p[13].parse().map_err(|_| bad("cache: rows"))?,
                    bad_rows: p[14].parse().map_err(|_| bad("cache: rows"))?,
                    mgmt_suspect: p[15] == "1",
                });
            }
            Some("S") if p.len() == 3 => {
                let f = filing.as_mut().ok_or_else(|| bad("cache: no header"))?;
                f.series.push((p[1].to_string(), p[2].to_string()));
            }
            Some("R") if p.len() == 18 => {
                let f = filing.as_mut().ok_or_else(|| bad("cache: no header"))?;
                let mut v = [0.0; 9];
                for (i, x) in p[9..].iter().enumerate() {
                    if !x.is_empty() {
                        v[i] = x.parse().map_err(|_| bad("cache: shares"))?;
                    }
                }
                f.rows.push(VoteRow {
                    cusip: p[1].to_string(),
                    issuer_name: p[2].to_string(),
                    meeting: date(p[3]).ok_or_else(|| bad("cache: meeting"))?,
                    key: p[4].to_string(),
                    wording: p[5].to_string(),
                    categories: p[6].parse().map_err(|_| bad("cache: categories"))?,
                    by_holder: match p[7] {
                        "1" => Some(true),
                        "0" => Some(false),
                        _ => None,
                    },
                    series: (!p[8].is_empty()).then(|| p[8].to_string()),
                    shares: Shares::from_values(v),
                });
            }
            _ => return Err(bad("cache: unknown line")),
        }
    }
    filing.ok_or_else(|| bad("cache: empty"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_with_or_without_leading_zeros() {
        for s in ["06/07/2024", "6/7/2024", "2024-06-07", "20240607"] {
            assert_eq!(date(s), "2024-06-07".parse().ok(), "{s}");
        }
        for s in ["6/7/24", "13/1/2024", "2/30/2024", "1/2/3/2024", ""] {
            assert_eq!(date(s), None, "{s}");
        }
    }

    /// An invented submission with two series, a split vote, a shareholder
    /// proposal and one broken row.
    pub(crate) fn submission(table: &str) -> String {
        format!(
            "<SEC-DOCUMENT>0000000001-26-000001.txt : 20260827
<SEC-HEADER>0000000001-26-000001.hdr.sgml : 20260827
<ACCEPTANCE-DATETIME>20260827071948
ACCESSION NUMBER:\t\t0000000001-26-000001
CONFORMED SUBMISSION TYPE:\tN-PX
CONFORMED PERIOD OF REPORT:\t20260630
FILED AS OF DATE:\t\t20260827

FILER:
\tCOMPANY DATA:
\t\tCOMPANY CONFORMED NAME:\t\t\tINVENTED INDEX FUNDS
\t\tCENTRAL INDEX KEY:\t\t\t0000000001
\tBUSINESS ADDRESS:
\t\tSTREET 1:\t\t1 Nowhere Road
<SERIES-AND-CLASSES-CONTRACTS-DATA>
<SERIES>
<SERIES-NAME>Invented 500 Fund
</SERIES>
</SEC-HEADER>
<DOCUMENT>
<TYPE>N-PX
<TEXT>
<XML>
<?xml version=\"1.0\"?>
<edgarSubmission xmlns=\"http://www.sec.gov/edgar/npx\">
 <headerData><submissionType>N-PX</submissionType><filerInfo><registrantType>RMIC</registrantType>
  <periodOfReport>06/30/2026</periodOfReport></filerInfo></headerData>
 <formData><coverPage>
   <reportingPerson><name>Invented Index Funds</name><phoneNumber>5550000000</phoneNumber></reportingPerson>
   <reportInfo><reportType>FUND VOTING REPORT</reportType></reportInfo>
  </coverPage>
  <seriesPage><seriesCount>1</seriesCount><seriesDetails><seriesReports>
     <idOfSeries>S000000007</idOfSeries><nameOfSeries>Invented 500 Fund</nameOfSeries>
  </seriesReports></seriesDetails></seriesPage>
  <signaturePage><reportingPerson>Invented Index Funds</reportingPerson><txSignature>Nobody</txSignature></signaturePage>
 </formData>
</edgarSubmission>
</XML>
</TEXT>
</DOCUMENT>
<DOCUMENT>
<TYPE>PROXY VOTING RECORD
<TEXT>
<XML>
{table}
</XML>
</TEXT>
</DOCUMENT>
</SEC-DOCUMENT>
"
        )
    }

    pub(crate) fn row(
        issuer: &str,
        cusip: &str,
        wording: &str,
        category: &str,
        source: &str,
        records: &[(&str, &str, &str)],
        series: &str,
    ) -> String {
        let records: String = records
            .iter()
            .map(|(how, n, rec)| {
                format!("<voteRecord><howVoted>{how}</howVoted><sharesVoted>{n}</sharesVoted><managementRecommendation>{rec}</managementRecommendation></voteRecord>")
            })
            .collect();
        format!(
            "<proxyTable><issuerName>{issuer}</issuerName><cusip>{cusip}</cusip><meetingDate>05/14/2026</meetingDate>\
             <voteDescription>{wording}</voteDescription><voteCategories><voteCategory><categoryType>{category}</categoryType></voteCategory></voteCategories>\
             <voteSource>{source}</voteSource><sharesVoted>100</sharesVoted><sharesOnLoan>5</sharesOnLoan><vote>{records}</vote><voteSeries>{series}</voteSeries></proxyTable>"
        )
    }

    fn table(rows: &[String]) -> String {
        format!(
            "<?xml version=\"1.0\"?><proxyVoteTable xmlns=\"x\">{}</proxyVoteTable>",
            rows.concat()
        )
    }

    #[test]
    fn reads_cover_series_and_sums_rows() {
        let a = row(
            "Invented Robotics, Inc.",
            "12345678a",
            "1a. Elect Director Ada Example",
            "DIRECTOR ELECTIONS",
            "ISSUER",
            &[("FOR", "70", "FOR"), ("AGAINST", "30", "AGAINST")],
            "S000000007",
        );
        // The same matter written with another item number joins it.
        let b = row(
            "Invented Robotics, Inc.",
            "12345678A",
            "Proposal 1: Elect director Ada Example.",
            "CORPORATE GOVERNANCE",
            "ISSUER",
            &[("FOR", "10", "FOR")],
            "S000000007",
        );
        let c = row(
            "Invented Robotics, Inc.",
            "12345678A",
            "Report on lobbying",
            "OTHER SOCIAL ISSUES",
            "SECURITY HOLDER",
            &[("1 YEAR", "5", "NONE")],
            "S000000007",
        );
        let broken = "<proxyTable><issuerName>Bad &nbsp; Co</issuerName></proxyTable>".to_string();
        let f = parse_submission(&submission(&table(&[a, b, c, broken]))).unwrap();
        assert_eq!(
            (f.accession.as_str(), f.cik, f.kind, f.form.as_str()),
            ("0000000001-26-000001", 1, FilerKind::Fund, "N-PX")
        );
        assert_eq!(f.accepted, "2026-08-27T07:19:48");
        assert_eq!(f.period.to_string(), "2026-06-30");
        assert_eq!(f.filer_name, "Invented Index Funds");
        assert_eq!(
            f.series,
            vec![("S000000007".to_string(), "Invented 500 Fund".to_string())]
        );
        assert_eq!((f.table_rows, f.bad_rows, f.rows.len()), (4, 1, 2));
        let d = &f.rows[0];
        assert_eq!(d.cusip, "12345678A");
        assert_eq!(d.wording, "1a. Elect Director Ada Example");
        assert_eq!(d.categories, CAT_DIRECTORS | (1 << 8));
        assert_eq!(d.shares.for_, 80.0);
        assert_eq!(d.shares.against, 30.0);
        assert_eq!(d.shares.with_mgmt, 80.0);
        assert_eq!(d.shares.against_mgmt, 30.0);
        assert_eq!(d.shares.on_loan, 10.0);
        let s = &f.rows[1];
        assert_eq!(s.by_holder, Some(true));
        assert_eq!(s.shares.other, 5.0);
        assert_eq!(s.shares.no_rec, 5.0);
        assert!(!f.mgmt_suspect);
        // No addresses, phones or signers in what is kept.
        let cache = to_cache(&f);
        for secret in ["Nowhere", "5550000000", "Nobody"] {
            assert!(!cache.contains(secret), "{secret}");
        }
        assert_eq!(from_cache(&cache).unwrap(), f);
    }

    #[test]
    fn prefixed_namespaces_and_isin_and_suspect_recommendations() {
        let one = |i: usize| {
            format!(
                "<inf:proxyTable><inf:issuerName>Widgets Corp</inf:issuerName><inf:isin>US9876543210</inf:isin>\
                 <inf:meetingDate>2026-04-01</inf:meetingDate><inf:voteDescription>Director {i}</inf:voteDescription>\
                 <inf:voteCategories><inf:voteCategory><inf:categoryType>DIRECTOR ELECTIONS</inf:categoryType></inf:voteCategory></inf:voteCategories>\
                 <inf:sharesVoted>10</inf:sharesVoted><inf:sharesOnLoan>0</inf:sharesOnLoan><inf:vote><inf:voteRecord>\
                 <inf:howVoted>WITHHOLD</inf:howVoted><inf:sharesVoted>10</inf:sharesVoted>\
                 <inf:managementRecommendation>FOR</inf:managementRecommendation></inf:voteRecord></inf:vote></inf:proxyTable>"
            )
        };
        let rows: Vec<String> = (0..12).map(one).collect();
        let t = format!(
            "<inf:proxyVoteTable xmlns:inf=\"x\">{}</inf:proxyVoteTable>",
            rows.concat()
        );
        let f = parse_submission(&submission(&t)).unwrap();
        assert_eq!(f.table_rows, 12);
        assert_eq!(f.rows.len(), 12);
        assert_eq!(f.rows[0].cusip, "987654321");
        assert!(f.mgmt_suspect);
    }

    #[test]
    fn keys_ignore_numbering_case_and_punctuation() {
        assert_eq!(
            matter_key("1. Election of Directors: Jo Roe"),
            "ELECTION OF DIRECTORS JO ROE"
        );
        assert_eq!(matter_key("Item 2B) Say on pay"), "SAY ON PAY");
        assert_eq!(matter_key("1.1 Elect A"), "ELECT A");
        // A number that is part of the matter stays.
        assert_eq!(matter_key("2026 Equity Plan"), "2026 EQUITY PLAN");
        assert_eq!(matter_key("401K PLAN"), "401K PLAN");
        assert_eq!(matter_hash("Say on Pay").len(), 32);
        assert_eq!(matter_hash("1. SAY-ON-PAY"), matter_hash("say on pay"));
    }

    #[test]
    fn refuses_what_is_not_an_n_px() {
        assert!(parse_submission("<SEC-DOCUMENT>x").is_err());
        assert!(from_cache("R\tx").is_err());
        assert!(from_cache("").is_err());
    }
}
