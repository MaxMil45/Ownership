//! Form 13F holdings (migration `0012_13f`, ADR 0012): load a data set, link
//! holdings to companies, rebuild each manager's quarterly positions, and
//! answer "what does this fund hold" and "who holds this company".
//!
//! CUSIPs are read from the data set only in memory: holdings are linked to
//! a company by the issuer name most filers wrote for the same CUSIP issuer
//! (its first six characters), matched against the issuer names of Forms
//! 3/4/5 in the ledger. Only the company's CIK is stored.

use crate::db::{check_schema, StoreError};
use crate::rows::copy_field;
use oe_bulk::f13::{DataSet, Filing13f, Holding, Read13f};
use oe_core::text::name_tokens;
use postgres::Client;
use std::collections::{HashMap, HashSet};
use std::io::Write;

// ---------------------------------------------------------------------------
// Linking holdings to companies

/// Words that do not tell companies apart in 13F and Form 4 names: legal
/// forms and states of incorporation (`/DE/`, `DEL`, `NEW`), share classes
/// written into the name, and joining words.
const NOISE: &[&str] = &[
    "OF",
    "ONT",
    "QUE",
    "ADS",
    "ADRS",
    "NPV",
    "AND",
    "DE",
    "DEL",
    "NEW",
    "MD",
    "NY",
    "PA",
    "NJ",
    "MA",
    "VA",
    "OH",
    "TX",
    "CA",
    "MN",
    "WA",
    "FL",
    "GA",
    "IL",
    "MI",
    "WI",
    "CT",
    "CO",
    "INC",
    "INCORPORATED",
    "CORP",
    "CORPORATION",
    "COMPANY",
    "LTD",
    "LIMITED",
    "PLC",
    "SA",
    "NV",
    "AG",
    "SE",
    "LP",
    "LLC",
    "HOLDING",
    "HOLDINGS",
    "HLDGS",
    "HLDG",
    "GROUP",
    "GRP",
    "CL",
    "CLASS",
    "COM",
    "ORD",
    "SHS",
    "ADR",
    "SPONSORED",
    "SPON",
    "THE",
];

/// Short forms used in 13F names and their long forms in Form 4 names.
const SHORT: &[(&str, &str)] = &[
    ("INTL", "INTERNATIONAL"),
    ("MATLS", "MATERIALS"),
    ("MACHS", "MACHINES"),
    ("PAC", "PACIFIC"),
    ("HLDNGS", "HOLDINGS"),
    ("MANUFAC", "MANUFACTURING"),
    ("MANUFACTURIN", "MANUFACTURING"),
    ("MFG", "MANUFACTURING"),
    ("MATL", "MATERIALS"),
    ("TECHN", "TECHNOLOGIES"),
    ("TECHNOLOG", "TECHNOLOGIES"),
    ("SEMICONDUCTR", "SEMICONDUCTOR"),
    ("CORPORATIO", "CORPORATION"),
    ("TR", "TRUST"),
    ("FD", "FUND"),
    ("FDS", "FUNDS"),
    ("MANAGMT", "MANAGEMENT"),
    ("MGT", "MANAGEMENT"),
    ("SVC", "SERVICES"),
    ("ELEC", "ELECTRIC"),
    ("ENERGI", "ENERGY"),
    ("TECHNOLOGIE", "TECHNOLOGIES"),
    ("TECHNOLOGY", "TECHNOLOGIES"),
    ("TECH", "TECHNOLOGIES"),
    ("SYS", "SYSTEMS"),
    ("SVCS", "SERVICES"),
    ("PHARMACEUTICAL", "PHARMACEUTICALS"),
    ("PHARMACEUTICALS", "PHARMACEUTICALS"),
    ("FINL", "FINANCIAL"),
    ("BANCORPORATION", "BANCORP"),
    ("MGMT", "MANAGEMENT"),
    ("COMMUNICATIONS", "COMMUNICATIONS"),
    ("COMMUNICATION", "COMMUNICATIONS"),
    ("ENTMT", "ENTERTAINMENT"),
    ("PPTYS", "PROPERTIES"),
    ("RLTY", "REALTY"),
    ("BK", "BANK"),
    ("NATL", "NATIONAL"),
    ("AMER", "AMERICA"),
    ("RES", "RESOURCES"),
    ("INDS", "INDUSTRIES"),
    ("MTRS", "MOTORS"),
    ("LABS", "LABORATORIES"),
    ("SOLUTIONS", "SOLUTIONS"),
];

