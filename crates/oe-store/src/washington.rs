//! Lobbying reports and federal contracts per company (migration
//! `0046_washington`, ADR 0020): load, link by exact name key, and read a
//! company's figures.
//!
//! These are separate public records about a company. Nothing here ties a
//! trade to a contract or a lobbying report, and nothing feeds an event, a
//! study, a model or the Lab.

use crate::db::{check_schema, StoreError};
use crate::f13::{issuer_key, reviewed_name_index, SHORT};
use crate::rows::{copy_field, copy_opt_num};
use oe_core::text::fold_accent;
use oe_edgar::lda::Report;
use oe_edgar::usaspending::Recipient;
use postgres::Client;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;

/// Rule that ties a lobbying client name to a company.
pub const CLIENT_RULE: &str = "washington.client_name_key@1";
/// Rule that ties a contract recipient to a company.
pub const RECIPIENT_RULE: &str = "washington.recipient_name_key@1";

/// Registrations carry no quarterly figures and are never "the report".
const REGISTRATIONS: [&str; 2] = ["RR", "RA"];

/// Lists on the company page.
pub const TOP_ISSUES: usize = 8;
pub const TOP_FIRMS: usize = 10;
pub const LATEST_REPORTS: usize = 15;
pub const TOP_AGENCIES: usize = 8;

// ---------------------------------------------------------------------------
// Names

/// What a name matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameLink {
    Company(i64),
    /// The key belongs to more than one company.
    Ambiguous,
    NoMatch,
}

/// Legal forms (and leftovers) that end a company name without telling
/// companies apart.
const LEGAL: &[&str] = &[
    "INC", "CORP", "CO", "LTD", "PLC", "LLC", "LLP", "LP", "NA", "SA", "NV", "AG", "SE", "THE",
    "AND", "COM", "DE", "DEL", "NEW",
];

/// Words that also end a name, but name another entity of the same family.
const FAMILY: &[&str] = &["HOLDING", "HOLDINGS", "HLDG", "HLDGS", "GROUP", "GRP"];

/// Forms of an unincorporated company: often a private firm, so it must agree
/// with the company's name in its [`FAMILY`] words too (`Citadel LLC` is not
/// `Citadel Holding Corp`).
const UNINCORPORATED: &[&str] = &["LLC", "LLP", "LP"];

/// One spelling for each legal form, wherever it stands in a name.
const SPELLINGS: &[(&str, &str)] = &[
    ("INCORPORATED", "INC"),
    ("CORPORATION", "CORP"),
    ("COMPANY", "CO"),
    ("COMPANIES", "COS"),
    ("LIMITED", "LTD"),
    ("HOLDING", "HOLDINGS"),
    ("HLDG", "HOLDINGS"),
    ("HLDGS", "HOLDINGS"),
    ("GRP", "GROUP"),
];

