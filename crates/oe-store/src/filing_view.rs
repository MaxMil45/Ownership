//! One filing as the ledger holds it: when it became public, where it came
//! from and its fingerprint, what it says (rows as stored), how it relates to
//! amendments (what it replaced, what replaced it, field by field), and the
//! events that cite it as a receipt.
//!
//! Every receipt in the app can open this instead of sending the reader
//! straight to sec.gov: the claim, its timing and its source stay side by
//! side. Forms 3/4/5 get typed rows with their amendment links; Form 144,
//! Schedule 13D/G, contest filings, Item 408 arrangements and 13F reports get
//! plain tables of what was stored.

use crate::as_of::{changed_fields, read_row, row_select, AsOfRow};
use crate::db::StoreError;
use crate::people::Receipt;
use postgres::Client;

/// A transaction row of a Form 3/4/5 with its amendment links.
#[derive(Debug, Clone, PartialEq)]
pub struct FilingLine {
    pub row: AsOfRow,
    /// The earlier row this one supersedes, and the fields that changed.
    pub replaces: Option<(AsOfRow, Vec<&'static str>)>,
    /// The later row that supersedes this one, and the fields that changed.
    pub replaced_by: Option<(AsOfRow, Vec<&'static str>)>,
}

/// One version of a Form 3/4/5 in a comparison between linked filings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRef {
    pub receipt: Receipt,
    pub form_type: String,
    /// Time of day in US Eastern (`HH:MM:SS`), `None` when `filing_date_only`.
    pub accepted_time_et: Option<String>,
}

/// One row matched across two directly linked versions with changed fields.
#[derive(Debug, Clone, PartialEq)]
pub struct RowChange {
    pub before: AsOfRow,
    pub after: AsOfRow,
    pub changed: Vec<&'static str>,
}

/// Plain comparison between two directly linked versions of a Form 3/4/5.
/// Built only for links whose ledger outcome is `loaded`; held-back and
/// ambiguous amendments never produce a comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct AmendmentComparison {
    pub earlier: VersionRef,
    pub later: VersionRef,
    /// `amendment_link.reason`.
    pub reason: String,
    pub changed: Vec<RowChange>,
    /// Rows linked across both versions whose compared fields are identical.
    pub unchanged: usize,
    /// Rows in `later` that supersede no row of `earlier`.
    pub added: Vec<AsOfRow>,
    /// Rows of `earlier` that no row of `later` supersedes. Never described as
    /// removed: an amendment may repeat only part of a filing.
    pub not_repeated: Vec<AsOfRow>,
}

/// An amendment link (`amendment_link`, ADR 0005).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmendmentRef {
    pub amendment: Receipt,
    pub form_type: String,
    pub original_accession: Option<String>,
    pub replaces_accession: Option<String>,
    /// `loaded`, `held_back` or `ambiguous`.
    pub outcome: String,
    pub reason: String,
}