/// A company name reduced to what tells it apart: `BANK OF AMERICA CORP /DE/`
/// and `BANK AMER CORP` both give `AMERICABANK`. Tokens are sorted and
/// joined without spaces, so `UNITEDHEALTH` and `UNITED HEALTH` meet.
/// Empty when nothing is left.
pub fn issuer_key(name: &str) -> String {
    let mut words: Vec<String> = name_tokens(&name.replace('&', " AND "))
        .into_iter()
        .map(|t| {
            SHORT
                .iter()
                .find(|(s, _)| *s == t)
                .map_or(t, |(_, l)| (*l).to_string())
        })
        .filter(|t| !NOISE.contains(&t.as_str()))
        .collect();
    words.sort();
    words.dedup();
    words.concat()
}

/// Issuer names to link 13F holdings with.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct IssuerIndex {
    /// Name key → company CIK, or `None` when the key is ambiguous.
    pub names: HashMap<String, Option<i64>>,
    /// Companies known only from the SEC's ticker list (no Forms 3/4/5).
    pub sec_only: HashSet<i64>,
}

/// A CIK with more tickers than this in the SEC's list is a trust of many
/// funds (iShares Trust, Vanguard funds): linking its name would add up
/// different funds on one company page, so it is left out.
pub const MAX_TICKERS_PER_COMPANY: usize = 3;

/// Issuer name keys from the ledger's Forms 3/4/5, then from the SEC's
/// ticker list (`sec_company`) for names the forms do not have. Forms:
/// when two companies share a key, the one that filed last wins unless both
/// filed within two years of each other (then ambiguous); a renamed or
/// re-incorporated company ("Marvell Technology Group" → "Marvell
/// Technology") keeps its name, and only the new one's insiders still file.
/// The list never overrides a name from the forms, so it cannot undo a link.
pub fn issuer_name_index(client: &mut Client) -> Result<IssuerIndex, StoreError> {
    check_schema(client)?;
    // key -> (cik, last filing day as days since 1970), or None = ambiguous
    let mut best: HashMap<String, Option<(i64, i64)>> = HashMap::new();
    let mut form_ciks: HashSet<i64> = HashSet::new();
    for row in client.query(
        "SELECT i.issuer_cik, i.issuer_name,
                (extract(epoch FROM max(f.accepted_at)) / 86400)::bigint
         FROM ownership_issuer i JOIN filing f USING (accession)
         GROUP BY i.issuer_cik, i.issuer_name",
        &[],
    )? {
        let cik: i64 = row.get(0);
        let last: i64 = row.get(2);
        form_ciks.insert(cik);
        let key = issuer_key(row.get(1));
        if key.len() < 3 {
            continue;
        }
        match best.get_mut(&key) {
            None => {
                best.insert(key, Some((cik, last)));
            }
            Some(slot) => {
                if let Some((c, l)) = *slot {
                    if c == cik {
                        *slot = Some((c, l.max(last)));
                    } else if (l - last).abs() <= 730 {
                        *slot = None;
                    } else if last > l {
                        *slot = Some((cik, last));
                    }
                }
            }
        }
    }
    let mut index = IssuerIndex {
        names: best
            .into_iter()
            .map(|(k, v)| (k, v.map(|(c, _)| c)))
            .collect(),
        sec_only: HashSet::new(),
    };
    // The SEC's list: one current name per company.
    let mut listed: HashMap<String, Option<i64>> = HashMap::new();
    for row in client.query(
        "SELECT cik, min(name) FROM sec_company GROUP BY cik HAVING count(*) <= $1",
        &[&(MAX_TICKERS_PER_COMPANY as i64)],
    )? {
        let cik: i64 = row.get(0);
        let key = issuer_key(row.get(1));
        if key.len() < 3 || index.names.contains_key(&key) {
            continue;
        }
        listed
            .entry(key)
            .and_modify(|v| {
                if *v != Some(cik) {
                    *v = None;
                }
            })
            .or_insert(Some(cik));
    }
    for (key, cik) in listed {
        if let Some(c) = cik {
            if !form_ciks.contains(&c) {
                index.sec_only.insert(c);
            }
        }
        index.names.insert(key, cik);
    }
    Ok(index)
}

