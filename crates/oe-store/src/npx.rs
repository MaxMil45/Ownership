//! Form N-PX in the store (ADR 0021): how funds and 13F managers voted, on
//! the companies we can link. A company is found by the CUSIP's issuer part
//! voting over the names filers wrote (as for 13F), and the chosen company
//! must also agree with one of those names word for word
//! ([`crate::washington::name_link`]): unlinked is better than wrong. CUSIPs
//! are used in memory only. Funds and institutional managers are never added
//! together.

use crate::db::{check_schema, StoreError};
use crate::f13::{issuer_key, MIN_VOTE_SHARE_INVERSE};
use crate::rows::copy_field;
use crate::washington::{name_link, strict_words, NameBook, NameLink};
use oe_bulk::npx::{FilerKind, NpxFiling, Shares, CATEGORIES, CAT_DIRECTORS, CAT_SAY_ON_PAY};
use oe_core::Date;
use postgres::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;

/// How many filings wrote each (CUSIP, issuer name); the CUSIP is empty for
/// rows that gave none.
pub type SecurityNames = HashMap<(String, String), u32>;

/// Adds one filing's securities (each once) to the counts.
pub fn count_securities(names: &mut SecurityNames, f: &NpxFiling) {
    let seen: HashSet<(&str, &str)> = f
        .rows
        .iter()
        .map(|r| (r.cusip.as_str(), r.issuer_name.as_str()))
        .collect();
    for (c, n) in seen {
        *names.entry((c.to_string(), n.to_string())).or_default() += 1;
    }
}

/// A security the vote over names found a company for, which no full name
/// confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The name written most.
    pub name: String,
    /// Filings naming this security.
    pub filings: u32,
    pub cik: i64,
}

#[derive(Debug, Default)]
pub struct NpxLinks {
    by_issuer: HashMap<String, i64>,
    /// Names written beside a linked CUSIP that look like another firm's.
    strangers: HashSet<(String, String)>,
    by_name: HashMap<String, i64>,
    pub refused: Vec<Refused>,
}

impl NpxLinks {
    pub fn company(&self, cusip: &str, name: &str) -> Option<i64> {
        match cusip.get(..6) {
            Some(i) => {
                let cik = self.by_issuer.get(i).copied()?;
                let stranger = !self.strangers.is_empty()
                    && self.strangers.contains(&(i.to_string(), name.to_string()));
                (!stranger).then_some(cik)
            }
            None => self.by_name.get(name).copied(),
        }
    }
}

/// The name as written, and, when it differs, with dots and slashes read as
/// spaces (`Amazon.com` is the SEC's `AMAZON COM`, `A/S` its `A S`).
fn spellings(name: &str) -> Vec<String> {
    let mut out = vec![name.to_string()];
    if name.contains(['.', '/']) {
        out.push(name.replace(['.', '/'], " "));
    }
    out
}

/// The company the 13F name key finds for this name.
fn keyed(book: &NameBook, name: &str) -> Option<(String, i64)> {
    spellings(name).iter().find_map(|v| {
        let key = issuer_key(v);
        if key.len() < 2 {
            return None;
        }
        book.keys.get(&key).copied().flatten().map(|c| (key, c))
    })
}

/// Whether the name is word for word one of the names the company has used
/// (only a legal ending may differ; "Group" or "Holdings" must be there on
/// both sides). One exception: a listed company named `<name> Holdings` that
/// took over from a company of exactly that name (`every` holds all companies'
/// names), as ExxonMobil Holdings did from Exxon Mobil.
///
/// For a `foreign` CUSIP an old name counts only for a widely held company and
/// a name of two words or more: a one-word or little-known former name
/// (`Discovery`, `Indus Holdings`) may be an unrelated firm's today.
fn confirms(book: &NameBook, every: &HashSet<&str>, cik: i64, name: &str, foreign: bool) -> bool {
    let Some(names) = book.full_names.get(&cik) else {
        return false;
    };
    spellings(name).iter().any(|v| {
        let parts = strict_words(v, false);
        let words = parts.concat();
        let present = |w: &str| book.present.get(&cik).is_some_and(|n| n.contains(w));
        // Endings the SEC's name has and filers leave out or shorten.
        if SEC_ENDINGS.iter().any(|e| present(&format!("{words}{e}")))
            || surname_first(&parts).iter().any(|w| present(w))
        {
            return true;
        }
        let used = names.contains(&words)
            || (book.active.contains(&cik)
                && every.contains(words.as_str())
                && names.contains(&format!("{words}HOLDINGS")));
        used && (!foreign
            || present(&words)
            || (parts.len() >= 2 && book.widely_held.contains(&cik)))
    })
}

/// `X plc` is also `X CORP PUBLIC LTD CO`, `X AG` `X AKTIENGESELLSCHAFT`,
/// `X, Inc.` `X, Inc. / Delaware`.
const SEC_ENDINGS: [&str; 6] = [
    "PUBLIC",
    "CORPPUBLIC",
    "AKTIENGESELLSCHAFT",
    "CORPOYJ",
    "INCDELAWARE",
    "CORPDELAWARE",
];

/// The SEC's way of writing a company named after a person with initials:
/// `J.B. Hunt Transport` is `HUNT J B TRANSPORT`.
fn surname_first(words: &[String]) -> Vec<String> {
    (1..words.len().min(4))
        // A surname, not another initial (`T.K.` is not `K T`).
        .filter(|&i| words[i].len() >= 3 && words[..i].iter().any(|w| w.len() == 1))
        .map(|i| {
            let mut moved = words.to_vec();
            moved[..=i].rotate_right(1);
            moved.concat()
        })
        .collect()
}

/// Full names that exactly one company has ever used.
fn sole_names(book: &NameBook) -> HashMap<&str, i64> {
    let mut owners: HashMap<&str, Option<i64>> = HashMap::new();
    for (&cik, names) in &book.full_names {
        for n in names {
            owners
                .entry(n.as_str())
                .and_modify(|o| {
                    if *o != Some(cik) {
                        *o = None;
                    }
                })
                .or_insert(Some(cik));
        }
    }
    owners
        .into_iter()
        .filter_map(|(n, o)| o.map(|c| (n, c)))
        .collect()
}

/// For a name the 13F key index does not know at all (it leaves out some REITs
/// and bank holding companies as if they were fund trusts): the one listed
/// company whose present name is word for word this one, two words or more.
fn named_outright(book: &NameBook, sole: &HashMap<&str, i64>, name: &str) -> Option<i64> {
    if book.keys.contains_key(&issuer_key(name)) {
        return None;
    }
    let parts = strict_words(name, false);
    if parts.len() < 2 {
        return None;
    }
    let words = parts.concat();
    let cik = *sole.get(words.as_str())?;
    (book.active.contains(&cik) && book.present.get(&cik).is_some_and(|n| n.contains(&words)))
        .then_some(cik)
}

/// Words too common to show that two names mean the same firm.
const COMMON_WORDS: [&str; 24] = [
    "THE",
    "OF",
    "AND",
    "INC",
    "CORP",
    "CORPORATION",
    "CO",
    "COMPANY",
    "LTD",
    "LIMITED",
    "PLC",
    "HOLDINGS",
    "HOLDING",
    "GROUP",
    "INTERNATIONAL",
    "FINANCIAL",
    "BANCORP",
    "BANK",
    "ENERGY",
    "THERAPEUTICS",
    "TECHNOLOGIES",
    "AMERICAN",
    "FIRST",
    "CAPITAL",
];

/// The name's distinctive words, and all its words run together.
fn name_parts(name: &str) -> (HashSet<String>, String) {
    let words = strict_words(&name.replace('\'', ""), false);
    let flat = words.concat();
    let own = words
        .into_iter()
        .filter(|w| w.len() > 1 && !COMMON_WORDS.contains(&w.as_str()))
        .collect();
    (own, flat)
}

