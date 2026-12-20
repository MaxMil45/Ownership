//! The SEC's **Form D Data Sets**: every Form D and Form D/A (notice of an
//! exempt private offering) as tab-separated tables, one zip per quarter
//! (ADR 0019).
//!
//! `https://www.sec.gov/data-research/sec-markets-data/form-d-data-sets`
//!
//! Zips are named `2026q3_d.zip`, or `2012q3_d_0.zip` for 2008q2 to 2013q4
//! (except 2012q1); the folder differs between years, so links are read
//! from the page.
//!
//! What this reader keeps, and what it leaves out on purpose:
//! - per filing: accession, SEC file number (shared by an offering's
//!   original and amendments), filing date, type (D or D/A), the primary
//!   issuer (CIK, name, entity type, jurisdiction and year of incorporation,
//!   state or country code), the offering (amounts, exemptions, first sale
//!   date, investors, fees) and the related persons (name, relationships,
//!   a short clarification).
//! - **never** a street, city, zip or phone number, of an issuer or a
//!   person; not the recipients (placement agents) nor the signatures.
//! - test filings are skipped and counted.

use crate::f13::{field, Tsv};
use crate::{parse_date, zip, BulkError};
use oe_core::Date;
use std::collections::HashMap;
use std::fmt;

/// The data-set page listing the zips.
pub const DATA_SETS_PAGE: &str =
    "https://www.sec.gov/data-research/sec-markets-data/form-d-data-sets";

/// A related person's clarification text longer than this is cut.
pub const MAX_CLARIFICATION: usize = 200;

/// One zip: a calendar quarter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DataSet {
    pub year: i32,
    pub quarter: u32,
}

impl DataSet {
    /// `2026q3`.
    pub fn name(&self) -> String {
        format!("{}q{}", self.year, self.quarter)
    }

    /// Reads a zip's file name: `2026q3_d.zip` or `2012q3_d_0.zip`.
    pub fn parse_file_name(file: &str) -> Option<DataSet> {
        let f = file.trim().to_ascii_lowercase();
        let stem = f
            .strip_suffix("_d_0.zip")
            .or_else(|| f.strip_suffix("_d.zip"))?;
        let (y, q) = stem.split_once('q')?;
        let year: i32 = y.parse().ok()?;
        let quarter: u32 = q.parse().ok()?;
        ((2000..=2200).contains(&year) && (1..=4).contains(&quarter))
            .then_some(DataSet { year, quarter })
    }
}

impl fmt::Display for DataSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// Every `_d.zip` / `_d_0.zip` link on the data-set page as a full URL and
/// the file name, oldest first.
pub fn parse_data_set_links(html: &str) -> Vec<(DataSet, String, String)> {
    let mut out: Vec<(DataSet, String, String)> = Vec::new();
    for part in html.split("href=\"").skip(1) {
        let Some(href) = part.split('"').next() else {
            continue;
        };
        let Some(file) = href.rsplit('/').next() else {
            continue;
        };
        let Some(ds) = DataSet::parse_file_name(file) else {
            continue;
        };
        let url = if href.starts_with("https://") {
            href.to_string()
        } else if href.starts_with('/') {
            format!("https://www.sec.gov{href}")
        } else {
            continue;
        };
        if !out.iter().any(|(x, _, _)| *x == ds) {
            out.push((ds, url, file.to_string()));
        }
    }
    out.sort();
    out
}

/// One related person (executive officer, director or promoter).
#[derive(Debug, Clone, PartialEq)]
pub struct RelatedPerson {
    pub seq: i32,
    /// First, middle and last name as filed, joined by spaces.
    pub name: String,
    /// `Executive Officer`, `Director`, `Promoter`.
    pub relationships: Vec<String>,
    pub clarification: Option<String>,
}

