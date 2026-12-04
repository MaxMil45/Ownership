//! The SEC's **Form N-PORT Data Sets**: what each mutual fund and ETF (fund
//! series) held, one zip per calendar quarter of filing (ADR 0014).
//!
//! `https://www.sec.gov/data-research/sec-markets-data/form-n-port-data-sets`
//!
//! Only stock is read: common and preferred equity (`EC`, `EP`) held in
//! shares (`NS`). A quarter's zip holds the reports *filed* that quarter,
//! each as of its own `REPORT_DATE` (the last month of the fund's fiscal
//! quarter: a data set filed in July to September is mostly May, June and
//! July). Values are in US dollars (Item C.2.c; checked against the
//! percent of net assets on foreign holdings).
//!
//! Never read: the registrant's address and phone, LEIs. The CUSIP (or the
//! CUSIP inside a US or Canadian ISIN) and the ticker stay in memory, for
//! linking only (ADR 0003, 0009).

use crate::f13::{field, num, Tsv};
use crate::{parse_date, zip, BulkError};
use oe_core::Date;
use std::collections::{HashMap, HashSet};

pub const DATA_SETS_PAGE: &str =
    "https://www.sec.gov/data-research/sec-markets-data/form-n-port-data-sets";

/// One quarter's data set, named as the SEC names it: `2026q3`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NportSet {
    pub year: i32,
    pub quarter: u32,
}

impl NportSet {
    pub fn parse(name: &str) -> Option<NportSet> {
        let (y, q) = name
            .trim()
            .to_ascii_lowercase()
            .split_once('q')
            .map(|(a, b)| (a.to_string(), b.to_string()))?;
        let year: i32 = y.parse().ok().filter(|y| (2019..=2100).contains(y))?;
        let quarter: u32 = q.parse().ok().filter(|q| (1..=4).contains(q))?;
        Some(NportSet { year, quarter })
    }

    pub fn name(&self) -> String {
        format!("{}q{}", self.year, self.quarter)
    }

    pub fn file_name(&self) -> String {
        format!("{}_nport.zip", self.name())
    }

    pub fn url(&self) -> String {
        format!(
            "https://www.sec.gov/files/dera/data/form-n-port-data-sets/{}",
            self.file_name()
        )
    }
}

impl std::fmt::Display for NportSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name())
    }
}