/// A plain table of stored values (other filing kinds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRef {
    pub key: String,
    pub rule_id: String,
    pub known_on: Option<String>,
    pub headline: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilingOwner {
    pub cik: i64,
    pub name: String,
    pub roles: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FilingView {
    pub accession: String,
    pub form_type: String,
    /// `ownership` (Forms 3/4/5), `form144`, `schedule13`, `contest`,
    /// `item408`, `13f`, or `other`.
    pub kind: &'static str,
    pub filer_cik: i64,
    /// The SEC acceptance time, UTC (`None` for 13F: the data sets give only
    /// the filing date).
    pub accepted_at: Option<String>,
    /// The acceptance time of day, US Eastern (`HH:MM:SS`), when known.
    pub accepted_time_et: Option<String>,
    /// US Eastern date it became public.
    pub known_on: String,
    /// Only the filing date is known (bulk data sets, 13F).
    pub filing_date_only: bool,
    /// `xml` (the filing itself), `bulk` (a quarterly data set) or `13f`
    /// (a 13F data set).
    pub source: String,
    pub source_url: String,
    /// When `oe` stored it, UTC.
    pub fetched_at: Option<String>,
    pub raw_sha256: Option<String>,
    /// The filing's folder on sec.gov.
    pub url: String,
    pub issuer_cik: Option<i64>,
    pub issuer_name: Option<String>,
    pub ticker: Option<String>,
    pub owners: Vec<FilingOwner>,
    pub rows: Vec<FilingLine>,
    /// Rows of an amendment that the ledger did not apply, as filed.
    pub held_rows: Vec<AsOfRow>,
    /// Filled when this filing is an amendment.
    pub amends: Option<AmendmentRef>,
    /// Amendments of this filing.
    pub amended_by: Vec<AmendmentRef>,
    /// Row-by-row comparisons for directly linked (`loaded`) Form 3/4/5
    /// amendments only. Empty when links are held back or ambiguous.
    pub comparisons: Vec<AmendmentComparison>,
    pub sections: Vec<Section>,
    pub events: Vec<EventRef>,
}

const UTC: &str = "'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'";
/// Event receipts listed at most.
pub const MAX_EVENTS: i64 = 50;

/// A plain accession number: digits and dashes, 20 characters.
pub fn is_accession(s: &str) -> bool {
    s.len() == 20
        && s.bytes().enumerate().all(|(i, b)| match i {
            10 | 13 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

fn num(v: Option<f64>) -> String {
    match v {
        None => String::new(),
        Some(x) => {
            let whole = x.trunc();
            let frac = x - whole;
            let digits = format!("{}", whole.abs() as i128);
            let mut out = String::new();
            for (i, c) in digits.chars().enumerate() {
                if i > 0 && (digits.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(c);
            }
            let sign = if x < 0.0 { "-" } else { "" };
            if frac.abs() > 1e-9 {
                let f = format!("{:.4}", frac.abs());
                format!(
                    "{sign}{out}{}",
                    f.trim_start_matches('0').trim_end_matches('0')
                )
            } else {
                format!("{sign}{out}")
            }
        }
    }
}

fn opt(v: Option<String>) -> String {
    v.unwrap_or_default()
}

fn folder_url(filer_cik: i64, accession: &str) -> String {
    oe_edgar::filing_folder_url(filer_cik as u64, &accession.replace('-', ""))
}

/// Compares two directly linked versions of a Form 3/4/5 using only the
/// ledger's `supersedes_id` links and [`changed_fields`].
///
/// * Rows in `later` whose `supersedes_id` points at a row in `earlier` are
///   paired: differing rows go in `changed`, identical rows increment
///   `unchanged`.
/// * Rows in `later` with `supersedes_id == None` go in `added`.
/// * Rows in `earlier` not superseded by any row in `later` go in
///   `not_repeated` (never called "removed", since an amendment may repeat only
///   part of a report).
/// * Rows in `later` whose `supersedes_id` points outside `earlier` are
///   ignored rather than misreported as added.
pub fn compare_versions(
    earlier: VersionRef,
    earlier_rows: &[AsOfRow],
    later: VersionRef,
    later_rows: &[AsOfRow],
    reason: String,
) -> AmendmentComparison {
    let earlier_by_id: std::collections::HashMap<i64, &AsOfRow> =
        earlier_rows.iter().map(|r| (r.id, r)).collect();
    let mut matched = std::collections::HashSet::new();
    let mut changed = Vec::new();
    let mut unchanged = 0usize;
    let mut added = Vec::new();

    for new_row in later_rows {
        match new_row.supersedes_id {
            Some(old_id) => {
                if let Some(&old_row) = earlier_by_id.get(&old_id) {
                    matched.insert(old_id);
                    let fields = changed_fields(old_row, new_row);
                    if fields.is_empty() {
                        unchanged += 1;
                    } else {
                        changed.push(RowChange {
                            before: old_row.clone(),
                            after: new_row.clone(),
                            changed: fields,
                        });
                    }
                }
            }
            None => added.push(new_row.clone()),
        }
    }

    let not_repeated = earlier_rows
        .iter()
        .filter(|old| !matched.contains(&old.id))
        .cloned()
        .collect();

    AmendmentComparison {
        earlier,
        later,
        reason,
        changed,
        unchanged,
        added,
        not_repeated,
    }
}

fn version_ref(client: &mut Client, accession: &str) -> Result<Option<VersionRef>, StoreError> {
    Ok(client
        .query_opt(
            "SELECT form_type, filer_cik,
                    to_char(accepted_at AT TIME ZONE 'America/New_York', 'HH24:MI:SS'),
                    (accepted_at AT TIME ZONE 'America/New_York')::date::text,
                    source
             FROM filing WHERE accession = $1",
            &[&accession],
        )?
        .map(|r| {
            let filer: i64 = r.get(1);
            let source: String = r.get(4);
            let bulk = source == "bulk";
            VersionRef {
                receipt: Receipt {
                    accession: accession.to_string(),
                    url: folder_url(filer, accession),
                    known_on: r.get(3),
                    filing_date_only: bulk,
                },
                form_type: r.get(0),
                accepted_time_et: if bulk { None } else { r.get(2) },
            }
        }))
}

fn ledger_rows(client: &mut Client, accession: &str) -> Result<Vec<AsOfRow>, StoreError> {
    Ok(client
        .query(
            &format!(
                "SELECT {} FROM insider_transaction t JOIN filing f ON f.accession = t.accession
                 WHERE t.accession = $1 ORDER BY t.row_in_filing",
                row_select()
            ),
            &[&accession],
        )?
        .iter()
        .map(|r| read_row(r, 0))
        .collect())
}

fn amendment_refs(
    client: &mut Client,
    where_sql: &str,
    accession: &str,
) -> Result<Vec<AmendmentRef>, StoreError> {
    Ok(client
        .query(
            &format!(
                "SELECT l.amendment_accession, f.filer_cik,
                        (f.accepted_at AT TIME ZONE 'America/New_York')::date::text, f.source,
                        f.form_type, l.original_accession, l.replaces_accession, l.outcome, l.reason
                 FROM amendment_link l JOIN filing f ON f.accession = l.amendment_accession
                 WHERE {where_sql}
                 ORDER BY f.accepted_at, l.amendment_accession"
            ),
            &[&accession],
        )?
        .iter()
        .map(|r| {
            let acc: String = r.get(0);
            let filer: i64 = r.get(1);
            let source: String = r.get(3);
            AmendmentRef {
                amendment: Receipt {
                    url: folder_url(filer, &acc),
                    accession: acc,
                    known_on: r.get(2),
                    filing_date_only: source == "bulk",
                },
                form_type: r.get(4),
                original_accession: r.get(5),
                replaces_accession: r.get(6),
                outcome: r.get(7),
                reason: r.get(8),
            }
        })
        .collect())
}

fn table(
    client: &mut Client,
    title: &str,
    columns: &[&str],
    sql: &str,
    accession: &str,
) -> Result<Option<Section>, StoreError> {
    let rows: Vec<Vec<String>> = client
        .query(sql, &[&accession])?
        .iter()
        .map(|r| (0..columns.len()).map(|i| opt(r.get(i))).collect())
        .collect();
    Ok((!rows.is_empty()).then(|| Section {
        title: title.to_string(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows,
    }))
}

/// Rows of numbers as text with thousands separators, in SQL: the values are
/// fetched as float8 and formatted here.
fn number_table(
    client: &mut Client,
    title: &str,
    columns: &[(&str, bool)],
    sql: &str,
    accession: &str,
) -> Result<Option<Section>, StoreError> {
    let rows: Vec<Vec<String>> = client
        .query(sql, &[&accession])?
        .iter()
        .map(|r| {
            columns
                .iter()
                .enumerate()
                .map(|(i, (_, is_num))| {
                    if *is_num {
                        num(r.get(i))
                    } else {
                        opt(r.get(i))
                    }
                })
                .collect()
        })
        .collect();
    Ok((!rows.is_empty()).then(|| Section {
        title: title.to_string(),
        columns: columns.iter().map(|(c, _)| c.to_string()).collect(),
        rows,
    }))
}

/// One filing, or `None` when neither the ledger nor the 13F tables hold it.
pub fn filing_view(client: &mut Client, accession: &str) -> Result<Option<FilingView>, StoreError> {
    let head = client.query_opt(
        &format!(
            "SELECT form_type, filer_cik, to_char(accepted_at AT TIME ZONE 'UTC', {UTC}),
                    to_char(accepted_at AT TIME ZONE 'America/New_York', 'HH24:MI:SS'),
                    (accepted_at AT TIME ZONE 'America/New_York')::date::text, source, source_url,
                    to_char(fetched_at AT TIME ZONE 'UTC', {UTC}), raw_sha256
             FROM filing WHERE accession = $1"
        ),
        &[&accession],
    )?;
    let Some(head) = head else {
        return f13_view(client, accession);
    };
    let filer_cik: i64 = head.get(1);
    let source: String = head.get(5);
    let bulk = source == "bulk";
    let mut v = FilingView {
        accession: accession.to_string(),
        form_type: head.get(0),
        kind: "other",
        filer_cik,
        accepted_at: head.get(2),
        accepted_time_et: if bulk { None } else { head.get(3) },
        known_on: head.get(4),
        filing_date_only: bulk,
        source,
        source_url: head.get(6),
        fetched_at: head.get(7),
        raw_sha256: head.get(8),
        url: folder_url(filer_cik, accession),
        issuer_cik: None,
        issuer_name: None,
        ticker: None,
        owners: Vec::new(),
        rows: Vec::new(),
        held_rows: Vec::new(),
        amends: None,
        amended_by: Vec::new(),
        comparisons: Vec::new(),
        sections: Vec::new(),
        events: Vec::new(),
    };
    let exists = |client: &mut Client, table: &str| -> Result<bool, StoreError> {
        Ok(client
            .query_one(
                &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE accession = $1)"),
                &[&accession],
            )?
            .get(0))
    };
    if exists(client, "ownership_filing")? {
        ownership(client, &mut v)?;
    } else if exists(client, "form144_notice")? {
        form144(client, &mut v)?;
    } else if exists(client, "schedule13_filing")? {
        schedule13(client, &mut v)?;
    } else if exists(client, "contest_filing")? {
        contest(client, &mut v)?;
    } else if exists(client, "trading_arrangement")? {
        item408(client, &mut v)?;
    }
    if let Some(issuer) = v.issuer_cik {
        let pattern = format!("%\"accession\":\"{accession}\"%");
        v.events = client
            .query(
                "SELECT alert_key, rule_id, known_on::text, headline FROM event_feed
                 WHERE issuer_cik = $1 AND body LIKE $2
                 ORDER BY known_on DESC NULLS LAST, alert_key LIMIT $3",
                &[&issuer, &pattern, &MAX_EVENTS],
            )?
            .iter()
            .map(|r| EventRef {
                key: r.get(0),
                rule_id: r.get(1),
                known_on: r.get(2),
                headline: r.get(3),
            })
            .collect();
    }
    Ok(Some(v))
}

fn ownership(client: &mut Client, v: &mut FilingView) -> Result<(), StoreError> {
    v.kind = "ownership";
    let acc = v.accession.clone();
    let r = client.query_one(
        "SELECT o.issuer_cik, i.issuer_name, i.ticker
         FROM ownership_filing o LEFT JOIN ownership_issuer i ON i.accession = o.accession
         WHERE o.accession = $1",
        &[&acc],
    )?;
    v.issuer_cik = Some(r.get(0));
    v.issuer_name = r.get(1);
    v.ticker = r.get(2);
    v.owners = client
        .query(
            "SELECT owner_cik, owner_name, is_director, is_officer, is_ten_percent_owner, is_other,
                    officer_title
             FROM filing_owner_role WHERE accession = $1 ORDER BY position",
            &[&acc],
        )?
        .iter()
        .map(|r| {
            let mut roles = Vec::new();
            if r.get::<_, bool>(2) {
                roles.push("director".to_string());
            }
            if r.get::<_, bool>(3) {
                let title: Option<String> = r.get(6);
                roles.push(
                    title
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or("officer".into()),
                );
            }
            if r.get::<_, bool>(4) {
                roles.push("10% owner".to_string());
            }
            if r.get::<_, bool>(5) {
                roles.push("other".to_string());
            }
            FilingOwner {
                cik: r.get(0),
                name: r.get(1),
                roles: roles.join(", "),
            }
        })
        .collect();
    let rows = ledger_rows(client, &acc)?;
    let own_rows = rows.clone();
    // Batch replaces / replaced_by lookups so large filings take 2 queries instead of 2N.
    let mut supersedes_ids: Vec<i64> = rows.iter().filter_map(|r| r.supersedes_id).collect();
    supersedes_ids.sort_unstable();
    supersedes_ids.dedup();
    let mut replaces_by_id: std::collections::HashMap<i64, AsOfRow> =
        std::collections::HashMap::new();
    if !supersedes_ids.is_empty() {
        for r in client.query(
            &format!(
                "SELECT {} FROM insider_transaction t JOIN filing f ON f.accession = t.accession
                 WHERE t.id = ANY($1)",
                row_select()
            ),
            &[&supersedes_ids],
        )? {
            let old = read_row(&r, 0);
            replaces_by_id.insert(old.id, old);
        }
    }
    let row_ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    let mut replaced_by_id: std::collections::HashMap<i64, AsOfRow> =
        std::collections::HashMap::new();
    if !row_ids.is_empty() {
        for r in client.query(
            &format!(
                "SELECT DISTINCT ON (t.supersedes_id) {} FROM insider_transaction t
                 JOIN filing f ON f.accession = t.accession
                 WHERE t.supersedes_id = ANY($1)
                 ORDER BY t.supersedes_id, t.known_at DESC, t.accession DESC, t.row_in_filing DESC",
                row_select()
            ),
            &[&row_ids],
        )? {
            let new = read_row(&r, 0);
            if let Some(prev_id) = new.supersedes_id {
                replaced_by_id.insert(prev_id, new);
            }
        }
    }
    for row in rows {
        let replaces = row
            .supersedes_id
            .and_then(|id| replaces_by_id.get(&id))
            .map(|old| {
                let changed = changed_fields(old, &row);
                (old.clone(), changed)
            });
        let replaced_by = replaced_by_id.remove(&row.id).map(|new| {
            let changed = changed_fields(&row, &new);
            (new, changed)
        });
        v.rows.push(FilingLine {
            row,
            replaces,
            replaced_by,
        });
    }
    if v.rows.is_empty() {
        // An amendment the ledger did not apply: its rows as filed.
        let (known_on, bulk) = (v.known_on.clone(), v.filing_date_only);
        let url = v.url.clone();
        v.held_rows = client
            .query(
                &format!(
                    "SELECT row_in_filing, owner_cik, is_derivative, transaction_date::text, code,
                            shares::float8, price_per_share::float8, acquired_disposed::text,
                            shares_after::float8, direct_indirect::text,
                            (SELECT r.owner_name FROM filing_owner_role r
                              WHERE r.accession = a.accession AND r.owner_cik = a.owner_cik
                              ORDER BY r.position LIMIT 1),
                            to_char(f.accepted_at AT TIME ZONE 'UTC', {UTC}), f.form_type
                     FROM amendment_transaction a JOIN filing f ON f.accession = a.accession
                     WHERE a.accession = $1 ORDER BY row_in_filing"
                ),
                &[&acc],
            )?
            .iter()
            .map(|r| AsOfRow {
                id: 0,
                accession: acc.clone(),
                row_in_filing: r.get(0),
                owner_cik: r.get(1),
                owner_name: r.get(10),
                derivative: r.get(2),
                transaction_date: r.get(3),
                code: r.get(4),
                shares: r.get(5),
                price: r.get(6),
                acquired_disposed: r.get(7),
                shares_after: r.get(8),
                direct_indirect: r.get(9),
                form_type: r.get(12),
                known_at: r.get(11),
                supersedes_id: None,
                receipt: Receipt {
                    accession: acc.clone(),
                    url: url.clone(),
                    known_on: known_on.clone(),
                    filing_date_only: bulk,
                },
            })
            .collect();
    }
    v.amends = amendment_refs(client, "l.amendment_accession = $1", &acc)?
        .into_iter()
        .next();
    v.amended_by = amendment_refs(
        client,
        "(l.original_accession = $1 OR l.replaces_accession = $1)",
        &acc,
    )?;
    let self_ref = VersionRef {
        receipt: Receipt {
            accession: v.accession.clone(),
            url: v.url.clone(),
            known_on: v.known_on.clone(),
            filing_date_only: v.filing_date_only,
        },
        form_type: v.form_type.clone(),
        accepted_time_et: v.accepted_time_et.clone(),
    };
    if let Some(a) = &v.amends {
        if a.outcome == "loaded" {
            if let Some(earlier_acc) = a.replaces_accession.as_deref() {
                if let Some(earlier_ref) = version_ref(client, earlier_acc)? {
                    let earlier_rows = ledger_rows(client, earlier_acc)?;
                    v.comparisons.push(compare_versions(
                        earlier_ref,
                        &earlier_rows,
                        self_ref.clone(),
                        &own_rows,
                        a.reason.clone(),
                    ));
                }
            }
        }
    }
    for a in &v.amended_by {
        if a.outcome == "loaded" && a.replaces_accession.as_deref() == Some(acc.as_str()) {
            let later_acc = &a.amendment.accession;
            if let Some(later_ref) = version_ref(client, later_acc)? {
                let later_rows = ledger_rows(client, later_acc)?;
                v.comparisons.push(compare_versions(
                    self_ref.clone(),
                    &own_rows,
                    later_ref,
                    &later_rows,
                    a.reason.clone(),
                ));
            }
        }
    }
    Ok(())
}

fn form144(client: &mut Client, v: &mut FilingView) -> Result<(), StoreError> {
    v.kind = "form144";
    let acc = v.accession.clone();
    let r = client.query_one(
        "SELECT issuer_cik, issuer_name, seller_name, array_to_string(relationships, ', '),
                notice_date::text, array_to_string(plan_adoption_dates::text[], ', '),
                nothing_sold_past_3_months::text, sold_past_3_months::float8
         FROM form144_notice WHERE accession = $1",
        &[&acc],
    )?;
    v.issuer_cik = Some(r.get(0));
    v.issuer_name = r.get(1);
    v.sections.push(Section {
        title: "Notice".into(),
        columns: vec!["Field".into(), "As filed".into()],
        rows: vec![
            vec!["Seller".into(), r.get(2)],
            vec!["Relationship to the company".into(), r.get(3)],
            vec!["Notice date".into(), opt(r.get(4))],
            vec!["Trading plan adopted on".into(), r.get(5)],
            vec!["Nothing sold in the past 3 months".into(), opt(r.get(6))],
            vec!["Sold in the past 3 months (units)".into(), num(r.get(7))],
        ],
    });
    if let Some(s) = number_table(
        client,
        "Securities to be sold",
        &[
            ("Class", false),
            ("Units", true),
            ("Market value ($)", true),
            ("Units outstanding", true),
            ("Approximate sale date", false),
            ("Exchange", false),
        ],
        "SELECT class_title, units::float8, aggregate_market_value::float8,
                units_outstanding::float8, approx_sale_date::text, exchange
         FROM form144_security WHERE accession = $1 ORDER BY position",
        &acc,
    )? {
        v.sections.push(s);
    }
    Ok(())
}

fn schedule13(client: &mut Client, v: &mut FilingView) -> Result<(), StoreError> {
    v.kind = "schedule13";
    let acc = v.accession.clone();
    let r = client.query_one(
        "SELECT issuer_cik, issuer_name, submission_type, amendment_no::text, class_title,
                event_date::text, previously_filed_13g::text, array_to_string(rules, ', '),
                purpose_of_transaction, previous_accession
         FROM schedule13_filing WHERE accession = $1",
        &[&acc],
    )?;
    v.issuer_cik = Some(r.get(0));
    v.issuer_name = r.get(1);
    let mut purpose: String = opt(r.get(8));
    if purpose.chars().count() > 2000 {
        purpose = purpose.chars().take(2000).collect::<String>() + " …";
    }
    v.sections.push(Section {
        title: "Schedule".into(),
        columns: vec!["Field".into(), "As filed".into()],
        rows: vec![
            vec!["Submission".into(), r.get(2)],
            vec!["Amendment number".into(), opt(r.get(3))],
            vec!["Class of shares".into(), r.get(4)],
            vec!["Date of the event".into(), opt(r.get(5))],
            vec!["Filed a 13G before".into(), opt(r.get(6))],
            vec!["Rules (13G)".into(), r.get(7)],
            vec!["Previous filing (as stated)".into(), opt(r.get(9))],
            vec!["Purpose of the transaction (Item 4)".into(), purpose],
        ],
    });
    if let Some(s) = number_table(
        client,
        "Reporting persons",
        &[
            ("Name", false),
            ("CIK", false),
            ("Type", false),
            ("Shares", true),
            ("Percent of class (as filed)", true),
            ("Sole voting", true),
            ("Shared voting", true),
            ("Group", false),
        ],
        "SELECT name, cik::text, person_type, aggregate_shares::float8, percent_of_class::float8,
                sole_voting::float8, shared_voting::float8, member_of_group
         FROM schedule13_person WHERE accession = $1 ORDER BY position",
        &acc,
    )? {
        v.sections.push(s);
    }
    Ok(())
}

fn contest(client: &mut Client, v: &mut FilingView) -> Result<(), StoreError> {
    v.kind = "contest";
    let acc = v.accession.clone();
    let r = client.query_one(
        "SELECT subject_cik, subject_name, form FROM contest_filing WHERE accession = $1",
        &[&acc],
    )?;
    v.issuer_cik = Some(r.get(0));
    v.issuer_name = r.get(1);
    let form: String = r.get(2);
    if let Some(mut s) = table(
        client,
        "Filed by",
        &["Name", "CIK"],
        "SELECT name, cik::text FROM contest_filer WHERE accession = $1 ORDER BY position",
        &acc,
    )? {
        s.title = format!("Filed by ({form}; from the filing's header, not its text)");
        v.sections.push(s);
    }
    Ok(())
}

fn item408(client: &mut Client, v: &mut FilingView) -> Result<(), StoreError> {
    v.kind = "item408";
    let acc = v.accession.clone();
    let issuer: i64 = client
        .query_one(
            "SELECT registrant_cik FROM trading_arrangement WHERE accession = $1 LIMIT 1",
            &[&acc],
        )?
        .get(0);
    v.issuer_cik = Some(issuer);
    v.issuer_name = client
        .query_opt(
            "SELECT issuer_name FROM ownership_issuer WHERE issuer_cik = $1
             ORDER BY accession DESC LIMIT 1",
            &[&issuer],
        )?
        .map(|r| r.get(0));
    if let Some(s) = number_table(
        client,
        "Trading arrangements (Item 408)",
        &[
            ("Person", false),
            ("Title", false),
            ("Report", false),
            ("Period end", false),
            ("Adopted", false),
            ("Terminated", false),
            ("Adoption date", false),
            ("Termination date", false),
            ("Shares", true),
        ],
        "SELECT person, title, report_type, period_end::text,
                CASE WHEN rule_10b5_1_adopted THEN 'Rule 10b5-1'
                     WHEN non_rule_adopted THEN 'other' END,
                CASE WHEN rule_10b5_1_terminated THEN 'Rule 10b5-1'
                     WHEN non_rule_terminated THEN 'other' END,
                adoption_date::text, termination_date::text, securities_amount::float8
         FROM trading_arrangement
         WHERE accession = $1
           AND (person IS NOT NULL OR rule_10b5_1_adopted OR rule_10b5_1_terminated
                OR non_rule_adopted OR non_rule_terminated)
         ORDER BY position",
        &acc,
    )? {
        v.sections.push(s);
    }
    Ok(())
}

fn f13_view(client: &mut Client, accession: &str) -> Result<Option<FilingView>, StoreError> {
    let Some(r) = client.query_opt(
        "SELECT f.filer_cik, f.filer_name, f.period::text, f.filed_on::text, f.submission_type,
                f.report_type, f.amendment_type, f.entry_total::float8, f.value_total,
                f.data_set, d.url, to_char(d.loaded_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
         FROM f13_filing f JOIN f13_data_set d ON d.name = f.data_set
         WHERE f.accession = $1",
        &[&accession],
    )?
    else {
        return Ok(None);
    };
    let filer_cik: i64 = r.get(0);
    let name: String = r.get(1);
    Ok(Some(FilingView {
        accession: accession.to_string(),
        form_type: r.get(4),
        kind: "13f",
        filer_cik,
        accepted_at: None,
        accepted_time_et: None,
        known_on: r.get(3),
        filing_date_only: true,
        source: "13f".into(),
        source_url: r.get(10),
        fetched_at: r.get(11),
        raw_sha256: None,
        url: folder_url(filer_cik, accession),
        issuer_cik: None,
        issuer_name: None,
        ticker: None,
        owners: vec![FilingOwner {
            cik: filer_cik,
            name,
            roles: "manager".into(),
        }],
        rows: Vec::new(),
        held_rows: Vec::new(),
        amends: None,
        amended_by: Vec::new(),
        comparisons: Vec::new(),
        sections: vec![Section {
            title: "13F report".into(),
            columns: vec!["Field".into(), "As filed".into()],
            rows: vec![
                vec!["Quarter end".into(), r.get(2)],
                vec!["Report type".into(), r.get(5)],
                vec!["Amendment type".into(), opt(r.get(6))],
                vec!["Holdings listed".into(), num(r.get(7))],
                vec!["Total value ($)".into(), num(r.get(8))],
                vec!["Data set".into(), r.get(9)],
            ],
        }],
        events: Vec::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accession_numbers_are_checked_strictly() {
        assert!(is_accession("0001567619-23-001723"));
        assert!(!is_accession("0001567619-23-00172"));
        assert!(!is_accession("000156761923-0017233"));
        assert!(!is_accession("0001567619-23-00172%"));
        assert!(!is_accession("0001567619_23-001723"));
    }

    #[test]
    fn numbers_get_thousands_separators() {
        assert_eq!(num(Some(1234567.0)), "1,234,567");
        assert_eq!(num(Some(950.0)), "950");
        assert_eq!(num(Some(-1500.5)), "-1,500.5");
        assert_eq!(num(Some(12.3456)), "12.3456");
        assert_eq!(num(None), "");
    }

    fn vref(acc: &str, form: &str, known_on: &str, time_et: Option<&str>) -> VersionRef {
        VersionRef {
            receipt: Receipt {
                accession: acc.into(),
                url: format!("https://www.sec.gov/{acc}"),
                known_on: known_on.into(),
                filing_date_only: time_et.is_none(),
            },
            form_type: form.into(),
            accepted_time_et: time_et.map(Into::into),
        }
    }

    fn tx(
        id: i64,
        acc: &str,
        row: i32,
        code: &str,
        shares: f64,
        shares_after: Option<f64>,
        supersedes_id: Option<i64>,
    ) -> AsOfRow {
        AsOfRow {
            id,
            accession: acc.into(),
            row_in_filing: row,
            owner_cik: 10,
            owner_name: Some("Doe Jane".into()),
            derivative: false,
            transaction_date: "2026-01-30".into(),
            code: code.into(),
            shares: Some(shares),
            price: Some(10.0),
            acquired_disposed: Some("A".into()),
            shares_after,
            direct_indirect: Some("D".into()),
            form_type: "4".into(),
            known_at: "2026-02-02T20:00:00Z".into(),
            supersedes_id,
            receipt: Receipt {
                accession: acc.into(),
                url: format!("https://www.sec.gov/{acc}"),
                known_on: "2026-02-02".into(),
                filing_date_only: false,
            },
        }
    }

    #[test]
    fn compare_versions_reports_changed_unchanged_added_and_not_repeated() {
        let earlier = vref("0000000010-26-000001", "4", "2026-02-02", Some("15:00:00"));
        let later = vref(
            "0000000010-26-000002",
            "4/A",
            "2026-02-20",
            Some("10:00:00"),
        );
        let old_rows = vec![
            tx(1, "0000000010-26-000001", 0, "P", 100.0, Some(1000.0), None),
            tx(2, "0000000010-26-000001", 1, "A", 50.0, Some(1050.0), None),
            tx(3, "0000000010-26-000001", 2, "G", 20.0, Some(1030.0), None),
        ];
        let new_rows = vec![
            tx(
                11,
                "0000000010-26-000002",
                0,
                "P",
                120.0,
                Some(1020.0),
                Some(1),
            ),
            tx(
                12,
                "0000000010-26-000002",
                1,
                "A",
                50.004,
                Some(1050.0),
                Some(2),
            ),
            tx(13, "0000000010-26-000002", 2, "M", 10.0, Some(1030.0), None),
            // Points at an unrelated row outside `earlier`: ignored, not added.
            tx(
                14,
                "0000000010-26-000002",
                3,
                "S",
                1.0,
                Some(1029.0),
                Some(999),
            ),
        ];
        let cmp = compare_versions(
            earlier,
            &old_rows,
            later,
            &new_rows,
            "restates 2 row(s)".into(),
        );
        assert_eq!(cmp.changed.len(), 1);
        assert_eq!(cmp.changed[0].before.id, 1);
        assert_eq!(cmp.changed[0].after.id, 11);
        assert_eq!(cmp.changed[0].changed, vec!["shares", "shares_after"]);
        assert_eq!(cmp.unchanged, 1, "0.004 rounding delta counts as unchanged");
        assert_eq!(cmp.added.len(), 1);
        assert_eq!(cmp.added[0].id, 13);
        assert_eq!(cmp.not_repeated.len(), 1);
        assert_eq!(cmp.not_repeated[0].id, 3);
    }

    #[test]
    fn compare_versions_handles_empty_earlier_report_with_added_rows() {
        let earlier = vref("0000000010-26-000001", "3", "2026-02-02", None);
        let later = vref(
            "0000000010-26-000002",
            "3/A",
            "2026-02-05",
            Some("11:30:00"),
        );
        let new_rows = vec![tx(
            21,
            "0000000010-26-000002",
            0,
            "A",
            200.0,
            Some(200.0),
            None,
        )];
        let cmp = compare_versions(
            earlier,
            &[],
            later,
            &new_rows,
            "restates 0 row(s), adds 1".into(),
        );
        assert!(cmp.changed.is_empty());
        assert_eq!(cmp.unchanged, 0);
        assert_eq!(cmp.added.len(), 1);
        assert!(cmp.not_repeated.is_empty());
    }
}
