//! Form D notices of exempt private offerings (migration `0045_form_d`,
//! ADR 0019): load a quarterly data set, and read a company's private raises
//! and the offerings that name an investor as officer, director or promoter.
//!
//! Facts as filed, with the filing as proof; never why. An amendment is a new
//! statement of the same offering (same SEC file number); "as known on a day"
//! is the latest statement filed by then.

use crate::db::{check_schema, StoreError};
use crate::registry::name_key;
use crate::rows::{copy_field, copy_opt as opt, copy_opt_num as optn};
use oe_bulk::form_d::{FormD, ReadFormD};
use postgres::Client;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;

/// Offerings listed on a company page and roles on a person's.
pub const LIST_LIMIT: usize = 50;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FormDLoadReport {
    /// Filings written.
    pub filings: u64,
    /// Filings of the data set that were already in the ledger.
    pub already_loaded: u64,
    pub related_persons: u64,
}

fn array(items: &[String]) -> String {
    if items.is_empty() {
        return "{}".into();
    }
    let inner: Vec<String> = items
        .iter()
        .map(|s| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect();
    copy_field(&format!("{{{}}}", inner.join(",")))
}

fn bool_field(b: bool) -> String {
    b.to_string()
}

/// Loads one data set in one transaction. Filings already in the ledger
/// (a data set read again, or a later one that repeats a filing) are
/// skipped, so a repeat load writes nothing new.
pub fn load_data_set(
    client: &mut Client,
    name: &str,
    url: &str,
    read: &ReadFormD,
) -> Result<FormDLoadReport, StoreError> {
    check_schema(client)?;
    let mut report = FormDLoadReport::default();
    let accessions: Vec<&str> = read.filings.iter().map(|f| f.accession.as_str()).collect();
    let known: HashSet<String> = client
        .query(
            "SELECT accession FROM form_d_filing WHERE accession = ANY($1)",
            &[&accessions],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let new: Vec<&FormD> = read
        .filings
        .iter()
        .filter(|f| !known.contains(&f.accession))
        .collect();
    report.already_loaded = (read.filings.len() - new.len()) as u64;
    let persons: i32 = new.iter().map(|f| f.related.len() as i32).sum();

    let mut tx = client.transaction()?;
    tx.execute(
        "INSERT INTO form_d_data_set (name, url, filings, related_persons, test_filings, bad_filings)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (name) DO UPDATE SET url = $2, filings = form_d_data_set.filings + $3,
             related_persons = form_d_data_set.related_persons + $4, test_filings = $5,
             bad_filings = $6, loaded_at = now()",
        &[
            &name,
            &url,
            &(new.len() as i32),
            &persons,
            &(read.test_filings as i32),
            &(read.bad_filings as i32),
        ],
    )?;
    {
        let mut w = tx.copy_in(
            "COPY form_d_filing (accession, file_number, filed_on, submission_type, issuer_cik,
                 issuer_name, other_issuers, entity_type, entity_type_other, jurisdiction,
                 year_of_inc, region, data_set) FROM STDIN",
        )?;
        for f in &new {
            let line = [
                copy_field(&f.accession),
                opt(f.file_number.as_deref()),
                f.filing_date.to_string(),
                copy_field(&f.submission_type),
                optn(f.issuer_cik),
                copy_field(&f.issuer_name),
                f.other_issuers.to_string(),
                opt(f.entity_type.as_deref()),
                opt(f.entity_type_other.as_deref()),
                opt(f.jurisdiction.as_deref()),
                optn(f.year_of_inc),
                opt(f.state_or_country.as_deref()),
                copy_field(name),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
            report.filings += 1;
        }
        w.finish()?;
    }
    {
        let mut w = tx.copy_in(
            "COPY form_d_offering (accession, industry_group, fund_type, exemptions, is_amendment,
                 previous_accession, first_sale_on, yet_to_occur, more_than_one_year, security_types,
                 minimum_investment, total_offering, total_offering_indefinite, amount_sold,
                 remaining, remaining_indefinite, investors, non_accredited, sales_commission,
                 finders_fee) FROM STDIN",
        )?;
        for f in &new {
            let line = [
                copy_field(&f.accession),
                opt(f.industry_group.as_deref()),
                opt(f.investment_fund_type.as_deref()),
                array(&f.exemptions),
                bool_field(f.is_amendment),
                opt(f.previous_accession.as_deref()),
                optn(f.first_sale_date),
                bool_field(f.yet_to_occur),
                bool_field(f.more_than_one_year),
                array(&f.security_types),
                optn(f.minimum_investment),
                optn(f.total_offering),
                bool_field(f.total_offering_indefinite),
                optn(f.amount_sold),
                optn(f.remaining),
                bool_field(f.remaining_indefinite),
                optn(f.investors),
                optn(f.non_accredited),
                optn(f.sales_commission),
                optn(f.finders_fee),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
        }
        w.finish()?;
    }
    {
        let mut w = tx.copy_in(
            "COPY form_d_related_person (accession, seq, name, relationships, clarification) FROM STDIN",
        )?;
        for f in &new {
            // The data set numbers persons itself; keep them unique per filing.
            let mut used = HashSet::new();
            for (i, p) in f.related.iter().enumerate() {
                let mut seq = if p.seq > 0 { p.seq } else { i as i32 + 1 };
                while !used.insert(seq) {
                    seq += 1000;
                }
                let line = [
                    copy_field(&f.accession),
                    seq.to_string(),
                    copy_field(&p.name),
                    array(&p.relationships),
                    opt(p.clarification.as_deref()),
                ]
                .join("\t");
                w.write_all(line.as_bytes())?;
                w.write_all(b"\n")?;
                report.related_persons += 1;
            }
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(report)
}

/// Data sets loaded, newest last: (name, filings, loaded_at).
pub fn loaded_data_sets(client: &mut Client) -> Result<Vec<(String, i32, String)>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT name, filings, loaded_at::text FROM form_d_data_set ORDER BY name",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect())
}

// ---------------------------------------------------------------------------
// Reads

#[derive(Debug, Clone, PartialEq)]
pub struct RelatedPersonOut {
    pub name: String,
    pub relationships: Vec<String>,
    pub clarification: Option<String>,
    /// The investor the registry tied this name to (rule
    /// `registry.form_d_related@1`), when it did.
    pub investor_id: Option<String>,
}

/// One private offering as last stated by a Form D or D/A.
#[derive(Debug, Clone, PartialEq)]
pub struct PrivateOffering {
    pub accession: String,
    pub url: String,
    pub file_number: Option<String>,
    pub filed_on: String,
    pub first_filed_on: String,
    /// Statements of this offering filed so far (the Form D and its amendments).
    pub statements: i64,
    pub submission_type: String,
    pub issuer_name: String,
    pub entity_type: Option<String>,
    pub industry_group: Option<String>,
    pub fund_type: Option<String>,
    pub exemptions: Vec<String>,
    pub first_sale_on: Option<String>,
    pub total_offering: Option<f64>,
    pub total_offering_indefinite: bool,
    pub amount_sold: Option<f64>,
    pub remaining: Option<f64>,
    pub remaining_indefinite: bool,
    pub investors: Option<i32>,
    pub minimum_investment: Option<f64>,
    pub related: Vec<RelatedPersonOut>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct YearTotal {
    /// Year of the offering's first Form D.
    pub year: i32,
    pub offerings: i64,
    /// Sum of the amounts sold as last stated.
    pub amount_sold: f64,
    /// Sum of the amounts offered, where one number is given.
    pub amount_offered: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PrivateRaises {
    pub cik: i64,
    pub offerings_total: usize,
    pub offerings: Vec<PrivateOffering>,
    pub years: Vec<YearTotal>,
}

fn url_for(cik: i64, accession: &str) -> String {
    oe_edgar::filing_folder_url(cik as u64, &accession.replace('-', ""))
}

/// The private offerings a company (as issuer) filed Form D for, each as last
/// stated on or before `as_of` (a `YYYY-MM-DD` day; `None` = today), newest
/// first, with totals per year. Related persons carry the investor id the
/// registry linked them to.
pub fn company_private_raises(
    client: &mut Client,
    cik: i64,
    as_of: Option<&str>,
) -> Result<PrivateRaises, StoreError> {
    check_schema(client)?;
    let rows = client.query(
        "WITH f AS (
             SELECT x.*, COALESCE(x.file_number, x.accession) AS okey
             FROM form_d_filing x
             WHERE x.issuer_cik = $1 AND ($2::text IS NULL OR x.filed_on <= $2::text::date)
         ), agg AS (
             SELECT okey, min(filed_on) AS first_on, count(*) AS n FROM f GROUP BY okey
         ), latest AS (
             SELECT DISTINCT ON (okey) * FROM f ORDER BY okey, filed_on DESC, accession DESC
         )
         SELECT l.accession, l.file_number, l.filed_on::text, a.first_on::text, a.n,
                l.submission_type, l.issuer_name, l.entity_type,
                o.industry_group, o.fund_type, o.exemptions, o.first_sale_on::text,
                o.total_offering, o.total_offering_indefinite, o.amount_sold, o.remaining,
                o.remaining_indefinite, o.investors, o.minimum_investment
         FROM latest l JOIN agg a USING (okey) JOIN form_d_offering o USING (accession)
         ORDER BY a.first_on DESC, l.accession DESC",
        &[&cik, &as_of],
    )?;
    let mut out = PrivateRaises {
        cik,
        ..Default::default()
    };
    let mut years: BTreeMap<i32, YearTotal> = BTreeMap::new();
    for r in &rows {
        let accession: String = r.get(0);
        let first: String = r.get(3);
        let sold: Option<f64> = r.get(14);
        let total: Option<f64> = r.get(12);
        let indefinite: bool = r.get(13);
        if let Ok(year) = first[..4].parse::<i32>() {
            let y = years.entry(year).or_insert(YearTotal {
                year,
                offerings: 0,
                amount_sold: 0.0,
                amount_offered: 0.0,
            });
            y.offerings += 1;
            y.amount_sold += sold.unwrap_or(0.0);
            if !indefinite {
                y.amount_offered += total.unwrap_or(0.0);
            }
        }
        if out.offerings.len() < LIST_LIMIT {
            out.offerings.push(PrivateOffering {
                url: url_for(cik, &accession),
                accession,
                file_number: r.get(1),
                filed_on: r.get(2),
                first_filed_on: first,
                statements: r.get(4),
                submission_type: r.get(5),
                issuer_name: r.get(6),
                entity_type: r.get(7),
                industry_group: r.get(8),
                fund_type: r.get(9),
                exemptions: r.get(10),
                first_sale_on: r.get(11),
                total_offering: total,
                total_offering_indefinite: indefinite,
                amount_sold: sold,
                remaining: r.get(15),
                remaining_indefinite: r.get(16),
                investors: r.get(17),
                minimum_investment: r.get(18),
                related: Vec::new(),
            });
        }
    }
    out.offerings_total = rows.len();
    out.years = years.into_values().collect();

    let accessions: Vec<String> = out.offerings.iter().map(|o| o.accession.clone()).collect();
    let mut people: HashMap<String, Vec<RelatedPersonOut>> = HashMap::new();
    for r in client.query(
        "SELECT accession, name, relationships, clarification
         FROM form_d_related_person WHERE accession = ANY($1) ORDER BY accession, seq",
        &[&accessions],
    )? {
        let name: String = r.get(1);
        let investor = linked_investor(client, cik, &name)?;
        people
            .entry(r.get(0))
            .or_default()
            .push(RelatedPersonOut {
                name,
                relationships: r.get(2),
                clarification: r.get(3),
                investor_id: investor,
            });
    }
    for o in &mut out.offerings {
        o.related = people.remove(&o.accession).unwrap_or_default();
    }
    Ok(out)
}

fn linked_investor(client: &mut Client, cik: i64, name: &str) -> Result<Option<String>, StoreError> {
    let key = name_key(name);
    if key.is_empty() {
        return Ok(None);
    }
    Ok(client
        .query_opt(
            "SELECT investor_id FROM identity WHERE identity_key = $1",
            &[&format!("fd:{cik}:{key}")],
        )?
        .map(|r| r.get(0)))
}

/// An offering that names an investor as officer, director or promoter.
#[derive(Debug, Clone, PartialEq)]
pub struct FormDRole {
    pub accession: String,
    pub url: String,
    pub issuer_cik: i64,
    pub issuer_name: String,
    pub file_number: Option<String>,
    pub filed_on: String,
    pub name_as_filed: String,
    pub relationships: Vec<String>,
    pub clarification: Option<String>,
    pub total_offering: Option<f64>,
    pub total_offering_indefinite: bool,
    pub amount_sold: Option<f64>,
    pub first_sale_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct InvestorFormD {
    pub total: usize,
    pub roles: Vec<FormDRole>,
}

/// The offerings that name the investor an identity key (`cik:123`) or id
/// (`inv:cik:123`) belongs to, through the registry's `fd:` identities; one
/// row per offering (its latest statement that names the person), newest
/// first.
pub fn investor_form_d(client: &mut Client, key: &str) -> Result<InvestorFormD, StoreError> {
    check_schema(client)?;
    let key: String = match client.query_opt(
        "SELECT investor_id FROM investor_redirect WHERE old_id = $1",
        &[&key],
    )? {
        Some(r) => r.get(0),
        None => key.to_string(),
    };
    let Some(row) = client.query_opt(
        "SELECT investor_id FROM identity WHERE identity_key = $1 OR investor_id = $1 LIMIT 1",
        &[&key],
    )?
    else {
        return Ok(InvestorFormD::default());
    };
    let id: String = row.get(0);
    // identity keys: fd:<issuer CIK>:<name key>
    let mut wanted: HashMap<i64, HashSet<String>> = HashMap::new();
    for r in client.query(
        "SELECT identity_key FROM identity WHERE investor_id = $1 AND identity_key LIKE 'fd:%'",
        &[&id],
    )? {
        let k: String = r.get(0);
        let mut p = k.splitn(3, ':');
        let (Some(_), Some(company), Some(name)) = (p.next(), p.next(), p.next()) else {
            continue;
        };
        if let Ok(company) = company.parse::<i64>() {
            wanted.entry(company).or_default().insert(name.to_string());
        }
    }
    if wanted.is_empty() {
        return Ok(InvestorFormD::default());
    }
    let companies: Vec<i64> = wanted.keys().copied().collect();
    let mut seen: HashSet<(i64, String, String)> = HashSet::new();
    let mut roles: Vec<FormDRole> = Vec::new();
    for r in client.query(
        "SELECT f.accession, f.issuer_cik, f.issuer_name, f.file_number, f.filed_on::text,
                p.name, p.relationships, p.clarification,
                o.total_offering, o.total_offering_indefinite, o.amount_sold, o.first_sale_on::text
         FROM form_d_filing f
         JOIN form_d_related_person p USING (accession)
         JOIN form_d_offering o USING (accession)
         WHERE f.issuer_cik = ANY($1)
         ORDER BY f.filed_on DESC, f.accession DESC",
        &[&companies],
    )? {
        let company: i64 = r.get(1);
        let name: String = r.get(5);
        let nk = name_key(&name);
        if !wanted.get(&company).is_some_and(|s| s.contains(&nk)) {
            continue;
        }
        let accession: String = r.get(0);
        let file_number: Option<String> = r.get(3);
        let offering = file_number.clone().unwrap_or_else(|| accession.clone());
        // Newest statement first: later rows of the same offering are repeats.
        if !seen.insert((company, offering, nk)) {
            continue;
        }
        roles.push(FormDRole {
            url: url_for(company, &accession),
            accession,
            issuer_cik: company,
            issuer_name: r.get(2),
            file_number,
            filed_on: r.get(4),
            name_as_filed: name,
            relationships: r.get(6),
            clarification: r.get(7),
            total_offering: r.get(8),
            total_offering_indefinite: r.get(9),
            amount_sold: r.get(10),
            first_sale_on: r.get(11),
        });
    }
    let total = roles.len();
    roles.truncate(LIST_LIMIT);
    Ok(InvestorFormD { total, roles })
}