/// The data sets the SEC's page links to, oldest first.
pub fn parse_nport_links(html: &str) -> Vec<NportSet> {
    let mut out: Vec<NportSet> = html
        .split("_nport.zip")
        .filter_map(|before| {
            let tail: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            NportSet::parse(&tail)
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct NportFiling {
    pub accession: String,
    /// The registrant (the trust, such as iShares Trust).
    pub registrant_cik: u64,
    pub registrant_name: String,
    /// `S000004310`; a few registrants report without one.
    pub series_id: Option<String>,
    pub series_name: String,
    /// The date the holdings are as of.
    pub report_date: Date,
    pub filed_on: Date,
    /// `NPORT-P` or `NPORT-P/A`.
    pub sub_type: String,
    pub net_assets: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FundHolding {
    pub accession: String,
    /// In memory only: the CUSIP as filed or taken from a US/CA ISIN; empty
    /// when neither is there (most foreign shares).
    pub cusip: String,
    /// In memory only.
    pub ticker: Option<String>,
    pub issuer_name: String,
    pub title: String,
    /// `EC` (common) or `EP` (preferred).
    pub asset_cat: String,
    /// A short position (`PAYOFF_PROFILE` Short).
    pub short: bool,
    pub shares: f64,
    /// US dollars.
    pub value_usd: f64,
    /// Percent of the fund's net assets, as filed.
    pub pct_of_fund: Option<f64>,
    pub country: Option<String>,
    /// Rows of the filing summed into this one.
    pub rows: u32,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ReadNport {
    pub filings: Vec<NportFiling>,
    pub holdings: Vec<FundHolding>,
    /// Rows of the holdings table.
    pub table_rows: usize,
    /// Rows kept (stock in shares) before summing.
    pub stock_rows: usize,
    /// Kept rows left out: no filing, or an unreadable number.
    pub bad_rows: usize,
    pub bad_filings: usize,
}

/// Reads one data-set zip (only the five tables needed).
pub fn read_nport(zip_bytes: &[u8]) -> Result<ReadNport, BulkError> {
    let a = zip::Archive::open(zip_bytes)?;
    let text = |name: &str| -> Result<String, BulkError> {
        let e = a
            .find(name)
            .ok_or_else(|| BulkError(format!("{name} is not in the archive")))?;
        Ok(String::from_utf8_lossy(&a.read(e)?).into_owned())
    };
    let sub = text("SUBMISSION.tsv")?;
    let reg = text("REGISTRANT.tsv")?;
    let info = text("FUND_REPORTED_INFO.tsv")?;
    let holding = text("FUND_REPORTED_HOLDING.tsv")?;
    let ids = text("IDENTIFIERS.tsv")?;
    read_nport_tables(&sub, &reg, &info, &holding, &ids)
}

/// A CUSIP that can be one: nine letters and digits, not all zeros.
fn real_cusip(s: &str) -> Option<String> {
    let c = s.trim().to_ascii_uppercase();
    (c.len() == 9 && c.chars().all(|x| x.is_ascii_alphanumeric()) && c.chars().any(|x| x != '0'))
        .then_some(c)
}

/// The CUSIP inside a US or Canadian ISIN (`US0378331005` -> `037833100`).
fn cusip_of_isin(isin: &str) -> Option<String> {
    let i = isin.trim().to_ascii_uppercase();
    if i.len() == 12 && (i.starts_with("US") || i.starts_with("CA")) {
        real_cusip(&i[2..11])
    } else {
        None
    }
}

/// The same as [`read_nport`], from the five tables' texts.
pub fn read_nport_tables(
    sub: &str,
    reg: &str,
    info: &str,
    holding: &str,
    identifiers: &str,
) -> Result<ReadNport, BulkError> {
    let mut out = ReadNport::default();

    // Registrants (name and CIK only).
    let r = Tsv::new(reg, "REGISTRANT")?;
    let (r_acc, r_cik, r_name) = (
        r.col("ACCESSION_NUMBER", "REGISTRANT")?,
        r.col("CIK", "REGISTRANT")?,
        r.col("REGISTRANT_NAME", "REGISTRANT")?,
    );
    let mut registrants: HashMap<String, (u64, String)> = HashMap::new();
    for row in r.flatten() {
        if let Ok(cik) = field(&row, Some(r_cik)).parse::<u64>() {
            registrants.insert(
                field(&row, Some(r_acc)).to_string(),
                (cik, field(&row, Some(r_name)).to_string()),
            );
        }
    }
    let f = Tsv::new(info, "FUND_REPORTED_INFO")?;
    let (f_acc, f_name, f_id, f_net) = (
        f.col("ACCESSION_NUMBER", "FUND_REPORTED_INFO")?,
        f.col("SERIES_NAME", "FUND_REPORTED_INFO")?,
        f.opt("SERIES_ID"),
        f.opt("NET_ASSETS"),
    );
    let mut series: HashMap<String, (String, Option<String>, Option<f64>)> = HashMap::new();
    for row in f.flatten() {
        let id = field(&row, f_id);
        let net = field(&row, f_net);
        series.insert(
            field(&row, Some(f_acc)).to_string(),
            (
                field(&row, Some(f_name)).to_string(),
                (!id.is_empty() && !id.eq_ignore_ascii_case("N/A"))
                    .then(|| id.to_ascii_uppercase()),
                (!net.is_empty()).then(|| num(net)).flatten(),
            ),
        );
    }
    let t = Tsv::new(sub, "SUBMISSION")?;
    let (t_acc, t_date, t_type, t_report) = (
        t.col("ACCESSION_NUMBER", "SUBMISSION")?,
        t.col("FILING_DATE", "SUBMISSION")?,
        t.col("SUB_TYPE", "SUBMISSION")?,
        t.col("REPORT_DATE", "SUBMISSION")?,
    );
    let mut index: HashMap<String, usize> = HashMap::new();
    for row in t {
        let Some(row) = row else {
            out.bad_filings += 1;
            continue;
        };
        let acc = field(&row, Some(t_acc)).to_string();
        let (Some(filed_on), Some(report_date), Some((cik, name))) = (
            parse_date(field(&row, Some(t_date))),
            parse_date(field(&row, Some(t_report))),
            registrants.remove(&acc),
        ) else {
            out.bad_filings += 1;
            continue;
        };
        let (series_name, series_id, net_assets) = series.remove(&acc).unwrap_or_default();
        index.insert(acc.clone(), out.filings.len());
        out.filings.push(NportFiling {
            accession: acc,
            registrant_cik: cik,
            registrant_name: name,
            series_id,
            series_name,
            report_date,
            filed_on,
            sub_type: field(&row, Some(t_type)).to_ascii_uppercase(),
            net_assets,
        });
    }

    // Holdings: stock in shares only. First the ids of those rows, so only
    // their identifiers are kept.
    let h = Tsv::new(holding, "FUND_REPORTED_HOLDING")?;
    let (
        h_acc,
        h_id,
        h_name,
        h_title,
        h_cusip,
        h_bal,
        h_unit,
        h_val,
        h_pct,
        h_pay,
        h_cat,
        h_country,
    ) = (
        h.col("ACCESSION_NUMBER", "FUND_REPORTED_HOLDING")?,
        h.col("HOLDING_ID", "FUND_REPORTED_HOLDING")?,
        h.col("ISSUER_NAME", "FUND_REPORTED_HOLDING")?,
        h.opt("ISSUER_TITLE"),
        h.opt("ISSUER_CUSIP"),
        h.col("BALANCE", "FUND_REPORTED_HOLDING")?,
        h.col("UNIT", "FUND_REPORTED_HOLDING")?,
        h.col("CURRENCY_VALUE", "FUND_REPORTED_HOLDING")?,
        h.opt("PERCENTAGE"),
        h.opt("PAYOFF_PROFILE"),
        h.col("ASSET_CAT", "FUND_REPORTED_HOLDING")?,
        h.opt("INVESTMENT_COUNTRY"),
    );
    let is_stock = |row: &[&str]| -> bool {
        let cat = field(row, Some(h_cat));
        (cat == "EC" || cat == "EP") && field(row, Some(h_unit)) == "NS"
    };
    let mut wanted: HashSet<&str> = HashSet::new();
    for row in Tsv::new(holding, "FUND_REPORTED_HOLDING")?.flatten() {
        out.table_rows += 1;
        if is_stock(&row) {
            wanted.insert(field(&row, Some(h_id)));
        }
    }
    let i = Tsv::new(identifiers, "IDENTIFIERS")?;
    let (i_id, i_isin, i_ticker) = (
        i.col("HOLDING_ID", "IDENTIFIERS")?,
        i.opt("IDENTIFIER_ISIN"),
        i.opt("IDENTIFIER_TICKER"),
    );
    let mut ident: HashMap<&str, (Option<String>, Option<String>)> = HashMap::new();
    for row in i.flatten() {
        let id = field(&row, Some(i_id));
        if !wanted.contains(id) {
            continue;
        }
        let e = ident.entry(id).or_default();
        if e.0.is_none() {
            e.0 = cusip_of_isin(field(&row, i_isin));
        }
        let tk = field(&row, i_ticker);
        if e.1.is_none() && !tk.is_empty() && !tk.eq_ignore_ascii_case("N/A") {
            e.1 = Some(tk.to_ascii_uppercase());
        }
    }
    drop(wanted);

    let mut at: HashMap<(usize, String, bool), usize> = HashMap::new();
    for row in h {
        let Some(row) = row else {
            continue;
        };
        if !is_stock(&row) {
            continue;
        }
        out.stock_rows += 1;
        let Some(&filing) = index.get(field(&row, Some(h_acc))) else {
            out.bad_rows += 1;
            continue;
        };
        let (Some(shares), Some(value)) =
            (num(field(&row, Some(h_bal))), num(field(&row, Some(h_val))))
        else {
            out.bad_rows += 1;
            continue;
        };
        let pct = field(&row, h_pct);
        let pct = (!pct.is_empty()).then(|| num(pct)).flatten();
        let id = field(&row, Some(h_id));
        let (isin_cusip, ticker) = ident.get(id).cloned().unwrap_or_default();
        let cusip = real_cusip(field(&row, h_cusip))
            .or(isin_cusip)
            .unwrap_or_default();
        let name = field(&row, Some(h_name)).to_string();
        let title = field(&row, h_title).to_string();
        let short = field(&row, h_pay).eq_ignore_ascii_case("Short");
        // Summed per filing, security and direction; without a CUSIP the
        // name and title stand for the security.
        let key_sec = if cusip.is_empty() {
            format!(
                "n:{}|{}",
                name.to_ascii_uppercase(),
                title.to_ascii_uppercase()
            )
        } else {
            cusip.clone()
        };
        let key = (filing, key_sec, short);
        match at.get(&key) {
            Some(&k) => {
                let x = &mut out.holdings[k];
                x.shares += shares;
                x.value_usd += value;
                x.pct_of_fund = match (x.pct_of_fund, pct) {
                    (Some(a), Some(b)) => Some(a + b),
                    (a, b) => a.or(b),
                };
                if x.ticker.is_none() {
                    x.ticker = ticker;
                }
                x.rows += 1;
            }
            None => {
                at.insert(key, out.holdings.len());
                let country = field(&row, h_country);
                out.holdings.push(FundHolding {
                    accession: out.filings[filing].accession.clone(),
                    cusip,
                    ticker,
                    issuer_name: name,
                    title,
                    asset_cat: field(&row, Some(h_cat)).to_string(),
                    short,
                    shares,
                    value_usd: value,
                    pct_of_fund: pct,
                    country: (!country.is_empty()).then(|| country.to_ascii_uppercase()),
                    rows: 1,
                });
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUB: &str = "ACCESSION_NUMBER\tFILING_DATE\tFILE_NUM\tSUB_TYPE\tREPORT_ENDING_PERIOD\tREPORT_DATE\tIS_LAST_FILING\n\
        0000000001-26-000001\t24-JUL-2026\t\tNPORT-P\t31-DEC-2026\t30-JUN-2026\tN\n\
        0000000002-26-000002\t25-JUL-2026\t\tNPORT-P/A\t31-DEC-2026\t31-MAY-2026\tN\n\
        0000000009-26-000009\tbad\t\tNPORT-P\t31-DEC-2026\t30-JUN-2026\tN\n";
    const REG: &str = "ACCESSION_NUMBER\tCIK\tREGISTRANT_NAME\tFILE_NUM\tLEI\tADDRESS1\tADDRESS2\tCITY\tSTATE\tCOUNTRY\tZIP\tPHONE\n\
        0000000001-26-000001\t0000001100\tInvented Index Trust\t811-1\tX\t1 Nowhere St\t\tSomewhere\tUS-NY\tUS\t10000\t555\n\
        0000000002-26-000002\t0000001200\tMade Up Funds\t811-2\tY\t2 Nowhere St\t\tElsewhere\tUS-NY\tUS\t10000\t555\n\
        0000000009-26-000009\t0000001900\tBroken\t811-9\tZ\t\t\t\t\t\t\t\n";
    const INFO: &str = "ACCESSION_NUMBER\tSERIES_NAME\tSERIES_ID\tSERIES_LEI\tTOTAL_ASSETS\tTOTAL_LIABILITIES\tNET_ASSETS\n\
        0000000001-26-000001\tInvented 500 ETF\tS000000001\tL\t1000000\t0\t1000000\n\
        0000000002-26-000002\tMade Up Value Fund\tN/A\tL\t5000\t0\t5000\n";
    const HOLD: &str = "ACCESSION_NUMBER\tHOLDING_ID\tISSUER_NAME\tISSUER_LEI\tISSUER_TITLE\tISSUER_CUSIP\tBALANCE\tUNIT\tOTHER_UNIT_DESC\tCURRENCY_CODE\tCURRENCY_VALUE\tEXCHANGE_RATE\tPERCENTAGE\tPAYOFF_PROFILE\tASSET_CAT\tOTHER_ASSET\tISSUER_TYPE\tOTHER_ISSUER\tINVESTMENT_COUNTRY\tIS_RESTRICTED_SECURITY\tFAIR_VALUE_LEVEL\tDERIVATIVE_CAT\n\
        0000000001-26-000001\t1\tExample Corp\tL\tCommon\t000000AA1\t100\tNS\t\tUSD\t5000\t\t.5\tLong\tEC\t\tCORP\t\tUS\tN\t1\t\n\
        0000000001-26-000001\t2\tExample Corp\tL\tCommon\t000000AA1\t50\tNS\t\tUSD\t2500\t\t.25\tLong\tEC\t\tCORP\t\tUS\tN\t1\t\n\
        0000000001-26-000001\t3\tExample Corp\tL\tNote\t000000AB9\t1000\tPA\t\tUSD\t990\t\t.1\tLong\tDBT\t\tCORP\t\tUS\tN\t2\t\n\
        0000000001-26-000001\t4\tFar Away AG\tL\tOrd\t000000000\t10\tNS\t\tEUR\t300\t.87\t.03\tLong\tEC\t\tCORP\t\tDE\tN\t1\t\n\
        0000000001-26-000001\t5\tCanada Corp\tL\tCommon\tN/A\t20\tNS\t\tCAD\t400\t1.3\t.04\tShort\tEC\t\tCORP\t\tCA\tN\t1\t\n\
        0000000002-26-000002\t6\tExample Corp\tL\tPfd\t000000AA9\t5\tNS\t\tUSD\t125\t\t2.5\tLong\tEP\t\tCORP\t\tUS\tN\t1\t\n\
        0000000009-26-000009\t7\tNo Filing\tL\tCommon\t000000ZZ1\t1\tNS\t\tUSD\t1\t\t1\tLong\tEC\t\tCORP\t\tUS\tN\t1\t\n";
    const IDS: &str = "HOLDING_ID\tIDENTIFIERS_ID\tIDENTIFIER_ISIN\tIDENTIFIER_TICKER\tOTHER_IDENTIFIER\tOTHER_IDENTIFIER_DESC\n\
        1\t10\tUS000000AA16\tEXM\t\t\n\
        4\t11\tDE0000000001\t\t\t\n\
        5\t12\tCA1234567890\tCANC\t\t\n\
        3\t13\tUS000000AB91\tIGNORED\t\t\n";

    #[test]
    fn reads_stock_in_shares_and_sums_per_security() {
        let r = read_nport_tables(SUB, REG, INFO, HOLD, IDS).unwrap();
        assert_eq!(r.filings.len(), 2);
        assert_eq!(r.bad_filings, 1);
        let f = &r.filings[0];
        assert_eq!(
            (
                f.registrant_cik,
                f.registrant_name.as_str(),
                f.series_id.as_deref(),
                f.series_name.as_str()
            ),
            (
                1100,
                "Invented Index Trust",
                Some("S000000001"),
                "Invented 500 ETF"
            )
        );
        assert_eq!(f.report_date.to_string(), "2026-06-30");
        assert_eq!(f.net_assets, Some(1_000_000.0));
        assert_eq!(r.filings[1].series_id, None, "N/A is no series id");
        assert_eq!(r.table_rows, 7);
        assert_eq!(r.stock_rows, 6, "the bond is left out");
        assert_eq!(r.bad_rows, 1, "a row whose filing is unreadable");
        assert_eq!(r.holdings.len(), 4);
        let ex = &r.holdings[0];
        assert_eq!(
            (
                ex.cusip.as_str(),
                ex.ticker.as_deref(),
                ex.shares,
                ex.value_usd,
                ex.pct_of_fund,
                ex.rows
            ),
            ("000000AA1", Some("EXM"), 150.0, 7500.0, Some(0.75), 2)
        );
        let de = &r.holdings[1];
        assert_eq!(de.cusip, "", "a German ISIN has no CUSIP");
        assert_eq!(de.country.as_deref(), Some("DE"));
        let ca = &r.holdings[2];
        assert_eq!((ca.cusip.as_str(), ca.short), ("123456789", true));
        assert_eq!(r.holdings[3].asset_cat, "EP");
    }

    #[test]
    fn data_set_names_and_links() {
        let s = NportSet::parse("2026q3").unwrap();
        assert_eq!((s.year, s.quarter), (2026, 3));
        assert_eq!(s.file_name(), "2026q3_nport.zip");
        assert!(NportSet::parse("2026q5").is_none());
        assert!(NportSet::parse("1999q1").is_none());
        let html = r#"<a href="/files/dera/data/form-n-port-data-sets/2026q3_nport.zip">x</a>
            <a href="/files/dera/data/form-n-port-data-sets/2019q4_nport.zip">y</a>
            <a href="/files/dera/data/form-n-port-data-sets/2026q3_nport.zip">again</a>"#;
        let l = parse_nport_links(html);
        assert_eq!(
            l.iter().map(|s| s.name()).collect::<Vec<_>>(),
            ["2019q4", "2026q3"]
        );
        assert_eq!(cusip_of_isin("US0378331005").as_deref(), Some("037833100"));
        assert_eq!(real_cusip("000000000"), None);
    }
}
