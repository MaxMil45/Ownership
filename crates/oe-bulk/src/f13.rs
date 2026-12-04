//! The SEC's **Form 13F Data Sets**: every 13F-HR/13F-NT (and amendments)
//! filed in a three-month window, as tab-separated tables in one zip
//! (ADR 0012).
//!
//! `https://www.sec.gov/data-research/sec-markets-data/form-13f-data-sets`
//!
//! Until 2023 the zips are named by calendar quarter (`2023q4_form13f.zip`);
//! from 2024 by date range (`01mar2026-31may2026_form13f.zip`, three months
//! ending February, May, August or November).
//!
//! What this reader keeps, and what it leaves out on purpose:
//! - per filing: filer CIK and name, period of report, filing date,
//!   submission and report type, amendment number and type, the summary
//!   totals. Never the manager's street address or the signature block.
//! - per holding: issuer name and class as filed, FIGI when given, put/call,
//!   shares or principal amount, market value **in dollars** (filings
//!   before 2023-01-03 reported thousands; this reader multiplies them),
//!   voting authority. Rows of the same security in one filing (split by
//!   discretion or other manager) are summed.
//! - the CUSIP only in memory, as [`Holding::cusip`], so the loader can link
//!   holdings to companies; it is never stored (a licensed identifier,
//!   ADR 0003 and 0009).

use crate::{parse_date, zip, BulkError};
use oe_core::Date;
use std::collections::HashMap;
use std::fmt;

/// The data-set page listing the zips.
pub const DATA_SETS_PAGE: &str =
    "https://www.sec.gov/data-research/sec-markets-data/form-13f-data-sets";

/// The first filing date with values in dollars instead of thousands.
pub const DOLLARS_FROM: (i32, u32, u32) = (2023, 1, 3);

/// One zip: its file stem and the window of filing dates it covers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DataSet {
    /// Last filing date covered, first so data sets sort by time.
    pub end: Date,
    pub start: Date,
    /// `2023q4` or `01mar2026-31may2026`.
    pub name: String,
}

impl DataSet {
    pub fn file_name(&self) -> String {
        format!("{}_form13f.zip", self.name)
    }

    /// Reads a stem: `2023q4` or `01mar2026-31may2026`.
    pub fn parse(stem: &str) -> Option<DataSet> {
        let s = stem.trim().to_ascii_lowercase();
        if let Some((y, q)) = s.split_once('q') {
            let year: i32 = y.parse().ok()?;
            let q: u32 = q.parse().ok()?;
            if !(1..=4).contains(&q) || !(2000..=2200).contains(&year) {
                return None;
            }
            let first = (q - 1) * 3 + 1;
            let last = first + 2;
            return Some(DataSet {
                start: Date::from_ymd(year, first, 1)?,
                end: month_end(year, last)?,
                name: s,
            });
        }
        let (a, b) = s.split_once('-')?;
        Some(DataSet {
            start: compact_date(a)?,
            end: compact_date(b)?,
            name: s,
        })
    }
}

impl fmt::Display for DataSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

fn month_end(y: i32, m: u32) -> Option<Date> {
    (28..=31).rev().find_map(|d| Date::from_ymd(y, m, d))
}

/// `01mar2026` → 2026-03-01.
fn compact_date(s: &str) -> Option<Date> {
    if s.len() != 9 || !s.is_ascii() {
        return None;
    }
    parse_date(&format!("{}-{}-{}", &s[..2], &s[2..5], &s[5..]))
}