/// One CUSIP issuer's names: (issuer part, names written in all, each
/// name key with its count, most written first).
type Ranked<'a> = (&'a str, usize, Vec<(&'a String, usize)>);

/// In the first pass a name must have at least 1 / this share of the names
/// written for a CUSIP issuer to link it (a fifth).
pub const MIN_VOTE_SHARE_INVERSE: usize = 5;

/// The company CIK for each holding, by the CUSIP's issuer part: the names
/// filers wrote for it, most written first, until one names a single
/// company in `index`.
pub fn link_holdings(
    holdings: &[Holding],
    index: &HashMap<String, Option<i64>>,
) -> Vec<Option<i64>> {
    let mut votes: HashMap<&str, HashMap<String, usize>> = HashMap::new();
    for h in holdings {
        if h.cusip.len() < 6 {
            continue;
        }
        *votes
            .entry(&h.cusip[..6])
            .or_default()
            .entry(issuer_key(&h.issuer_name))
            .or_default() += 1;
    }
    // Pass 1: a CUSIP issuer links through a name with at least a fifth of
    // the names written for it (most written first).
    // Pass 2: one still unlinked may use a rarer name, but never a company
    // that another CUSIP issuer already took in pass 1. Without this rule a
    // few filers' mistakes decided for everyone: Shopify's holdings went to
    // Blackstone, whose name some filers wrote against Shopify's CUSIP.
    // Without pass 2, companies whose usual 13F spelling is short
    // ("APPLIED MATLS INC") and whose full name only a few filers write
    // would stay unlinked.
    let mut ranked_of: Vec<Ranked> = votes
        .iter()
        .map(|(issuer, names)| {
            let mut r: Vec<(&String, usize)> = names.iter().map(|(k, n)| (k, *n)).collect();
            r.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            (*issuer, names.values().sum(), r)
        })
        .collect();
    ranked_of.sort_by(|a, b| a.0.cmp(b.0));
    let mut chosen: HashMap<&str, Option<i64>> = HashMap::new();
    let mut taken: HashSet<i64> = HashSet::new();
    for (issuer, total, ranked) in &ranked_of {
        let cik = ranked
            .iter()
            .filter(|(k, n)| k.len() >= 3 && n * MIN_VOTE_SHARE_INVERSE >= *total)
            .find_map(|(k, _)| index.get(*k).copied().flatten());
        if let Some(c) = cik {
            taken.insert(c);
            chosen.insert(issuer, Some(c));
        }
    }
    for (issuer, total, ranked) in &ranked_of {
        if chosen.contains_key(issuer) {
            continue;
        }
        // A company another CUSIP issuer took (its bonds, an older issuer
        // number) is still allowed when at least 1% of the filers wrote its
        // name here (IBM's full name: 2%; Blackstone on Shopify's CUSIP: 0.1%).
        let cik = ranked
            .iter()
            .filter(|(k, _)| k.len() >= 3)
            .filter_map(|(k, n)| index.get(*k).copied().flatten().map(|c| (c, *n)))
            .find(|(c, n)| !taken.contains(c) || n * 100 >= *total)
            .map(|(c, _)| c);
        chosen.insert(issuer, cik);
    }
    holdings
        .iter()
        .map(|h| {
            h.cusip
                .get(..6)
                .and_then(|i| chosen.get(i).copied().flatten())
        })
        .collect()
}

/// The same security across one manager's quarters.
pub fn security_key(h: &Holding, issuer_cik: Option<i64>) -> String {
    let class = name_tokens(&h.class_title).join(" ");
    let pc = h.put_call.as_deref().unwrap_or("");
    match issuer_cik {
        Some(c) => format!("c{c}|{class}|{pc}|{}", h.share_type),
        None => format!(
            "n{}|{class}|{pc}|{}",
            issuer_key(&h.issuer_name),
            h.share_type
        ),
    }
}

// ---------------------------------------------------------------------------
// Loading

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct F13LoadReport {
    /// The data set was loaded before: nothing written.
    pub already_loaded: bool,
    pub filings: u64,
    pub holdings: u64,
    pub linked: u64,
}

fn opt(v: Option<&str>) -> String {
    v.map_or_else(|| "\\N".to_string(), copy_field)
}

fn optn<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "\\N".to_string(), |x| x.to_string())
}