/// One Form D or Form D/A.
#[derive(Debug, Clone, PartialEq)]
pub struct FormD {
    pub accession: String,
    pub file_number: Option<String>,
    pub filing_date: Date,
    /// `D` or `D/A`.
    pub submission_type: String,
    pub issuer_cik: Option<i64>,
    pub issuer_name: String,
    /// Issuers beyond the primary one (rare: one filing for a family of funds).
    pub other_issuers: usize,
    pub entity_type: Option<String>,
    pub entity_type_other: Option<String>,
    pub jurisdiction: Option<String>,
    pub year_of_inc: Option<i32>,
    /// State or country code of the issuer (never a street or city).
    pub state_or_country: Option<String>,
    pub industry_group: Option<String>,
    pub investment_fund_type: Option<String>,
    /// `06b`, `06c`, `04`, `3C.7`, ... as filed.
    pub exemptions: Vec<String>,
    pub is_amendment: bool,
    pub previous_accession: Option<String>,
    pub first_sale_date: Option<Date>,
    pub yet_to_occur: bool,
    pub more_than_one_year: bool,
    pub security_types: Vec<String>,
    pub minimum_investment: Option<f64>,
    pub total_offering: Option<f64>,
    pub total_offering_indefinite: bool,
    pub amount_sold: Option<f64>,
    pub remaining: Option<f64>,
    pub remaining_indefinite: bool,
    pub investors: Option<i32>,
    pub non_accredited: Option<i32>,
    pub sales_commission: Option<f64>,
    pub finders_fee: Option<f64>,
    pub related: Vec<RelatedPerson>,
}

#[derive(Debug, Default)]
pub struct ReadFormD {
    pub filings: Vec<FormD>,
    /// Test filings left out.
    pub test_filings: usize,
    /// Filings left out: no issuer row, no offering row or an unreadable date.
    pub bad_filings: usize,
    /// Related-person rows of a filing that is not in the set.
    pub orphan_persons: usize,
}

/// Reads one data-set zip.
pub fn read_data_set(zip_bytes: &[u8]) -> Result<ReadFormD, BulkError> {
    let a = zip::Archive::open(zip_bytes)?;
    let text = |name: &str| -> Result<String, BulkError> {
        let e = a
            .find(name)
            .ok_or_else(|| BulkError(format!("{name} is not in the archive")))?;
        Ok(String::from_utf8_lossy(&a.read(e)?).into_owned())
    };
    read_tables(
        &text("FORMDSUBMISSION.tsv")?,
        &text("ISSUERS.tsv")?,
        &text("OFFERING.tsv")?,
        &text("RELATEDPERSONS.tsv")?,
    )
}

/// A date as these tables write it: `30-SEP-2026`, `2025-01-20` or
/// `2008-01-02 06:01:00` (the time is dropped).
pub fn parse_any_date(s: &str) -> Option<Date> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let day = s.split(' ').next()?;
    // An ISO time after a `T` ("2025-01-20T06:01:00"); the `T` of OCT is not one.
    let day = match day.find('T') {
        Some(i) if i > 0 && day.as_bytes()[i - 1].is_ascii_digit() => &day[..i],
        _ => day,
    };
    if let Some(d) = parse_date(day) {
        return Some(d);
    }
    let mut p = day.split('-');
    let (y, m, d) = (p.next()?, p.next()?, p.next()?);
    if p.next().is_some() {
        return None;
    }
    Date::from_ymd(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
}

fn dollars(s: &str) -> Option<f64> {
    oe_core::text::parse_decimal(s).filter(|v| *v >= 0.0)
}

fn count(s: &str) -> Option<i32> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| *v >= 0.0 && *v < 1e9)
        .map(|v| v as i32)
}

fn indefinite(s: &str) -> bool {
    s.trim().eq_ignore_ascii_case("indefinite")
}

fn some(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty() && !t.eq_ignore_ascii_case("none")).then(|| t.to_string())
}

fn truthy(s: &str) -> bool {
    s.trim().eq_ignore_ascii_case("true") || s.trim().eq_ignore_ascii_case("yes")
}