/// Every `_form13f.zip` link on the data-set page, as full URLs, oldest
/// first. The folder is read from the page (it changed in 2026).
pub fn parse_data_set_links(html: &str) -> Vec<(DataSet, String)> {
    let mut out: Vec<(DataSet, String)> = Vec::new();
    for part in html.split("href=\"").skip(1) {
        let Some(href) = part.split('"').next() else {
            continue;
        };
        let Some(file) = href.rsplit('/').next() else {
            continue;
        };
        let Some(ds) = file.strip_suffix("_form13f.zip").and_then(DataSet::parse) else {
            continue;
        };
        let url = if href.starts_with("https://") {
            href.to_string()
        } else if href.starts_with('/') {
            format!("https://www.sec.gov{href}")
        } else {
            continue;
        };
        if !out.iter().any(|(x, _)| x.name == ds.name) {
            out.push((ds, url));
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------------------
// Filings and holdings

#[derive(Debug, Clone, PartialEq)]
pub struct Filing13f {
    pub accession: String,
    pub filer_cik: u64,
    pub filer_name: String,
    /// The quarter end the report is for.
    pub period: Date,
    pub filed_on: Date,
    /// `13F-HR`, `13F-HR/A`, `13F-NT`, `13F-NT/A`.
    pub submission_type: String,
    /// `13F HOLDINGS REPORT`, `13F NOTICE`, `13F COMBINATION REPORT`.
    pub report_type: String,
    pub is_amendment: bool,
    pub amendment_no: Option<i32>,
    /// `RESTATEMENT` or `NEW HOLDINGS` (upper case), for amendments.
    pub amendment_type: Option<String>,
    pub entry_total: Option<i64>,
    /// In dollars (multiplied for filings before 2023-01-03).
    pub value_total: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Holding {
    pub accession: String,
    /// In memory only: never stored (see the module notes).
    pub cusip: String,
    pub issuer_name: String,
    pub class_title: String,
    pub figi: Option<String>,
    /// `PUT`, `CALL` or none.
    pub put_call: Option<String>,
    /// `SH` (shares) or `PRN` (principal amount).
    pub share_type: String,
    pub shares: f64,
    /// Dollars.
    pub value: f64,
    pub voting_sole: f64,
    pub voting_shared: f64,
    pub voting_none: f64,
    /// How many rows of the filing were summed into this one.
    pub rows: u32,
}

/// The part of one summed holding that the filing attributes to other
/// included managers (the information table's `OTHERMANAGER` column: the
/// sequence numbers of the filing's own list of included managers, for
/// example `21` or `2,3`). Rows with the column empty belong to the filer
/// itself and are not listed here.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberPart {
    /// Index into `Read13f::holdings`.
    pub holding: usize,
    /// The column as filed, numbers normalised to `2,3` (sorted, no spaces).
    pub managers: String,
    pub shares: f64,
    /// Dollars.
    pub value: f64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Read13f {
    pub filings: Vec<Filing13f>,
    pub holdings: Vec<Holding>,
    /// Which included managers' accounts each holding line came from, summed
    /// per holding and manager list (see [`MemberPart`]).
    pub members: Vec<MemberPart>,
    /// Rows of the information table read before summing.
    pub table_rows: usize,
    /// Rows left out: no filing, an unreadable number or an empty CUSIP.
    pub bad_rows: usize,
    /// Filings left out: unreadable CIK or dates.
    pub bad_filings: usize,
}

/// Reads one data-set zip.
pub fn read_data_set(zip_bytes: &[u8]) -> Result<Read13f, BulkError> {
    let a = zip::Archive::open(zip_bytes)?;
    let text = |name: &str| -> Result<String, BulkError> {
        let e = a
            .find(name)
            .ok_or_else(|| BulkError(format!("{name} is not in the archive")))?;
        Ok(String::from_utf8_lossy(&a.read(e)?).into_owned())
    };
    let sub = text("SUBMISSION.tsv")?;
    let cover = text("COVERPAGE.tsv")?;
    let summary = text("SUMMARYPAGE.tsv")?;
    let info = text("INFOTABLE.tsv")?;
    read_tables(&sub, &cover, &summary, &info)
}

// ---------------------------------------------------------------------------
// Other managers (fund families)

/// How another manager is named in a filing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherKind {
    /// Cover page (`OTHERMANAGER`): this manager's holdings are reported by
    /// that other manager (13F notice or combination report).
    ReportedBy,
    /// Summary page (`OTHERMANAGER2`): that other manager's holdings are
    /// included in this filing.
    Included,
}

impl OtherKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OtherKind::ReportedBy => "reported_by",
            OtherKind::Included => "included",
        }
    }
}