/// A company name's words with only its ending dropped (legal form,
/// "Holdings", "Group"), in order: `ExxonMobil Holdings Corp` and `EXXON
/// MOBIL CORP` agree once run together, `Commerce Bank` and `Bank of
/// Commerce` do not, nor `NY Sun Works` and `Sunworks`. [`issuer_key`] alone
/// is made for 13F holdings, where a CUSIP vouches for the name; here the
/// name is all there is.
fn all_words(name: &str) -> Vec<String> {
    let mut name = name.trim_end();
    if let Some(body) = name.strip_suffix('\\') {
        name = body.rfind('\\').map_or(body, |at| &body[..at]);
    }
    // The SEC's state suffix, with or without a space: `/DE/`, `INC / MA`.
    let body = name.strip_suffix('/').unwrap_or(name);
    if let Some((head, tail)) = body.rsplit_once('/') {
        let tail = tail.trim();
        if (1..=3).contains(&tail.len()) && tail.chars().all(|c| c.is_ascii_alphabetic()) {
            name = head;
        }
    }
    let name = name
        .to_uppercase()
        .replace(['&', '+'], " AND ")
        .replace(".COM", " COM");
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in name.chars() {
        let c = fold_accent(c);
        if c.is_alphanumeric() {
            word.extend(c.to_uppercase());
        } else if !matches!(c, '.' | '\'' | '\u{2019}') && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    for w in &mut words {
        for table in [SHORT, SPELLINGS] {
            if let Some((_, to)) = table.iter().find(|(from, _)| from == w) {
                *w = (*to).to_string();
            }
        }
    }
    if words.first().is_some_and(|w| w == "THE") {
        words.remove(0);
    }
    words
}

/// [`all_words`] with the ending dropped.
pub(crate) fn strict_words(name: &str, family: bool) -> Vec<String> {
    let mut words = all_words(name);
    loop {
        if words.ends_with(&["NATIONAL".into(), "ASSOCIATION".into()]) {
            words.truncate(words.len() - 2);
        } else if words.last().is_some_and(|w| {
            LEGAL.contains(&w.as_str()) || (family && FAMILY.contains(&w.as_str()))
        }) {
            words.pop();
        } else {
            return words;
        }
    }
}

/// [`strict_words`] run together, so `UNITEDHEALTH` and `UNITED HEALTH` agree.
pub fn strict_name(name: &str) -> String {
    strict_words(name, true).concat()
}

/// True when the name's last word (before any state suffix) is an
/// unincorporated form.
fn unincorporated(name: &str) -> bool {
    let compact: String = name
        .chars()
        .filter(|c| !matches!(c, '.'))
        .collect::<String>()
        .to_uppercase();
    compact
        .split(|c: char| !c.is_alphanumeric())
        .rfind(|w| !w.is_empty())
        .is_some_and(|w| UNINCORPORATED.contains(&w))
}

/// A name of one word (`Ceres`, `Atlas`, `Index`) is shared too easily: it
/// links only when it is a company's present name and the company is in the
/// SEC's ticker list or filed within this many years.
pub const ONE_WORD_ACTIVE_YEARS: i32 = 3;

/// A company at least this many 13F managers hold is known well enough that a
/// former name of it, or its name without "Holdings" or "Group", still means
/// it. For the rest the old names of shell companies (`Tech Scan`) and names
/// like `Alpha Technology Group` belong to unrelated firms too.
pub const WIDELY_HELD: i64 = 100;

/// A name last used before this day links nothing: the contract records start
/// in fiscal year 2008.
pub const FORMER_NAME_SINCE: &str = "2008-01-01";

/// The company names a record's name is matched against.
#[derive(Debug, Default, Clone)]
pub struct NameBook {
    /// The 13F name index: key → company, `None` when ambiguous.
    pub keys: HashMap<String, Option<i64>>,
    /// Each company's names as [`strict_name`], present and former.
    pub names: HashMap<i64, HashSet<String>>,
    /// The same with [`FAMILY`] words kept.
    pub full_names: HashMap<i64, HashSet<String>>,
    /// The present names as written ([`all_words`]), endings kept.
    pub exact: HashMap<i64, HashSet<String>>,
    /// The present names alone (both forms).
    pub present: HashMap<i64, HashSet<String>>,
    /// Companies in the ticker list or with a recent filing.
    pub active: HashSet<i64>,
    /// Companies with [`WIDELY_HELD`] managers.
    pub widely_held: HashSet<i64>,
}

/// The spellings a company name is known by: as written, and with the first
/// word moved behind the others, since the SEC writes a company named after a
/// person surname first (`SCHWAB CHARLES CORP`, `PRICE T ROWE GROUP INC`).
fn spellings(name: &str, family: bool) -> Vec<String> {
    let mut words = strict_words(name, family);
    if words.is_empty() {
        return Vec::new();
    }
    let written = words.concat();
    let end = words
        .iter()
        .position(|w| FAMILY.contains(&w.as_str()))
        .unwrap_or(words.len());
    if end > 1 {
        words[..end].rotate_left(1);
    }
    vec![written, words.concat()]
}

impl NameBook {
    /// A name the company had or has.
    pub fn add_name(&mut self, cik: i64, name: &str) {
        for (family, book) in [(true, &mut self.names), (false, &mut self.full_names)] {
            book.entry(cik).or_default().extend(spellings(name, family));
        }
    }

    /// The name the company has now (or had last).
    pub fn add_present(&mut self, cik: i64, name: &str) {
        self.add_name(cik, name);
        self.exact
            .entry(cik)
            .or_default()
            .insert(all_words(name).concat());
        for family in [true, false] {
            let names = self.present.entry(cik).or_default();
            names.extend(spellings(name, family));
        }
    }
}

/// Reads the [`NameBook`] from the database.
pub fn name_book(client: &mut Client) -> Result<NameBook, StoreError> {
    let mut book = NameBook {
        keys: reviewed_name_index(client)?.names,
        ..NameBook::default()
    };
    for row in client.query(
        "SELECT i.issuer_cik, i.issuer_name
           FROM ownership_issuer i JOIN filing f USING (accession)
          WHERE f.accepted_at >= $1::text::date
         UNION SELECT cik, name FROM issuer_alias
          WHERE to_on IS NULL OR to_on >= $1::text::date",
        &[&FORMER_NAME_SINCE],
    )? {
        book.add_name(row.get(0), row.get(1));
    }
    // The ticker list's name, and the one on the latest ownership filing.
    for row in client.query(
        "SELECT cik, name, true FROM sec_company
         UNION ALL
         SELECT cik, name, accepted_at >= now() - make_interval(years => $1) FROM (
             SELECT DISTINCT ON (i.issuer_cik) i.issuer_cik AS cik, i.issuer_name AS name,
                    f.accepted_at
               FROM ownership_issuer i JOIN filing f USING (accession)
              ORDER BY i.issuer_cik, f.accepted_at DESC) latest",
        &[&ONE_WORD_ACTIVE_YEARS],
    )? {
        let cik: i64 = row.get(0);
        book.add_present(cik, row.get(1));
        if row.get(2) {
            book.active.insert(cik);
        }
    }
    for row in client.query(
        "SELECT issuer_cik FROM f13_position
          WHERE issuer_cik IS NOT NULL AND period = (
                SELECT period FROM f13_period
                 WHERE managers * 2 >= (SELECT max(managers) FROM f13_period)
                 ORDER BY period DESC LIMIT 1)
          GROUP BY issuer_cik HAVING count(DISTINCT filer_cik) >= $1",
        &[&WIDELY_HELD],
    )? {
        book.widely_held.insert(row.get(0));
    }
    Ok(book)
}

/// The company `name` is the name of: the 13F name key finds it, and one of
/// that company's names must then agree word for word ([`strict_name`]). Text
/// after "f/k/a", "on behalf of" or in brackets is not guessed at.
pub fn name_link(book: &NameBook, name: &str) -> NameLink {
    let key = issuer_key(name);
    if key.len() < 2 {
        return NameLink::NoMatch;
    }
    match book.keys.get(&key) {
        Some(Some(cik)) => {
            let widely = book.widely_held.contains(cik);
            // "Holdings" and "Group" count unless the company is well known,
            // and always for an unincorporated name.
            let family = widely && !unincorporated(name);
            let words = strict_words(name, family);
            let strict = words.concat();
            let present = book.present.get(cik).is_some_and(|n| n.contains(&strict));
            let allowed = match (words.len() < 2, present) {
                (true, present) => present && book.active.contains(cik),
                (false, true) => true,
                (false, false) => widely,
            };
            if !allowed {
                return NameLink::NoMatch;
            }
            if words.len() < 2 {
                let written = all_words(name);
                // `Compass Group PLC` is not `Compass, Inc.`: a "Group" or
                // "Holdings" the company does not have is another firm.
                if written.iter().any(|w| FAMILY.contains(&w.as_str()))
                    && !book
                        .full_names
                        .get(cik)
                        .is_some_and(|n| n.contains(&strict_words(name, false).concat()))
                {
                    return NameLink::NoMatch;
                }
                // Nor is `Team Corporation` the little known `Team, Inc.`.
                if !widely
                    && !book
                        .exact
                        .get(cik)
                        .is_some_and(|n| n.contains(&written.concat()))
                {
                    return NameLink::NoMatch;
                }
            }
            let names = if family {
                &book.names
            } else {
                &book.full_names
            };
            match names.get(cik) {
                Some(names) if names.contains(&strict) => NameLink::Company(*cik),
                _ => NameLink::NoMatch,
            }
        }
        Some(None) => NameLink::Ambiguous,
        None => NameLink::NoMatch,
    }
}

// ---------------------------------------------------------------------------
// Lobbying: load

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LdaLoadReport {
    pub new: u64,
    /// Already in the ledger.
    pub known: u64,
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

/// PostgreSQL text cannot hold a NUL.
fn clean(s: &str) -> String {
    copy_field(&s.replace('\0', ""))
}

/// Appends reports not yet in the ledger, in one transaction. A report that
/// is already there is left exactly as it is, so a repeat load writes
/// nothing.
pub fn load_reports(client: &mut Client, reports: &[Report]) -> Result<LdaLoadReport, StoreError> {
    check_schema(client)?;
    let ids: Vec<&str> = reports.iter().map(|r| r.uuid.as_str()).collect();
    let known: HashSet<String> = client
        .query("SELECT uuid FROM lda_report WHERE uuid = ANY($1)", &[&ids])?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let mut seen = HashSet::new();
    let new: Vec<&Report> = reports
        .iter()
        .filter(|r| !known.contains(&r.uuid) && seen.insert(r.uuid.as_str()))
        .collect();
    let out = LdaLoadReport {
        new: new.len() as u64,
        known: known.len() as u64,
    };
    if new.is_empty() {
        return Ok(out);
    }
    let mut tx = client.transaction()?;
    tx.batch_execute(
        "CREATE TEMP TABLE lda_stage (LIKE lda_report INCLUDING DEFAULTS) ON COMMIT DROP",
    )?;
    {
        let mut w = tx.copy_in(
            "COPY lda_stage (uuid, filing_type, year, period, posted_at, known_on, client_id,
                 client_name, registrant_id, registrant_name, income, expenses, lobbyists,
                 covered_positions, document_url) FROM STDIN",
        )?;
        for r in &new {
            // known_on is filled from posted_at below; the COPY needs a value.
            let line = [
                clean(&r.uuid),
                clean(&r.filing_type),
                r.year.to_string(),
                clean(&r.period),
                clean(&r.posted_at),
                "1970-01-01".to_string(),
                r.client_id.to_string(),
                clean(&r.client_name),
                r.registrant_id.to_string(),
                clean(&r.registrant_name),
                copy_opt_num(r.income),
                copy_opt_num(r.expenses),
                r.lobbyists.to_string(),
                r.covered_positions.to_string(),
                clean(&r.document_url),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
        }
        w.finish()?;
    }
    tx.batch_execute(
        "UPDATE lda_stage SET known_on = (posted_at AT TIME ZONE 'America/New_York')::date;
         INSERT INTO lda_report SELECT * FROM lda_stage",
    )?;
    {
        let mut w = tx.copy_in(
            "COPY lda_activity (report_uuid, seq, issue_code, issue_name, description,
                 government_entities) FROM STDIN",
        )?;
        for r in &new {
            for (i, a) in r.activities.iter().enumerate() {
                let line = [
                    clean(&r.uuid),
                    (i + 1).to_string(),
                    clean(&a.issue_code),
                    clean(&a.issue_name),
                    clean(&a.description),
                    array(&a.government_entities),
                ]
                .join("\t");
                w.write_all(line.as_bytes())?;
                w.write_all(b"\n")?;
            }
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(out)
}

/// What one sweep read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sweep {
    /// A full sweep of one year and period.
    pub period: Option<(i32, String)>,
    /// Or everything posted after this day (`yyyy-mm-dd`).
    pub since: Option<String>,
    /// When the sweep started (seconds since 1970, UTC).
    pub started_at: i64,
    /// The count the service stated.
    pub expected: u64,
    /// Distinct reports kept.
    pub kept: u64,
}

impl Sweep {
    /// A period with no report at all is not "read in full": it has not
    /// happened yet, or the answer was wrong.
    pub fn complete(&self) -> bool {
        self.kept == self.expected && (self.since.is_some() || self.kept > 0)
    }
}

/// The day to fetch from on the next incremental run (the day before the last
/// one that covered everything, or before the first full sweep), `None` when
/// no period was ever read in full.
pub fn lda_resume_day(client: &mut Client) -> Result<Option<String>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query_one(
            "SELECT (coalesce(
                (SELECT max(started_at) FROM lda_sweep WHERE complete AND advances),
                (SELECT min(started_at) FROM lda_sweep WHERE complete AND period IS NOT NULL)
             ) AT TIME ZONE 'America/New_York')::date::text",
            &[],
        )?
        .get(0))
}

