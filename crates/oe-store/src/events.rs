//! The event feed (migration `0008_event_feed`): every alert the rules find,
//! stored for the local API. Derived, not part of the ledger: each build
//! replaces it whole, in one transaction.

use crate::db::{check_schema, StoreError};
use crate::rows::copy_field;
use postgres::types::ToSql;
use postgres::Client;
use std::io::Write;

/// One event, ready to store. `body` is the alert's JSON object.
#[derive(Debug, Clone, PartialEq)]
pub struct EventRow {
    pub key: String,
    pub rule_id: String,
    /// `YYYY-MM-DD`
    pub known_on: Option<String>,
    pub issuer_cik: Option<u64>,
    pub issuer_name: Option<String>,
    pub ticker: Option<String>,
    pub headline: String,
    pub amount_usd: Option<f64>,
    pub percent: Option<f64>,
    pub body: String,
    /// Canonical registry investor ids named in this event (`inv:...`).
    pub investor_ids: Vec<String>,
}

pub(crate) fn pg_text_array(items: &[String]) -> String {
    if items.is_empty() {
        return "{}".to_string();
    }
    let mut out = String::from("{");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('"');
        for c in item.chars() {
            if c == '\\' || c == '"' {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
    }
    out.push('}');
    copy_field(&out)
}

fn opt(v: Option<String>) -> String {
    crate::rows::copy_opt(v.as_deref())
}

fn num(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => x.to_string(),
        _ => "\\N".to_string(),
    }
}

/// Replaces the whole feed with `rows` (one per key: later duplicates are
/// dropped). Returns how many were stored.
pub fn replace_event_feed(client: &mut Client, rows: &[EventRow]) -> Result<u64, StoreError> {
    check_schema(client)?;
    let mut seen = std::collections::HashSet::new();
    let mut tx = client.transaction()?;
    tx.batch_execute(
        "DROP INDEX IF EXISTS event_feed_headline_trgm;
         DROP INDEX IF EXISTS event_feed_issuer_trgm;
         DROP INDEX IF EXISTS event_feed_investors;
         TRUNCATE event_feed",
    )?;
    let mut stored = 0u64;
    {
        let mut w = tx.copy_in(
            "COPY event_feed (alert_key, rule_id, known_on, issuer_cik, issuer_name, ticker, headline, amount_usd, percent, body, investor_ids) FROM STDIN",
        )?;
        let mut buf = String::with_capacity(64 * 1024);
        for r in rows {
            if !seen.insert(r.key.as_str()) {
                continue;
            }
            use std::fmt::Write as _;
            let _ = writeln!(
                buf,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                copy_field(&r.key),
                copy_field(&r.rule_id),
                opt(r.known_on.clone()),
                r.issuer_cik
                    .map_or_else(|| "\\N".to_string(), |c| c.to_string()),
                opt(r.issuer_name.clone()),
                opt(r.ticker.clone()),
                copy_field(&r.headline),
                num(r.amount_usd),
                num(r.percent),
                copy_field(&r.body),
                pg_text_array(&r.investor_ids),
            );
            if buf.len() >= 64 * 1024 {
                w.write_all(buf.as_bytes())?;
                buf.clear();
            }
            stored += 1;
        }
        if !buf.is_empty() {
            w.write_all(buf.as_bytes())?;
        }
        w.finish()?;
    }
    tx.batch_execute(
        "CREATE INDEX event_feed_headline_trgm ON event_feed USING gin (headline public.gin_trgm_ops);
         CREATE INDEX event_feed_issuer_trgm ON event_feed USING gin (issuer_name public.gin_trgm_ops);
         CREATE INDEX event_feed_investors ON event_feed USING gin (investor_ids)",
    )?;
    tx.commit()?;
    client.batch_execute("ANALYZE event_feed")?;
    Ok(stored)
}

/// What to list. Every field is optional; all given ones must hold.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventFilter {
    /// `YYYY-MM-DD`, inclusive.
    pub since: Option<String>,
    pub until: Option<String>,
    /// A rule id, with or without its version: `insider.cluster_buy` matches
    /// every version, `insider.cluster_buy@2` only that one.
    pub rule: Option<String>,
    pub ticker: Option<String>,
    pub issuer_cik: Option<i64>,
    /// Canonical investor id (`inv:...`); matched via the GIN index on `investor_ids`.
    pub investor_id: Option<String>,
    pub min_amount: Option<f64>,
    /// Words that must all appear in the headline or the company name.
    pub text: Option<String>,
    /// Largest dollar amount first (then newest) instead of newest first.
    pub largest_first: bool,
    pub limit: i64,
    pub offset: i64,
}

/// A page of the feed: the matching events' JSON objects (newest first, or
/// largest first with [`EventFilter::largest_first`]), and
/// how many match in all.
#[derive(Debug, Clone, PartialEq)]
pub struct EventPage {
    pub total: i64,
    pub events: Vec<String>,
    /// When the feed was built (`None` if it is empty).
    pub built_at: Option<String>,
}