/// One other manager a 13F names. Name and SEC number only (never the file
/// numbers' owners' addresses; the tables have none).
#[derive(Debug, Clone, PartialEq)]
pub struct OtherManager {
    pub accession: String,
    pub kind: OtherKind,
    /// The order in the filing, from 1.
    pub sequence: i32,
    pub cik: Option<u64>,
    pub name: String,
}

/// The two tables' texts (`OTHERMANAGER.tsv`, `OTHERMANAGER2.tsv`; either may
/// be empty) into other managers.
pub fn read_other_manager_tables(
    reported_by: &str,
    included: &str,
) -> Result<Vec<OtherManager>, BulkError> {
    let mut out = Vec::new();
    for (text, name, kind) in [
        (reported_by, "OTHERMANAGER", OtherKind::ReportedBy),
        (included, "OTHERMANAGER2", OtherKind::Included),
    ] {
        if text.trim().is_empty() {
            continue;
        }
        let t = Tsv::new(text, name)?;
        let (acc, cik, nm, seq) = (
            t.col("ACCESSION_NUMBER", name)?,
            t.col("CIK", name)?,
            t.col("NAME", name)?,
            t.opt("SEQUENCENUMBER"),
        );
        let mut counter: HashMap<String, i32> = HashMap::new();
        for row in t.flatten() {
            let a = field(&row, Some(acc)).to_string();
            if a.is_empty() {
                continue;
            }
            let n = counter.entry(a.clone()).or_insert(0);
            *n += 1;
            let sequence = field(&row, seq).parse::<i32>().unwrap_or(*n);
            out.push(OtherManager {
                accession: a,
                kind,
                sequence,
                cik: field(&row, Some(cik))
                    .parse::<u64>()
                    .ok()
                    .filter(|c| *c > 0),
                name: field(&row, Some(nm)).to_string(),
            });
        }
    }
    Ok(out)
}

/// The other managers of one data-set zip. A zip without the tables gives
/// none.
pub fn read_other_managers(zip_bytes: &[u8]) -> Result<Vec<OtherManager>, BulkError> {
    let a = zip::Archive::open(zip_bytes)?;
    let text = |name: &str| -> Result<String, BulkError> {
        match a.find(name) {
            Some(e) => Ok(String::from_utf8_lossy(&a.read(e)?).into_owned()),
            None => Ok(String::new()),
        }
    };
    read_other_manager_tables(&text("OTHERMANAGER.tsv")?, &text("OTHERMANAGER2.tsv")?)
}

/// A header-indexed view of one tab-separated text, read line by line (the
/// information table has millions of rows; nothing is copied up front).
pub(crate) struct Tsv<'a> {
    cols: HashMap<&'a str, usize>,
    lines: std::str::Lines<'a>,
    width: usize,
}

impl<'a> Tsv<'a> {
    pub(crate) fn new(text: &'a str, name: &str) -> Result<Tsv<'a>, BulkError> {
        let mut lines = text.lines();
        let header = lines
            .next()
            .ok_or_else(|| BulkError(format!("{name} is empty")))?;
        let cols: HashMap<&str, usize> = header
            .trim_start_matches('\u{feff}')
            .split('\t')
            .enumerate()
            .map(|(i, h)| (h.trim(), i))
            .collect();
        Ok(Tsv {
            width: cols.len(),
            cols,
            lines,
        })
    }

    pub(crate) fn col(&self, name: &str, table: &str) -> Result<usize, BulkError> {
        self.cols
            .get(name)
            .copied()
            .ok_or_else(|| BulkError(format!("{table}: column {name} is missing")))
    }

    pub(crate) fn opt(&self, name: &str) -> Option<usize> {
        self.cols.get(name).copied()
    }
}

impl<'a> Iterator for Tsv<'a> {
    /// The fields, or `None` for a row of the wrong width.
    type Item = Option<Vec<&'a str>>;
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let line = self.lines.next()?;
            if line.is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            return Some((f.len() == self.width).then_some(f));
        }
    }
}