/// The same as [`read_data_set`], from the four tables' texts.
pub fn read_tables(
    sub: &str,
    issuers: &str,
    offering: &str,
    persons: &str,
) -> Result<ReadFormD, BulkError> {
    let mut out = ReadFormD::default();

    // Issuers: the primary one per accession, and how many others.
    struct Issuer {
        cik: Option<i64>,
        name: String,
        entity_type: Option<String>,
        entity_other: Option<String>,
        jurisdiction: Option<String>,
        year: Option<i32>,
        state: Option<String>,
        primary: bool,
    }
    let t = Tsv::new(issuers, "ISSUERS")?;
    let (i_acc, i_name) = (
        t.col("ACCESSIONNUMBER", "ISSUERS")?,
        t.col("ENTITYNAME", "ISSUERS")?,
    );
    let (i_prim, i_cik, i_state, i_jur, i_type, i_other, i_year) = (
        t.opt("IS_PRIMARYISSUER_FLAG"),
        t.opt("CIK"),
        t.opt("STATEORCOUNTRY"),
        t.opt("JURISDICTIONOFINC"),
        t.opt("ENTITYTYPE"),
        t.opt("ENTITYTYPEOTHERDESC"),
        t.opt("YEAROFINC_VALUE_ENTERED"),
    );
    let mut by_acc: HashMap<String, (Issuer, usize)> = HashMap::new();
    for row in t.flatten() {
        let acc = row[i_acc].trim().to_string();
        if acc.is_empty() {
            continue;
        }
        let issuer = Issuer {
            cik: field(&row, i_cik).parse().ok(),
            name: field(&row, Some(i_name)).to_string(),
            entity_type: some(field(&row, i_type)),
            entity_other: some(field(&row, i_other)),
            jurisdiction: some(field(&row, i_jur)),
            year: field(&row, i_year)
                .parse()
                .ok()
                .filter(|y| (1700..=2200).contains(y)),
            state: some(field(&row, i_state)),
            primary: field(&row, i_prim).eq_ignore_ascii_case("yes"),
        };
        match by_acc.get_mut(&acc) {
            None => {
                by_acc.insert(acc, (issuer, 0));
            }
            Some((cur, others)) => {
                if issuer.primary && !cur.primary {
                    *cur = issuer;
                }
                *others += 1;
            }
        }
    }

    // Offerings.
    let t = Tsv::new(offering, "OFFERING")?;
    let o_acc = t.col("ACCESSIONNUMBER", "OFFERING")?;
    let col = |n: &str| t.opt(n);
    let (o_ind, o_ift, o_ex, o_prev, o_sale, o_yet, o_more) = (
        col("INDUSTRYGROUPTYPE"),
        col("INVESTMENTFUNDTYPE"),
        col("FEDERALEXEMPTIONS_ITEMS_LIST"),
        col("PREVIOUSACCESSIONNUMBER"),
        col("SALE_DATE"),
        col("YETTOOCCUR"),
        col("MORETHANONEYEAR"),
    );
    let (o_min, o_total, o_sold, o_rem, o_inv, o_nonacc, o_comm, o_find) = (
        col("MINIMUMINVESTMENTACCEPTED"),
        col("TOTALOFFERINGAMOUNT"),
        col("TOTALAMOUNTSOLD"),
        col("TOTALREMAINING"),
        col("TOTALNUMBERALREADYINVESTED"),
        col("NUMBERNONACCREDITEDINVESTORS"),
        col("SALESCOMM_DOLLARAMOUNT"),
        col("FINDERSFEE_DOLLARAMOUNT"),
    );
    let types: [(&str, Option<usize>); 8] = [
        ("equity", col("ISEQUITYTYPE")),
        ("debt", col("ISDEBTTYPE")),
        ("option", col("ISOPTIONTOACQUIRETYPE")),
        ("security_to_be_acquired", col("ISSECURITYTOBEACQUIREDTYPE")),
        ("pooled_fund", col("ISPOOLEDINVESTMENTFUNDTYPE")),
        ("tenant_in_common", col("ISTENANTINCOMMONTYPE")),
        ("mineral", col("ISMINERALPROPERTYTYPE")),
        ("other", col("ISOTHERTYPE")),
    ];
    let o_amend = col("ISAMENDMENT");
    let mut offerings: HashMap<String, usize> = HashMap::new();
    let mut raw_offering: Vec<Vec<String>> = Vec::new();
    for row in t.flatten() {
        let acc = row[o_acc].trim().to_string();
        offerings.insert(acc, raw_offering.len());
        raw_offering.push(row.iter().map(|s| s.to_string()).collect());
    }

    // Related persons by accession.
    let t = Tsv::new(persons, "RELATEDPERSONS")?;
    let (p_acc, p_seq, p_last) = (
        t.col("ACCESSIONNUMBER", "RELATEDPERSONS")?,
        t.col("RELATEDPERSON_SEQ_KEY", "RELATEDPERSONS")?,
        t.col("LASTNAME", "RELATEDPERSONS")?,
    );
    let (p_first, p_mid, p_rel1, p_rel2, p_rel3, p_clar) = (
        t.opt("FIRSTNAME"),
        t.opt("MIDDLENAME"),
        t.opt("RELATIONSHIP_1"),
        t.opt("RELATIONSHIP_2"),
        t.opt("RELATIONSHIP_3"),
        t.opt("RELATIONSHIPCLARIFICATION"),
    );
    let mut people: HashMap<String, Vec<RelatedPerson>> = HashMap::new();
    for row in t.flatten() {
        let name = [
            field(&row, p_first),
            field(&row, p_mid),
            field(&row, Some(p_last)),
        ]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
        if name.is_empty() {
            continue;
        }
        let relationships: Vec<String> = [p_rel1, p_rel2, p_rel3]
            .iter()
            .filter_map(|i| some(field(&row, *i)))
            .collect();
        let clarification =
            some(field(&row, p_clar)).map(|c| c.chars().take(MAX_CLARIFICATION).collect());
        people
            .entry(row[p_acc].trim().to_string())
            .or_default()
            .push(RelatedPerson {
                seq: row[p_seq].trim().parse().unwrap_or(0),
                name,
                relationships,
                clarification,
            });
    }

    // Submissions drive the result.
    let t = Tsv::new(sub, "FORMDSUBMISSION")?;
    let (s_acc, s_date, s_type) = (
        t.col("ACCESSIONNUMBER", "FORMDSUBMISSION")?,
        t.col("FILING_DATE", "FORMDSUBMISSION")?,
        t.col("SUBMISSIONTYPE", "FORMDSUBMISSION")?,
    );
    let (s_file, s_live) = (t.opt("FILE_NUM"), t.opt("TESTORLIVE"));
    let mut seen = std::collections::HashSet::new();
    for row in t.flatten() {
        let acc = row[s_acc].trim().to_string();
        if let Some(live) = s_live {
            let v = row[live].trim();
            if !v.is_empty() && !v.eq_ignore_ascii_case("live") {
                out.test_filings += 1;
                continue;
            }
        }
        let (Some(date), Some((issuer, others)), Some(oi)) = (
            parse_any_date(&row[s_date]),
            by_acc.get(&acc),
            offerings.get(&acc).copied(),
        ) else {
            out.bad_filings += 1;
            continue;
        };
        if !seen.insert(acc.clone()) {
            continue;
        }
        let o: Vec<&str> = raw_offering[oi].iter().map(|s| s.as_str()).collect();
        let total_raw = field(&o, o_total);
        let rem_raw = field(&o, o_rem);
        let mut related = people.remove(&acc).unwrap_or_default();
        related.sort_by_key(|p| p.seq);
        out.filings.push(FormD {
            accession: acc,
            file_number: s_file.and_then(|i| some(&row[i])),
            filing_date: date,
            submission_type: row[s_type].trim().to_string(),
            issuer_cik: issuer.cik.filter(|c| *c > 0),
            issuer_name: issuer.name.clone(),
            other_issuers: *others,
            entity_type: issuer.entity_type.clone(),
            entity_type_other: issuer.entity_other.clone(),
            jurisdiction: issuer.jurisdiction.clone(),
            year_of_inc: issuer.year,
            state_or_country: issuer.state.clone(),
            industry_group: some(field(&o, o_ind)),
            investment_fund_type: some(field(&o, o_ift)),
            exemptions: field(&o, o_ex)
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            is_amendment: truthy(field(&o, o_amend)),
            previous_accession: some(field(&o, o_prev)),
            first_sale_date: parse_any_date(field(&o, o_sale)),
            yet_to_occur: truthy(field(&o, o_yet)),
            more_than_one_year: truthy(field(&o, o_more)),
            security_types: types
                .iter()
                .filter(|(_, i)| truthy(field(&o, *i)))
                .map(|(n, _)| n.to_string())
                .collect(),
            minimum_investment: dollars(field(&o, o_min)),
            total_offering: dollars(total_raw),
            total_offering_indefinite: indefinite(total_raw),
            amount_sold: dollars(field(&o, o_sold)),
            remaining: dollars(rem_raw),
            remaining_indefinite: indefinite(rem_raw),
            investors: count(field(&o, o_inv)),
            non_accredited: count(field(&o, o_nonacc)),
            sales_commission: dollars(field(&o, o_comm)),
            finders_fee: dollars(field(&o, o_find)),
            related,
        });
    }
    out.orphan_persons = people.values().map(|v| v.len()).sum();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUB: &str = "ACCESSIONNUMBER\tFILE_NUM\tFILING_DATE\tSIC_CODE\tSCHEMAVERSION\tSUBMISSIONTYPE\tTESTORLIVE\n\
        0000000001-26-000001\t021-100001   \t30-SEP-2026\t\tX0708\tD\tLIVE\n\
        0000000002-26-000002\t021-100001   \t02-OCT-2026\t\tX0708\tD/A\tLIVE\n\
        0000000003-26-000003\t021-100003\t01-OCT-2026\t\tX0708\tD\tTEST\n\
        0000000004-26-000004\t021-100004\t01-OCT-2026\t\tX0708\tD\tLIVE\n\
        0000000005-26-000005\t021-100005\tbad\t\tX0708\tD\tLIVE\n\
        0000000006-08-000006\t021-100006\t2008-01-02 06:01:00\t\tX0603\tD\tLIVE\n";
    const ISS: &str = "ACCESSIONNUMBER\tIS_PRIMARYISSUER_FLAG\tISSUER_SEQ_KEY\tCIK\tENTITYNAME\tSTREET1\tCITY\tSTATEORCOUNTRY\tZIPCODE\tISSUERPHONENUMBER\tJURISDICTIONOFINC\tENTITYTYPE\tENTITYTYPEOTHERDESC\tYEAROFINC_VALUE_ENTERED\n\
        0000000001-26-000001\tNO\t102\t0000000777\tSecond Fund LP\t9 Side St\tTown\tNY\t10001\t555\tDELAWARE\tLimited Partnership\t\t2020\n\
        0000000001-26-000001\tYES\t101\t0000000555\tInvented Ventures LLC\t1 Nowhere St\tSomewhere\tCA\t90001\t555-1234\tDELAWARE\tLimited Liability Company\t\t2023\n\
        0000000002-26-000002\tYES\t101\t0000000555\tInvented Ventures LLC\t1 Nowhere St\tSomewhere\tCA\t90001\t555-1234\tDELAWARE\tLimited Liability Company\t\t2023\n\
        0000000003-26-000003\tYES\t101\t0000000999\tTest Co\tx\ty\tTX\t1\t1\tTEXAS\tCorporation\t\t2019\n\
        0000000004-26-000004\tYES\t101\t0000000888\tNo Offering Inc\tx\ty\tTX\t1\t1\tTEXAS\tCorporation\t\t2019\n\
        0000000005-26-000005\tYES\t101\t0000000444\tBad Date Inc\tx\ty\tTX\t1\t1\tTEXAS\tCorporation\t\t2019\n\
        0000000006-08-000006\tYES\t101\t0000000333\tOld Co\tx\ty\tGA\t1\t1\tGEORGIA\tCorporation\t\t1999\n";
    const OFF: &str = "ACCESSIONNUMBER\tINDUSTRYGROUPTYPE\tINVESTMENTFUNDTYPE\tFEDERALEXEMPTIONS_ITEMS_LIST\tISAMENDMENT\tPREVIOUSACCESSIONNUMBER\tSALE_DATE\tYETTOOCCUR\tMORETHANONEYEAR\tISEQUITYTYPE\tISPOOLEDINVESTMENTFUNDTYPE\tMINIMUMINVESTMENTACCEPTED\tTOTALOFFERINGAMOUNT\tTOTALAMOUNTSOLD\tTOTALREMAINING\tTOTALNUMBERALREADYINVESTED\tNUMBERNONACCREDITEDINVESTORS\tSALESCOMM_DOLLARAMOUNT\tFINDERSFEE_DOLLARAMOUNT\n\
        0000000001-26-000001\tOther Real Estate\t\t06b, 3C, 3C.7\tfalse\t\t2026-09-01\tfalse\ttrue\ttrue\tfalse\t100000\t50000000\t4665000\t45335000\t16\t0\t0\t0\n\
        0000000002-26-000002\tOther Real Estate\t\t06b\ttrue\t0000000001-26-000001\t2026-09-01\tfalse\ttrue\ttrue\tfalse\t100000\tIndefinite\t5000000\tIndefinite\t18\t\t\t12,500\n\
        0000000003-26-000003\tOther\t\t06c\tfalse\t\t\ttrue\tfalse\ttrue\tfalse\t0\t1\t0\t1\t0\t0\t0\t0\n\
        0000000005-26-000005\tOther\t\t06c\tfalse\t\t\ttrue\tfalse\ttrue\tfalse\t0\t1\t0\t1\t0\t0\t0\t0\n\
        0000000006-08-000006\tBanking\t\t06\tfalse\t\t\tfalse\tfalse\ttrue\ttrue\t0\t10000000\t0\t10000000\t0\t0\t0\t0\n";
    const PEOPLE: &str = "ACCESSIONNUMBER\tRELATEDPERSON_SEQ_KEY\tFIRSTNAME\tMIDDLENAME\tLASTNAME\tSTREET1\tCITY\tZIPCODE\tRELATIONSHIP_1\tRELATIONSHIP_2\tRELATIONSHIP_3\tRELATIONSHIPCLARIFICATION\n\
        0000000001-26-000001\t102\tJane\tQ\tDoe\t2 Home Rd\tTown\t10001\tDirector\tPromoter\t\t\n\
        0000000001-26-000001\t101\tJohn\t\tSmith III\t2 Home Rd\tTown\t10001\tExecutive Officer\t\t\tManaging Member\n\
        0000000002-26-000002\t101\tJohn\t\tSmith III\t2 Home Rd\tTown\t10001\tExecutive Officer\t\t\t\n\
        0000000099-26-000099\t101\tNo\t\tFiling\tx\ty\t1\tDirector\t\t\t\n";

    #[test]
    fn reads_filings_with_amounts_persons_and_no_addresses() {
        let r = read_tables(SUB, ISS, OFF, PEOPLE).unwrap();
        assert_eq!(r.test_filings, 1);
        assert_eq!(r.bad_filings, 2, "no offering row, unreadable date");
        assert_eq!(r.orphan_persons, 1);
        assert_eq!(r.filings.len(), 3);
        let f = &r.filings[0];
        assert_eq!(f.accession, "0000000001-26-000001");
        assert_eq!(f.file_number.as_deref(), Some("021-100001"));
        assert_eq!(f.issuer_cik, Some(555), "the primary issuer");
        assert_eq!(f.other_issuers, 1);
        assert_eq!(f.state_or_country.as_deref(), Some("CA"));
        assert_eq!(f.year_of_inc, Some(2023));
        assert_eq!(f.exemptions, ["06b", "3C", "3C.7"]);
        assert_eq!(f.total_offering, Some(50_000_000.0));
        assert_eq!(f.amount_sold, Some(4_665_000.0));
        assert_eq!(f.remaining, Some(45_335_000.0));
        assert_eq!(f.investors, Some(16));
        assert_eq!(f.first_sale_date, Date::from_ymd(2026, 9, 1));
        assert!(f.more_than_one_year && !f.is_amendment);
        assert_eq!(f.security_types, ["equity"]);
        assert_eq!(f.related.len(), 2);
        assert_eq!(f.related[0].name, "John Smith III", "sorted by sequence");
        assert_eq!(
            f.related[0].clarification.as_deref(),
            Some("Managing Member")
        );
        assert_eq!(f.related[1].name, "Jane Q Doe");
        assert_eq!(f.related[1].relationships, ["Director", "Promoter"]);
        // Nothing of an address is carried.
        let debug = format!("{r:?}");
        for addr in ["Nowhere St", "Home Rd", "555-1234", "90001", "Somewhere"] {
            assert!(!debug.contains(addr), "{addr} leaked");
        }
    }

    #[test]
    fn amendments_and_indefinite_amounts() {
        let r = read_tables(SUB, ISS, OFF, PEOPLE).unwrap();
        let a = &r.filings[1];
        assert_eq!(a.submission_type, "D/A");
        assert!(a.is_amendment);
        assert_eq!(
            a.previous_accession.as_deref(),
            Some("0000000001-26-000001")
        );
        assert_eq!(a.file_number, r.filings[0].file_number);
        assert!(a.total_offering_indefinite && a.total_offering.is_none());
        assert!(a.remaining_indefinite);
        assert_eq!(a.sales_commission, None, "blank is unknown, not zero");
        assert_eq!(a.finders_fee, Some(12_500.0));
        let old = &r.filings[2];
        assert_eq!(Some(old.filing_date), Date::from_ymd(2008, 1, 2));
    }

    #[test]
    fn dates_in_both_formats() {
        assert_eq!(parse_any_date("30-SEP-2026"), Date::from_ymd(2026, 9, 30));
        assert_eq!(parse_any_date("2025-01-20"), Date::from_ymd(2025, 1, 20));
        assert_eq!(
            parse_any_date("2008-01-02 06:01:00"),
            Date::from_ymd(2008, 1, 2)
        );
        assert_eq!(parse_any_date(""), None);
        assert_eq!(parse_any_date("2025-13-40"), None);
    }

    #[test]
    fn file_names_and_links() {
        assert_eq!(
            DataSet::parse_file_name("2026q3_d.zip"),
            Some(DataSet {
                year: 2026,
                quarter: 3
            })
        );
        assert_eq!(
            DataSet::parse_file_name("2012q3_d_0.zip").map(|d| d.name()),
            Some("2012q3".to_string())
        );
        assert_eq!(DataSet::parse_file_name("2026q5_d.zip"), None);
        assert_eq!(DataSet::parse_file_name("2026q3_form13f.zip"), None);
        let html = "<a href=\"/files/structureddata/data/form-d-data-sets/2025q4_d.zip\">x</a>\
            <a href=\"/files/datastandardsinnovation/data/form-d-data-sets/2026q3_d.zip\">y</a>\
            <a href=\"/files/x/2012q3_d_0.zip\">z</a><a href=\"/files/Form_D.pdf\">p</a>";
        let l = parse_data_set_links(html);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].0.name(), "2012q3");
        assert!(l[2]
            .1
            .starts_with("https://www.sec.gov/files/datastandardsinnovation/"));
    }

    #[test]
    fn reads_a_zip() {
        let z = crate::zip::tests_support::write(&[
            ("2026Q3_d/FORMDSUBMISSION.tsv", SUB.as_bytes(), true),
            ("2026Q3_d/ISSUERS.tsv", ISS.as_bytes(), true),
            ("2026Q3_d/OFFERING.tsv", OFF.as_bytes(), true),
            ("2026Q3_d/RELATEDPERSONS.tsv", PEOPLE.as_bytes(), false),
        ]);
        assert_eq!(read_data_set(&z).unwrap().filings.len(), 3);
        let missing =
            crate::zip::tests_support::write(&[("FORMDSUBMISSION.tsv", SUB.as_bytes(), true)]);
        assert!(read_data_set(&missing)
            .unwrap_err()
            .0
            .contains("ISSUERS.tsv"));
    }
}
