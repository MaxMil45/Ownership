//! Reader for SEC XBRL `companyfacts` JSON (`CIK{cik:010}.json`, either from
//! the bulk `companyfacts.zip` or `https://data.sec.gov/api/xbrl/companyfacts/`).
//!
//! Unlike XBRL Frames (`frames.rs`), every fact in `companyfacts` carries the
//! filing date (`filed`) and accession (`accn`). Keeping the earliest `filed`
//! date per `(concept, end)` gives a true point-in-time `known_on` and avoids
//! future comparative restatements (finding #6).

use crate::json::{parse, Json};
use std::collections::BTreeMap;

/// Bulk download URL for all companies' XBRL facts (~1.5 GB zip; stream with
/// `EdgarClient::save_to_file`).
pub const COMPANYFACTS_ZIP_URL: &str =
    "https://www.sec.gov/Archives/edgar/daily-index/xbrl/companyfacts.zip";

/// Per-company XBRL facts URL.
pub fn companyfacts_url(cik: u64) -> String {
    format!("https://data.sec.gov/api/xbrl/companyfacts/CIK{cik:010}.json")
}

/// One point-in-time shares-outstanding observation extracted from `companyfacts`.
#[derive(Debug, Clone, PartialEq)]
pub struct CompanySharesFact {
    /// Prefixed concept, e.g. `"dei:EntityCommonStockSharesOutstanding"` or
    /// `"us-gaap:CommonStockSharesOutstanding"`.
    pub concept: String,
    /// Balance-sheet or cover-page date (`YYYY-MM-DD`).
    pub end: String,
    /// Earliest SEC filing date on which this `(concept, end)` was reported (`YYYY-MM-DD`).
    pub filed: String,
    /// Shares outstanding (> 0).
    pub shares: f64,
    /// Accession of that earliest filing.
    pub accession: String,
}

const TARGET_CONCEPTS: &[(&str, &str)] = &[
    ("dei", "EntityCommonStockSharesOutstanding"),
    ("us-gaap", "CommonStockSharesOutstanding"),
];

/// Parses one company's `companyfacts` JSON and returns its shares-outstanding
/// facts, deduplicated by `(concept, end)` keeping the **earliest `filed`**
/// date (so later comparative restatements never leak future splits backwards).
pub fn parse_companyfacts_shares(text: &str) -> Result<(u64, Vec<CompanySharesFact>), String> {
    let root = parse(text).map_err(|e| format!("invalid companyfacts JSON: {e}"))?;
    let cik = match root.get("cik") {
        Some(Json::Number(n)) => *n as u64,
        Some(Json::String(s)) => s
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("invalid cik {s:?}"))?,
        _ => return Err("companyfacts JSON missing cik".into()),
    };
    let Some(facts) = root.get("facts") else {
        return Ok((cik, Vec::new()));
    };

    // Key: (concept, end) -> earliest (filed, accession, shares).
    let mut earliest: BTreeMap<(String, String), (String, String, f64)> = BTreeMap::new();

    for &(taxonomy, tag) in TARGET_CONCEPTS {
        let Some(units) = facts
            .get(taxonomy)
            .and_then(|t| t.get(tag))
            .and_then(|c| c.get("units"))
            .and_then(|u| u.get("shares"))
            .and_then(Json::as_array)
        else {
            continue;
        };
        let concept = format!("{taxonomy}:{tag}");
        for item in units {
            let Some(end) = item.get("end").and_then(Json::as_str) else {
                continue;
            };
            let Some(filed) = item.get("filed").and_then(Json::as_str) else {
                continue;
            };
            let Some(val) = item.get("val").and_then(Json::as_f64) else {
                continue;
            };
            if end.len() != 10
                || filed.len() != 10
                || !val.is_finite()
                || val <= 0.0
                || end.parse::<oe_core::Date>().is_err()
                || filed.parse::<oe_core::Date>().is_err()
            {
                continue;
            }
            let accn = item
                .get("accn")
                .and_then(Json::as_str)
                .unwrap_or("")
                .to_string();
            let key = (concept.clone(), end.to_string());
            let candidate = (filed.to_string(), accn, val);
            match earliest.get(&key) {
                Some(prev) if prev.0 <= candidate.0 => {}
                _ => {
                    earliest.insert(key, candidate);
                }
            }
        }
    }

    let out = earliest
        .into_iter()
        .map(
            |((concept, end), (filed, accession, shares))| CompanySharesFact {
                concept,
                end,
                filed,
                shares,
                accession,
            },
        )
        .collect();
    Ok((cik, out))
}