/// Loads one data set in one transaction. Filings already in the ledger
/// (from an overlapping data set) are skipped with their holdings.
pub fn load_data_set(
    client: &mut Client,
    ds: &DataSet,
    url: &str,
    read: &Read13f,
    links: &[Option<i64>],
    sec_only: &HashSet<i64>,
) -> Result<F13LoadReport, StoreError> {
    check_schema(client)?;
    let mut report = F13LoadReport::default();
    let done: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM f13_data_set WHERE name = $1)",
            &[&ds.name],
        )?
        .get(0);
    if done {
        report.already_loaded = true;
        return Ok(report);
    }
    let accessions: Vec<&str> = read.filings.iter().map(|f| f.accession.as_str()).collect();
    let known: HashSet<String> = client
        .query(
            "SELECT accession FROM f13_filing WHERE accession = ANY($1)",
            &[&accessions],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let new: Vec<&Filing13f> = read
        .filings
        .iter()
        .filter(|f| !known.contains(&f.accession))
        .collect();
    let new_set: HashSet<&str> = new.iter().map(|f| f.accession.as_str()).collect();

    let mut tx = client.transaction()?;
    let linked = links.iter().filter(|l| l.is_some()).count() as i32;
    tx.execute(
        "INSERT INTO f13_data_set (name, url, starts_on, ends_on, filings, holdings, linked_holdings)
         VALUES ($1, $2, $3::text::date, $4::text::date, $5, $6, $7)",
        &[
            &ds.name,
            &url,
            &ds.start.to_string(),
            &ds.end.to_string(),
            &(new.len() as i32),
            &(read.holdings.len() as i32),
            &linked,
        ],
    )?;
    {
        let mut w = tx.copy_in(
            "COPY f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type,
                 report_type, is_amendment, amendment_no, amendment_type, entry_total, value_total, data_set)
             FROM STDIN",
        )?;
        for f in &new {
            let line = [
                copy_field(&f.accession),
                f.filer_cik.to_string(),
                copy_field(&f.filer_name),
                f.period.to_string(),
                f.filed_on.to_string(),
                copy_field(&f.submission_type),
                copy_field(&f.report_type),
                f.is_amendment.to_string(),
                optn(f.amendment_no),
                opt(f.amendment_type.as_deref()),
                optn(f.entry_total),
                optn(f.value_total),
                copy_field(&ds.name),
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
            "COPY f13_holding (accession, line, issuer_cik, issuer_name, class_title, figi, put_call,
                 share_type, shares, value_usd, security_key) FROM STDIN",
        )?;
        let mut line_of: HashMap<&str, i32> = HashMap::new();
        for (h, link) in read.holdings.iter().zip(links) {
            if !new_set.contains(h.accession.as_str()) {
                continue;
            }
            let n = line_of.entry(h.accession.as_str()).or_insert(0);
            *n += 1;
            let line = [
                copy_field(&h.accession),
                n.to_string(),
                optn(*link),
                copy_field(&h.issuer_name),
                copy_field(&h.class_title),
                opt(h.figi.as_deref()),
                opt(h.put_call.as_deref()),
                copy_field(&h.share_type),
                h.shares.to_string(),
                h.value.to_string(),
                copy_field(&security_key(h, *link)),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
            report.holdings += 1;
            if link.is_some() {
                report.linked += 1;
            }
        }
        w.finish()?;
    }
    write_links(&mut tx, read, links, sec_only, &new_set)?;
    tx.commit()?;
    Ok(report)
}