pub(crate) fn field<'a>(row: &[&'a str], i: Option<usize>) -> &'a str {
    i.and_then(|i| row.get(i))
        .map_or("", |s| s.trim().trim_matches('"'))
}

pub(crate) fn num(s: &str) -> Option<f64> {
    if s.is_empty() {
        return Some(0.0);
    }
    oe_core::text::parse_decimal(s)
}

/// A cover page: manager name, amendment?, amendment number and type,
/// report type.
type Cover = (String, bool, Option<i32>, Option<String>, String);

/// The same as [`read_data_set`], from the four tables' texts.
pub fn read_tables(
    sub: &str,
    cover: &str,
    summary: &str,
    info: &str,
) -> Result<Read13f, BulkError> {
    let dollars_from =
        Date::from_ymd(DOLLARS_FROM.0, DOLLARS_FROM.1, DOLLARS_FROM.2).expect("a real date");
    let mut out = Read13f::default();

    // Cover pages and summaries, by accession.
    let c = Tsv::new(cover, "COVERPAGE")?;
    let (c_acc, c_name, c_amend, c_no, c_type, c_report) = (
        c.col("ACCESSION_NUMBER", "COVERPAGE")?,
        c.col("FILINGMANAGER_NAME", "COVERPAGE")?,
        c.opt("ISAMENDMENT"),
        c.opt("AMENDMENTNO"),
        c.opt("AMENDMENTTYPE"),
        c.opt("REPORTTYPE"),
    );
    let mut covers: HashMap<String, Cover> = HashMap::new();
    for row in c.flatten() {
        let acc = field(&row, Some(c_acc)).to_string();
        let flag = field(&row, c_amend);
        let kind = field(&row, c_type).to_ascii_uppercase();
        covers.insert(
            acc,
            (
                field(&row, Some(c_name)).to_string(),
                flag.eq_ignore_ascii_case("Y") || flag.eq_ignore_ascii_case("true"),
                field(&row, c_no).parse().ok(),
                (!kind.is_empty()).then_some(kind),
                field(&row, c_report).to_ascii_uppercase(),
            ),
        );
    }
    let s = Tsv::new(summary, "SUMMARYPAGE")?;
    let (s_acc, s_n, s_v) = (
        s.col("ACCESSION_NUMBER", "SUMMARYPAGE")?,
        s.opt("TABLEENTRYTOTAL"),
        s.opt("TABLEVALUETOTAL"),
    );
    let mut totals: HashMap<String, (Option<i64>, Option<f64>)> = HashMap::new();
    for row in s.flatten() {
        let n = field(&row, s_n);
        let v = field(&row, s_v);
        totals.insert(
            field(&row, Some(s_acc)).to_string(),
            (n.parse().ok(), (!v.is_empty()).then(|| num(v)).flatten()),
        );
    }

    // Submissions: one filing each.
    let t = Tsv::new(sub, "SUBMISSION")?;
    let (t_acc, t_date, t_type, t_cik, t_period) = (
        t.col("ACCESSION_NUMBER", "SUBMISSION")?,
        t.col("FILING_DATE", "SUBMISSION")?,
        t.col("SUBMISSIONTYPE", "SUBMISSION")?,
        t.col("CIK", "SUBMISSION")?,
        t.col("PERIODOFREPORT", "SUBMISSION")?,
    );
    // Accession → (index in filings, values in thousands?).
    let mut index: HashMap<String, (usize, bool)> = HashMap::new();
    for row in t {
        let Some(row) = row else {
            out.bad_filings += 1;
            continue;
        };
        let acc = field(&row, Some(t_acc)).to_string();
        let (Ok(cik), Some(filed_on), Some(period)) = (
            field(&row, Some(t_cik)).parse::<u64>(),
            parse_date(field(&row, Some(t_date))),
            parse_date(field(&row, Some(t_period))),
        ) else {
            out.bad_filings += 1;
            continue;
        };
        let (name, is_amendment, amendment_no, amendment_type, report_type) =
            covers.remove(&acc).unwrap_or_default();
        let thousands = filed_on < dollars_from;
        let (entry_total, value_total) = totals.remove(&acc).unwrap_or((None, None));
        index.insert(acc.clone(), (out.filings.len(), thousands));
        out.filings.push(Filing13f {
            accession: acc,
            filer_cik: cik,
            filer_name: name,
            period,
            filed_on,
            submission_type: field(&row, Some(t_type)).to_ascii_uppercase(),
            report_type,
            is_amendment,
            amendment_no,
            amendment_type,
            entry_total,
            value_total: value_total.map(|v| if thousands { v * 1000.0 } else { v }),
        });
    }

    // The information table, summed per filing and security.
    let i = Tsv::new(info, "INFOTABLE")?;
    let (i_acc, i_name, i_class, i_cusip, i_value, i_amt, i_type) = (
        i.col("ACCESSION_NUMBER", "INFOTABLE")?,
        i.col("NAMEOFISSUER", "INFOTABLE")?,
        i.col("TITLEOFCLASS", "INFOTABLE")?,
        i.col("CUSIP", "INFOTABLE")?,
        i.col("VALUE", "INFOTABLE")?,
        i.col("SSHPRNAMT", "INFOTABLE")?,
        i.col("SSHPRNAMTTYPE", "INFOTABLE")?,
    );
    let (i_figi, i_pc, i_sole, i_shared, i_none) = (
        i.opt("FIGI"),
        i.opt("PUTCALL"),
        i.opt("VOTING_AUTH_SOLE"),
        i.opt("VOTING_AUTH_SHARED"),
        i.opt("VOTING_AUTH_NONE"),
    );
    let i_om = i.opt("OTHERMANAGER");
    let mut parts: HashMap<(usize, String), (f64, f64)> = HashMap::new();
    let mut at: HashMap<(usize, String, Option<String>, String), usize> = HashMap::new();
    for row in i {
        out.table_rows += 1;
        let Some(row) = row else {
            out.bad_rows += 1;
            continue;
        };
        let acc = field(&row, Some(i_acc));
        let cusip = field(&row, Some(i_cusip)).to_ascii_uppercase();
        let Some(&(filing, thousands)) = index.get(acc) else {
            out.bad_rows += 1;
            continue;
        };
        let (Some(value), Some(shares), Some(sole), Some(shared), Some(none)) = (
            num(field(&row, Some(i_value))),
            num(field(&row, Some(i_amt))),
            num(field(&row, i_sole)),
            num(field(&row, i_shared)),
            num(field(&row, i_none)),
        ) else {
            out.bad_rows += 1;
            continue;
        };
        if cusip.is_empty() {
            out.bad_rows += 1;
            continue;
        }
        let value = if thousands { value * 1000.0 } else { value };
        let pc = field(&row, i_pc).to_ascii_uppercase();
        let put_call = (!pc.is_empty()).then_some(pc);
        let share_type = field(&row, Some(i_type)).to_ascii_uppercase();
        let key = (filing, cusip.clone(), put_call.clone(), share_type.clone());
        let om = managers_list(field(&row, i_om));
        match at.get(&key) {
            Some(&k) => {
                if !om.is_empty() {
                    let p = parts.entry((k, om)).or_default();
                    p.0 += shares;
                    p.1 += value;
                }
                let h = &mut out.holdings[k];
                h.shares += shares;
                h.value += value;
                h.voting_sole += sole;
                h.voting_shared += shared;
                h.voting_none += none;
                h.rows += 1;
            }
            None => {
                if !om.is_empty() {
                    let p = parts.entry((out.holdings.len(), om)).or_default();
                    p.0 += shares;
                    p.1 += value;
                }
                at.insert(key, out.holdings.len());
                let figi = field(&row, i_figi);
                out.holdings.push(Holding {
                    accession: acc.to_string(),
                    cusip,
                    issuer_name: field(&row, Some(i_name)).to_string(),
                    class_title: field(&row, Some(i_class)).to_string(),
                    figi: (!figi.is_empty()).then(|| figi.to_ascii_uppercase()),
                    put_call,
                    share_type,
                    shares,
                    value,
                    voting_sole: sole,
                    voting_shared: shared,
                    voting_none: none,
                    rows: 1,
                });
            }
        }
    }
    let mut members: Vec<MemberPart> = parts
        .into_iter()
        .map(|((holding, managers), (shares, value))| MemberPart {
            holding,
            managers,
            shares,
            value,
        })
        .collect();
    members.sort_by(|a, b| (a.holding, &a.managers).cmp(&(b.holding, &b.managers)));
    out.members = members;
    Ok(out)
}