pub fn query_events(client: &mut Client, f: &EventFilter) -> Result<EventPage, StoreError> {
    check_schema(client)?;
    let mut clauses: Vec<String> = Vec::new();
    let mut params: Vec<Box<dyn ToSql + Sync>> = Vec::new();
    // `?` in a clause becomes the number of the parameter just pushed.
    fn add(
        clauses: &mut Vec<String>,
        params: &mut Vec<Box<dyn ToSql + Sync>>,
        clause: &str,
        v: Box<dyn ToSql + Sync>,
    ) {
        params.push(v);
        clauses.push(clause.replace('?', &format!("${}", params.len())));
    }
    let (c, p) = (&mut clauses, &mut params);
    if let Some(s) = &f.since {
        add(c, p, "known_on >= ?::text::date", Box::new(s.clone()));
    }
    if let Some(u) = &f.until {
        add(c, p, "known_on <= ?::text::date", Box::new(u.clone()));
    }
    if let Some(r) = &f.rule {
        if r.contains('@') {
            add(c, p, "rule_id = ?", Box::new(r.clone()));
        } else {
            let escaped = crate::rows::escape_like(r);
            add(c, p, "(rule_id = ? OR rule_id LIKE ?)", Box::new(r.clone()));
            // Rewrite the second placeholder to use a separate escaped prefix parameter.
            let prefix_param = format!("{escaped}@%");
            let idx = p.len();
            p.push(Box::new(prefix_param));
            let last = c.last_mut().unwrap();
            *last = format!("(rule_id = ${idx} OR rule_id LIKE ${})", idx + 1);
        }
    }
    if let Some(t) = &f.ticker {
        add(c, p, "upper(ticker) = upper(?)", Box::new(t.clone()));
    }
    if let Some(cik) = f.issuer_cik {
        add(c, p, "issuer_cik = ?", Box::new(cik));
    }
    if let Some(inv) = &f.investor_id {
        add(
            c,
            p,
            "investor_ids @> ARRAY[?]::text[]",
            Box::new(inv.clone()),
        );
    }
    if let Some(m) = f.min_amount {
        add(c, p, "amount_usd >= ?", Box::new(m));
    }
    if let Some(text) = &f.text {
        for word in text.split_whitespace().take(8) {
            let pattern = format!("%{}%", crate::rows::escape_like(word));
            add(
                c,
                p,
                "(headline ILIKE ? OR coalesce(issuer_name, '') ILIKE ?)",
                Box::new(pattern),
            );
        }
    }
    let filter = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let refs: Vec<&(dyn ToSql + Sync)> = params.iter().map(|b| b.as_ref()).collect();
    let total: i64 = client
        .query_one(&format!("SELECT count(*) FROM event_feed {filter}"), &refs)?
        .get(0);
    let n = refs.len();
    let mut page_refs = refs.clone();
    page_refs.push(&f.limit);
    page_refs.push(&f.offset);
    let order = if f.largest_first {
        "amount_usd DESC NULLS LAST, known_on DESC NULLS LAST, alert_key"
    } else {
        "known_on DESC NULLS LAST, amount_usd DESC NULLS LAST, alert_key"
    };
    let events = client
        .query(
            &format!(
                // Some rules (cluster buys) know only the ticker: the company's
                // name is filled in from the directory when the page is read.
                // A quote inside a JSON string is escaped, so the replaced
                // text can only be the field itself.
                "SELECT CASE WHEN e.issuer_name IS NULL AND d.name IS NOT NULL
                        THEN replace(e.body, '\"issuer_name\":null',
                                     '\"issuer_name\":' || to_json(d.name)::text)
                        ELSE e.body END
                 FROM (SELECT body, issuer_name, issuer_cik, known_on, amount_usd, alert_key
                       FROM event_feed {filter}
                       ORDER BY {order}
                       LIMIT ${} OFFSET ${}) e
                 LEFT JOIN issuer_directory d ON d.cik = e.issuer_cik
                 ORDER BY {order}",
                n + 1,
                n + 2
            ),
            &page_refs,
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let built_at = client
        .query_opt(
            "SELECT to_char(built_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             FROM event_feed LIMIT 1",
            &[],
        )?
        .and_then(|r| r.get(0));
    Ok(EventPage {
        total,
        events,
        built_at,
    })
}

/// Events per US Eastern day and rule, for charts: (day, rule id, count).
pub fn event_counts(client: &mut Client) -> Result<Vec<(String, String, i64)>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT known_on::text, rule_id, count(*) FROM event_feed
             WHERE known_on IS NOT NULL GROUP BY 1, 2 ORDER BY 1, 2",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect())
}

