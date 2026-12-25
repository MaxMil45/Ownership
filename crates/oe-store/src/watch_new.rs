//! What is new for the pins of a watchlist (`POST /v1/watchlist/new`).
//!
//! A pin is a company or an investor. Filings are found by number only: the
//! company's CIK, the CIKs the registry ties to the investor, or a member's
//! Bioguide id. Never by name; a pin without a number is reported as not covered.
//!
//! # "New since you last looked", without skipping a filing
//!
//! `filing.fetched_at` is the *start* of the transaction that loaded a filing,
//! and every filing of that batch has the same value. A batch can start before
//! a reader looks and commit after it, so "loaded after the last look" alone
//! would skip it for good. So:
//!
//! 1. The answer carries `read_at`, the database's own time when the read
//!    began (one repeatable-read snapshot, taken after that time).
//! 2. It also carries `recent`: every filing of the pin loaded in the
//!    [`OVERLAP_HOURS`] before `read_at`, or later, that the snapshot saw.
//! 3. The next look asks for everything loaded since `read_at` minus
//!    [`OVERLAP_HOURS`], and leaves out exactly those `recent` filings by
//!    their accession number.
//!
//! A filing the reader did not see is not in `recent`, so it is listed next
//! time whatever its load time, as long as its load took under
//! [`OVERLAP_HOURS`] (the loaders commit in batches of seconds to minutes).
//!
//! House reports keep no usable load time (their trades are refilled whole),
//! so for them `recent` holds every report in the window.

use crate::db::{check_schema, StoreError};
use crate::registry::investor_ciks;
use postgres::{Client, IsolationLevel, Transaction};
use std::collections::{HashMap, HashSet};

/// Longest load the marker allows for.
pub const OVERLAP_HOURS: i32 = 24;
/// Filings public longer ago than this are not listed, so loading years of
/// history does not flood the list (a longer absence widens the window).
pub const WINDOW_DAYS: i32 = 90;
/// What a pin nobody has marked yet shows.
pub const FIRST_LOOK_DAYS: i32 = 30;
/// Most filings listed for one pin, and most a marker can recognise.
pub const MAX_ROWS: usize = 300;
/// Most pins in one request.
pub const MAX_PINS: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub enum PinId {
    Company(i64),
    /// A registry id (`inv:...`) or an identity key (`cik:...`, `bioguide:...`).
    Investor(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    /// The caller's own key, given back unchanged.
    pub key: String,
    pub id: PinId,
    /// `read_at` of the answer last marked as seen; `None` = never marked.
    pub since: Option<String>,
    /// `recent` of that answer.
    pub seen: Vec<String>,
}

/// The rows of one kind in a Form 3/4/5, added up as filed.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTrade {
    pub code: String,
    pub derivative: bool,
    pub acquired_disposed: Option<String>,
    pub rows: i64,
    /// `None` when a row states no number.
    pub shares: Option<f64>,
    pub price_min: Option<f64>,
    pub price_max: Option<f64>,
    /// Some rows state no price.
    pub price_missing: bool,
    pub first_trade: String,
    pub last_trade: String,
}

/// One class in a Form 144.
#[derive(Debug, Clone, PartialEq)]
pub struct NewNotice {
    pub class_title: String,
    pub units: Option<f64>,
}