/// Logs a sweep. An incremental sweep moves the start of the next one only
/// when it is complete and started no later than the day that start stands
/// for (a later `--since` would leave a gap).
pub fn log_sweep(client: &mut Client, s: &Sweep) -> Result<bool, StoreError> {
    let advances = match (&s.since, lda_resume_day(client)?) {
        (Some(since), Some(resume)) => s.complete() && since.as_str() <= resume.as_str(),
        _ => false,
    };
    let (year, period) = match &s.period {
        Some((y, p)) => (Some(*y), Some(p.as_str())),
        None => (None, None),
    };
    client.execute(
        "INSERT INTO lda_sweep (year, period, since, started_at, expected, kept, complete, advances)
         VALUES ($1, $2, ($3::text)::date, to_timestamp($4::float8), $5, $6, $7, $8)",
        &[
            &year,
            &period,
            &s.since,
            &(s.started_at as f64),
            &(s.expected as i64),
            &(s.kept as i64),
            &s.complete(),
            &advances,
        ],
    )?;
    Ok(advances)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LinkCounts {
    pub names: u64,
    pub linked: u64,
    pub ambiguous: u64,
    /// The stored links differed and were rewritten.
    pub changed: bool,
}

/// Rebuilds `lda_client_link` from every client name in the ledger; writes
/// only when the links differ.
pub fn link_clients(client: &mut Client) -> Result<LinkCounts, StoreError> {
    let book = name_book(client)?;
    let mut counts = LinkCounts::default();
    let mut links: BTreeMap<String, i64> = BTreeMap::new();
    for row in client.query("SELECT DISTINCT client_name FROM lda_report", &[])? {
        let name: String = row.get(0);
        counts.names += 1;
        match name_link(&book, &name) {
            NameLink::Company(cik) => {
                links.insert(name, cik);
            }
            NameLink::Ambiguous => counts.ambiguous += 1,
            NameLink::NoMatch => {}
        }
    }
    counts.linked = links.len() as u64;
    let old: BTreeMap<String, i64> = client
        .query(
            "SELECT client_name, issuer_cik FROM lda_client_link WHERE rule = $1",
            &[&CLIENT_RULE],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    let others: i64 = client
        .query_one(
            "SELECT count(*) FROM lda_client_link WHERE rule <> $1",
            &[&CLIENT_RULE],
        )?
        .get(0);
    if old == links && others == 0 {
        return Ok(counts);
    }
    counts.changed = true;
    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE lda_client_link")?;
    {
        let mut w =
            tx.copy_in("COPY lda_client_link (client_name, issuer_cik, rule) FROM STDIN")?;
        for (name, cik) in &links {
            writeln!(w, "{}\t{cik}\t{CLIENT_RULE}", copy_field(name))?;
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(counts)
}

// ---------------------------------------------------------------------------
// Contracts: link and load

/// A recipient tied to a company.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkedRecipient {
    pub recipient: Recipient,
    pub issuer_cik: i64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct RecipientLinks {
    pub linked: Vec<LinkedRecipient>,
    /// Recipients of levels `P` and `R` looked at.
    pub considered: u64,
    pub ambiguous: u64,
    /// Matched by name, but the reviewed list says it is not that company.
    pub refused: u64,
    /// Matched by name and not on the reviewed list: not used.
    pub to_review: Vec<LinkedRecipient>,
}

/// The reviewed recipients: id to (company, whether it is that company).
///
/// Among some 85,000 contractors, unrelated ones often carry a listed company's
/// exact name (Gentex, Snap, American Apparel), and the service's parent
/// records sometimes hold another group's businesses, so a name match is only
/// a candidate.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct RecipientReview(HashMap<String, (i64, bool)>);

/// The list in the repository, `registry/contract-recipients.tsv`.
pub fn recipient_review() -> Result<RecipientReview, String> {
    parse_recipient_review(include_str!("../../../registry/contract-recipients.tsv"))
}

/// Reads the list: a header, then `recipient_id, issuer_cik, link (yes/no), ...`
/// separated by tabs; lines starting with `#` are comments.
pub fn parse_recipient_review(text: &str) -> Result<RecipientReview, String> {
    let mut out = HashMap::new();
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'));
    match lines.next() {
        Some((_, l)) if l.starts_with("recipient_id\tissuer_cik\tlink\t") => {}
        _ => return Err("contract recipients: no header line".into()),
    }
    for (i, l) in lines {
        let bad = |what: &str| format!("contract recipients, line {}: {what}", i + 1);
        let cells: Vec<&str> = l.split('\t').collect();
        let [id, cik, link, basis, name, _state] = cells[..] else {
            return Err(bad("six columns expected"));
        };
        if id.is_empty() || basis.is_empty() || name.is_empty() {
            return Err(bad("id, basis and name are needed"));
        }
        let cik = cik.parse().map_err(|_| bad("not a CIK"))?;
        let yes = match link {
            "yes" => true,
            "no" => false,
            _ => return Err(bad("link must be yes or no")),
        };
        if out.insert(id.to_string(), (cik, yes)).is_some() {
            return Err(bad("this recipient is listed twice"));
        }
    }
    Ok(RecipientReview(out))
}

impl RecipientLinks {
    /// Keeps only the links the reviewed list confirms for the same company.
    pub fn reviewed(mut self, review: &RecipientReview) -> RecipientLinks {
        for l in std::mem::take(&mut self.linked) {
            match review.0.get(&l.recipient.id) {
                Some((cik, yes)) if *cik == l.issuer_cik => {
                    if *yes {
                        self.linked.push(l);
                    } else {
                        self.refused += 1;
                    }
                }
                _ => self.to_review.push(l),
            }
        }
        self
    }
}

/// The recipients of levels `P` and `R` (a `C` is inside its parent) whose
/// name matches one company: candidates for [`RecipientLinks::reviewed`].
pub fn link_recipient_names(book: &NameBook, recipients: &[Recipient]) -> RecipientLinks {
    let mut out = RecipientLinks::default();
    let mut seen = HashSet::new();
    for r in recipients {
        if !matches!(r.level.as_str(), "P" | "R") || !seen.insert(r.id.as_str()) {
            continue;
        }
        out.considered += 1;
        match name_link(book, &r.name) {
            NameLink::Company(issuer_cik) => out.linked.push(LinkedRecipient {
                recipient: r.clone(),
                issuer_cik,
            }),
            NameLink::Ambiguous => out.ambiguous += 1,
            NameLink::NoMatch => {}
        }
    }
    out
}

/// [`link_recipient_names`] with the database's company names, kept to what the
/// reviewed list confirms.
pub fn link_recipients(
    client: &mut Client,
    recipients: &[Recipient],
    review: &RecipientReview,
) -> Result<RecipientLinks, StoreError> {
    Ok(link_recipient_names(&name_book(client)?, recipients).reviewed(review))
}

/// One recipient's figures as fetched.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipientFigures {
    pub recipient: LinkedRecipient,
    /// `yyyy-mm-dd`.
    pub fetched_on: String,
    /// `(fiscal year, obligations)`.
    pub years: Vec<(i32, f64)>,
    /// `(awarding agency, obligations)`, largest first.
    pub agencies: Vec<(String, f64)>,
}

/// Replaces one recipient's rows, unless they already say exactly this.
/// Returns whether anything was written.
pub fn replace_recipient(client: &mut Client, f: &RecipientFigures) -> Result<bool, StoreError> {
    check_schema(client)?;
    let r = &f.recipient.recipient;
    let uei = (!r.uei.is_empty()).then_some(r.uei.as_str());
    let old = client.query_opt(
        "SELECT uei, name, level, issuer_cik, rule, last_12m, fetched_on::text
         FROM contract_recipient WHERE recipient_id = $1",
        &[&r.id],
    )?;
    let same_head = old.is_some_and(|o| {
        o.get::<_, Option<String>>(0).as_deref() == uei
            && o.get::<_, String>(1) == r.name
            && o.get::<_, String>(2) == r.level
            && o.get::<_, i64>(3) == f.recipient.issuer_cik
            && o.get::<_, String>(4) == RECIPIENT_RULE
            && o.get::<_, Option<f64>>(5) == Some(r.amount)
            && o.get::<_, String>(6) == f.fetched_on
    });
    if same_head {
        let years: Vec<(i32, f64)> = client
            .query(
                "SELECT fiscal_year, amount FROM contract_year WHERE recipient_id = $1
                 ORDER BY fiscal_year",
                &[&r.id],
            )?
            .iter()
            .map(|x| (x.get(0), x.get(1)))
            .collect();
        let agencies: Vec<(String, f64)> = client
            .query(
                "SELECT agency, amount FROM contract_agency WHERE recipient_id = $1 ORDER BY rank",
                &[&r.id],
            )?
            .iter()
            .map(|x| (x.get(0), x.get(1)))
            .collect();
        if years == f.years && agencies == f.agencies {
            return Ok(false);
        }
    }
    let mut tx = client.transaction()?;
    tx.execute(
        "DELETE FROM contract_recipient WHERE recipient_id = $1",
        &[&r.id],
    )?;
    tx.execute(
        "INSERT INTO contract_recipient (recipient_id, uei, name, level, issuer_cik, rule,
             last_12m, fetched_on) VALUES ($1, $2, $3, $4, $5, $6, $7, ($8::text)::date)",
        &[
            &r.id,
            &uei,
            &r.name,
            &r.level,
            &f.recipient.issuer_cik,
            &RECIPIENT_RULE,
            &r.amount,
            &f.fetched_on,
        ],
    )?;
    for (year, amount) in &f.years {
        tx.execute(
            "INSERT INTO contract_year (recipient_id, fiscal_year, amount) VALUES ($1, $2, $3)
             ON CONFLICT (recipient_id, fiscal_year) DO NOTHING",
            &[&r.id, year, amount],
        )?;
    }
    for (rank, (agency, amount)) in f.agencies.iter().enumerate() {
        tx.execute(
            "INSERT INTO contract_agency (recipient_id, rank, agency, amount)
             VALUES ($1, $2, $3, $4)",
            &[&r.id, &(rank as i32 + 1), agency, amount],
        )?;
    }
    tx.commit()?;
    Ok(true)
}

/// Drops the recipients no longer linked (after a full list was linked).
pub fn drop_unlinked_recipients(client: &mut Client, keep: &[String]) -> Result<u64, StoreError> {
    Ok(client.execute(
        "DELETE FROM contract_recipient WHERE NOT (recipient_id = ANY($1))",
        &[&keep],
    )?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractRun {
    /// Seconds since 1970, UTC.
    pub started_at: i64,
    pub listed: u64,
    pub linked: u64,
    pub fetched: u64,
    pub failed: u64,
    /// Every linked recipient was handled (no `--limit`, no failure).
    pub complete: bool,
}

pub fn log_contract_run(client: &mut Client, r: &ContractRun) -> Result<(), StoreError> {
    check_schema(client)?;
    client.execute(
        "INSERT INTO contract_run (started_at, listed, linked, fetched, failed, complete)
         VALUES (to_timestamp($1::float8), $2, $3, $4, $5, $6)",
        &[
            &(r.started_at as f64),
            &(r.listed as i32),
            &(r.linked as i32),
            &(r.fetched as i32),
            &(r.failed as i32),
            &r.complete,
        ],
    )?;
    Ok(())
}

/// Days since the last complete contracts run, `None` when there was none.
pub fn contract_run_age_days(client: &mut Client) -> Result<Option<i32>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query_one(
            "SELECT (current_date - max(finished_at)::date)::int FROM contract_run WHERE complete",
            &[],
        )?
        .get(0))
}

// ---------------------------------------------------------------------------
// Reads

/// A (year, period) read in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPeriod {
    pub year: i32,
    /// 1 to 4.
    pub quarter: u32,
    /// Day the sweep was run.
    pub read_on: String,
}

pub fn quarter_of_period(period: &str) -> Option<u32> {
    oe_edgar::lda::QUARTERS
        .iter()
        .position(|p| *p == period)
        .map(|i| i as u32 + 1)
}

/// The day a quarter's reports are due (`yyyy-mm-dd`): the 20th of the month
/// after it.
fn reports_due(year: i32, quarter: u32) -> String {
    match quarter {
        4 => format!("{}-01-20", year + 1),
        q => format!("{year}-{:02}-20", q * 3 + 1),
    }
}

/// One current report of the company (the latest posted for its registrant,
/// client, year and period).
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentReport {
    pub uuid: String,
    pub filing_type: String,
    pub year: i32,
    pub quarter: u32,
    pub known_on: String,
    pub registrant: String,
    pub client: String,
    pub income: Option<f64>,
    pub expenses: Option<f64>,
    pub lobbyists: i32,
    pub covered_positions: i32,
    pub url: String,
    /// `(issue code, issue name)`, one per code.
    pub issues: Vec<(String, String)>,
}

impl CurrentReport {
    /// The company's own report: it states expenses, or states no amount and
    /// the registrant is the client.
    pub fn is_own(&self) -> bool {
        self.expenses.is_some()
            || (self.income.is_none() && issuer_key(&self.registrant) == issuer_key(&self.client))
    }

    pub fn amount(&self) -> Option<f64> {
        if self.is_own() {
            self.expenses
        } else {
            self.income
        }
    }
}

/// How a quarter's total was worked out. Outside firms are never added to the
/// company's own expenses: those already include what it pays them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// The company's own expenses.
    Own,
    /// The sum of the outside firms' income.
    Firms,
    /// No amount in any report.
    None,
}