/// The `us-gaap` concepts (in USD) stored: the ones the distress model reads
/// (`models/specs/company.bankruptcy.v1.md`; the model skips every other tag) and
/// the revenue tags the company page shows (`oe_store::company_context`).
pub const FINANCIAL_CONCEPTS: &[&str] = &[
    "Assets",
    "Liabilities",
    "LiabilitiesAndStockholdersEquity",
    "StockholdersEquity",
    "StockholdersEquityIncludingPortionAttributableToNoncontrollingInterest",
    "NetIncomeLoss",
    "ProfitLoss",
    "CashAndCashEquivalentsAtCarryingValue",
    "CashCashEquivalentsRestrictedCashAndRestrictedCashEquivalents",
    "Revenues",
    "RevenueFromContractWithCustomerExcludingAssessedTax",
    "RevenueFromContractWithCustomerIncludingAssessedTax",
    "SalesRevenueNet",
    "SalesRevenueGoodsNet",
];

/// Facts with an `end` before this are left out (XBRL starts 2009-2011).
pub const FINANCIALS_FROM: &str = "2009-01-01";

/// One point-in-time USD fact from `companyfacts`, as first reported.
#[derive(Debug, Clone, PartialEq)]
pub struct CompanyFinancialFact {
    /// Bare `us-gaap` tag, e.g. `"Assets"`.
    pub concept: String,
    /// Start of a duration (income statement); empty for an instant (balance sheet).
    pub start: String,
    pub end: String,
    /// Earliest filing date on which this `(concept, start, end)` was reported.
    pub filed: String,
    pub value: f64,
    pub accession: String,
}