/// Whether two names share a distinctive word or begin alike (`TOTAL
/// ENERGIES`, `TotalEnergies`; a leading "The" aside).
fn related(a: &(HashSet<String>, String), b: &(HashSet<String>, String)) -> bool {
    let flat = |s: &str| s.strip_prefix("THE").unwrap_or(s).to_string();
    let (x, y) = (flat(&a.1), flat(&b.1));
    let start = x.bytes().zip(y.bytes()).take_while(|(x, y)| x == y).count();
    !a.0.is_disjoint(&b.0) || start >= 5 || (start >= 3 && start == x.len().min(y.len()))
}

/// Whether the first word of `short` is the initials of `long`'s first words.
fn initials(short: &str, long: &str) -> bool {
    let first = strict_words(short, false).into_iter().next();
    let Some(first) = first.filter(|w| (2..=5).contains(&w.len())) else {
        return false;
    };
    let words = strict_words(long, false);
    words.len() >= first.len() && first.chars().zip(&words).all(|(c, w)| w.starts_with(c))
}

/// Links every security (see the module). A CUSIP issuer takes the company of
/// a name with at least a fifth of its filings, else of one with at least 1%,
/// and only when some name with at least 1% is word for word one of that
/// company's (see [`confirms`]; a foreign issuer's CUSIP starts with a letter). A name beside that CUSIP
/// that shares nothing with the confirming names is left out: filers mistype
/// CUSIPs. A row without a CUSIP needs the stricter [`name_link`].
pub fn link_securities(names: &SecurityNames, book: &NameBook) -> NpxLinks {
    let mut links = NpxLinks::default();
    let sole = sole_names(book);
    let mut groups: HashMap<&str, Vec<(&str, u32)>> = HashMap::new();
    for ((cusip, name), n) in names {
        match cusip.get(..6) {
            Some(i) => groups.entry(i).or_default().push((name, *n)),
            None => {
                let by_key = spellings(name)
                    .iter()
                    .find_map(|v| match name_link(book, v) {
                        NameLink::Company(c) => Some(c),
                        _ => None,
                    });
                if let Some(c) = by_key.or_else(|| named_outright(book, &sole, name)) {
                    links.by_name.insert(name.clone(), c);
                }
            }
        }
    }
    let every: HashSet<&str> = book
        .full_names
        .values()
        .flatten()
        .map(String::as_str)
        .collect();
    let mut issuers: Vec<&str> = groups.keys().copied().collect();
    issuers.sort_unstable();
    for issuer in issuers {
        let mut written = groups.remove(issuer).unwrap_or_default();
        written.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let total: u32 = written.iter().map(|w| w.1).sum();
        let foreign = issuer.starts_with(|c: char| c.is_ascii_alphabetic());
        // Filings by name key, with the company that key names.
        let mut keys: HashMap<String, (u32, i64)> = HashMap::new();
        for (name, n) in &written {
            if let Some((key, cik)) = keyed(book, name) {
                keys.entry(key).or_insert((0, cik)).0 += n;
            }
        }
        let mut ranked: Vec<(String, (u32, i64))> = keys.into_iter().collect();
        ranked.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));
        let mut candidate = None;
        let mut chosen = None;
        for share in [MIN_VOTE_SHARE_INVERSE as u32, 100] {
            for (_, (n, c)) in &ranked {
                if n * share < total {
                    continue;
                }
                candidate.get_or_insert(*c);
                if written
                    .iter()
                    .any(|(name, k)| k * 100 >= total && confirms(book, &every, *c, name, foreign))
                {
                    chosen = Some(*c);
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        if candidate.is_none() {
            chosen = written
                .iter()
                .filter(|(_, n)| n * MIN_VOTE_SHARE_INVERSE as u32 >= total)
                .find_map(|(name, _)| named_outright(book, &sole, name));
        }
        match (chosen, candidate) {
            (Some(c), _) => {
                let anchors: Vec<_> = written
                    .iter()
                    .filter(|(name, _)| confirms(book, &every, c, name, false))
                    .map(|(name, _)| (*name, name_parts(name)))
                    .collect();
                for (name, _) in &written {
                    let parts = name_parts(name);
                    if !anchors
                        .iter()
                        .any(|(a, p)| related(p, &parts) || initials(name, a))
                    {
                        links
                            .strangers
                            .insert((issuer.to_string(), name.to_string()));
                    }
                }
                links.by_issuer.insert(issuer.to_string(), c);
            }
            (None, Some(c)) => links.refused.push(Refused {
                name: written.first().map(|w| w.0.to_string()).unwrap_or_default(),
                filings: total,
                cik: c,
            }),
            (None, None) => {}
        }
    }
    links
        .refused
        .sort_by(|a, b| b.filings.cmp(&a.filings).then_with(|| a.name.cmp(&b.name)));
    links
}

// ---------------------------------------------------------------------------
// Which reports count

/// What [`which_count`] needs of a filing.
#[derive(Debug, Clone)]
pub struct Report {
    /// Sorts by acceptance time, then accession.
    pub order: (String, String),
    pub restatement: bool,
    pub original: bool,
    pub manager: bool,
    pub series: BTreeSet<i32>,
}

/// For each report of one filer and period: whether it counts, and which of
/// its series a later report replaced (ADR 0021, 7).
pub fn which_count(reports: &[Report]) -> Vec<(bool, Vec<i32>)> {
    let mut order: Vec<usize> = (0..reports.len()).collect();
    order.sort_by(|&a, &b| reports[a].order.cmp(&reports[b].order));
    let mut counts = vec![true; reports.len()];
    let mut replaced = vec![BTreeSet::<i32>::new(); reports.len()];
    for (at, &later) in order.iter().enumerate() {
        let f = &reports[later];
        for &earlier in &order[..at] {
            let e = &reports[earlier];
            if f.restatement {
                if f.manager || (f.series.is_empty() && e.series.is_empty()) {
                    counts[earlier] = false;
                } else {
                    replaced[earlier].extend(e.series.intersection(&f.series));
                    if !e.series.is_empty() && replaced[earlier].len() == e.series.len() {
                        counts[earlier] = false;
                    }
                }
            } else if f.original && e.original && f.series == e.series {
                // The same report filed again.
                counts[earlier] = false;
            }
        }
    }
    counts
        .into_iter()
        .zip(replaced)
        .map(|(c, r)| {
            let r: Vec<i32> = if c {
                r.into_iter().collect()
            } else {
                Vec::new()
            };
            (c, r)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Loading

/// `S000002839` -> 2839.
pub fn series_number(id: &str) -> Option<i32> {
    id.strip_prefix('S')?.parse().ok()
}

fn accession_url(cik: u64, accession: &str) -> String {
    format!(
        "https://www.sec.gov/Archives/edgar/data/{cik}/{}/{accession}-index.htm",
        accession.replace('-', "")
    )
}

/// The accessions already loaded.
pub fn npx_loaded(client: &mut Client) -> Result<HashSet<String>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query("SELECT accession FROM npx_filing", &[])?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

/// Empties every N-PX table (a relink reloads them from the kept files).
pub fn clear_npx(client: &mut Client) -> Result<(), StoreError> {
    check_schema(client)?;
    client.batch_execute(
        "TRUNCATE npx_vote, npx_matter_total, npx_meeting, npx_filer_meeting, npx_pending, npx_series,
                  npx_matter, npx_filing RESTART IDENTITY",
    )?;
    Ok(())
}

struct Summed<'a> {
    wording: &'a str,
    categories: u16,
    shares: Shares,
}

type VoteKey<'a> = (i64, Date, &'a str, Option<i32>, Option<bool>);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NpxLoadReport {
    pub filings: u64,
    pub votes: u64,
    pub unlinked: u64,
}

fn share_field(x: f64) -> String {
    if x != 0.0 && x.is_finite() {
        x.to_string()
    } else {
        "\\N".to_string()
    }
}

/// Loads filings not yet loaded, in one transaction. Run [`rebuild_npx`]
/// after the last batch.
pub fn load_npx_filings(
    client: &mut Client,
    filings: &[NpxFiling],
    links: &NpxLinks,
) -> Result<NpxLoadReport, StoreError> {
    check_schema(client)?;
    let mut report = NpxLoadReport::default();
    let accessions: Vec<&str> = filings.iter().map(|f| f.accession.as_str()).collect();
    let mut tx = client.transaction()?;
    let known: HashSet<String> = tx
        .query(
            "SELECT accession FROM npx_filing WHERE accession = ANY($1)",
            &[&accessions],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let insert_filing = tx.prepare(
        "INSERT INTO npx_filing (accession, form, filer_cik, filer_name, filer_kind,
             report_type, period, filed_on, accepted_at, known_on, amendment_type, amendment_no,
             url, table_rows, bad_rows, kept_rows, unlinked_rows, mgmt_suspect)
         VALUES ($1, $2, $3, $4, $5, $6, $7::text::date, $8::text::date,
             $9::text::timestamp AT TIME ZONE 'America/New_York', $9::text::timestamp::date,
             $10, $11, $12, $13, $14, $15, $16, $17)
         RETURNING filing_no",
    )?;
    let insert_series = tx.prepare(
        "INSERT INTO npx_series (filing_no, series, series_id, name) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
    )?;
    // (filing_no, summed votes), and the matters they name.
    let mut loaded: Vec<(i32, Vec<(VoteKey, Summed)>)> = Vec::new();
    let mut matters: HashMap<(i64, Date, &str), &str> = HashMap::new();
    let mut new = HashSet::new();
    for f in filings {
        if known.contains(&f.accession) || !new.insert(f.accession.as_str()) {
            continue;
        }
        let mut order: Vec<VoteKey> = Vec::new();
        let mut sums: HashMap<VoteKey, Summed> = HashMap::new();
        let mut unlinked = 0i64;
        for r in &f.rows {
            let Some(cik) = links.company(&r.cusip, &r.issuer_name) else {
                unlinked += 1;
                continue;
            };
            let series = r.series.as_deref().and_then(series_number);
            let key: VoteKey = (cik, r.meeting, r.key.as_str(), series, r.by_holder);
            match sums.get_mut(&key) {
                Some(s) => {
                    s.categories |= r.categories;
                    s.shares.add(&r.shares);
                }
                None => {
                    order.push(key);
                    sums.insert(
                        key,
                        Summed {
                            wording: &r.wording,
                            categories: r.categories,
                            shares: r.shares,
                        },
                    );
                    matters
                        .entry((cik, r.meeting, r.key.as_str()))
                        .or_insert(&r.wording);
                }
            }
        }
        let row = tx.query_one(
            &insert_filing,
            &[
                &f.accession,
                &f.form,
                &(f.cik as i64),
                &f.filer_name,
                &f.kind.as_str(),
                &f.report_type,
                &f.period.to_string(),
                &f.filed_on.to_string(),
                &f.accepted,
                &f.amendment_type,
                &f.amendment_no.map(|n| n as i32),
                &accession_url(f.cik, &f.accession),
                &(f.table_rows as i64),
                &(f.bad_rows as i64),
                &(order.len() as i64),
                &unlinked,
                &f.mgmt_suspect,
            ],
        )?;
        let filing_no: i32 = row.get(0);
        for (id, name) in &f.series {
            if let Some(n) = series_number(id) {
                tx.execute(&insert_series, &[&filing_no, &n, id, name])?;
            }
        }
        report.filings += 1;
        report.unlinked += unlinked as u64;
        loaded.push((
            filing_no,
            order
                .into_iter()
                .filter_map(|k| sums.remove(&k).map(|s| (k, s)))
                .collect(),
        ));
    }
    // Matters first, so votes can name them.
    tx.batch_execute(
        "CREATE TEMP TABLE npx_matter_in (issuer_cik BIGINT, meeting_date DATE, key TEXT,
             wording TEXT) ON COMMIT DROP",
    )?;
    {
        let mut w = tx.copy_in("COPY npx_matter_in FROM STDIN")?;
        for ((cik, date, key), wording) in &matters {
            writeln!(w, "{cik}\t{date}\t{key}\t{}", copy_field(wording))?;
        }
        w.finish()?;
    }
    tx.batch_execute(
        "INSERT INTO npx_matter (issuer_cik, meeting_date, key, wording)
         SELECT issuer_cik, meeting_date, key, wording FROM npx_matter_in
         ORDER BY issuer_cik, meeting_date, key
         ON CONFLICT (issuer_cik, meeting_date, key) DO NOTHING",
    )?;
    let numbers: HashMap<(i64, String, String), i32> = tx
        .query(
            "SELECT m.matter_no, m.issuer_cik, m.meeting_date::text, m.key
               FROM npx_matter m JOIN npx_matter_in t USING (issuer_cik, meeting_date, key)",
            &[],
        )?
        .iter()
        .map(|r| ((r.get(1), r.get(2), r.get(3)), r.get(0)))
        .collect();
    tx.batch_execute(
        "INSERT INTO npx_pending (matter_no)
         SELECT m.matter_no FROM npx_matter m JOIN npx_matter_in t USING (issuer_cik, meeting_date, key)
         ON CONFLICT DO NOTHING",
    )?;
    {
        let mut w = tx.copy_in(
            "COPY npx_vote (voted_for, against, abstain, withhold, other, with_mgmt,
                 against_mgmt, no_rec, on_loan, matter_no, filing_no, series, categories, by_holder)
             FROM STDIN",
        )?;
        let mut dates: HashMap<Date, String> = HashMap::new();
        for (filing_no, votes) in &loaded {
            for ((cik, date, key, series, by_holder), s) in votes {
                let date = dates.entry(*date).or_insert_with(|| date.to_string());
                let matter = numbers
                    .get(&(*cik, date.clone(), (*key).to_string()))
                    .ok_or_else(|| {
                        StoreError::Io(std::io::Error::other(format!(
                            "matter {cik} {date} {} missing",
                            s.wording
                        )))
                    })?;
                let x = &s.shares;
                let line = [
                    share_field(x.for_),
                    share_field(x.against),
                    share_field(x.abstain),
                    share_field(x.withhold),
                    share_field(x.other),
                    share_field(x.with_mgmt),
                    share_field(x.against_mgmt),
                    share_field(x.no_rec),
                    share_field(x.on_loan),
                    matter.to_string(),
                    filing_no.to_string(),
                    series.map_or_else(|| "\\N".into(), |n| n.to_string()),
                    s.categories.to_string(),
                    by_holder.map_or_else(|| "\\N".into(), |b| b.to_string()),
                ]
                .join("\t");
                w.write_all(line.as_bytes())?;
                w.write_all(b"\n")?;
                report.votes += 1;
            }
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(report)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NpxBuildReport {
    /// Reports replaced in whole or part.
    pub superseded: u64,
    pub matters_summed: u64,
}

/// Marks which reports count, then sums the matters touched since the last
/// build. Safe to repeat.
pub fn rebuild_npx(client: &mut Client) -> Result<NpxBuildReport, StoreError> {
    check_schema(client)?;
    let mut out = NpxBuildReport::default();
    let mut tx = client.transaction()?;
    // Filings with their series, grouped by filer and period.
    let mut series: HashMap<i32, BTreeSet<i32>> = HashMap::new();
    for r in tx.query("SELECT filing_no, series FROM npx_series", &[])? {
        series.entry(r.get(0)).or_default().insert(r.get(1));
    }
    type Stored = (i32, bool, Vec<i32>);
    let mut groups: HashMap<(i64, String), Vec<(Stored, Report)>> = HashMap::new();
    for r in tx.query(
        "SELECT filing_no, filer_cik, period::text, accepted_at::text, accession,
                coalesce(amendment_type, ''), form, filer_kind, counts, superseded_series
           FROM npx_filing",
        &[],
    )? {
        let no: i32 = r.get(0);
        let amendment: String = r.get(5);
        let form: String = r.get(6);
        // An N-PX/A that does not say it adds new votes restates.
        let restatement = form == "N-PX/A" && amendment != "NEW PROXY";
        groups.entry((r.get(1), r.get(2))).or_default().push((
            (no, r.get(8), r.get(9)),
            Report {
                order: (r.get(3), r.get(4)),
                restatement,
                original: form == "N-PX",
                manager: r.get::<_, &str>(7) == "manager",
                series: series.remove(&no).unwrap_or_default(),
            },
        ));
    }
    let mut changed: Vec<i32> = Vec::new();
    for group in groups.values() {
        let reports: Vec<Report> = group.iter().map(|g| g.1.clone()).collect();
        for (((no, counts, old), _), (c, replaced)) in group.iter().zip(which_count(&reports)) {
            if !c || !replaced.is_empty() {
                out.superseded += 1;
            }
            if *counts != c || *old != replaced {
                tx.execute(
                    "UPDATE npx_filing SET counts = $2, superseded_series = $3 WHERE filing_no = $1",
                    &[no, &c, &replaced],
                )?;
                changed.push(*no);
            }
        }
    }
    tx.execute(
        "INSERT INTO npx_pending (matter_no)
         SELECT DISTINCT matter_no FROM npx_vote WHERE filing_no = ANY($1)
         ON CONFLICT DO NOTHING",
        &[&changed],
    )?;
    tx.batch_execute(
        "SET LOCAL work_mem = '256MB';
         ANALYZE npx_pending;
         CREATE TEMP TABLE npx_touched ON COMMIT DROP AS
             SELECT DISTINCT m.issuer_cik, m.meeting_date
               FROM npx_matter m JOIN npx_pending p USING (matter_no);
         ANALYZE npx_touched;
         DELETE FROM npx_matter_total t USING npx_pending p WHERE t.matter_no = p.matter_no;
         DELETE FROM npx_meeting g USING npx_touched t
          WHERE g.issuer_cik = t.issuer_cik AND g.meeting_date = t.meeting_date;",
    )?;
    out.matters_summed = tx
        .query_one("SELECT count(*) FROM npx_pending", &[])?
        .get::<_, i64>(0) as u64;
    tx.batch_execute(
        "INSERT INTO npx_matter_total (matter_no, kind, reports, reports_against,
             reports_against_mgmt, categories, by_holder, voted_for, against, abstain, withhold,
             other, with_mgmt, against_mgmt)
         SELECT v.matter_no,
                CASE WHEN f.filer_kind = 'fund' THEN 0 ELSE 1 END,
                count(*),
                count(*) FILTER (WHERE coalesce(v.against, 0) + coalesce(v.withhold, 0) > 0),
                count(*) FILTER (WHERE NOT f.mgmt_suspect
                                   AND v.against_mgmt > coalesce(v.with_mgmt, 0)),
                mode() WITHIN GROUP (ORDER BY v.categories),
                mode() WITHIN GROUP (ORDER BY v.by_holder),
                coalesce(sum(v.voted_for), 0), coalesce(sum(v.against), 0),
                coalesce(sum(v.abstain), 0), coalesce(sum(v.withhold), 0),
                coalesce(sum(v.other), 0),
                coalesce(sum(v.with_mgmt) FILTER (WHERE NOT f.mgmt_suspect), 0),
                coalesce(sum(v.against_mgmt) FILTER (WHERE NOT f.mgmt_suspect), 0)
           FROM npx_vote v
           JOIN npx_pending p ON p.matter_no = v.matter_no
           JOIN npx_filing f ON f.filing_no = v.filing_no
          WHERE f.counts AND (v.series IS NULL OR NOT v.series = ANY(f.superseded_series))
          GROUP BY 1, 2;
         INSERT INTO npx_meeting (issuer_cik, meeting_date, kind, reports)
         SELECT m.issuer_cik, m.meeting_date,
                CASE WHEN f.filer_kind = 'fund' THEN 0 ELSE 1 END,
                count(DISTINCT (v.filing_no, coalesce(v.series, 0)))
           FROM npx_touched t
           JOIN npx_matter m ON m.issuer_cik = t.issuer_cik AND m.meeting_date = t.meeting_date
           JOIN npx_vote v ON v.matter_no = m.matter_no
           JOIN npx_filing f ON f.filing_no = v.filing_no
          WHERE f.counts AND (v.series IS NULL OR NOT v.series = ANY(f.superseded_series))
          GROUP BY 1, 2, 3;
         TRUNCATE npx_pending;",
    )?;
    sum_filers(&mut tx, &changed)?;
    tx.commit()?;
    client.batch_execute(
        "ANALYZE npx_filing; ANALYZE npx_series; ANALYZE npx_matter; ANALYZE npx_vote;
         ANALYZE npx_matter_total; ANALYZE npx_meeting; ANALYZE npx_filer_meeting;",
    )?;
    Ok(out)
}

/// Rebuilds `npx_filer_meeting` for every filer and period with a report not
/// yet summed or whose flags `changed`.
fn sum_filers(tx: &mut postgres::Transaction, changed: &[i32]) -> Result<(), StoreError> {
    tx.execute(
        "CREATE TEMP TABLE npx_redo ON COMMIT DROP AS
             SELECT DISTINCT filer_cik, period FROM npx_filing
              WHERE NOT summed OR filing_no = ANY($1)",
        &[&changed],
    )?;
    tx.batch_execute(
        "ANALYZE npx_redo;
         DELETE FROM npx_filer_meeting t USING npx_redo r
          WHERE t.filer_cik = r.filer_cik AND t.period = r.period;
         CREATE TEMP VIEW npx_redo_votes AS
             SELECT f.filer_cik, f.period, v.series, m.meeting_date, m.issuer_cik, v.matter_no,
                    (NOT f.mgmt_suspect
                        AND v.against_mgmt > coalesce(v.with_mgmt, 0)) AS against
               FROM npx_redo r
               JOIN npx_filing f ON f.filer_cik = r.filer_cik AND f.period = r.period
               JOIN npx_vote v ON v.filing_no = f.filing_no
               JOIN npx_matter m ON m.matter_no = v.matter_no
              WHERE f.counts AND (v.series IS NULL OR NOT v.series = ANY(f.superseded_series));
         INSERT INTO npx_filer_meeting
         SELECT filer_cik, period, 0, meeting_date, issuer_cik,
                count(DISTINCT matter_no), count(DISTINCT matter_no) FILTER (WHERE against)
           FROM npx_redo_votes GROUP BY 1, 2, 4, 5
         UNION ALL
         SELECT filer_cik, period, series, meeting_date, issuer_cik,
                count(DISTINCT matter_no), count(DISTINCT matter_no) FILTER (WHERE against)
           FROM npx_redo_votes WHERE series > 0 GROUP BY 1, 2, 3, 4, 5
          ORDER BY 1, 2, 3, 4, 5;
         DROP VIEW npx_redo_votes;
         UPDATE npx_filing f SET summed = true FROM npx_redo r
          WHERE f.filer_cik = r.filer_cik AND f.period = r.period AND NOT f.summed;",
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Reading

/// The season a meeting belongs to: the year of the 30 June that ends it.
pub fn season_of(date: &Date) -> i32 {
    let (y, m, _) = date.ymd();
    if m >= 7 {
        y + 1
    } else {
        y
    }
}

fn season_range(season: i32) -> (String, String) {
    (format!("{}-07-01", season - 1), format!("{season}-06-30"))
}

pub fn category_names(bits: i16) -> Vec<&'static str> {
    CATEGORIES
        .iter()
        .enumerate()
        .filter(|(i, _)| bits as u16 & (1 << i) != 0)
        .map(|(_, c)| *c)
        .collect()
}

/// Where a matter is shown. A shareholder proposal is one whatever its
/// category; frequency votes on pay fall under say-on-pay.
pub fn group_of(categories: i16, by_holder: Option<bool>) -> &'static str {
    let bits = categories as u16;
    if by_holder == Some(true) {
        "shareholder"
    } else if bits & CAT_SAY_ON_PAY != 0 {
        "say_on_pay"
    } else if bits & CAT_DIRECTORS != 0 {
        "directors"
    } else {
        "other"
    }
}

pub const GROUPS: [&str; 4] = ["say_on_pay", "directors", "shareholder", "other"];

/// Shares voted on one matter or group by one kind of filer. `reports` counts
/// are 0 for a group of matters (they cannot be added).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Tally {
    pub reports: i32,
    pub reports_against: i32,
    pub reports_against_mgmt: i32,
    pub for_: f64,
    pub against: f64,
    pub abstain: f64,
    pub withhold: f64,
    pub other: f64,
    pub with_mgmt: f64,
    pub against_mgmt: f64,
}

impl Tally {
    fn add_shares(&mut self, o: &Tally) {
        self.for_ += o.for_;
        self.against += o.against;
        self.abstain += o.abstain;
        self.withhold += o.withhold;
        self.other += o.other;
        self.with_mgmt += o.with_mgmt;
        self.against_mgmt += o.against_mgmt;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Matter {
    pub matter_no: i32,
    pub wording: String,
    pub categories: Vec<&'static str>,
    pub by_holder: Option<bool>,
    pub group: &'static str,
    pub funds: Option<Tally>,
    pub managers: Option<Tally>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub group: &'static str,
    pub matters: i32,
    pub funds: Tally,
    pub managers: Tally,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Meeting {
    pub date: String,
    pub fund_reports: i32,
    pub manager_reports: i32,
    pub groups: Vec<Group>,
    /// Most reported first, at most the limit asked for.
    pub matters: Vec<Matter>,
    pub matters_total: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyVotes {
    pub cik: i64,
    pub name: Option<String>,
    pub seasons: Vec<i32>,
    /// The season shown (none when nothing is loaded for the company).
    pub season: Option<i32>,
    pub meetings: Vec<Meeting>,
}

fn company_name(client: &mut Client, cik: i64) -> Result<Option<String>, StoreError> {
    Ok(client
        .query_opt("SELECT name FROM issuer_directory WHERE cik = $1", &[&cik])?
        .map(|r| r.get(0)))
}

/// Sorts and sums one meeting's matters.
pub fn summarise_meeting(
    date: String,
    fund_reports: i32,
    manager_reports: i32,
    mut matters: Vec<Matter>,
    limit: usize,
) -> Meeting {
    let reports = |m: &Matter| {
        m.funds.as_ref().map_or(0, |t| t.reports) + m.managers.as_ref().map_or(0, |t| t.reports)
    };
    matters.sort_by(|a, b| {
        reports(b)
            .cmp(&reports(a))
            .then_with(|| a.wording.cmp(&b.wording))
    });
    let groups = GROUPS
        .iter()
        .filter_map(|g| {
            let mut group = Group {
                group: g,
                matters: 0,
                funds: Tally::default(),
                managers: Tally::default(),
            };
            for m in matters.iter().filter(|m| m.group == *g) {
                group.matters += 1;
                if let Some(t) = &m.funds {
                    group.funds.add_shares(t);
                }
                if let Some(t) = &m.managers {
                    group.managers.add_shares(t);
                }
            }
            (group.matters > 0).then_some(group)
        })
        .collect();
    let matters_total = matters.len() as i32;
    matters.truncate(limit);
    Meeting {
        date,
        fund_reports,
        manager_reports,
        groups,
        matters,
        matters_total,
    }
}

/// The latest season with at least a tenth of the reports of the fullest one:
/// a mistyped meeting date should not be the season shown first.
pub fn latest_full_season(reports: &BTreeMap<i32, i64>) -> Option<i32> {
    let most = *reports.values().max()?;
    reports
        .iter()
        .rev()
        .find(|(_, &n)| n * 10 >= most)
        .map(|(&s, _)| s)
}

/// How funds and managers voted at one company's meetings of one season
/// (the latest loaded one by default). `meeting` asks for one meeting with
/// all its matters.
pub fn company_votes(
    client: &mut Client,
    cik: i64,
    season: Option<i32>,
    meeting: Option<&str>,
    matters_limit: usize,
) -> Result<CompanyVotes, StoreError> {
    check_schema(client)?;
    // Reports by season, from the meetings.
    let mut by_season: BTreeMap<i32, i64> = BTreeMap::new();
    for r in client.query(
        "SELECT meeting_date::text, sum(reports)::bigint FROM npx_meeting
          WHERE issuer_cik = $1 GROUP BY 1",
        &[&cik],
    )? {
        if let Ok(d) = r.get::<_, &str>(0).parse::<Date>() {
            *by_season.entry(season_of(&d)).or_default() += r.get::<_, i64>(1);
        }
    }
    // Meeting dates are typed by the filer: only the seasons that reports were
    // loaded for are offered (a date mistyped as 2047 is not a season).
    let latest: Option<i32> = client
        .query_one(
            "SELECT extract(year FROM max(period))::int FROM npx_filing
              WHERE period >= '2024-01-01' AND period <= filed_on",
            &[],
        )?
        .get(0);
    by_season.retain(|&s, _| s >= 2024 && latest.is_some_and(|l| s <= l));
    let seasons: Vec<i32> = by_season.keys().rev().copied().collect();
    let season = meeting
        .and_then(|m| m.parse::<Date>().ok())
        .map(|d| season_of(&d))
        .or(season)
        .or_else(|| latest_full_season(&by_season));
    let mut out = CompanyVotes {
        cik,
        name: company_name(client, cik)?,
        seasons,
        season,
        meetings: Vec::new(),
    };
    let Some(season) = season else {
        return Ok(out);
    };
    let (from, to) = season_range(season);
    let (from, to) = match meeting {
        Some(m) => (m.to_string(), m.to_string()),
        None => (from, to),
    };
    let mut reports: HashMap<String, [i32; 2]> = HashMap::new();
    for r in client.query(
        "SELECT meeting_date::text, kind::int, reports FROM npx_meeting
          WHERE issuer_cik = $1 AND meeting_date BETWEEN $2::text::date AND $3::text::date",
        &[&cik, &from, &to],
    )? {
        let kind = (r.get::<_, i32>(1) as usize).min(1);
        reports.entry(r.get(0)).or_default()[kind] = r.get(2);
    }
    let mut meetings: HashMap<String, Vec<Matter>> = HashMap::new();
    let mut index: HashMap<i32, (String, usize)> = HashMap::new();
    for r in client.query(
        "SELECT m.matter_no, m.meeting_date::text, m.wording, t.kind::int, t.reports,
                t.reports_against, t.reports_against_mgmt, t.categories, t.by_holder,
                t.voted_for, t.against, t.abstain, t.withhold, t.other, t.with_mgmt, t.against_mgmt
           FROM npx_matter m JOIN npx_matter_total t ON t.matter_no = m.matter_no
          WHERE m.issuer_cik = $1 AND m.meeting_date BETWEEN $2::text::date AND $3::text::date
          ORDER BY m.matter_no, t.kind",
        &[&cik, &from, &to],
    )? {
        let matter_no: i32 = r.get(0);
        let date: String = r.get(1);
        let kind: i32 = r.get(3);
        let categories: i16 = r.get(7);
        let by_holder: Option<bool> = r.get(8);
        let tally = Tally {
            reports: r.get(4),
            reports_against: r.get(5),
            reports_against_mgmt: r.get(6),
            for_: r.get(9),
            against: r.get(10),
            abstain: r.get(11),
            withhold: r.get(12),
            other: r.get(13),
            with_mgmt: r.get(14),
            against_mgmt: r.get(15),
        };
        let list = meetings.entry(date.clone()).or_default();
        let (_, at) = index.entry(matter_no).or_insert_with(|| {
            list.push(Matter {
                matter_no,
                wording: r.get(2),
                categories: category_names(categories),
                by_holder,
                group: group_of(categories, by_holder),
                funds: None,
                managers: None,
            });
            (date.clone(), list.len() - 1)
        });
        let m = &mut list[*at];
        if kind == 0 {
            m.funds = Some(tally);
        } else {
            m.managers = Some(tally);
        }
    }
    let limit = if meeting.is_some() {
        usize::MAX
    } else {
        matters_limit
    };
    let mut list: Vec<Meeting> = meetings
        .into_iter()
        .map(|(date, matters)| {
            let [f, m] = reports.get(&date).copied().unwrap_or_default();
            summarise_meeting(date, f, m, matters, limit)
        })
        .collect();
    list.sort_by(|a, b| b.date.cmp(&a.date));
    out.meetings = list;
    Ok(out)
}

/// One report's vote on a matter.
#[derive(Debug, Clone, PartialEq)]
pub struct Voter {
    pub filer_cik: i64,
    pub filer_name: String,
    pub kind: String,
    pub series_id: Option<String>,
    pub series_name: Option<String>,
    pub for_: f64,
    pub against: f64,
    pub abstain: f64,
    pub withhold: f64,
    pub other: f64,
    pub against_mgmt: f64,
    pub with_mgmt: f64,
    /// The filer's recommendation column is not usable.
    pub mgmt_unknown: bool,
    pub known_on: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatterVotes {
    pub matter_no: i32,
    pub cik: i64,
    pub name: Option<String>,
    pub meeting_date: String,
    pub wording: String,
    pub voters_total: i64,
    pub voters: Vec<Voter>,
}

/// Who voted how on one matter: the largest votes first, or those against
/// management only.
pub fn matter_votes(
    client: &mut Client,
    matter_no: i32,
    against_only: bool,
    limit: i64,
) -> Result<Option<MatterVotes>, StoreError> {
    check_schema(client)?;
    let Some(m) = client.query_opt(
        "SELECT issuer_cik, meeting_date::text, wording FROM npx_matter WHERE matter_no = $1",
        &[&matter_no],
    )?
    else {
        return Ok(None);
    };
    let cik: i64 = m.get(0);
    let filter = "v.matter_no = $1 AND f.counts
          AND (v.series IS NULL OR NOT v.series = ANY(f.superseded_series))
          AND (NOT $2 OR (NOT f.mgmt_suspect AND v.against_mgmt > 0
                  AND v.against_mgmt > coalesce(v.with_mgmt, 0)))";
    let total: i64 = client
        .query_one(
            &format!(
                "SELECT count(*) FROM npx_vote v JOIN npx_filing f ON f.filing_no = v.filing_no
                  WHERE {filter}"
            ),
            &[&matter_no, &against_only],
        )?
        .get(0);
    let voters = client
        .query(
            &format!(
                "SELECT f.filer_cik, f.filer_name, f.filer_kind, s.series_id, s.name,
                        coalesce(v.voted_for, 0), coalesce(v.against, 0), coalesce(v.abstain, 0),
                        coalesce(v.withhold, 0), coalesce(v.other, 0),
                        coalesce(v.against_mgmt, 0), f.mgmt_suspect, f.known_on::text, f.url,
                        coalesce(v.with_mgmt, 0)
                   FROM npx_vote v JOIN npx_filing f ON f.filing_no = v.filing_no
                   LEFT JOIN npx_series s ON s.filing_no = v.filing_no AND s.series = v.series
                  WHERE {filter}
                  ORDER BY coalesce(v.voted_for, 0) + coalesce(v.against, 0)
                         + coalesce(v.abstain, 0) + coalesce(v.withhold, 0)
                         + coalesce(v.other, 0) DESC, f.filer_name, s.name
                  LIMIT $3"
            ),
            &[&matter_no, &against_only, &limit],
        )?
        .iter()
        .map(|r| Voter {
            filer_cik: r.get(0),
            filer_name: r.get(1),
            kind: r.get(2),
            series_id: r.get(3),
            series_name: r.get(4),
            for_: r.get(5),
            against: r.get(6),
            abstain: r.get(7),
            withhold: r.get(8),
            other: r.get(9),
            against_mgmt: r.get(10),
            mgmt_unknown: r.get(11),
            known_on: r.get(12),
            url: r.get(13),
            with_mgmt: r.get(14),
        })
        .collect();
    Ok(Some(MatterVotes {
        matter_no,
        cik,
        name: company_name(client, cik)?,
        meeting_date: m.get(1),
        wording: m.get(2),
        voters_total: total,
        voters,
    }))
}

/// Whose votes to read: a fund series (the N-PORT series id) or a filer by
/// CIK (a 13F manager's CIK is its N-PX CIK).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VotesOf {
    Series(String),
    Filer(i64),
}

/// One meeting as one filer voted it.
#[derive(Debug, Clone, PartialEq)]
pub struct FilerMeeting {
    pub cik: i64,
    pub name: Option<String>,
    pub ticker: Option<String>,
    pub date: String,
    pub matters: i64,
    pub against_mgmt_matters: i64,
}

/// One matter as one filer voted it.
#[derive(Debug, Clone, PartialEq)]
pub struct FilerVote {
    pub matter_no: i32,
    pub cik: i64,
    pub name: Option<String>,
    pub date: String,
    pub wording: String,
    pub for_: f64,
    pub against: f64,
    pub abstain: f64,
    pub withhold: f64,
    pub other: f64,
    pub against_mgmt: f64,
    pub with_mgmt: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FilerReport {
    pub url: String,
    pub filed_on: String,
    pub amendment: bool,
    pub mgmt_unknown: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FilerVotes {
    pub filer_cik: i64,
    pub filer_name: String,
    pub kind: String,
    pub series_id: Option<String>,
    pub series_name: Option<String>,
    pub seasons: Vec<i32>,
    pub season: i32,
    pub meetings_total: i64,
    pub matters_total: i64,
    pub against_mgmt_total: i64,
    /// Newest first, a page of `limit`.
    pub meetings: Vec<FilerMeeting>,
    /// Matters voted against management, newest meeting first, at most 100.
    pub against_mgmt: Vec<FilerVote>,
    /// With `company`: every matter there.
    pub company: Vec<FilerVote>,
    pub filings: Vec<FilerReport>,
}

pub const AGAINST_SHOWN: i64 = 100;

/// How one fund series or manager voted in one season.
pub fn filer_votes(
    client: &mut Client,
    of: &VotesOf,
    season: Option<i32>,
    company: Option<i64>,
    offset: i64,
    limit: i64,
) -> Result<Option<FilerVotes>, StoreError> {
    check_schema(client)?;
    let (rows, series) = match of {
        VotesOf::Series(id) => {
            let Some(n) = series_number(id) else {
                return Ok(None);
            };
            (
                client.query(
                    "SELECT f.filing_no, f.filer_cik, f.filer_name, f.filer_kind, f.period::text,
                            f.url, f.filed_on::text, f.form = 'N-PX/A', f.mgmt_suspect, s.name
                       FROM npx_series s JOIN npx_filing f ON f.filing_no = s.filing_no
                      WHERE s.series = $1 AND f.counts AND NOT s.series = ANY(f.superseded_series)
                      ORDER BY f.period DESC, f.accepted_at DESC",
                    &[&n],
                )?,
                Some(n),
            )
        }
        VotesOf::Filer(cik) => (
            client.query(
                "SELECT f.filing_no, f.filer_cik, f.filer_name, f.filer_kind, f.period::text,
                        f.url, f.filed_on::text, f.form = 'N-PX/A', f.mgmt_suspect, NULL::text
                   FROM npx_filing f
                  WHERE f.filer_cik = $1 AND f.counts
                  ORDER BY f.period DESC, f.accepted_at DESC",
                &[cik],
            )?,
            None,
        ),
    };
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    let year = |s: &str| s.get(..4).and_then(|y| y.parse::<i32>().ok()).unwrap_or(0);
    let mut seasons: Vec<i32> = rows
        .iter()
        .map(|r| year(r.get::<_, &str>(4)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .rev()
        .collect();
    seasons.dedup();
    let season = season.unwrap_or_else(|| seasons.first().copied().unwrap_or(0));
    let chosen: Vec<&postgres::Row> = rows
        .iter()
        .filter(|r| year(r.get::<_, &str>(4)) == season)
        .collect();
    let filings: Vec<i32> = chosen.iter().map(|r| r.get(0)).collect();
    let (from, to) = season_range(season);
    let mut out = FilerVotes {
        filer_cik: first.get(1),
        filer_name: first.get(2),
        kind: first.get(3),
        series_id: series.and(match of {
            VotesOf::Series(id) => Some(id.clone()),
            VotesOf::Filer(_) => None,
        }),
        series_name: first.get(9),
        seasons,
        season,
        meetings_total: 0,
        matters_total: 0,
        against_mgmt_total: 0,
        meetings: Vec::new(),
        against_mgmt: Vec::new(),
        company: Vec::new(),
        filings: chosen
            .iter()
            .map(|r| FilerReport {
                url: r.get(5),
                filed_on: r.get(6),
                amendment: r.get(7),
                mgmt_unknown: r.get(8),
            })
            .collect(),
    };
    // Totals and meetings are summed ahead (`npx_filer_meeting`).
    let summed = "FROM npx_filer_meeting g
         WHERE g.filer_cik = $1 AND g.period = ANY($2::text[]::date[]) AND g.series = $3
           AND g.meeting_date BETWEEN $4::text::date AND $5::text::date";
    let periods: Vec<String> = chosen.iter().map(|r| r.get(4)).collect();
    let level = series.unwrap_or(0);
    let filer: i64 = first.get(1);
    let keys: [&(dyn postgres::types::ToSql + Sync); 5] = [&filer, &periods, &level, &from, &to];
    // A meeting reported for two periods is one line.
    let grouped = format!(
        "SELECT g.issuer_cik, g.meeting_date, sum(g.matters)::bigint AS matters,
                sum(g.against_mgmt_matters)::bigint AS against
         {summed} GROUP BY 1, 2"
    );
    // The votes of the chosen reports (of one series when one was asked).
    let votes = "FROM npx_vote v
          JOIN npx_filing f ON f.filing_no = v.filing_no
          JOIN npx_matter m ON m.matter_no = v.matter_no
         WHERE v.filing_no = ANY($1)
           AND ($2::int IS NULL OR v.series = $2)
           AND (v.series IS NULL OR NOT v.series = ANY(f.superseded_series))
           AND m.meeting_date BETWEEN $3::text::date AND $4::text::date";
    let params: [&(dyn postgres::types::ToSql + Sync); 4] = [&filings, &series, &from, &to];
    let totals = client.query_one(
        &format!(
            "SELECT count(*), coalesce(sum(matters), 0)::bigint, coalesce(sum(against), 0)::bigint
               FROM ({grouped}) t"
        ),
        &keys,
    )?;
    out.meetings_total = totals.get(0);
    out.matters_total = totals.get(1);
    out.against_mgmt_total = totals.get(2);
    let mut meeting_params: Vec<&(dyn postgres::types::ToSql + Sync)> = keys.to_vec();
    meeting_params.push(&offset);
    meeting_params.push(&limit);
    out.meetings = client
        .query(
            &format!(
                "SELECT g.issuer_cik, d.name, d.ticker, g.meeting_date::text, g.matters, g.against
                   FROM ({grouped}) g
                   LEFT JOIN issuer_directory d ON d.cik = g.issuer_cik
                  ORDER BY g.meeting_date DESC, d.name, g.issuer_cik
                  OFFSET $6 LIMIT $7"
            ),
            &meeting_params,
        )?
        .iter()
        .map(|r| FilerMeeting {
            cik: r.get(0),
            name: r.get(1),
            ticker: r.get(2),
            date: r.get(3),
            matters: r.get(4),
            against_mgmt_matters: r.get(5),
        })
        .collect();
    let listed = |client: &mut Client,
                  extra: &str,
                  having: &str,
                  more: Option<i64>,
                  cap: i64|
     -> Result<Vec<FilerVote>, StoreError> {
        let mut p: Vec<&(dyn postgres::types::ToSql + Sync)> = params.to_vec();
        p.push(&cap);
        if let Some(c) = more.as_ref() {
            p.push(c);
        }
        Ok(client
            .query(
                &format!(
                    "SELECT g.matter_no, m.issuer_cik, d.name, m.meeting_date::text, m.wording,
                            g.f, g.a, g.ab, g.w, g.o, g.am, g.wm
                       FROM (SELECT v.matter_no, coalesce(sum(v.voted_for), 0) AS f,
                                    coalesce(sum(v.against), 0) AS a,
                                    coalesce(sum(v.abstain), 0) AS ab,
                                    coalesce(sum(v.withhold), 0) AS w,
                                    coalesce(sum(v.other), 0) AS o,
                                    coalesce(sum(v.against_mgmt)
                                        FILTER (WHERE NOT f.mgmt_suspect), 0) AS am,
                                    coalesce(sum(v.with_mgmt)
                                        FILTER (WHERE NOT f.mgmt_suspect), 0) AS wm
                             {votes} {extra}
                             GROUP BY v.matter_no {having}) g
                       JOIN npx_matter m ON m.matter_no = g.matter_no
                       LEFT JOIN issuer_directory d ON d.cik = m.issuer_cik
                      ORDER BY m.meeting_date DESC, d.name, g.matter_no
                      LIMIT $5"
                ),
                &p,
            )?
            .iter()
            .map(|r| FilerVote {
                matter_no: r.get(0),
                cik: r.get(1),
                name: r.get(2),
                date: r.get(3),
                wording: r.get(4),
                for_: r.get(5),
                against: r.get(6),
                abstain: r.get(7),
                withhold: r.get(8),
                other: r.get(9),
                against_mgmt: r.get(10),
                with_mgmt: r.get(11),
            })
            .collect())
    };
    out.against_mgmt = listed(
        client,
        // Matters where one of the chosen reports voted mostly against; the
        // figures add all of them. Grouping the reports once is far faster
        // than looking each candidate matter up again.
        "",
        "HAVING bool_or(NOT f.mgmt_suspect AND v.against_mgmt > 0
                        AND v.against_mgmt > coalesce(v.with_mgmt, 0))",
        None,
        AGAINST_SHOWN,
    )?;
    if let Some(c) = company {
        out.company = listed(client, "AND m.issuer_cik = $6", "", Some(c), 500)?;
    }
    Ok(Some(out))
}

/// What is loaded, per season.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonCoverage {
    pub season: i32,
    pub fund_reports: i64,
    pub manager_reports: i64,
    pub last_filed: String,
}

pub fn npx_coverage(client: &mut Client) -> Result<Vec<SeasonCoverage>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT extract(year FROM period)::int,
                    count(*) FILTER (WHERE filer_kind = 'fund'),
                    count(*) FILTER (WHERE filer_kind = 'manager'),
                    max(filed_on)::text
               FROM npx_filing WHERE period >= '2024-01-01' GROUP BY 1 ORDER BY 1 DESC",
            &[],
        )?
        .iter()
        .map(|r| SeasonCoverage {
            season: r.get(0),
            fund_reports: r.get(1),
            manager_reports: r.get(2),
            last_filed: r.get(3),
        })
        .collect())
}

/// The filer kind of a loaded filing (for the CLI's report).
pub fn kind_label(k: FilerKind) -> &'static str {
    k.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> NameBook {
        let mut b = NameBook::default();
        for (cik, name) in [
            (1, "INVENTED ROBOTICS INC"),
            (2, "BANK OF COMMERCE HOLDINGS"),
            (3, "WIDGETS CORP"),
        ] {
            b.keys.insert(issuer_key(name), Some(cik));
            b.add_present(cik, name);
            b.active.insert(cik);
        }
        b
    }

    #[test]
    fn a_new_holding_company_takes_its_predecessors_name() {
        let mut b = NameBook::default();
        b.add_name(10, "INVENTED MOTOR CORP");
        b.add_present(11, "Invented Motor Holdings Corp");
        b.add_present(12, "Widgets Group Inc");
        b.active.extend([11, 12]);
        b.keys.insert(issuer_key("Invented Motor"), Some(11));
        b.keys.insert(issuer_key("Widgets"), Some(12));
        let mut names = SecurityNames::new();
        names.insert(("333333300".into(), "Invented Motor Corporation".into()), 9);
        // Another firm that only shares the word.
        names.insert(("444444400".into(), "Widgets Plc".into()), 9);
        let l = link_securities(&names, &b);
        assert_eq!(l.company("333333300", ""), Some(11));
        assert_eq!(l.company("444444400", ""), None);
    }

    #[test]
    fn wrong_cusips_and_old_foreign_names_stay_unlinked() {
        let mut b = book();
        b.add_name(3, "Faraway Holdings Inc");
        b.keys.insert(issuer_key("Faraway Holding"), Some(3));
        let mut names = SecurityNames::new();
        names.insert(("111111100".into(), "Invented Robotics Inc".into()), 40);
        // Another firm's name beside this CUSIP.
        names.insert(("111111100".into(), "Somewhere Resorts".into()), 3);
        // Only a former name, and the CUSIP is a foreign one.
        names.insert(("D11111100".into(), "Faraway Holding AG".into()), 9);
        let l = link_securities(&names, &b);
        assert_eq!(l.company("111111100", "Invented Robotics Inc"), Some(1));
        assert_eq!(l.company("111111100", "Somewhere Resorts"), None);
        assert_eq!(l.company("D11111100", "Faraway Holding AG"), None);
    }

    #[test]
    fn initials_and_spacing_are_the_same_firm() {
        let words = |s: &str| strict_words(s, false);
        assert!(surname_first(&words("J B Hunt Transport")).contains(&"HUNTJBTRANSPORT".into()));
        assert!(surname_first(&words("Invented Robotics")).is_empty());
        let mut b = book();
        b.keys.insert(issuer_key("U S Widgetry"), Some(4));
        b.add_present(4, "U S WIDGETRY INC");
        let mut names = SecurityNames::new();
        names.insert(("555555500".into(), "U.S. Widgetry, Inc.".into()), 9);
        assert_eq!(
            link_securities(&names, &b).company("555555500", "x"),
            Some(4)
        );
        assert!(initials("GE Aerospace", "General Electric Co"));
        assert!(initials("IBM Corp", "International Business Machines"));
        assert!(!initials("Somewhere Resorts", "General Electric Co"));
        assert!(related(
            &name_parts("The RealReal, Inc."),
            &name_parts("TheRealReal, Inc.")
        ));
        assert!(surname_first(&words("T K Corp")).is_empty());
        assert!(!related(
            &name_parts("G2 Goldfields Inc"),
            &name_parts("Gold Fields Ltd")
        ));
        assert!(!related(
            &name_parts("Martinrea International"),
            &name_parts("Manitex International")
        ));
    }

    #[test]
    fn a_name_the_key_index_leaves_out_needs_one_exact_present_name() {
        let mut b = book();
        for (cik, name) in [(20, "Invented Lodging Trust"), (21, "Twin Peaks Inc")] {
            b.add_present(cik, name);
            b.active.insert(cik);
        }
        // Two companies have used this name: neither gets it.
        b.add_name(22, "Twin Peaks Inc");
        let mut names = SecurityNames::new();
        names.insert(("666666600".into(), "Invented Lodging Trust".into()), 9);
        names.insert(("777777700".into(), "Twin Peaks, Inc.".into()), 9);
        let l = link_securities(&names, &b);
        assert_eq!(l.company("666666600", "x"), Some(20));
        assert_eq!(l.company("777777700", "x"), None);
    }

    #[test]
    fn links_need_a_vote_and_a_full_name() {
        let mut names = SecurityNames::new();
        let mut add = |c: &str, n: &str, k: u32| {
            names.insert((c.to_string(), n.to_string()), k);
        };
        add("111111100", "Invented Robotics, Inc.", 40);
        add("111111100", "INVENTED ROBOTIC", 60);
        // Key-equal to a company, but not its name.
        add("222222200", "Commerce Bank", 5);
        add("", "Widgets Corp", 2);
        add("", "Widgets Co of Somewhere", 2);
        let l = link_securities(&names, &book());
        assert_eq!(l.company("111111AAA", "anything"), Some(1));
        assert_eq!(l.company("222222200", "Commerce Bank"), None);
        assert_eq!(l.company("", "Widgets Corp"), Some(3));
        assert_eq!(l.company("", "Widgets Co of Somewhere"), None);
        assert_eq!(
            l.refused,
            vec![Refused {
                name: "Commerce Bank".into(),
                filings: 5,
                cik: 2
            }]
        );
    }

    fn report(n: u32, restatement: bool, manager: bool, series: &[i32]) -> Report {
        Report {
            order: (format!("2026-08-{n:02}"), format!("a{n}")),
            restatement,
            original: !restatement,
            manager,
            series: series.iter().copied().collect(),
        }
    }

    #[test]
    fn restatements_replace_the_series_they_cover() {
        // Two originals for different series, one restating one series.
        let out = which_count(&[
            report(1, false, false, &[1, 2]),
            report(2, false, false, &[3]),
            report(3, true, false, &[2]),
        ]);
        assert_eq!(out, vec![(true, vec![2]), (true, vec![]), (true, vec![])]);
        // All series restated: the original no longer counts.
        let out = which_count(&[report(5, true, false, &[1]), report(1, false, false, &[1])]);
        assert_eq!(out, vec![(true, vec![]), (false, vec![])]);
        // A manager's restatement replaces the earlier report.
        let out = which_count(&[report(1, false, true, &[]), report(2, true, true, &[])]);
        assert_eq!(out, vec![(false, vec![]), (true, vec![])]);
        // The same report filed twice counts once; a different series set does not replace.
        let out = which_count(&[
            report(1, false, false, &[]),
            report(2, false, false, &[]),
            report(3, false, false, &[4]),
        ]);
        assert_eq!(out, vec![(false, vec![]), (true, vec![]), (true, vec![])]);
    }

    #[test]
    fn seasons_and_groups() {
        let r = BTreeMap::from([(2025, 400), (2026, 300), (2031, 1)]);
        assert_eq!(latest_full_season(&r), Some(2026));
        assert_eq!(latest_full_season(&BTreeMap::new()), None);
        let d = |s: &str| s.parse::<Date>().unwrap();
        assert_eq!(season_of(&d("2025-07-01")), 2026);
        assert_eq!(season_of(&d("2026-06-30")), 2026);
        assert_eq!(group_of(2, Some(false)), "say_on_pay");
        assert_eq!(group_of(2 | 1, Some(true)), "shareholder");
        assert_eq!(group_of(1, None), "directors");
        assert_eq!(group_of(4, None), "other");
        assert_eq!(category_names(3).len(), 2);
    }

    #[test]
    fn meeting_groups_add_all_matters_and_keep_the_most_reported() {
        let matter = |no: i32, group: &'static str, reports: i32| Matter {
            matter_no: no,
            wording: format!("m{no}"),
            categories: vec![],
            by_holder: None,
            group,
            funds: Some(Tally {
                reports,
                for_: 10.0,
                ..Tally::default()
            }),
            managers: None,
        };
        let m = summarise_meeting(
            "2026-05-14".into(),
            9,
            0,
            vec![
                matter(1, "directors", 1),
                matter(2, "directors", 5),
                matter(3, "other", 3),
            ],
            2,
        );
        assert_eq!(m.matters_total, 3);
        assert_eq!(
            m.matters.iter().map(|x| x.matter_no).collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(m.groups.len(), 2);
        assert_eq!((m.groups[0].matters, m.groups[0].funds.for_), (2, 20.0));
    }
}