impl Basis {
    pub fn as_str(self) -> &'static str {
        match self {
            Basis::Own => "own",
            Basis::Firms => "firms",
            Basis::None => "none",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuarterFigure {
    pub year: i32,
    pub quarter: u32,
    pub own: Option<f64>,
    pub firms: Option<f64>,
    pub total: Option<f64>,
    pub basis: Basis,
    pub own_reports: u32,
    pub firm_reports: u32,
    /// Reports with no amount (under $5,000 or none reported).
    pub reports_without_amount: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueCount {
    pub code: String,
    pub name: String,
    pub reports: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Firm {
    pub name: String,
    pub reports: u32,
    /// `None` when no report states an amount.
    pub income: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lobbying {
    pub periods: Vec<LoadedPeriod>,
    /// Latest day any sweep read reports.
    pub accessed_on: Option<String>,
    /// One per loaded quarter, oldest first.
    pub quarters: Vec<QuarterFigure>,
    pub issues: Vec<IssueCount>,
    pub firms: Vec<Firm>,
    pub latest: Vec<CurrentReport>,
    pub client_names: Vec<String>,
    pub reports_total: u64,
}

fn add(total: &mut Option<f64>, amount: Option<f64>) {
    if let Some(a) = amount {
        *total = Some(total.unwrap_or(0.0) + a);
    }
}

/// Quarter figures, top issues and firms from the current reports.
pub fn summarize_lobbying(
    periods: Vec<LoadedPeriod>,
    accessed_on: Option<String>,
    mut reports: Vec<CurrentReport>,
) -> Lobbying {
    let mut quarters: Vec<QuarterFigure> = periods
        .iter()
        .map(|p| QuarterFigure {
            year: p.year,
            quarter: p.quarter,
            own: None,
            firms: None,
            total: None,
            basis: Basis::None,
            own_reports: 0,
            firm_reports: 0,
            reports_without_amount: 0,
        })
        .collect();
    quarters.sort_by_key(|q| (q.year, q.quarter));
    let mut issues: BTreeMap<String, (String, u32)> = BTreeMap::new();
    let mut firms: BTreeMap<String, Firm> = BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    for r in &reports {
        let own = r.is_own();
        if let Some(q) = quarters
            .iter_mut()
            .find(|q| q.year == r.year && q.quarter == r.quarter)
        {
            if own {
                q.own_reports += 1;
                add(&mut q.own, r.expenses);
            } else {
                q.firm_reports += 1;
                add(&mut q.firms, r.income);
            }
            if r.amount().is_none() {
                q.reports_without_amount += 1;
            }
        }
        if !own {
            let f = firms.entry(r.registrant.clone()).or_insert_with(|| Firm {
                name: r.registrant.clone(),
                reports: 0,
                income: None,
            });
            f.reports += 1;
            add(&mut f.income, r.income);
        }
        for (code, name) in &r.issues {
            let e = issues.entry(code.clone()).or_insert((name.clone(), 0));
            e.1 += 1;
        }
        if !names.contains(&r.client) {
            names.push(r.client.clone());
        }
    }
    for q in &mut quarters {
        (q.total, q.basis) = match (q.own, q.firms) {
            (Some(o), _) => (Some(o), Basis::Own),
            (None, Some(f)) => (Some(f), Basis::Firms),
            (None, None) => (None, Basis::None),
        };
    }
    let mut issues: Vec<IssueCount> = issues
        .into_iter()
        .map(|(code, (name, reports))| IssueCount {
            code,
            name,
            reports,
        })
        .collect();
    issues.sort_by(|a, b| b.reports.cmp(&a.reports).then_with(|| a.code.cmp(&b.code)));
    issues.truncate(TOP_ISSUES);
    let mut firms: Vec<Firm> = firms.into_values().collect();
    firms.sort_by(|a, b| {
        b.income
            .unwrap_or(0.0)
            .total_cmp(&a.income.unwrap_or(0.0))
            .then_with(|| b.reports.cmp(&a.reports))
            .then_with(|| a.name.cmp(&b.name))
    });
    firms.truncate(TOP_FIRMS);
    names.sort();
    let reports_total = reports.len() as u64;
    reports.sort_by(|a, b| {
        b.known_on
            .cmp(&a.known_on)
            .then_with(|| (b.year, b.quarter).cmp(&(a.year, a.quarter)))
            .then_with(|| a.uuid.cmp(&b.uuid))
    });
    reports.truncate(LATEST_REPORTS);
    Lobbying {
        periods,
        accessed_on,
        quarters,
        issues,
        firms,
        latest: reports,
        client_names: names,
        reports_total,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContractRecipient {
    pub id: String,
    pub uei: Option<String>,
    pub name: String,
    pub level: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FiscalYear {
    pub year: i32,
    pub amount: f64,
    /// The year was not over when the figures were fetched.
    pub unfinished: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Contracts {
    /// A full run has been made (so "none found" can be said).
    pub loaded: bool,
    /// Oldest day the shown figures were fetched.
    pub fetched_on: Option<String>,
    pub years: Vec<FiscalYear>,
    pub agencies: Vec<(String, f64)>,
    pub recipients: Vec<ContractRecipient>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Washington {
    pub cik: i64,
    pub lobbying: Lobbying,
    /// `None` when reading "as of" a day: the figures are today's totals.
    pub contracts: Option<Contracts>,
}

/// The US federal fiscal year a day falls in (it starts on 1 October).
pub fn fiscal_year_of(day: &str) -> Option<i32> {
    let year: i32 = day.get(0..4)?.parse().ok()?;
    let month: u32 = day.get(5..7)?.parse().ok()?;
    Some(year + i32::from(month >= 10))
}

fn lobbying(client: &mut Client, cik: i64, as_of: Option<&str>) -> Result<Lobbying, StoreError> {
    let mut periods = Vec::new();
    for r in client.query(
        // Runs that advance read everything posted since the sweeps before them.
        "SELECT year, period, (greatest(max(started_at),
                (SELECT max(started_at) FROM lda_sweep WHERE advances))
                AT TIME ZONE 'America/New_York')::date::text
         FROM lda_sweep WHERE complete AND period IS NOT NULL
         GROUP BY year, period",
        &[],
    )? {
        let (year, read_on): (i32, String) = (r.get(0), r.get(2));
        if let Some(quarter) = quarter_of_period(r.get(1)) {
            // Before the deadline most reports are missing: not shown yet.
            if read_on > reports_due(year, quarter) {
                periods.push(LoadedPeriod {
                    year,
                    quarter,
                    read_on,
                });
            }
        }
    }
    periods.sort_by_key(|p| (p.year, p.quarter));
    let accessed_on: Option<String> = client
        .query_one(
            "SELECT (max(started_at) AT TIME ZONE 'America/New_York')::date::text
             FROM lda_sweep WHERE complete",
            &[],
        )?
        .get(0);
    let registrations: Vec<&str> = REGISTRATIONS.to_vec();
    // The latest posted statement per registrant, client, year and period is
    // chosen first; only then must its client name be one linked here (an
    // amendment that renames the client replaces the figures all the same).
    let rows = client.query(
        "WITH names AS (SELECT client_name FROM lda_client_link WHERE issuer_cik = $1),
         ids AS (SELECT DISTINCT client_id FROM lda_report
                 WHERE client_name IN (SELECT client_name FROM names)),
         current AS (
             SELECT DISTINCT ON (registrant_id, client_id, year, period) *
             FROM lda_report
             WHERE client_id IN (SELECT client_id FROM ids)
               AND NOT (filing_type = ANY($2))
               AND ($3::text IS NULL OR known_on <= ($3::text)::date)
             ORDER BY registrant_id, client_id, year, period, posted_at DESC, uuid DESC)
         SELECT uuid, filing_type, year, period, known_on::text, registrant_name, client_name,
                income, expenses, lobbyists, covered_positions, document_url
         FROM current WHERE client_name IN (SELECT client_name FROM names)",
        &[&cik, &registrations, &as_of],
    )?;
    let mut reports = Vec::new();
    for r in rows {
        let year: i32 = r.get(2);
        let Some(quarter) = quarter_of_period(r.get(3)) else {
            continue;
        };
        // Only periods read in full, so a total is never partly loaded.
        if !periods
            .iter()
            .any(|p| p.year == year && p.quarter == quarter)
        {
            continue;
        }
        reports.push(CurrentReport {
            uuid: r.get(0),
            filing_type: r.get(1),
            year,
            quarter,
            known_on: r.get(4),
            registrant: r.get(5),
            client: r.get(6),
            income: r.get(7),
            expenses: r.get(8),
            lobbyists: r.get(9),
            covered_positions: r.get(10),
            url: r.get(11),
            issues: Vec::new(),
        });
    }
    let ids: Vec<&str> = reports.iter().map(|r| r.uuid.as_str()).collect();
    let mut issues: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for r in client.query(
        "SELECT report_uuid, issue_code, issue_name FROM lda_activity
         WHERE report_uuid = ANY($1) ORDER BY report_uuid, seq",
        &[&ids],
    )? {
        let list = issues.entry(r.get(0)).or_default();
        let code: String = r.get(1);
        if !code.is_empty() && !list.iter().any(|(c, _)| *c == code) {
            list.push((code, r.get(2)));
        }
    }
    for r in &mut reports {
        r.issues = issues.remove(&r.uuid).unwrap_or_default();
    }
    Ok(summarize_lobbying(periods, accessed_on, reports))
}

fn contracts(client: &mut Client, cik: i64) -> Result<Contracts, StoreError> {
    let loaded: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM contract_run WHERE complete)",
            &[],
        )?
        .get(0);
    let recipients: Vec<ContractRecipient> = client
        .query(
            "SELECT recipient_id, uei, name, level FROM contract_recipient
             WHERE issuer_cik = $1 ORDER BY last_12m DESC NULLS LAST, recipient_id",
            &[&cik],
        )?
        .iter()
        .map(|r| ContractRecipient {
            id: r.get(0),
            uei: r.get(1),
            name: r.get(2),
            level: r.get(3),
        })
        .collect();
    let fetched_on: Option<String> = client
        .query_one(
            "SELECT min(fetched_on)::text FROM contract_recipient WHERE issuer_cik = $1",
            &[&cik],
        )?
        .get(0);
    let fetched_on = match fetched_on {
        Some(d) => Some(d),
        None => client
            .query_one(
                "SELECT max(finished_at)::date::text FROM contract_run WHERE complete",
                &[],
            )?
            .get(0),
    };
    let unfinished_from = fetched_on.as_deref().and_then(fiscal_year_of);
    let years = client
        .query(
            "SELECT y.fiscal_year, sum(y.amount) FROM contract_year y
             JOIN contract_recipient r USING (recipient_id)
             WHERE r.issuer_cik = $1 GROUP BY y.fiscal_year ORDER BY y.fiscal_year",
            &[&cik],
        )?
        .iter()
        .map(|r| {
            let year: i32 = r.get(0);
            FiscalYear {
                year,
                amount: r.get(1),
                unfinished: unfinished_from.is_some_and(|f| year >= f),
            }
        })
        .collect();
    let agencies = client
        .query(
            "SELECT a.agency, sum(a.amount) FROM contract_agency a
             JOIN contract_recipient r USING (recipient_id)
             WHERE r.issuer_cik = $1 GROUP BY a.agency ORDER BY 2 DESC, 1 LIMIT $2",
            &[&cik, &(TOP_AGENCIES as i64)],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    Ok(Contracts {
        loaded,
        fetched_on,
        years,
        agencies,
        recipients,
    })
}

/// A company's lobbying figures and federal contracts. With `as_of`, lobbying
/// reports posted later are not used and no contract figures are given: they
/// are today's totals and were not known then.
pub fn company_washington(
    client: &mut Client,
    cik: i64,
    as_of: Option<&str>,
) -> Result<Washington, StoreError> {
    check_schema(client)?;
    let lobbying = lobbying(client, cik, as_of)?;
    let contracts = match as_of {
        None => Some(contracts(client, cik)?),
        Some(_) => None,
    };
    Ok(Washington {
        cik,
        lobbying,
        contracts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(registrant: &str, income: Option<f64>, expenses: Option<f64>) -> CurrentReport {
        CurrentReport {
            uuid: format!("{registrant}-{income:?}-{expenses:?}"),
            filing_type: "Q1".into(),
            year: 2026,
            quarter: 1,
            known_on: "2026-04-20".into(),
            registrant: registrant.into(),
            client: "Example Corp".into(),
            income,
            expenses,
            lobbyists: 1,
            covered_positions: 0,
            url: String::new(),
            issues: vec![("TAX".into(), "Taxation".into())],
        }
    }

    fn q1() -> Vec<LoadedPeriod> {
        vec![LoadedPeriod {
            year: 2026,
            quarter: 1,
            read_on: "2026-05-01".into(),
        }]
    }

    #[test]
    fn own_expenses_are_never_added_to_the_firms_income() {
        let out = summarize_lobbying(
            q1(),
            None,
            vec![
                report("EXAMPLE CORP", None, Some(500_000.0)),
                report("FIRM A", Some(40_000.0), None),
                report("FIRM B", None, None),
            ],
        );
        let q = &out.quarters[0];
        assert_eq!(
            (q.own, q.firms, q.total, q.basis),
            (Some(500_000.0), Some(40_000.0), Some(500_000.0), Basis::Own)
        );
        assert_eq!(
            (q.own_reports, q.firm_reports, q.reports_without_amount),
            (1, 2, 1)
        );
        assert_eq!(out.firms.len(), 2);
        assert_eq!(out.firms[1].income, None, "no amount is not zero");
    }

    #[test]
    fn without_own_expenses_the_firms_are_summed() {
        let out = summarize_lobbying(
            q1(),
            None,
            vec![
                report("FIRM A", Some(40_000.0), None),
                report("FIRM B", Some(10_000.0), None),
                report("EXAMPLE CORP", None, None),
            ],
        );
        let q = &out.quarters[0];
        assert_eq!((q.total, q.basis), (Some(50_000.0), Basis::Firms));
        assert_eq!((q.own_reports, q.reports_without_amount), (1, 1));
        assert_eq!(out.issues[0].reports, 3);
    }

    #[test]
    fn a_quarter_with_no_report_has_no_total() {
        let out = summarize_lobbying(q1(), None, Vec::new());
        assert_eq!(out.quarters[0].total, None);
        assert_eq!(out.quarters[0].basis, Basis::None);
    }

    fn index() -> NameBook {
        let mut book = NameBook::default();
        for (name, cik) in [
            ("Example Corp", Some(1)),
            ("Twin Industries Inc", None),
            ("Meridian", Some(3)),
        ] {
            book.keys.insert(issuer_key(name), cik);
            if let Some(cik) = cik {
                book.add_present(cik, name);
                book.active.insert(cik);
            }
        }
        book
    }

    #[test]
    fn a_shared_name_key_is_not_enough() {
        // Invented names that reduce to the same 13F key as the company's.
        for (company, other) in [
            ("Sunzeta, Inc.", "NY Sun Zeta"),
            ("Bank of Exampleton Holdings", "Exampleton Bank"),
            ("AG Zenith Group III, Inc.", "Holdings Zenith Co., L.P."),
        ] {
            let mut book = NameBook::default();
            book.keys.insert(issuer_key(company), Some(7));
            book.add_present(7, company);
            book.active.insert(7);
            assert_eq!(issuer_key(company), issuer_key(other), "{other}");
            assert_eq!(name_link(&book, other), NameLink::NoMatch, "{other}");
            assert_eq!(name_link(&book, company), NameLink::Company(7));
        }
    }

    #[test]
    fn an_unincorporated_name_keeps_the_family_words() {
        let mut book = NameBook::default();
        book.keys.insert(issuer_key("Zenith Holding Corp"), Some(9));
        book.add_present(9, "Zenith Holding Corp");
        assert_eq!(name_link(&book, "Zenith"), NameLink::NoMatch, "gone");
        book.active.insert(9);
        assert_eq!(name_link(&book, "ZENITH, L.L.C."), NameLink::NoMatch);
        assert_eq!(name_link(&book, "Zenith Holding LLC"), NameLink::Company(9));
        assert_eq!(
            name_link(&book, "Zenith"),
            NameLink::NoMatch,
            "little known"
        );
        book.widely_held.insert(9);
        assert_eq!(name_link(&book, "Zenith"), NameLink::Company(9));
    }

    #[test]
    fn a_one_word_name_is_not_claimed_by_a_former_name() {
        let mut book = NameBook::default();
        book.keys.insert(issuer_key("Zenith"), Some(4));
        book.add_name(4, "Zenith Holdings Inc");
        book.add_present(4, "Example Pharmaceuticals Inc");
        book.active.insert(4);
        book.widely_held.insert(4);
        assert_eq!(name_link(&book, "ZENITH GROUP, LTD."), NameLink::NoMatch);
    }

    #[test]
    fn a_former_name_links_only_for_a_widely_held_company() {
        let mut book = NameBook::default();
        book.keys.insert(issuer_key("Zenith Example"), Some(4));
        book.add_name(4, "Zenith Example Inc");
        book.add_present(4, "Other Name Corp");
        assert_eq!(name_link(&book, "Zenith Example"), NameLink::NoMatch);
        book.widely_held.insert(4);
        assert_eq!(name_link(&book, "Zenith Example"), NameLink::Company(4));
    }

    #[test]
    fn a_one_word_name_needs_the_same_ending_or_a_widely_held_company() {
        let mut book = NameBook::default();
        book.keys.insert(issuer_key("Zenith Inc"), Some(5));
        book.add_present(5, "Zenith, Inc.");
        book.active.insert(5);
        assert_eq!(name_link(&book, "ZENITH INC"), NameLink::Company(5));
        assert_eq!(name_link(&book, "Zenith Corporation"), NameLink::NoMatch);
        book.widely_held.insert(5);
        assert_eq!(name_link(&book, "Zenith Corporation"), NameLink::Company(5));
        assert_eq!(name_link(&book, "Zenith Group PLC"), NameLink::NoMatch);
    }

    #[test]
    fn endings_and_spellings_do_not_matter() {
        for (a, b) in [
            ("ExxonMobil Holdings Corp", "EXXON MOBIL CORPORATION"),
            ("US BANCORP \\DE\\", "U.S. Bancorp"),
            (
                "ZIONS BANCORPORATION, NATIONAL ASSOCIATION /UT/",
                "Zions Bancorp",
            ),
            ("THE EXAMPLE & SONS CO.", "Example and Sons, LLC"),
            ("MERCK & CO INC", "Merck and Co., Inc."),
            ("W&T OFFSHORE INC", "W+T Offshore"),
            ("AMAZON COM INC", "Amazon"),
            ("LEGALZOOM.COM, INC.", "LegalZoom, Inc."),
            (
                "EXAMPLE PHARMACEUTICALS INC / MA",
                "Example Pharmaceuticals",
            ),
            (
                "EXAMPLE CORP OF AMERICA HOLDINGS",
                "Example Corporation of America",
            ),
        ] {
            assert_eq!(strict_name(a), strict_name(b), "{a} / {b}");
        }
        assert_eq!(strict_name("The Co, Inc."), "");
        let mut book = NameBook::default();
        book.add_present(8, "Group");
        book.add_present(8, "Holdings Zenith Group");
        book.keys.insert(issuer_key("DOE J Q GROUP INC"), Some(8));
        book.add_present(8, "DOE J Q GROUP INC");
        assert_eq!(name_link(&book, "J. Q. Doe Group"), NameLink::Company(8));
    }

    #[test]
    fn a_name_links_only_as_a_whole_and_an_ambiguous_one_not_at_all() {
        let i = index();
        assert_eq!(name_link(&i, "EXAMPLE CORPORATION"), NameLink::Company(1));
        assert_eq!(name_link(&i, "Twin Industries"), NameLink::Ambiguous);
        for other in [
            "Example Corp (formerly Sample)",
            "Some Firm on behalf of Example Corp",
            "Example Corp f/k/a Sample",
            "Example",
        ] {
            if other == "Example" {
                // One word without the company's ending: another firm may
                // have it.
                assert_eq!(name_link(&i, other), NameLink::NoMatch);
            } else {
                assert_eq!(name_link(&i, other), NameLink::NoMatch, "{other}");
            }
        }
        assert_eq!(name_link(&i, "&"), NameLink::NoMatch);
    }

    fn recipient(id: &str, name: &str, level: &str) -> Recipient {
        Recipient {
            id: id.into(),
            uei: String::new(),
            name: name.into(),
            level: level.into(),
            amount: 1.0,
        }
    }

    #[test]
    fn child_recipients_are_skipped() {
        let out = link_recipient_names(
            &index(),
            &[
                recipient("a-P", "EXAMPLE CORP", "P"),
                recipient("b-C", "EXAMPLE CORP", "C"),
                recipient("c-R", "TWIN INDUSTRIES", "R"),
                recipient("a-P", "EXAMPLE CORP", "P"),
            ],
        );
        assert_eq!((out.considered, out.ambiguous), (2, 1));
        assert_eq!(out.linked.len(), 1);
        assert_eq!(out.linked[0].issuer_cik, 1);
    }

    #[test]
    fn only_reviewed_recipients_are_linked() {
        let head = "# a comment\nrecipient_id\tissuer_cik\tlink\tbasis\trecipient_name\tstate\n";
        let row =
            |id: &str, cik: i64, link: &str| format!("{id}\t{cik}\t{link}\tb\tEXAMPLE CORP\t\n");
        let review = parse_recipient_review(&format!(
            "{head}{}{}{}",
            row("a-P", 1, "yes"),
            row("b-P", 1, "no"),
            row("c-P", 2, "yes")
        ))
        .unwrap();
        let recipients = ["a-P", "b-P", "c-P", "d-P"].map(|id| recipient(id, "EXAMPLE CORP", "P"));
        let out = link_recipient_names(&index(), &recipients).reviewed(&review);
        let ids = |l: &[LinkedRecipient]| -> Vec<String> {
            l.iter().map(|l| l.recipient.id.clone()).collect()
        };
        assert_eq!(ids(&out.linked), ["a-P"]);
        assert_eq!(out.refused, 1);
        // Confirmed for another company, or not seen before: not used.
        assert_eq!(ids(&out.to_review), ["c-P", "d-P"]);

        assert!(parse_recipient_review("").is_err());
        for bad in [
            row("a-P", 1, "maybe"),
            "a-P\t1\tyes\n".to_string(),
            row("a-P", 1, "yes") + &row("a-P", 1, "no"),
        ] {
            assert!(
                parse_recipient_review(&format!("{head}{bad}")).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_reviewed_list_in_the_repository_reads() {
        let review = recipient_review().unwrap();
        assert!(review.0.len() > 1_000);
        assert!(review.0.values().any(|(_, yes)| !yes));
    }

    #[test]
    fn the_fiscal_year_starts_in_october() {
        assert_eq!(fiscal_year_of("2026-09-30"), Some(2026));
        assert_eq!(fiscal_year_of("2026-10-01"), Some(2027));
        assert_eq!(fiscal_year_of("x"), None);
    }

    #[test]
    fn reports_are_due_twenty_days_after_the_quarter() {
        assert_eq!(reports_due(2026, 3), "2026-10-20");
        assert_eq!(reports_due(2026, 4), "2027-01-20");
    }

    #[test]
    fn a_sweep_is_complete_only_when_the_counts_agree() {
        let s = |period: bool, expected, kept| Sweep {
            period: period.then(|| (2026, "first_quarter".to_string())),
            since: (!period).then(|| "2026-01-01".to_string()),
            started_at: 0,
            expected,
            kept,
        };
        assert!(s(true, 5, 5).complete());
        assert!(!s(true, 6, 5).complete());
        assert!(!s(true, 0, 0).complete(), "an empty period is not read");
        assert!(s(false, 0, 0).complete(), "no new postings is fine");
    }
}