/// Reads one company's `companyfacts` JSON for [`FINANCIAL_CONCEPTS`], keeping each
/// `(concept, start, end)` at its **earliest `filed`** date, so a later restatement or
/// comparative never changes what was known earlier. Values may be negative.
pub fn parse_companyfacts_financials(
    text: &str,
) -> Result<(u64, Vec<CompanyFinancialFact>), String> {
    let root = parse(text).map_err(|e| format!("invalid companyfacts JSON: {e}"))?;
    let cik = match root.get("cik") {
        Some(Json::Number(n)) => *n as u64,
        Some(Json::String(s)) => s
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("invalid cik {s:?}"))?,
        _ => return Err("companyfacts JSON missing cik".into()),
    };
    let Some(gaap) = root.get("facts").and_then(|f| f.get("us-gaap")) else {
        return Ok((cik, Vec::new()));
    };
    let mut earliest: BTreeMap<(String, String, String), (String, String, f64)> = BTreeMap::new();
    for &tag in FINANCIAL_CONCEPTS {
        let Some(units) = gaap
            .get(tag)
            .and_then(|c| c.get("units"))
            .and_then(|u| u.get("USD"))
            .and_then(Json::as_array)
        else {
            continue;
        };
        for item in units {
            let (Some(end), Some(filed), Some(val)) = (
                item.get("end").and_then(Json::as_str),
                item.get("filed").and_then(Json::as_str),
                item.get("val").and_then(Json::as_f64),
            ) else {
                continue;
            };
            let start = item.get("start").and_then(Json::as_str).unwrap_or("");
            if end < FINANCIALS_FROM
                || !val.is_finite()
                || end.parse::<oe_core::Date>().is_err()
                || filed.parse::<oe_core::Date>().is_err()
                || (!start.is_empty() && start.parse::<oe_core::Date>().is_err())
            {
                continue;
            }
            let accn = item.get("accn").and_then(Json::as_str).unwrap_or("");
            let key = (tag.to_string(), start.to_string(), end.to_string());
            match earliest.get(&key) {
                Some(prev) if prev.0.as_str() <= filed => {}
                _ => {
                    earliest.insert(key, (filed.to_string(), accn.to_string(), val));
                }
            }
        }
    }
    let out = earliest
        .into_iter()
        .map(
            |((concept, start, end), (filed, accession, value))| CompanyFinancialFact {
                concept,
                start,
                end,
                filed,
                value,
                accession,
            },
        )
        .collect();
    Ok((cik, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_earliest_filed_date_per_period_and_ignores_late_comparatives() {
        let sample = r#"{
            "cik": 320193,
            "entityName": "Apple Inc.",
            "facts": {
                "dei": {
                    "EntityCommonStockSharesOutstanding": {
                        "units": {
                            "shares": [
                                {"end": "2016-07-15", "val": 5388443000, "accn": "0001628280-16-017809", "filed": "2016-07-27"},
                                {"end": "2016-07-15", "val": 21553772000, "accn": "0000320193-20-000096", "filed": "2020-10-30"}
                            ]
                        }
                    }
                },
                "us-gaap": {
                    "CommonStockSharesOutstanding": {
                        "units": {
                            "shares": [
                                {"end": "2015-09-26", "val": 22314000000, "accn": "0000320193-17-000070", "filed": "2017-11-03"},
                                {"end": "2015-09-26", "val": 5578753000, "accn": "0001193125-15-356351", "filed": "2015-10-28"},
                                {"end": "2015-09-26", "val": -1, "accn": "bad", "filed": "2015-10-01"}
                            ]
                        }
                    }
                }
            }
        }"#;
        let (cik, facts) = parse_companyfacts_shares(sample).unwrap();
        assert_eq!(cik, 320193);
        assert_eq!(facts.len(), 2);
        assert_eq!(facts[0].concept, "dei:EntityCommonStockSharesOutstanding");
        assert_eq!(facts[0].filed, "2016-07-27");
        assert_eq!(facts[0].shares, 5388443000.0);
        assert_eq!(facts[1].concept, "us-gaap:CommonStockSharesOutstanding");
        assert_eq!(facts[1].filed, "2015-10-28");
        assert_eq!(facts[1].shares, 5578753000.0);
    }

    #[test]
    fn financials_keep_the_first_report_of_each_period() {
        let sample = r#"{
            "cik": "0000000042",
            "facts": {"us-gaap": {
                "Assets": {"units": {"USD": [
                    {"end": "2020-12-31", "val": 1000, "accn": "a1", "filed": "2021-03-01"},
                    {"end": "2020-12-31", "val": 1200, "accn": "a2", "filed": "2022-03-01"},
                    {"end": "2008-12-31", "val": 5, "accn": "old", "filed": "2009-03-01"}
                ]}},
                "NetIncomeLoss": {"units": {"USD": [
                    {"start": "2020-01-01", "end": "2020-12-31", "val": -300, "accn": "a1", "filed": "2021-03-01"},
                    {"start": "2020-10-01", "end": "2020-12-31", "val": -90, "accn": "a1", "filed": "2021-03-01"}
                ]}},
                "InterestExpense": {"units": {"USD": [{"end": "2020-12-31", "val": 1, "filed": "2021-03-01"}]}}
            }}
        }"#;
        let (cik, facts) = parse_companyfacts_financials(sample).unwrap();
        assert_eq!(cik, 42);
        assert_eq!(facts.len(), 3, "{facts:?}");
        let assets = facts.iter().find(|f| f.concept == "Assets").unwrap();
        assert_eq!(
            (assets.value, assets.filed.as_str()),
            (1000.0, "2021-03-01")
        );
        assert!(assets.start.is_empty());
        let years: Vec<_> = facts
            .iter()
            .filter(|f| f.concept == "NetIncomeLoss")
            .map(|f| (f.start.as_str(), f.value))
            .collect();
        assert_eq!(years, vec![("2020-01-01", -300.0), ("2020-10-01", -90.0)]);
    }
}