/// `" 3, 2 "` or `2;3` -> `2,3`; anything that is not a list of numbers is
/// kept as filed (trimmed), an empty column stays empty.
fn managers_list(s: &str) -> String {
    let t = s.trim();
    let parts: Vec<&str> = t
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    let mut nums: Vec<u32> = Vec::new();
    for p in &parts {
        match p.parse::<u32>() {
            Ok(n) => nums.push(n),
            Err(_) => return t.to_string(),
        }
    }
    nums.sort_unstable();
    nums.dedup();
    nums.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUB: &str = "ACCESSION_NUMBER\tFILING_DATE\tSUBMISSIONTYPE\tCIK\tPERIODOFREPORT\n\
        0000000001-26-000001\t14-NOV-2026\t13F-HR\t1001\t30-SEP-2026\n\
        0000000001-22-000001\t14-NOV-2022\t13F-HR\t1001\t30-SEP-2022\n\
        0000000002-26-000002\t20-NOV-2026\t13F-HR/A\t1002\t30-SEP-2026\n\
        bad\tnot-a-date\t13F-HR\tx\t30-SEP-2026\n";
    const COVER: &str = "ACCESSION_NUMBER\tREPORTCALENDARORQUARTER\tISAMENDMENT\tAMENDMENTNO\tAMENDMENTTYPE\tFILINGMANAGER_NAME\tFILINGMANAGER_STREET1\tFILINGMANAGER_CITY\tREPORTTYPE\n\
        0000000001-26-000001\t30-SEP-2026\tN\t\t\tInvented Capital LLC\t1 Nowhere St\tSomewhere\t13F HOLDINGS REPORT\n\
        0000000001-22-000001\t30-SEP-2022\tN\t\t\tInvented Capital LLC\t1 Nowhere St\tSomewhere\t13F HOLDINGS REPORT\n\
        0000000002-26-000002\t30-SEP-2026\tY\t1\tNEW HOLDINGS\tMade Up Partners LP\t2 Nowhere St\tElsewhere\t13F HOLDINGS REPORT\n";
    const SUMMARY: &str = "ACCESSION_NUMBER\tOTHERINCLUDEDMANAGERSCOUNT\tTABLEENTRYTOTAL\tTABLEVALUETOTAL\tISCONFIDENTIALOMITTED\n\
        0000000001-26-000001\t0\t3\t3500\tN\n\
        0000000001-22-000001\t0\t1\t7\tN\n";
    const INFO: &str = "ACCESSION_NUMBER\tINFOTABLE_SK\tNAMEOFISSUER\tTITLEOFCLASS\tCUSIP\tFIGI\tVALUE\tSSHPRNAMT\tSSHPRNAMTTYPE\tPUTCALL\tINVESTMENTDISCRETION\tOTHERMANAGER\tVOTING_AUTH_SOLE\tVOTING_AUTH_SHARED\tVOTING_AUTH_NONE\n\
        0000000001-26-000001\t1\tEXAMPLE CORP\tCOM\t000000AA1\t\t1000\t10\tSH\t\tSOLE\t\t10\t0\t0\n\
        0000000001-26-000001\t2\tEXAMPLE CORP\tCOM\t000000AA1\t\t2000\t20\tSH\t\tDFND\t1\t0\t20\t0\n\
        0000000001-26-000001\t3\tEXAMPLE CORP\tCOM\t000000AA1\t\t500\t5\tSH\tCall\tSOLE\t\t5\t0\t0\n\
        0000000001-22-000001\t4\tOLD CO\tCOM\t000000BB2\tBBG000000001\t7\t100\tSH\t\tSOLE\t\t100\t0\t0\n\
        0000000002-26-000002\t5\tOTHER INC\tCL A\t000000CC3\t\tx\t1\tSH\t\tSOLE\t\t1\t0\t0\n\
        0000000009-26-000009\t6\tNO FILING\tCOM\t000000DD4\t\t1\t1\tSH\t\tSOLE\t\t1\t0\t0\n";

    #[test]
    fn other_managers_come_from_both_tables() {
        let cover = "ACCESSION_NUMBER\tOTHERMANAGER_SK\tCIK\tFORM13FFILENUMBER\tCRDNUMBER\tSECFILENUMBER\tNAME\n\
            0000000001-26-000001\t9\t0000001234\t028-1\t\t\tReporter Capital\n\
            0000000001-26-000001\t10\t\t028-2\t\t\tNo Number LLC\n\
            \tbad\n";
        let incl = "ACCESSION_NUMBER\tSEQUENCENUMBER\tCIK\tFORM13FFILENUMBER\tCRDNUMBER\tSECFILENUMBER\tNAME\n\
            0000000002-26-000002\t4\t0000005678\t028-3\t\t\tIncluded Adviser Inc\n";
        let r = read_other_manager_tables(cover, incl).unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(
            (r[0].kind, r[0].cik, r[0].sequence),
            (OtherKind::ReportedBy, Some(1234), 1)
        );
        assert_eq!((r[1].cik, r[1].sequence), (None, 2));
        assert_eq!(
            (r[2].kind, r[2].cik, r[2].sequence),
            (OtherKind::Included, Some(5678), 4)
        );
        assert!(read_other_manager_tables("", "").unwrap().is_empty());
    }

    #[test]
    fn lines_naming_included_managers_are_kept_per_holding() {
        let r = read_tables(SUB, COVER, SUMMARY, INFO).unwrap();
        // Only the second line names a manager ("1"); the first and third
        // (the filer's own) do not. Lines are summed per holding.
        assert_eq!(r.members.len(), 1);
        let m = &r.members[0];
        assert_eq!(r.holdings[m.holding].issuer_name, "EXAMPLE CORP");
        assert_eq!(
            (m.managers.as_str(), m.shares, m.value),
            ("1", 20.0, 2000.0)
        );
        assert_eq!(managers_list(" 3, 2 "), "2,3");
        assert_eq!(managers_list("2;3;2"), "2,3");
        assert_eq!(managers_list(""), "");
        assert_eq!(managers_list("ALL"), "ALL");
    }

    #[test]
    fn data_set_names_and_links() {
        let q = DataSet::parse("2023q4").unwrap();
        assert_eq!(
            (q.start.to_string(), q.end.to_string()),
            ("2023-10-01".into(), "2023-12-31".into())
        );
        let r = DataSet::parse("01dec2025-28feb2026").unwrap();
        assert_eq!(
            (r.start.to_string(), r.end.to_string()),
            ("2025-12-01".into(), "2026-02-28".into())
        );
        assert_eq!(r.file_name(), "01dec2025-28feb2026_form13f.zip");
        assert!(DataSet::parse("2023q5").is_none() && DataSet::parse("nonsense").is_none());
        let html = r#"<a href="/files/structureddata/data/form-13f-data-sets/2023q4_form13f.zip">x</a>
            <a href="/files/datastandardsinnovation/data/form-13f-data-sets/01jun2026-31aug2026_form13f.zip">y</a>
            <a href="/files/structureddata/data/form-13f-data-sets/01dec2025-28feb2026_form13f.zip">z</a>
            <a href="/files/form_13f_readme.pdf">readme</a>"#;
        let links = parse_data_set_links(html);
        let names: Vec<&str> = links.iter().map(|(d, _)| d.name.as_str()).collect();
        assert_eq!(
            names,
            ["2023q4", "01dec2025-28feb2026", "01jun2026-31aug2026"]
        );
        assert!(links[2]
            .1
            .starts_with("https://www.sec.gov/files/datastandardsinnovation/"));
    }

    #[test]
    fn reads_filings_and_sums_holdings_without_addresses() {
        let r = read_tables(SUB, COVER, SUMMARY, INFO).unwrap();
        assert_eq!(r.filings.len(), 3);
        assert_eq!(r.bad_filings, 1);
        let f = &r.filings[0];
        assert_eq!(f.filer_cik, 1001);
        assert_eq!(f.filer_name, "Invented Capital LLC");
        assert_eq!(f.period.to_string(), "2026-09-30");
        assert_eq!(f.report_type, "13F HOLDINGS REPORT");
        assert_eq!((f.entry_total, f.value_total), (Some(3), Some(3500.0)));
        let a = &r.filings[2];
        assert!(a.is_amendment);
        assert_eq!(a.amendment_type.as_deref(), Some("NEW HOLDINGS"));

        // Two rows of the same security summed; the call kept apart.
        assert_eq!(r.table_rows, 6);
        assert_eq!(
            r.bad_rows, 2,
            "an unreadable value and a row with no filing"
        );
        let common: Vec<&Holding> = r
            .holdings
            .iter()
            .filter(|h| h.issuer_name == "EXAMPLE CORP")
            .collect();
        assert_eq!(common.len(), 2);
        assert_eq!(
            (common[0].shares, common[0].value, common[0].rows),
            (30.0, 3000.0, 2)
        );
        assert_eq!(
            (common[0].voting_sole, common[0].voting_shared),
            (10.0, 20.0)
        );
        assert_eq!(common[1].put_call.as_deref(), Some("CALL"));

        // Before 2023-01-03 values were in thousands.
        let old = r
            .holdings
            .iter()
            .find(|h| h.issuer_name == "OLD CO")
            .unwrap();
        assert_eq!(old.value, 7000.0);
        assert_eq!(old.figi.as_deref(), Some("BBG000000001"));
        assert_eq!(r.filings[1].value_total, Some(7000.0));
    }

    #[test]
    fn reads_a_zip() {
        let z = crate::zip::tests_support::write(&[
            ("SUBMISSION.tsv", SUB.as_bytes(), true),
            ("COVERPAGE.tsv", COVER.as_bytes(), true),
            ("SUMMARYPAGE.tsv", SUMMARY.as_bytes(), false),
            ("INFOTABLE.tsv", INFO.as_bytes(), true),
        ]);
        let r = read_data_set(&z).unwrap();
        assert_eq!((r.filings.len(), r.holdings.len()), (3, 3));
        let missing = crate::zip::tests_support::write(&[("SUBMISSION.tsv", SUB.as_bytes(), true)]);
        assert!(read_data_set(&missing)
            .unwrap_err()
            .0
            .contains("COVERPAGE.tsv"));
    }
}