/// Each issuer's trading symbol as its latest Form 3/4/5 gives it
/// (`ownership_issuer`), falling back to the SEC company ticker list
/// (`sec_company`) for 13F-only companies without insider filings.
pub fn latest_tickers(
    client: &mut Client,
) -> Result<std::collections::HashMap<u64, String>, StoreError> {
    check_schema(client)?;
    let mut out: std::collections::HashMap<u64, String> = client
        .query(
            "SELECT DISTINCT ON (i.issuer_cik) i.issuer_cik, i.ticker
             FROM ownership_issuer i JOIN filing f USING (accession)
             WHERE i.ticker IS NOT NULL
               AND upper(btrim(i.ticker)) NOT IN ('', 'NONE', 'N/A', 'NA', 'NULL', '-')
             ORDER BY i.issuer_cik, f.accepted_at DESC",
            &[],
        )?
        .iter()
        .map(|r| {
            (
                r.get::<_, i64>(0) as u64,
                r.get::<_, String>(1).to_uppercase(),
            )
        })
        .collect();
    for r in client.query(
        "SELECT DISTINCT ON (cik) cik, ticker FROM sec_company
         WHERE ticker IS NOT NULL ORDER BY cik, ticker",
        &[],
    )? {
        let cik = r.get::<_, i64>(0) as u64;
        out.entry(cik)
            .or_insert_with(|| r.get::<_, String>(1).to_uppercase());
    }
    Ok(out)
}

/// One open-market purchase as the ledger holds it now, with who made it
/// and where it was filed: the input of the cluster-buy rule over the whole
/// history.
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerPurchase {
    pub issuer_cik: u64,
    pub ticker: Option<String>,
    pub owner_cik: u64,
    pub owner_name: String,
    pub is_director: bool,
    pub is_officer: bool,
    pub officer_title: Option<String>,
    /// The other owners of a joint filing.
    pub co_owners: Vec<u64>,
    /// `YYYY-MM-DD`
    pub date: String,
    pub shares: Option<f64>,
    pub price: Option<f64>,
    pub plan_10b5_1: Option<bool>,
    /// US Eastern date the filing became known.
    pub known_on: String,
    pub accession: String,
    pub from_amendment: bool,
}

/// What [`ledger_purchases`] left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PurchasesLeftOut {
    /// Transaction date before 2015, after the filing's own date, or more
    /// than a year before it: typos as filed (years 0024, 2033, ...).
    pub implausible_dates: i64,
}

/// Every open-market purchase (code P, not disposed, non-derivative) in the
/// ledger as the public can know it now (amended rows once), except those
/// with an implausible transaction date.
pub fn ledger_purchases(
    client: &mut Client,
) -> Result<(Vec<LedgerPurchase>, PurchasesLeftOut), StoreError> {
    check_schema(client)?;
    let day = "(t.known_at AT TIME ZONE 'America/New_York')::date";
    let is_purchase =
        "NOT t.is_derivative AND t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D'";
    let sane = format!(
        "t.transaction_date >= DATE '2015-01-01' AND t.transaction_date <= {day}
         AND t.transaction_date >= {day} - 365"
    );
    let left_out: i64 = client
        .query_one(
            &format!(
                "SELECT count(*) FROM insider_transaction_as_of(now()) t
                 WHERE {is_purchase} AND NOT ({sane})"
            ),
            &[],
        )?
        .get(0);
    let rows = client.query(
        &format!(
            "SELECT t.issuer_cik, i.ticker, t.owner_cik, coalesce(r.owner_name, ''),
                    coalesce(r.is_director, false), coalesce(r.is_officer, false), r.officer_title,
                    (SELECT array_agg(fo.owner_cik) FROM filing_owner fo
                      WHERE fo.accession = t.accession AND fo.owner_cik <> t.owner_cik),
                    t.transaction_date::text, t.shares::float8, t.price_per_share::float8,
                    t.plan_10b5_1, {day}::text, t.accession, t.supersedes_id IS NOT NULL
             FROM insider_transaction_as_of(now()) t
             LEFT JOIN filing_owner_role r ON r.accession = t.accession AND r.position = 0
             LEFT JOIN ownership_issuer i ON i.accession = t.accession
             WHERE {is_purchase} AND {sane}
             ORDER BY t.issuer_cik, t.transaction_date, t.accession, t.row_in_filing"
        ),
        &[],
    )?;
    let items = rows
        .iter()
        .map(|r| LedgerPurchase {
            issuer_cik: r.get::<_, i64>(0) as u64,
            ticker: r.get(1),
            owner_cik: r.get::<_, i64>(2) as u64,
            owner_name: r.get(3),
            is_director: r.get(4),
            is_officer: r.get(5),
            officer_title: r.get(6),
            co_owners: r
                .get::<_, Option<Vec<i64>>>(7)
                .unwrap_or_default()
                .into_iter()
                .map(|c| c as u64)
                .collect(),
            date: r.get(8),
            shares: r.get(9),
            price: r.get(10),
            plan_10b5_1: r.get(11),
            known_on: r.get(12),
            accession: r.get(13),
            from_amendment: r.get(14),
        })
        .collect();
    Ok((
        items,
        PurchasesLeftOut {
            implausible_dates: left_out,
        },
    ))
}