/// The link rows of the holdings whose accession is in `only`, numbered as
/// on load (in reading order, per accession).
fn write_links(
    tx: &mut postgres::Transaction,
    read: &Read13f,
    links: &[Option<i64>],
    sec_only: &HashSet<i64>,
    only: &HashSet<&str>,
) -> Result<u64, StoreError> {
    let mut w = tx.copy_in(
        "COPY f13_holding_link (accession, line, issuer_cik, security_key, linked_by) FROM STDIN",
    )?;
    let mut line_of: HashMap<&str, i32> = HashMap::new();
    let mut linked = 0u64;
    for (h, link) in read.holdings.iter().zip(links) {
        if !only.contains(h.accession.as_str()) {
            continue;
        }
        let n = line_of.entry(h.accession.as_str()).or_insert(0);
        *n += 1;
        let by = link.map(|c| {
            if sec_only.contains(&c) {
                "sec_list"
            } else {
                "forms345"
            }
        });
        if link.is_some() {
            linked += 1;
        }
        let line = [
            copy_field(&h.accession),
            n.to_string(),
            optn(*link),
            copy_field(&security_key(h, *link)),
            opt(by),
        ]
        .join("\t");
        w.write_all(line.as_bytes())?;
        w.write_all(b"\n")?;
    }
    w.finish()?;
    Ok(linked)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct F13RelinkReport {
    pub holdings: u64,
    pub linked: u64,
    pub by_sec_list: u64,
}

/// Replaces the links of one loaded data set's holdings (`read` is the same
/// zip read again). The holdings themselves are not touched.
pub fn relink_data_set(
    client: &mut Client,
    ds: &DataSet,
    read: &Read13f,
    links: &[Option<i64>],
    sec_only: &HashSet<i64>,
) -> Result<F13RelinkReport, StoreError> {
    check_schema(client)?;
    let mine: HashSet<String> = client
        .query(
            "SELECT accession FROM f13_filing WHERE data_set = $1",
            &[&ds.name],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let only: HashSet<&str> = mine.iter().map(String::as_str).collect();
    let mut tx = client.transaction()?;
    tx.execute(
        "DELETE FROM f13_holding_link l USING f13_filing f
         WHERE f.accession = l.accession AND f.data_set = $1",
        &[&ds.name],
    )?;
    let linked = write_links(&mut tx, read, links, sec_only, &only)?;
    let r = tx.query_one(
        "SELECT count(*), count(*) FILTER (WHERE l.linked_by = 'sec_list')
         FROM f13_holding_link l JOIN f13_filing f USING (accession) WHERE f.data_set = $1",
        &[&ds.name],
    )?;
    tx.commit()?;
    Ok(F13RelinkReport {
        holdings: r.get::<_, i64>(0) as u64,
        linked,
        by_sec_list: r.get::<_, i64>(1) as u64,
    })
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct F13BuildReport {
    pub positions: u64,
    /// Values filed in the wrong unit and put right.
    pub rescaled: u64,
    pub managers: u64,
    pub periods: u64,
}

/// Rebuilds the derived positions, managers and periods from every filing.
pub fn rebuild_positions(client: &mut Client) -> Result<F13BuildReport, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.batch_execute(
        "TRUNCATE f13_position, f13_manager, f13_period;
         CREATE TEMP TABLE f13_effective ON COMMIT DROP AS
         WITH reports AS (
             SELECT accession, filer_cik, period, filed_on, is_amendment, amendment_type
             FROM f13_filing WHERE report_type <> '13F NOTICE'
         ), base AS (
             SELECT DISTINCT ON (filer_cik, period) accession, filer_cik, period, filed_on
             FROM reports
             WHERE NOT is_amendment OR coalesce(amendment_type, '') <> 'NEW HOLDINGS'
             ORDER BY filer_cik, period, filed_on DESC, accession DESC
         )
         SELECT b.accession, b.filer_cik, b.period, b.filed_on, b.accession AS base FROM base b
         UNION ALL
         SELECT r.accession, r.filer_cik, r.period, r.filed_on, b.accession
         FROM reports r JOIN base b USING (filer_cik, period)
         WHERE r.is_amendment AND r.amendment_type = 'NEW HOLDINGS'
           AND (r.filed_on, r.accession) > (b.filed_on, b.accession);
         INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title,
                                   put_call, share_type, shares, value_usd, filed_on, accession)
         SELECT e.filer_cik, e.period, l.security_key, max(l.issuer_cik), min(h.issuer_name),
                min(h.class_title), min(h.put_call), min(h.share_type), sum(h.shares), sum(h.value_usd),
                max(e.filed_on), min(e.base)
         FROM f13_effective e
         JOIN f13_holding h USING (accession)
         JOIN f13_holding_link l ON l.accession = h.accession AND l.line = h.line
         GROUP BY e.filer_cik, e.period, l.security_key;
         ANALYZE f13_position;
         -- A value a thousand times too small (or large) against what the
         -- other managers wrote for the same security that quarter was filed
         -- in the wrong unit: put right and marked.
         CREATE TEMP TABLE f13_price ON COMMIT DROP AS
         SELECT split_part(security_key, '|', 1) AS issuer, period,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY value_usd / shares) AS median
         FROM f13_position
         WHERE share_type = 'SH' AND put_call IS NULL AND shares > 0 AND value_usd > 0
         GROUP BY 1, 2 HAVING count(*) >= 5;
         ALTER TABLE f13_price ADD PRIMARY KEY (issuer, period);
         ANALYZE f13_price;
         UPDATE f13_position p
         SET value_usd = p.value_usd * CASE WHEN p.value_usd / p.shares < pr.median THEN 1000 ELSE 0.001 END,
             value_scaled = CASE WHEN p.value_usd / p.shares < pr.median THEN 3 ELSE -3 END
         FROM f13_price pr
         WHERE split_part(p.security_key, '|', 1) = pr.issuer AND p.period = pr.period
           AND p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
           AND pr.median > 0
           AND ((p.value_usd / p.shares BETWEEN pr.median / 3000 AND pr.median / 300)
             OR (p.value_usd / p.shares BETWEEN pr.median * 300 AND pr.median * 3000));
         INSERT INTO f13_period (period, managers, positions, value_usd)
         SELECT period, count(DISTINCT filer_cik), count(*), sum(value_usd)
         FROM f13_position GROUP BY period;
         INSERT INTO f13_manager (filer_cik, name, first_period, latest_period, latest_filed_on, positions, value_usd)
         WITH per AS (
             SELECT filer_cik, period, count(*) AS n, sum(value_usd) AS v
             FROM f13_position GROUP BY filer_cik, period
         ), latest AS (
             SELECT DISTINCT ON (filer_cik) filer_cik, period, n, v FROM per ORDER BY filer_cik, period DESC
         ), names AS (
             SELECT filer_cik, (array_agg(filer_name ORDER BY filed_on DESC, accession DESC))[1] AS name,
                    min(period) AS first_period, max(period) AS last_period, max(filed_on) AS filed_on
             FROM f13_filing GROUP BY filer_cik
         )
         SELECT n.filer_cik, n.name, n.first_period, coalesce(l.period, n.last_period), n.filed_on,
                coalesce(l.n, 0), coalesce(l.v, 0)
         FROM names n LEFT JOIN latest l USING (filer_cik);
         ANALYZE f13_position;",
    )?;
    let count = |tx: &mut postgres::Transaction, t: &str| -> Result<u64, StoreError> {
        Ok(tx
            .query_one(&format!("SELECT count(*) FROM {t}"), &[])?
            .get::<_, i64>(0) as u64)
    };
    let report = F13BuildReport {
        positions: count(&mut tx, "f13_position")?,
        rescaled: tx
            .query_one(
                "SELECT count(*) FROM f13_position WHERE value_scaled <> 0",
                &[],
            )?
            .get::<_, i64>(0) as u64,
        managers: count(&mut tx, "f13_manager")?,
        periods: count(&mut tx, "f13_period")?,
    };
    tx.commit()?;
    Ok(report)
}