/// One line of a House report.
#[derive(Debug, Clone, PartialEq)]
pub struct NewHouseTrade {
    pub tx_type: String,
    pub asset: String,
    /// The range as written.
    pub amount: String,
    pub tx_date: Option<String>,
    /// `SP`, `JT`, `DC`; `None` = the member.
    pub owner: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewFiling {
    /// Accession number, or a House report's document id.
    pub id: String,
    /// `ownership`, `form144`, `schedule13`, `contest` or `house`.
    pub kind: &'static str,
    pub form: String,
    pub amendment: bool,
    /// US Eastern day it became public (House: the filing date in the index).
    pub public_on: String,
    pub filing_date_only: bool,
    pub url: String,
    pub issuer_cik: Option<i64>,
    pub issuer_name: Option<String>,
    pub ticker: Option<String>,
    /// Who filed or is reported on, as named in the filing.
    pub who: Vec<String>,
    pub trades: Vec<NewTrade>,
    pub notices: Vec<NewNotice>,
    /// The largest percent one reporting person states (13D/G), and its shares.
    pub percent: Option<f64>,
    pub shares: Option<f64>,
    pub house: Vec<NewHouseTrade>,
    /// False for a House report whose lines were not read (scanned, or not yet).
    pub read: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PinNews {
    pub key: String,
    /// What was looked at: `ownership`, `form144`, `schedule13`, `schedule13d`
    /// (13D only: a 13G gives no holder number), `contest`, `house`. Empty =
    /// the pin is not covered and `problem` says why.
    pub checked: Vec<&'static str>,
    /// `no_number`, `unknown_id` or `no_house_reports`.
    pub problem: Option<&'static str>,
    /// The investor files 13F reports, which are not looked at here.
    pub files_13f: bool,
    /// At least one filing of the kinds looked at is loaded, of any age.
    pub any_loaded: bool,
    /// Never marked: `rows` are the last [`FIRST_LOOK_DAYS`] days.
    pub first_look: bool,
    /// New filings in all; `rows` holds at most [`MAX_ROWS`].
    pub total: usize,
    pub rows: Vec<NewFiling>,
    /// What to send back as `seen` once these rows are marked as seen.
    pub recent: Vec<String>,
    /// False when `rows` or `recent` was cut short: marking could hide a filing.
    pub markable: bool,
}

/// The newest filing loaded of each kind (`None` = none loaded).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewestLoaded {
    pub ownership: Option<String>,
    pub form144: Option<String>,
    pub schedule13: Option<String>,
    pub contest: Option<String>,
    pub house: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct WatchNews {
    pub read_at: String,
    pub newest: NewestLoaded,
    pub items: Vec<PinNews>,
}

/// One filing in the window, before the rows are described.
#[derive(Debug, Clone, PartialEq)]
struct Found {
    id: String,
    kind: &'static str,
    form: String,
    public_on: String,
    filing_date_only: bool,
    url: String,
    /// Loaded within the overlap before this read (always true for the House).
    recent: bool,
    /// Loaded since the last look, or public in the first-look days.
    candidate: bool,
}

/// Leaves out what the last look saw. Returns (new filings, what this look saw).
fn split(found: &[Found], seen: &[String]) -> (Vec<Found>, Vec<String>) {
    let seen: HashSet<&str> = seen.iter().map(String::as_str).collect();
    let new = found
        .iter()
        .filter(|f| f.candidate && !seen.contains(f.id.as_str()))
        .cloned()
        .collect();
    let recent = found
        .iter()
        .filter(|f| f.recent)
        .map(|f| f.id.clone())
        .collect();
    (new, recent)
}

/// Each source reads one index by number; UNION removes a filing found twice.
const COMPANY_FILINGS: &str = "
    SELECT accession, 'ownership' AS kind FROM ownership_filing WHERE issuer_cik = ANY($1)
    UNION SELECT accession, 'form144' FROM form144_notice WHERE issuer_cik = ANY($1)
    UNION SELECT accession, 'schedule13' FROM schedule13_filing WHERE issuer_cik = ANY($1)
    UNION SELECT accession, 'contest' FROM contest_filing WHERE subject_cik = ANY($1)";
const INVESTOR_FILINGS: &str = "
    SELECT accession, 'ownership' AS kind FROM filing_owner WHERE owner_cik = ANY($1)
    UNION SELECT accession, 'schedule13' FROM schedule13_person WHERE cik = ANY($1)";

fn kind_of(s: &str) -> &'static str {
    match s {
        "form144" => "form144",
        "schedule13" => "schedule13",
        "contest" => "contest",
        _ => "ownership",
    }
}

fn sec_filings(
    tx: &mut Transaction<'_>,
    source: &str,
    ciks: &[i64],
    since: Option<&str>,
) -> Result<(Vec<Found>, bool), StoreError> {
    let any: bool = tx
        .query_one(&format!("SELECT EXISTS ({source})"), &[&ciks])?
        .get(0);
    if !any {
        return Ok((Vec::new(), false));
    }
    // A marker from a clock that ran ahead counts as now.
    let rows = tx.query(
        &format!(
            "WITH c AS ({source}),
             m AS (SELECT least($2::text::timestamptz, now()) - make_interval(hours => $3) AS from_at)
             SELECT f.accession, c.kind, f.form_type,
                    (f.accepted_at AT TIME ZONE 'America/New_York')::date::text,
                    f.source = 'bulk', f.filer_cik,
                    f.fetched_at >= now() - make_interval(hours => $3),
                    CASE WHEN $2::text IS NULL THEN f.accepted_at >= now() - make_interval(days => $5)
                         ELSE f.fetched_at >= m.from_at END
             FROM c JOIN filing f USING (accession) CROSS JOIN m
             WHERE f.accepted_at >= least(now() - make_interval(days => $4), m.from_at)
             ORDER BY f.accepted_at DESC, f.accession DESC"
        ),
        &[&ciks, &since, &OVERLAP_HOURS, &WINDOW_DAYS, &FIRST_LOOK_DAYS],
    )?;
    let found = rows
        .iter()
        .map(|r| {
            let id: String = r.get(0);
            let filer: i64 = r.get(5);
            Found {
                url: oe_edgar::filing_folder_url(filer as u64, &id.replace('-', "")),
                id,
                kind: kind_of(r.get(1)),
                form: r.get(2),
                public_on: r.get(3),
                filing_date_only: r.get(4),
                recent: r.get(6),
                candidate: r.get(7),
            }
        })
        .collect();
    Ok((found, true))
}

fn house_reports(
    tx: &mut Transaction<'_>,
    members: &[String],
    since: Option<&str>,
) -> Result<(Vec<Found>, bool), StoreError> {
    const FROM: &str = "FROM house_report_link l JOIN house_report r USING (doc_id)
                        WHERE l.bioguide_id = ANY($1) AND r.filing_type = 'P'";
    let any: bool = tx
        .query_one(&format!("SELECT EXISTS (SELECT 1 {FROM})"), &[&members])?
        .get(0);
    if !any {
        return Ok((Vec::new(), false));
    }
    let rows = tx.query(
        &format!(
            "SELECT r.doc_id, r.filed_on::text, r.source_url,
                    $2::text IS NOT NULL OR r.filed_on >= (now() - make_interval(days => $5))::date
             {FROM}
               AND r.filed_on >= least(now() - make_interval(days => $4),
                                       $2::text::timestamptz - make_interval(hours => $3))::date
             ORDER BY r.filed_on DESC, r.doc_id DESC"
        ),
        &[
            &members,
            &since,
            &OVERLAP_HOURS,
            &WINDOW_DAYS,
            &FIRST_LOOK_DAYS,
        ],
    )?;
    let found = rows
        .iter()
        .map(|r| Found {
            id: r.get(0),
            kind: "house",
            form: "House report".into(),
            public_on: r.get(1),
            filing_date_only: true,
            url: r.get(2),
            recent: true,
            candidate: r.get(3),
        })
        .collect();
    Ok((found, true))
}

fn newest(tx: &mut Transaction<'_>) -> Result<NewestLoaded, StoreError> {
    let mut of = |forms: &[&str]| -> Result<Option<String>, StoreError> {
        // One index probe per form type (filing_form_accepted).
        Ok(tx
            .query_one(
                "SELECT (max(x.newest) AT TIME ZONE 'America/New_York')::date::text
                 FROM unnest($1::text[]) t(form)
                 CROSS JOIN LATERAL (SELECT accepted_at AS newest FROM filing
                     WHERE form_type = t.form ORDER BY accepted_at DESC LIMIT 1) x",
                &[&forms],
            )?
            .get(0))
    };
    let mut n = NewestLoaded {
        ownership: of(&["3", "4", "5", "3/A", "4/A", "5/A"])?,
        form144: of(&["144", "144/A"])?,
        schedule13: of(&[
            "SCHEDULE 13D",
            "SCHEDULE 13D/A",
            "SCHEDULE 13G",
            "SCHEDULE 13G/A",
        ])?,
        contest: of(&[
            "PREC14A", "PREC14C", "DEFC14A", "DEFC14C", "PREN14A", "PRRN14A", "DEFN14A", "DFAN14A",
        ])?,
        house: None,
    };
    n.house = tx
        .query_one(
            "SELECT max(filed_on)::text FROM house_report WHERE filed_on <= now()::date",
            &[],
        )?
        .get(0);
    Ok(n)
}

/// The numbers a pinned investor is looked up by: SEC CIKs and Bioguide ids.
type Numbers = (Vec<i64>, Vec<String>);

/// `None` for an id the registry does not know.
fn numbers(client: &mut Client, key: &str) -> Result<Option<Numbers>, StoreError> {
    if let Some((id, ciks)) = investor_ciks(client, key)? {
        let members = client
            .query(
                "SELECT substr(identity_key, 10) FROM identity
                 WHERE investor_id = $1 AND identity_key LIKE 'bioguide:%'",
                &[&id],
            )?
            .iter()
            .map(|r| r.get(0))
            .collect();
        return Ok(Some((ciks, members)));
    }
    // Pins made before the registry was built carry the number itself.
    if let Some(n) = key.strip_prefix("cik:").and_then(|n| n.parse().ok()) {
        return Ok(Some((vec![n], Vec::new())));
    }
    if let Some(b) = key.strip_prefix("bioguide:") {
        return Ok(Some((Vec::new(), vec![b.to_string()])));
    }
    if key.starts_with("holder:") {
        return Ok(Some((Vec::new(), Vec::new())));
    }
    Ok(None)
}

/// What is new for each pin, from one snapshot of the database.
pub fn watch_news(client: &mut Client, pins: &[Pin]) -> Result<WatchNews, StoreError> {
    check_schema(client)?;
    let mut known = Vec::with_capacity(pins.len());
    for p in pins {
        known.push(match &p.id {
            PinId::Company(_) => None,
            PinId::Investor(key) => numbers(client, key)?,
        });
    }
    let mut tx = client
        .build_transaction()
        .isolation_level(IsolationLevel::RepeatableRead)
        .read_only(true)
        .start()?;
    // now() is the start of this transaction; its snapshot is taken after it.
    let mut out = WatchNews {
        read_at: tx
            .query_one(
                "SELECT to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
                &[],
            )?
            .get(0),
        newest: newest(&mut tx)?,
        items: Vec::with_capacity(pins.len()),
    };
    for (p, nums) in pins.iter().zip(known) {
        let since = p.since.as_deref();
        let mut item = PinNews {
            key: p.key.clone(),
            first_look: since.is_none(),
            ..Default::default()
        };
        let mut found = Vec::new();
        match (&p.id, nums) {
            (PinId::Company(cik), _) => {
                item.checked = vec!["ownership", "form144", "schedule13", "contest"];
                (found, item.any_loaded) = sec_filings(&mut tx, COMPANY_FILINGS, &[*cik], since)?;
            }
            (PinId::Investor(_), None) => item.problem = Some("unknown_id"),
            (PinId::Investor(_), Some((ciks, members))) => {
                if ciks.is_empty() && members.is_empty() {
                    item.problem = Some("no_number");
                }
                if !ciks.is_empty() {
                    item.checked = vec!["ownership", "schedule13d"];
                    (found, item.any_loaded) =
                        sec_filings(&mut tx, INVESTOR_FILINGS, &ciks, since)?;
                    item.files_13f = tx
                        .query_one(
                            "SELECT EXISTS (SELECT 1 FROM f13_filing WHERE filer_cik = ANY($1))",
                            &[&ciks],
                        )?
                        .get(0);
                }
                if !members.is_empty() {
                    let (house, any) = house_reports(&mut tx, &members, since)?;
                    if any {
                        item.checked.push("house");
                        item.any_loaded = true;
                        found.extend(house);
                    } else {
                        item.problem = Some("no_house_reports");
                    }
                }
            }
        }
        found.sort_by(|a, b| (&b.public_on, &b.id).cmp(&(&a.public_on, &a.id)));
        let (mut new, mut recent) = split(&found, &p.seen);
        item.total = new.len();
        item.markable =
            !item.checked.is_empty() && new.len() <= MAX_ROWS && recent.len() <= MAX_ROWS;
        new.truncate(MAX_ROWS);
        if !item.markable {
            recent.clear();
        }
        item.recent = recent;
        item.rows = describe(&mut tx, &new)?;
        out.items.push(item);
    }
    tx.commit()?;
    Ok(out)
}

/// Fills in what each filing says.
fn describe(tx: &mut Transaction<'_>, found: &[Found]) -> Result<Vec<NewFiling>, StoreError> {
    let mut rows: Vec<NewFiling> = found
        .iter()
        .map(|f| NewFiling {
            id: f.id.clone(),
            kind: f.kind,
            form: f.form.clone(),
            amendment: f.form.ends_with("/A"),
            public_on: f.public_on.clone(),
            filing_date_only: f.filing_date_only,
            url: f.url.clone(),
            read: true,
            ..Default::default()
        })
        .collect();
    let at: HashMap<String, usize> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id.clone(), i))
        .collect();
    let ids = |kind: &str| -> Vec<&str> {
        found
            .iter()
            .filter(|f| f.kind == kind)
            .map(|f| f.id.as_str())
            .collect()
    };

    let ownership = ids("ownership");
    if !ownership.is_empty() {
        for r in tx.query(
            "SELECT accession, issuer_cik, issuer_name, ticker FROM ownership_issuer WHERE accession = ANY($1)",
            &[&ownership],
        )? {
            let row = &mut rows[at[r.get::<_, &str>(0)]];
            row.issuer_cik = r.get(1);
            row.issuer_name = r.get(2);
            row.ticker = r.get(3);
        }
        for r in tx.query(
            "SELECT accession, owner_name FROM filing_owner_role
             WHERE accession = ANY($1) ORDER BY accession, position",
            &[&ownership],
        )? {
            rows[at[r.get::<_, &str>(0)]].who.push(r.get(1));
        }
        // An amendment's rows as filed are in amendment_transaction, linked or
        // not; a linked one's copies in insider_transaction are left out here.
        for r in tx.query(
            "SELECT accession, code, is_derivative, acquired_disposed::text, count(*),
                    CASE WHEN count(shares) = count(*) THEN sum(shares)::float8 END,
                    min(price_per_share)::float8, max(price_per_share)::float8,
                    count(price_per_share) < count(*),
                    min(transaction_date)::text, max(transaction_date)::text
             FROM (SELECT t.accession, t.code, t.is_derivative, t.acquired_disposed, t.shares,
                          t.price_per_share, t.transaction_date
                   FROM insider_transaction t JOIN filing f USING (accession)
                   WHERE t.accession = ANY($1) AND f.form_type NOT LIKE '%/A'
                   UNION ALL
                   SELECT accession, code, is_derivative, acquired_disposed, shares,
                          price_per_share, transaction_date
                   FROM amendment_transaction WHERE accession = ANY($1)) x
             GROUP BY accession, code, is_derivative, acquired_disposed
             ORDER BY accession, is_derivative, code NOT IN ('P', 'S'), code, 4",
            &[&ownership],
        )? {
            rows[at[r.get::<_, &str>(0)]].trades.push(NewTrade {
                code: r.get(1),
                derivative: r.get(2),
                acquired_disposed: r.get(3),
                rows: r.get(4),
                shares: r.get(5),
                price_min: r.get(6),
                price_max: r.get(7),
                price_missing: r.get(8),
                first_trade: r.get(9),
                last_trade: r.get(10),
            });
        }
    }

    let notices = ids("form144");
    if !notices.is_empty() {
        for r in tx.query(
            "SELECT accession, issuer_cik, issuer_name, seller_name FROM form144_notice WHERE accession = ANY($1)",
            &[&notices],
        )? {
            let row = &mut rows[at[r.get::<_, &str>(0)]];
            row.issuer_cik = r.get(1);
            row.issuer_name = r.get(2);
            row.who.push(r.get(3));
        }
        for r in tx.query(
            "SELECT accession, class_title, units::float8 FROM form144_security
             WHERE accession = ANY($1) ORDER BY accession, position",
            &[&notices],
        )? {
            rows[at[r.get::<_, &str>(0)]].notices.push(NewNotice {
                class_title: r.get(1),
                units: r.get(2),
            });
        }
    }

    let stakes = ids("schedule13");
    if !stakes.is_empty() {
        for r in tx.query(
            "SELECT s.accession, s.issuer_cik, s.issuer_name, p.name, p.percent_of_class::float8,
                    p.aggregate_shares::float8
             FROM schedule13_filing s LEFT JOIN schedule13_person p USING (accession)
             WHERE s.accession = ANY($1) ORDER BY s.accession, p.position",
            &[&stakes],
        )? {
            let row = &mut rows[at[r.get::<_, &str>(0)]];
            row.issuer_cik = r.get(1);
            row.issuer_name = r.get(2);
            row.who.extend(r.get::<_, Option<String>>(3));
            let percent: Option<f64> = r.get(4);
            if percent.is_some_and(|p| row.percent.is_none_or(|most| p > most)) {
                row.percent = percent;
                row.shares = r.get(5);
            }
        }
    }

    let contests = ids("contest");
    if !contests.is_empty() {
        for r in tx.query(
            "SELECT c.accession, c.subject_cik, c.subject_name, p.name
             FROM contest_filing c LEFT JOIN contest_filer p USING (accession)
             WHERE c.accession = ANY($1) ORDER BY c.accession, p.position",
            &[&contests],
        )? {
            let row = &mut rows[at[r.get::<_, &str>(0)]];
            row.issuer_cik = r.get(1);
            row.issuer_name = r.get(2);
            row.who.extend(r.get::<_, Option<String>>(3));
        }
    }

    let house = ids("house");
    if !house.is_empty() {
        for r in tx.query(
            "SELECT r.doc_id, trim(r.first_name || ' ' || r.last_name), d.doc_id IS NOT NULL AND NOT r.scanned
             FROM house_report r LEFT JOIN house_report_read d USING (doc_id)
             WHERE r.doc_id = ANY($1)",
            &[&house],
        )? {
            let row = &mut rows[at[r.get::<_, &str>(0)]];
            row.who.push(r.get(1));
            row.read = r.get(2);
        }
        for r in tx.query(
            "SELECT doc_id, tx_type, asset, amount, tx_date::text, owner,
                    coalesce(filing_status ILIKE 'amend%', false)
             FROM house_transaction WHERE doc_id = ANY($1) ORDER BY doc_id, line_no",
            &[&house],
        )? {
            let row = &mut rows[at[r.get::<_, &str>(0)]];
            row.house.push(NewHouseTrade {
                tx_type: r.get(1),
                asset: r.get(2),
                amount: r.get(3),
                tx_date: r.get(4),
                owner: r.get(5),
            });
            row.amendment |= r.get::<_, bool>(6);
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, recent: bool, candidate: bool) -> Found {
        Found {
            id: id.into(),
            kind: "ownership",
            form: "4".into(),
            public_on: "2026-12-01".into(),
            filing_date_only: false,
            url: String::new(),
            recent,
            candidate,
        }
    }

    #[test]
    fn a_filing_in_the_overlap_is_new_unless_the_last_look_saw_it() {
        // "late" has the same load time as "seen" but was committed after the look.
        let all = [found("seen", true, true), found("late", true, true)];
        let (new, recent) = split(&all, &["seen".to_string()]);
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].id, "late");
        assert_eq!(recent, ["seen", "late"], "both are recognised next time");
        assert!(split(&all, &recent).0.is_empty());
    }

    #[test]
    fn what_was_loaded_before_the_overlap_is_neither_new_nor_remembered() {
        let (new, recent) = split(&[found("old", false, false)], &[]);
        assert!(new.is_empty() && recent.is_empty());
    }
}
