//! The XBRL frames API: one value per company for one concept and one
//! calendar period, `https://data.sec.gov/api/xbrl/frames/{taxonomy}/{tag}/{unit}/{period}.json`.
//!
//! Used for shares outstanding (`dei:EntityCommonStockSharesOutstanding`,
//! the cover-page count, and `us-gaap:CommonStockSharesOutstanding`, the
//! balance-sheet count) at quarter ends (`CY2026Q2I`, "I" for an instant).
//!
//! What a frame is and is not (field guide): the SEC picks, for each company,
//! the fact that best fits the calendar period, as last filed. Facts with
//! dimensions (one count per share class) are not in frames, so companies
//! that report only per class (Alphabet A/B/C) are missing. A frame row has
//! the accession of the filing it comes from but not its filing date.

use crate::json::{self, Json};

#[derive(Debug, Clone, PartialEq)]
pub struct FrameFact {
    pub cik: u64,
    pub entity_name: String,
    /// The accession of the filing the value comes from.
    pub accession: String,
    /// The date the value is as of (`YYYY-MM-DD`).
    pub end: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub taxonomy: String,
    pub tag: String,
    pub unit: String,
    /// `CY2026Q2I`
    pub period: String,
    pub facts: Vec<FrameFact>,
}

/// The URL of one frame.
pub fn frame_url(taxonomy: &str, tag: &str, unit: &str, period: &str) -> String {
    format!("https://data.sec.gov/api/xbrl/frames/{taxonomy}/{tag}/{unit}/{period}.json")
}

/// The instant frame name for the calendar quarter ending in `year`/`q`:
/// `CY2026Q2I`.
pub fn quarter_instant(year: i32, q: u32) -> String {
    format!("CY{year}Q{q}I")
}

/// The quarter (year, 1-4) of a quarter-end date `YYYY-MM-DD`, if it is one
/// of the four calendar quarter ends.
pub fn quarter_of(date: &str) -> Option<(i32, u32)> {
    let y: i32 = date.get(..4)?.parse().ok()?;
    let q = match date.get(5..)? {
        "03-31" => 1,
        "06-30" => 2,
        "09-30" => 3,
        "12-31" => 4,
        _ => return None,
    };
    Some((y, q))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameError(pub String);

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FrameError {}

/// Reads a frame's JSON. Rows without a CIK, accession or number are left
/// out (counted by the caller from the lengths).
pub fn parse_frame(text: &str) -> Result<Frame, FrameError> {
    let root = json::parse(text).map_err(|e| FrameError(e.to_string()))?;
    let s = |v: &Json, k: &str| v.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let data = root
        .get("data")
        .and_then(Json::as_array)
        .ok_or_else(|| FrameError("a frame without a data array".into()))?;
    let mut facts = Vec::with_capacity(data.len());
    for d in data {
        let cik = d.get("cik").and_then(Json::as_f64);
        let value = d.get("val").and_then(Json::as_f64);
        let accession = s(d, "accn");
        let end = s(d, "end");
        let (Some(cik), Some(value)) = (cik, value) else {
            continue;
        };
        if accession.is_empty() || end.len() != 10 || cik < 1.0 {
            continue;
        }
        facts.push(FrameFact {
            cik: cik as u64,
            entity_name: s(d, "entityName"),
            accession,
            end,
            value,
        });
    }
    Ok(Frame {
        taxonomy: s(&root, "taxonomy"),
        tag: s(&root, "tag"),
        unit: s(&root, "uom"),
        period: s(&root, "ccp"),
        facts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"taxonomy":"dei","tag":"EntityCommonStockSharesOutstanding","ccp":"CY2026Q2I","uom":"shares","label":"Entity Common Stock, Shares Outstanding","description":"x","pts":3,
      "data":[
        {"accn":"0000000001-26-000010","cik":1001,"entityName":"Invented Widgets Inc","loc":"US-CA","end":"2026-07-18","val":14840390000},
        {"accn":"0000000002-26-000020","cik":1002,"entityName":"Made Up Corp","loc":"US-DE","end":"2026-06-30","val":1250.5},
        {"accn":"","cik":1003,"entityName":"No Accession","end":"2026-06-30","val":5},
        {"accn":"0000000004-26-000040","cik":1004,"entityName":"No Value","end":"2026-06-30"}
      ]}"#;

    #[test]
    fn reads_a_frame() {
        let f = parse_frame(SAMPLE).unwrap();
        assert_eq!(
            (f.taxonomy.as_str(), f.period.as_str(), f.unit.as_str()),
            ("dei", "CY2026Q2I", "shares")
        );
        assert_eq!(f.facts.len(), 2);
        assert_eq!(f.facts[0].cik, 1001);
        assert_eq!(f.facts[0].value, 14_840_390_000.0);
        assert_eq!(f.facts[0].end, "2026-07-18");
        assert!(parse_frame("{}").is_err());
    }

    #[test]
    fn names_quarters_and_urls() {
        assert_eq!(quarter_instant(2026, 2), "CY2026Q2I");
        assert_eq!(quarter_of("2026-06-30"), Some((2026, 2)));
        assert_eq!(quarter_of("2025-12-31"), Some((2025, 4)));
        assert_eq!(quarter_of("2026-06-29"), None);
        assert_eq!(
            frame_url("dei", "EntityCommonStockSharesOutstanding", "shares", "CY2026Q2I"),
            "https://data.sec.gov/api/xbrl/frames/dei/EntityCommonStockSharesOutstanding/shares/CY2026Q2I.json"
        );
    }
}