// ---------------------------------------------------------------------------
// Reading

/// The quarters with holdings: (period, managers, positions, value), newest
/// first.
pub fn f13_periods(client: &mut Client) -> Result<Vec<(String, i32, i32, f64)>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT period::text, managers, positions, value_usd FROM f13_period ORDER BY period DESC",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect())
}

/// The newest quarter that most managers have reported (at least half as
/// many as the best-covered quarter): the newest data set may still be
/// arriving.
pub fn latest_complete_period(client: &mut Client) -> Result<Option<String>, StoreError> {
    let periods = f13_periods(client)?;
    let most = periods.iter().map(|p| p.1).max().unwrap_or(0);
    Ok(periods.into_iter().find(|p| p.1 * 2 >= most).map(|p| p.0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PositionRow {
    pub issuer_cik: Option<i64>,
    pub issuer_name: String,
    pub class_title: String,
    pub put_call: Option<String>,
    pub share_type: String,
    pub shares: f64,
    pub value_usd: f64,
    /// In the manager's previous quarter; `None` = not held then.
    pub prev_shares: Option<f64>,
    pub prev_value_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManagerHoldings {
    pub filer_cik: i64,
    pub name: String,
    pub period: String,
    pub prev_period: Option<String>,
    pub filed_on: String,
    pub accession: String,
    pub positions: i64,
    pub value_usd: f64,
    pub periods: Vec<(String, i64, f64)>,
    /// Largest first, then the ones sold out (held last quarter, not now).
    pub rows: Vec<PositionRow>,
}

/// A manager's holdings in `period` (default: their latest), largest
/// first, at most `limit`, each against their previous quarter; then up to
/// `limit` positions sold out since.
pub fn manager_holdings(
    client: &mut Client,
    filer_cik: i64,
    period: Option<&str>,
    limit: i64,
) -> Result<Option<ManagerHoldings>, StoreError> {
    check_schema(client)?;
    let Some(m) = client.query_opt(
        "SELECT name FROM f13_manager WHERE filer_cik = $1",
        &[&filer_cik],
    )?
    else {
        return Ok(None);
    };
    let name: String = m.get(0);
    let periods: Vec<(String, i64, f64)> = client
        .query(
            "SELECT period::text, count(*), sum(value_usd) FROM f13_position WHERE filer_cik = $1
             GROUP BY period ORDER BY period DESC",
            &[&filer_cik],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let chosen = match period {
        Some(p) => periods.iter().find(|x| x.0 == p),
        None => periods.first(),
    };
    let Some((period, positions, value)) = chosen.cloned() else {
        return Ok(None);
    };
    let prev = periods.iter().find(|x| x.0 < period).map(|x| x.0.clone());
    let head = client.query_one(
        "SELECT max(filed_on)::text, min(accession) FROM f13_position WHERE filer_cik = $1 AND period = $2::text::date",
        &[&filer_cik, &period],
    )?;
    let row = |r: &postgres::Row| PositionRow {
        issuer_cik: r.get(0),
        issuer_name: r.get(1),
        class_title: r.get(2),
        put_call: r.get(3),
        share_type: r.get(4),
        shares: r.get(5),
        value_usd: r.get(6),
        prev_shares: r.get(7),
        prev_value_usd: r.get(8),
    };
    let mut rows: Vec<PositionRow> = client
        .query(
            "SELECT p.issuer_cik, p.issuer_name, p.class_title, p.put_call, p.share_type, p.shares, p.value_usd,
                    q.shares, q.value_usd
             FROM f13_position p
             LEFT JOIN f13_position q ON q.filer_cik = p.filer_cik AND q.period = $3::text::date
                                     AND q.security_key = p.security_key
             WHERE p.filer_cik = $1 AND p.period = $2::text::date
             ORDER BY p.value_usd DESC, p.security_key LIMIT $4",
            &[&filer_cik, &period, &prev.clone().unwrap_or_default(), &limit],
        )?
        .iter()
        .map(row)
        .collect();
    if let Some(prev) = &prev {
        rows.extend(
            client
                .query(
                    "SELECT q.issuer_cik, q.issuer_name, q.class_title, q.put_call, q.share_type, 0::float8, 0::float8,
                            q.shares, q.value_usd
                     FROM f13_position q
                     WHERE q.filer_cik = $1 AND q.period = $3::text::date
                       AND NOT EXISTS (SELECT 1 FROM f13_position p WHERE p.filer_cik = q.filer_cik
                                       AND p.period = $2::text::date AND p.security_key = q.security_key)
                     ORDER BY q.value_usd DESC, q.security_key LIMIT $4",
                    &[&filer_cik, &period, prev, &limit],
                )?
                .iter()
                .map(row),
        );
    }
    Ok(Some(ManagerHoldings {
        filer_cik,
        name,
        period,
        prev_period: prev,
        filed_on: head.get(0),
        accession: head.get(1),
        positions,
        value_usd: value,
        periods,
        rows,
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub struct HolderRow {
    pub filer_cik: i64,
    pub name: String,
    pub shares: f64,
    pub value_usd: f64,
    pub prev_shares: Option<f64>,
    pub filed_on: String,
    pub accession: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyHolders {
    pub issuer_cik: i64,
    pub period: String,
    pub prev_period: Option<String>,
    pub holders: i64,
    pub shares: f64,
    pub value_usd: f64,
    /// Every quarter: (period, holders, shares, value), oldest first.
    pub history: Vec<(String, i64, f64, f64)>,
    /// Largest holders first (shares, not options), at most `limit`.
    pub rows: Vec<HolderRow>,
    /// Managers that held it last quarter and not now: how many.
    pub sold_out: i64,
    /// Managers that hold it now and did not last quarter: how many.
    pub new_holders: i64,
}

/// Who held a company's shares at a quarter end (default: the latest
/// complete quarter), summed over its share classes, options left out.
pub fn company_holders(
    client: &mut Client,
    issuer_cik: i64,
    period: Option<&str>,
    limit: i64,
) -> Result<Option<CompanyHolders>, StoreError> {
    check_schema(client)?;
    let history: Vec<(String, i64, f64, f64)> = client
        .query(
            "SELECT period::text, count(DISTINCT filer_cik), sum(shares), sum(value_usd)
             FROM f13_position
             WHERE issuer_cik = $1 AND put_call IS NULL AND share_type = 'SH'
             GROUP BY period ORDER BY period",
            &[&issuer_cik],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect();
    if history.is_empty() {
        return Ok(None);
    }
    let period = match period {
        Some(p) => p.to_string(),
        None => match latest_complete_period(client)? {
            Some(p) if history.iter().any(|h| h.0 == p) => p,
            _ => history.last().map(|h| h.0.clone()).unwrap_or_default(),
        },
    };
    let Some(now) = history.iter().find(|h| h.0 == period).cloned() else {
        return Ok(None);
    };
    let prev = history
        .iter()
        .rev()
        .find(|h| h.0 < period)
        .map(|h| h.0.clone());
    let p_prev = prev.clone().unwrap_or_default();
    let rows = client
        .query(
            "WITH now AS (
                 SELECT p.filer_cik, sum(p.shares) AS shares, sum(p.value_usd) AS value,
                        max(p.filed_on)::text AS filed_on, min(p.accession) AS accession
                 FROM f13_position p
                 WHERE p.issuer_cik = $1 AND p.period = $2::text::date AND p.put_call IS NULL AND p.share_type = 'SH'
                 GROUP BY p.filer_cik
             ), before AS (
                 SELECT q.filer_cik, sum(q.shares) AS shares
                 FROM f13_position q
                 WHERE q.issuer_cik = $1 AND q.period = $3::text::date AND q.put_call IS NULL AND q.share_type = 'SH'
                 GROUP BY q.filer_cik
             )
             SELECT n.filer_cik, m.name, n.shares, n.value, b.shares, n.filed_on, n.accession
             FROM now n JOIN f13_manager m USING (filer_cik) LEFT JOIN before b USING (filer_cik)
             ORDER BY n.shares DESC, n.filer_cik LIMIT $4",
            &[&issuer_cik, &period, &p_prev, &limit],
        )?
        .iter()
        .map(|r| HolderRow {
            filer_cik: r.get(0),
            name: r.get(1),
            shares: r.get(2),
            value_usd: r.get(3),
            prev_shares: r.get(4),
            filed_on: r.get(5),
            accession: r.get(6),
        })
        .collect();
    let (new_holders, sold_out) = if prev.is_some() {
        let r = client.query_one(
            "WITH a AS (SELECT DISTINCT filer_cik FROM f13_position WHERE issuer_cik = $1 AND period = $2::text::date
                          AND put_call IS NULL AND share_type = 'SH'),
                  b AS (SELECT DISTINCT filer_cik FROM f13_position WHERE issuer_cik = $1 AND period = $3::text::date
                          AND put_call IS NULL AND share_type = 'SH')
             SELECT (SELECT count(*) FROM a WHERE filer_cik NOT IN (SELECT filer_cik FROM b)),
                    (SELECT count(*) FROM b WHERE filer_cik NOT IN (SELECT filer_cik FROM a))",
            &[&issuer_cik, &period, &p_prev],
        )?;
        (r.get(0), r.get(1))
    } else {
        (0, 0)
    };
    Ok(Some(CompanyHolders {
        issuer_cik,
        period,
        prev_period: prev,
        holders: now.1,
        shares: now.2,
        value_usd: now.3,
        history,
        rows,
        sold_out,
        new_holders,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(cusip: &str, name: &str) -> Holding {
        Holding {
            accession: "a".into(),
            cusip: cusip.into(),
            issuer_name: name.into(),
            class_title: "COM".into(),
            figi: None,
            put_call: None,
            share_type: "SH".into(),
            shares: 1.0,
            value: 1.0,
            voting_sole: 0.0,
            voting_shared: 0.0,
            voting_none: 0.0,
            rows: 1,
        }
    }

    #[test]
    fn issuer_keys_meet_across_spellings() {
        assert_eq!(
            issuer_key("BANK OF AMERICA CORP /DE/"),
            issuer_key("BANK AMER CORP")
        );
        assert_eq!(
            issuer_key("Procter & Gamble Co"),
            issuer_key("PROCTER AND GAMBLE CO")
        );
        assert_eq!(
            issuer_key("BERKSHIRE HATHAWAY INC DEL"),
            issuer_key("Berkshire Hathaway Inc")
        );
        assert_eq!(
            issuer_key("UNITEDHEALTH GROUP INC"),
            issuer_key("UnitedHealth Group Incorporated")
        );
        assert_eq!(issuer_key("Apple Inc."), "APPLE");
        assert_ne!(
            issuer_key("APPLE HOSPITALITY REIT INC"),
            issuer_key("APPLE INC")
        );
        assert_eq!(issuer_key("THE CO INC"), "");
    }

    #[test]
    fn a_name_few_filers_wrote_does_not_link_the_cusip() {
        let names: HashMap<String, Option<i64>> = [(issuer_key("Blackstone Inc"), Some(1393818))]
            .into_iter()
            .collect();
        let mut hs: Vec<Holding> = (0..500)
            .map(|_| holding("82509L107", "SHOPIFY INC"))
            .collect();
        hs.push(holding("82509L107", "BLACKSTONE INC"));
        hs.push(holding("82509L107", "BLACKSTONE INC"));
        hs.extend((0..30).map(|_| holding("09260D107", "BLACKSTONE INC")));
        let links = link_holdings(&hs, &names);
        assert!(
            links[..502].iter().all(|l| l.is_none()),
            "Blackstone is taken by its own CUSIP"
        );
        assert!(links[502..].iter().all(|l| *l == Some(1393818)));
        // A rarer full name links a company no other CUSIP took.
        let names2: HashMap<String, Option<i64>> =
            [(issuer_key("Applied Materials Inc"), Some(6951))]
                .into_iter()
                .collect();
        let mut hs: Vec<Holding> = (0..40)
            .map(|_| holding("038222105", "APPLIED MATLZ INC"))
            .collect();
        hs.push(holding("038222105", "APPLIED MATERIALS INC"));
        assert!(link_holdings(&hs, &names2).iter().all(|l| *l == Some(6951)));
        // With a fifth of the votes it may.
        let mut hs: Vec<Holding> = (0..8)
            .map(|_| holding("09260D107", "BLACKSTONE GROUP"))
            .collect();
        hs.extend((0..2).map(|_| holding("09260D107", "BLACKSTONE INC")));
        assert!(link_holdings(&hs, &names)
            .iter()
            .all(|l| *l == Some(1393818)));
    }

    #[test]
    fn holdings_link_by_the_name_most_filers_wrote() {
        let names: HashMap<String, Option<i64>> = [
            (issuer_key("Apple Inc"), Some(320193)),
            (issuer_key("Same Name Corp"), None),
        ]
        .into_iter()
        .collect();
        let hs = vec![
            holding("037833100", "APPLE INC"),
            holding("037833100", "APPLE COMPUTER"),
            holding("037833AB6", "APPL INC NOTE"),
            holding("999999109", "SAME NAME CORP"),
            holding("12", "SHORT"),
        ];
        let links = link_holdings(&hs, &names);
        assert_eq!(
            links,
            [Some(320193), Some(320193), Some(320193), None, None]
        );
        assert_eq!(security_key(&hs[0], links[0]), "c320193|COM||SH");
        assert_eq!(security_key(&hs[3], None), "nNAMESAME|COM||SH");
    }
}
