//! The Strategy Lab's database side (ADR 0018, migration `0042_lab`): builds
//! the derived signal table, loads backtest inputs, and keeps the append-only
//! records (strategies, runs, frozen strategies, the paper book).

use crate::db::{check_schema, StoreError};
use crate::prices::BENCHMARK;
use crate::study::{adj_lateral, shares_lateral, NEW_13D_BY_INTENT, SIZE_BAND};
use oe_core::date::Date;
use oe_core::sha256_hex;
use oe_edgar::json::{self, Json};
use oe_lab::data::{BandPool, Inputs, PriceSeries, SignalRow, SizeBand, Val};
use oe_lab::stats::TrialStats;
use oe_lab::Strategy;
use postgres::Client;
use std::collections::{BTreeMap, HashMap};
use std::fmt;

/// The method version stored with every run.
pub const METHOD: &str = "lab_method@1";
/// Signals before this day are not used (thin price and role history).
pub const FIRST_SIGNAL_DAY: &str = "2016-01-01";
/// The holdout starts here and runs to the end of the price file. Fixed when
/// the lab was made (2026-12-14: the last 24 months of the file), so that
/// refreshing prices never moves it.
pub const HOLDOUT_START: &str = "2024-12-14";
/// Holdout looks after which the lab warns that T2 means little.
pub const WORN_AFTER_LOOKS: i64 = 20;
const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug)]
pub enum LabError {
    Store(StoreError),
    /// A rule of the lab refused the request (the text says which).
    Refused(String),
}

impl fmt::Display for LabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LabError::Store(e) => write!(f, "{e}"),
            LabError::Refused(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for LabError {}

impl From<StoreError> for LabError {
    fn from(e: StoreError) -> Self {
        LabError::Store(e)
    }
}

impl From<postgres::Error> for LabError {
    fn from(e: postgres::Error) -> Self {
        LabError::Store(StoreError::Db(e))
    }
}

fn epoch() -> Date {
    Date::from_ymd(1970, 1, 1).expect("epoch")
}

fn date_of(days: i32) -> Date {
    epoch().add_days(days)
}

fn parse_day(s: &str) -> Result<Date, LabError> {
    s.parse::<Date>()
        .map_err(|e| LabError::Refused(e.to_string()))
}

// ---------------------------------------------------------------- signals

const SIC_DIVISION: &str = "CASE WHEN sic.sic ~ '^[0-9]{1,4}$' THEN
    CASE WHEN sic.sic::int / 100 BETWEEN 1 AND 9 THEN 'A'
         WHEN sic.sic::int / 100 BETWEEN 10 AND 14 THEN 'B'
         WHEN sic.sic::int / 100 BETWEEN 15 AND 17 THEN 'C'
         WHEN sic.sic::int / 100 BETWEEN 20 AND 39 THEN 'D'
         WHEN sic.sic::int / 100 BETWEEN 40 AND 49 THEN 'E'
         WHEN sic.sic::int / 100 BETWEEN 50 AND 51 THEN 'F'
         WHEN sic.sic::int / 100 BETWEEN 52 AND 59 THEN 'G'
         WHEN sic.sic::int / 100 BETWEEN 60 AND 67 THEN 'H'
         WHEN sic.sic::int / 100 BETWEEN 70 AND 89 THEN 'I'
         WHEN sic.sic::int / 100 BETWEEN 91 AND 99 THEN 'J'
         ELSE '?' END
    ELSE '?' END";

/// Insider purchases or sales as first reported, one signal per owner and
/// trade day (the same population as the `insider.buy_by_role` study).
fn insider_signals_sql(family: &str, code: &str, side_ok: &str, flag: &str) -> String {
    format!(
        "WITH raw AS (
    SELECT t.issuer_cik, t.owner_cik, t.transaction_date,
           t.accession, f.accepted_at,
           (f.accepted_at AT TIME ZONE 'America/New_York')::date AS acc_day,
           min((f.accepted_at AT TIME ZONE 'America/New_York')::date)
             OVER (PARTITION BY t.issuer_cik, t.owner_cik, t.transaction_date) AS first_day,
           t.shares, t.price_per_share
    FROM insider_transaction t
    JOIN filing f ON f.accession = t.accession
    WHERE NOT t.is_derivative AND t.code = '{code}' AND {side_ok}
      AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
      AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
),
trades AS (
    SELECT issuer_cik, owner_cik, transaction_date, first_day AS known_on,
           (array_agg(accession ORDER BY accepted_at, accession))[1] AS first_acc,
           sum(shares * price_per_share) FILTER (WHERE acc_day = first_day
               AND price_per_share > 0 AND price_per_share <= 2000000
               AND shares * price_per_share <= 2000000000)::float8 AS value
    FROM raw
    GROUP BY issuer_cik, owner_cik, transaction_date, first_day
),
prev AS (
    SELECT *, max(transaction_date) OVER (
               PARTITION BY issuer_cik, owner_cik
               ORDER BY known_on, transaction_date
               ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS prev_date
    FROM trades
)
INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
SELECT '{family}',
       b.issuer_cik || '|' || b.owner_cik || '|' || b.transaction_date || '|{code}',
       b.issuer_cik, b.known_on, b.first_acc,
       jsonb_build_object(
         'role_group',
           CASE WHEN r.officer_title ~* '(CHIEF EXECUTIVE|(^|[^A-Z])CEO([^A-Z]|$))' THEN 'ceo'
                WHEN r.officer_title ~* '(CHIEF FINANCIAL|(^|[^A-Z])CFO([^A-Z]|$))' THEN 'cfo'
                WHEN r.is_officer THEN 'other_officer'
                WHEN r.is_director THEN 'director'
                WHEN r.is_ten_percent_owner THEN 'ten_percent_owner'
                ELSE 'other' END,
         'value_usd', b.value,
         '{flag}', CASE WHEN b.prev_date IS NULL THEN 99999
                        ELSE greatest(0, b.transaction_date - b.prev_date) END)
FROM prev b
LEFT JOIN LATERAL (
    SELECT * FROM filing_owner_role r
    WHERE r.accession = b.first_acc AND r.owner_cik = b.owner_cik
    ORDER BY r.position LIMIT 1
) r ON true
WHERE b.known_on >= DATE '{FIRST_SIGNAL_DAY}'
ON CONFLICT DO NOTHING"
    )
}

fn event_signals_sql(rule_prefix: &str, family: &str, attrs: &str) -> String {
    format!(
        "INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
SELECT '{family}', e.alert_key, e.issuer_cik, e.known_on,
       e.body::jsonb -> 'receipts' -> 0 ->> 'accession',
       {attrs}
FROM event_feed e
WHERE e.rule_id LIKE '{rule_prefix}@%' AND e.issuer_cik IS NOT NULL
  AND e.known_on IS NOT NULL AND e.known_on >= DATE '{FIRST_SIGNAL_DAY}'
ON CONFLICT DO NOTHING"
    )
}

/// Which families came from which build, for the log.
#[derive(Debug, Clone, Default)]
pub struct SignalBuild {
    pub by_family: BTreeMap<String, i64>,
    pub rows: i64,
    pub pool_rows: i64,
    pub congress: bool,
}

/// Rebuilds `lab_signal` and `lab_pool` from the ledger, the event feed and
/// the price tables. With `congress`, also the House members' trades
/// (personal use only, ADR 0018 item 5).
pub fn build_signals(client: &mut Client, congress: bool) -> Result<SignalBuild, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE lab_signal; TRUNCATE lab_pool")?;

    tx.batch_execute(&insider_signals_sql(
        "insider.buy",
        "P",
        "t.acquired_disposed IS DISTINCT FROM 'D'",
        "first_buy_in_days",
    ))?;
    tx.batch_execute(&insider_signals_sql(
        "insider.sale",
        "S",
        "t.acquired_disposed IS DISTINCT FROM 'A'",
        "first_sale_in_days",
    ))?;
    // Point-in-time buyer count: only buyers whose filing was public on or
    // before `e.known_on` (using `buyers_by_day` as in study `cluster_buy@3`),
    // never later buyers in the 10-day window.
    tx.batch_execute(&event_signals_sql(
        "insider.cluster_buy",
        "insider.cluster_buy",
        "jsonb_build_object(
           'buyers', coalesce(
             (SELECT max((b->>'buyers')::int)
              FROM jsonb_array_elements(e.body::jsonb -> 'buyers_by_day') b
              WHERE (b->>'day')::date <= e.known_on),
             jsonb_array_length(e.body::jsonb -> 'people')
           ),
           'value_usd', e.amount_usd)",
    ))?;
    tx.batch_execute(&event_signals_sql(
        "insider.planned_sale",
        "insider.planned_sale",
        "jsonb_build_object('value_usd', e.amount_usd,
                            'is_first', (e.headline LIKE '%(first in a year)')::int,
                            'is_routine', (e.headline LIKE '%(routine seller)')::int)",
    ))?;
    tx.batch_execute(&event_signals_sql(
        "insider.plan_terminated",
        "insider.plan_terminated",
        "jsonb_build_object(
           'within_cooling_off', (EXISTS (SELECT 1 FROM jsonb_array_elements_text(e.body::jsonb -> 'details') d
                                   WHERE d LIKE 'The plan was adopted %within the 90-day cooling-off%'))::int,
           'plan_days', (SELECT substring(d from 'lasted ([0-9]+) days')::int
                         FROM jsonb_array_elements_text(e.body::jsonb -> 'details') d
                         WHERE d ~ 'lasted [0-9]+ days' LIMIT 1))",
    ))?;
    // The intent classes of the activist.new_13d_by_intent study, same rules.
    tx.batch_execute(&format!(
        "INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
SELECT 'activist.new_13d', e.alert_key, e.issuer_cik, e.known_on, x.receipt,
       jsonb_build_object('intent', x.grp, 'percent', e.percent)
FROM ({intent}) x
JOIN event_feed e ON e.alert_key = x.ref
WHERE e.issuer_cik IS NOT NULL AND e.known_on IS NOT NULL
  AND e.known_on >= DATE '{FIRST_SIGNAL_DAY}'
ON CONFLICT DO NOTHING",
        intent = NEW_13D_BY_INTENT.replace("$1", "DATE '2100-01-01'")
    ))?;
    // Pre-2025 Schedule 13D text history (research.sc13d_history@2, blind audit
    // passed: 60/60 Item 4 group, 59/60 percent & date), unlocking 2016..2024
    // development-window activist signals.
    tx.batch_execute(&format!(
        "INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
SELECT 'activist.new_13d', 'sc13d_text|' || t.accession, t.subject_cik, t.known_on, t.accession,
       jsonb_build_object('intent', coalesce(t.item4_group, 'no_item4'), 'percent', t.largest_percent)
FROM schedule13_text_filing t
WHERE t.status = 'ok' AND t.extractor = 'R2@research.sc13d_history.v2'
  AND t.subject_cik IS NOT NULL AND t.known_on >= DATE '{FIRST_SIGNAL_DAY}'
  AND t.known_on < DATE '2024-12-23'
  AND coalesce(t.largest_percent, 0) >= 5.0
ON CONFLICT DO NOTHING"
    ))?;
    tx.batch_execute(&event_signals_sql(
        "activist.passive_to_active",
        "activist.passive_to_active",
        "jsonb_build_object('percent', e.percent)",
    ))?;
    tx.batch_execute(&event_signals_sql(
        "activist.proxy_contest",
        "activist.proxy_contest",
        "jsonb_build_object('earlier_filings',
           coalesce((SELECT substring(d from '([0-9]+) earlier')::int
                     FROM jsonb_array_elements_text(e.body::jsonb -> 'details') d
                     WHERE d ~ '[0-9]+ earlier' LIMIT 1), 0))",
    ))?;
    tx.batch_execute(&event_signals_sql(
        "fund.new_position",
        "fund.new_position",
        "jsonb_build_object('manager', split_part(e.alert_key, '|', 2),
                            'value_usd', e.amount_usd, 'pct_of_company', e.percent)",
    ))?;
    if congress {
        tx.batch_execute(&format!(
            "INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
SELECT CASE WHEN h.tx_type = 'P' THEN 'official.buy' ELSE 'official.sale' END,
       h.doc_id || '|' || h.line_no, h.issuer_cik, r.filed_on, h.doc_id,
       jsonb_build_object('member', l.bioguide_id,
           'value_usd', CASE WHEN h.amount_min IS NOT NULL AND h.amount_max IS NOT NULL
                             THEN (h.amount_min + h.amount_max) / 2.0 END)
FROM house_transaction h
JOIN house_report r USING (doc_id)
JOIN house_report_link l USING (doc_id)
WHERE h.issuer_cik IS NOT NULL AND h.tx_type IN ('P', 'S', 'S (partial)')
  AND l.bioguide_id IS NOT NULL AND r.filed_on >= DATE '{FIRST_SIGNAL_DAY}'
ON CONFLICT DO NOTHING"
        ))?;
    }

    // Size band (at the entry day, as in the studies) and sector division.
    let update = format!(
        "UPDATE lab_signal s
SET attrs = s.attrs || jsonb_build_object('size_band', x.band, 'sic_division', x.div)
FROM (
    SELECT p.family, p.ref,
           CASE WHEN en.close IS NULL OR sh.shares IS NULL THEN 'unknown' ELSE {SIZE_BAND} END AS band,
           coalesce({SIC_DIVISION}, '?') AS div
    FROM lab_signal p
    LEFT JOIN issuer_price_series ips
           ON ips.issuer_cik = p.issuer_cik AND ips.status IN ('ok', 'ok_adjusted')
    LEFT JOIN LATERAL (
        SELECT close FROM price_daily
        WHERE symbol = ips.symbol AND day > p.known_on AND day <= p.known_on + 10
        ORDER BY day LIMIT 1
    ) en ON true
    {shares}
    {adj}
    LEFT JOIN issuer_sic sic ON sic.cik = p.issuer_cik
) x
WHERE s.family = x.family AND s.ref = x.ref",
        shares = shares_lateral("p.issuer_cik", "p.known_on"),
        adj = adj_lateral("p.issuer_cik", "ips.symbol"),
    );
    tx.batch_execute(&update)?;

    // The placebo pool: companies with an accepted series, by month and band.
    let pool = format!(
        "INSERT INTO lab_pool (year, month, band, issuer_cik)
SELECT DISTINCT extract(year FROM o.entry_day)::int, extract(month FROM o.entry_day)::int,
       CASE WHEN band = 'large' THEN 'large' WHEN band = 'mid' THEN 'mid' ELSE 'small' END,
       issuer_cik
FROM (
    SELECT o.entry_day, o.issuer_cik, {SIZE_BAND} AS band
    FROM outcome o
    JOIN issuer_price_series ips
      ON ips.issuer_cik = o.issuer_cik AND ips.status IN ('ok', 'ok_adjusted')
    JOIN price_daily en ON en.symbol = ips.symbol AND en.day = o.entry_day
    {shares}
    {adj}
    WHERE o.family = 'baseline.any_month' AND sh.shares IS NOT NULL
) o
WHERE band <> 'unknown'",
        shares = shares_lateral("o.issuer_cik", "o.known_on"),
        adj = adj_lateral("o.issuer_cik", "ips.symbol"),
    );
    tx.batch_execute(&pool)?;

    let mut out = SignalBuild {
        congress,
        ..Default::default()
    };
    for r in tx.query(
        "SELECT family, count(*) FROM lab_signal GROUP BY family ORDER BY family",
        &[],
    )? {
        let n: i64 = r.get(1);
        out.rows += n;
        out.by_family.insert(r.get(0), n);
    }
    out.pool_rows = tx.query_one("SELECT count(*) FROM lab_pool", &[])?.get(0);
    let fam_json: Vec<String> = out
        .by_family
        .iter()
        .map(|(k, v)| format!("\"{k}\":{v}"))
        .collect();
    tx.execute(
        "INSERT INTO lab_signal_build (congress, rows, by_family) VALUES ($1, $2, $3::text::jsonb)",
        &[&congress, &out.rows, &format!("{{{}}}", fam_json.join(","))],
    )?;
    tx.commit()?;
    Ok(out)
}

/// When the signals were last built, and whether with Congress data.
pub fn last_signal_build(client: &mut Client) -> Result<Option<(String, bool, i64)>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query_opt(
            "SELECT built_at::text, congress, rows FROM lab_signal_build ORDER BY built_at DESC LIMIT 1",
            &[],
        )?
        .map(|r| (r.get(0), r.get(1), r.get(2))))
}

// ----------------------------------------------------------------- inputs

fn val_of(j: &Json) -> Option<Val> {
    match j {
        Json::Number(n) if n.is_finite() => Some(Val::Num(*n)),
        Json::String(s) => Some(Val::Text(s.clone())),
        Json::Bool(b) => Some(Val::Num(if *b { 1.0 } else { 0.0 })),
        _ => None,
    }
}

/// Loads what a backtest of the strategy needs: its family's signals and those
/// of the families its `combine` rule names (from `since`), the accepted price
/// series, SPY, the delisting filings and the placebo pool.
pub fn load_inputs(
    client: &mut Client,
    families: &[String],
    since: Date,
) -> Result<Inputs, LabError> {
    load_inputs_in(client, families, since, None)
}

/// What today's picks need: like [`load_inputs`], but price series only for
/// companies with a signal of `families` known in `(from, to]` (no placebo pool).
pub fn load_candidate_inputs(
    client: &mut Client,
    families: &[String],
    from: Date,
    to: Date,
) -> Result<Inputs, LabError> {
    load_inputs_in(client, families, from, Some((from, to)))
}

fn load_inputs_in(
    client: &mut Client,
    families: &[String],
    since: Date,
    only_signals_in: Option<(Date, Date)>,
) -> Result<Inputs, LabError> {
    check_schema(client)?;
    let mut inputs = Inputs::default();
    let since_text = since.to_string();

    // Signals (the combine rule looks back, so a margin before `since`).
    let rows = client.query(
        "SELECT family, ref, issuer_cik, known_on - DATE '1970-01-01', receipt, attrs::text
         FROM lab_signal
         WHERE family = ANY($1) AND known_on >= $2::text::date - 400",
        &[&families, &since_text],
    )?;
    for r in &rows {
        let attrs_text: String = r.get(5);
        let mut attrs = BTreeMap::new();
        if let Ok(Json::Object(pairs)) = json::parse(&attrs_text) {
            for (k, v) in pairs {
                if let Some(val) = val_of(&v) {
                    attrs.insert(k, val);
                }
            }
        }
        let days: i32 = r.get(3);
        inputs.signals.push(SignalRow {
            issuer_cik: r.get(2),
            known_on: date_of(days),
            family: r.get(0),
            reference: r.get(1),
            attrs,
        });
    }

    // Accepted price series. Each is read from `since` minus a margin so the
    // dollar-volume window before the first entry exists.
    let series_rows = match only_signals_in {
        None => client.query(
            "SELECT issuer_cik, symbol FROM issuer_price_series WHERE status IN ('ok', 'ok_adjusted')",
            &[],
        )?,
        Some((from, to)) => client.query(
            "SELECT issuer_cik, symbol FROM issuer_price_series
             WHERE status IN ('ok', 'ok_adjusted')
               AND issuer_cik IN (SELECT issuer_cik FROM lab_signal
                                  WHERE family = ANY($1)
                                    AND known_on > $2::text::date AND known_on <= $3::text::date)",
            &[&families, &from.to_string(), &to.to_string()],
        )?,
    };
    let mut by_symbol: HashMap<String, Vec<i64>> = HashMap::new();
    for r in &series_rows {
        by_symbol.entry(r.get(1)).or_default().push(r.get(0));
    }
    let mut symbols: Vec<String> = by_symbol.keys().cloned().collect();
    if !by_symbol.contains_key(BENCHMARK) {
        symbols.push(BENCHMARK.to_string());
    }
    for chunk in symbols.chunks(250) {
        let rows = client.query(
            "SELECT symbol, day - DATE '1970-01-01', close, volume
             FROM price_daily
             WHERE symbol = ANY($1) AND day >= $2::text::date - 90
             ORDER BY symbol, day",
            &[&chunk.to_vec(), &since_text],
        )?;
        let mut current: Option<(String, PriceSeries)> = None;
        let flush = |cur: Option<(String, PriceSeries)>, inputs: &mut Inputs| {
            if let Some((sym, s)) = cur {
                if sym == BENCHMARK {
                    inputs.spy = s.clone();
                }
                if let Some(ciks) = by_symbol.get(&sym) {
                    for &cik in ciks {
                        inputs.prices.insert(cik, s.clone());
                    }
                }
            }
        };
        for r in &rows {
            let sym: String = r.get(0);
            if current.as_ref().map(|(s, _)| s != &sym).unwrap_or(true) {
                let prev = current.take();
                flush(prev, &mut inputs);
                current = Some((sym, PriceSeries::default()));
            }
            let (_, s) = current.as_mut().expect("series");
            let d: i32 = r.get(1);
            s.days.push(date_of(d));
            s.close.push(r.get(2));
            s.volume.push(r.get(3));
        }
        flush(current.take(), &mut inputs);
    }

    for r in client.query(
        "SELECT issuer_cik, known_on - DATE '1970-01-01' FROM delisting ORDER BY issuer_cik, known_on",
        &[],
    )? {
        let days: i32 = r.get(1);
        inputs
            .delistings
            .entry(r.get(0))
            .or_default()
            .push(date_of(days));
    }

    let mut pool = BandPool::default();
    let pool_rows = if only_signals_in.is_some() {
        Vec::new()
    } else {
        client.query("SELECT year, month, band, issuer_cik FROM lab_pool", &[])?
    };
    for r in &pool_rows {
        let (y, m): (i32, i32) = (r.get(0), r.get(1));
        let band = SizeBand::parse(&r.get::<_, String>(2));
        let cik: i64 = r.get(3);
        if inputs.prices.contains_key(&cik) {
            pool.by_month_band
                .entry((y, m as u32, band))
                .or_default()
                .push(cik);
        }
    }
    inputs.pool = pool;
    Ok(inputs)
}

/// The filing (accession) behind each signal reference of a family, when the
/// signal has one: what a pick's receipt link opens.
pub fn signal_receipts(
    client: &mut Client,
    family: &str,
    refs: &[String],
) -> Result<HashMap<String, String>, LabError> {
    check_schema(client)?;
    let mut out = HashMap::new();
    if refs.is_empty() {
        return Ok(out);
    }
    for r in client.query(
        "SELECT ref, receipt FROM lab_signal
         WHERE family = $1 AND ref = ANY($2) AND receipt IS NOT NULL",
        &[&family, &refs.to_vec()],
    )? {
        out.insert(r.get(0), r.get(1));
    }
    Ok(out)
}

/// The last day of the price file (SPY's last close).
pub fn price_end(client: &mut Client) -> Result<Option<Date>, LabError> {
    check_schema(client)?;
    let r = client.query_one(
        "SELECT max(day)::text FROM price_daily WHERE symbol = $1",
        &[&BENCHMARK],
    )?;
    let t: Option<String> = r.get(0);
    t.map(|s| parse_day(&s)).transpose()
}

/// The families a strategy reads signals from.
pub fn families_of(st: &Strategy) -> Vec<String> {
    let mut f = vec![st.family.clone()];
    if let Some(c) = &st.combine {
        for x in &c.require_families {
            if !f.contains(x) {
                f.push(x.clone());
            }
        }
    }
    f
}

// ------------------------------------------------------------- strategies

pub fn save_strategy(client: &mut Client, st: &Strategy, json_text: &str) -> Result<(), LabError> {
    check_schema(client)?;
    client.execute(
        "INSERT INTO lab_strategy (hash, name, json, canonical) VALUES ($1, $2, $3, $4)
         ON CONFLICT (hash) DO NOTHING",
        &[&st.hash(), &st.name, &json_text, &st.canonical_json()],
    )?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct StrategyRow {
    pub hash: String,
    pub name: String,
    pub created_at: String,
    pub json: String,
    pub dev_runs: i64,
    pub holdout_runs: i64,
    pub frozen: bool,
}

pub fn list_strategies(client: &mut Client) -> Result<Vec<StrategyRow>, LabError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT s.hash, s.name, s.created_at::text, s.json,
                    (SELECT count(*) FROM lab_run r WHERE r.strategy_hash = s.hash AND NOT r.is_holdout),
                    (SELECT count(*) FROM lab_run r WHERE r.strategy_hash = s.hash AND r.is_holdout),
                    EXISTS (SELECT 1 FROM lab_frozen z WHERE z.strategy_hash = s.hash)
             FROM lab_strategy s ORDER BY s.created_at DESC, s.hash",
            &[],
        )?
        .iter()
        .map(|r| StrategyRow {
            hash: r.get(0),
            name: r.get(1),
            created_at: r.get(2),
            json: r.get(3),
            dev_runs: r.get(4),
            holdout_runs: r.get(5),
            frozen: r.get(6),
        })
        .collect())
}

/// A strategy by hash, by hash prefix (8+ characters) or by its latest name.
pub fn find_strategy(client: &mut Client, key: &str) -> Result<Option<StrategyRow>, LabError> {
    let all = list_strategies(client)?;
    if let Some(s) = all.iter().find(|s| s.hash == key) {
        return Ok(Some(s.clone()));
    }
    if key.len() >= 8 {
        let m: Vec<&StrategyRow> = all.iter().filter(|s| s.hash.starts_with(key)).collect();
        if m.len() == 1 {
            return Ok(Some(m[0].clone()));
        }
    }
    Ok(all.into_iter().find(|s| s.name == key))
}

// ------------------------------------------------------------------ trials

/// What the deflated Sharpe needs: how many distinct strategies have been
/// tried on the development window (counting `hash` itself) and the variance
/// of their monthly Sharpe ratios. The variance is the larger of the sample
/// variance over the earlier trials and `1 / months` (what chance alone gives
/// a Sharpe estimate), so a handful of trials cannot lower the bar.
pub fn trial_stats(client: &mut Client, hash: &str, months: usize) -> Result<TrialStats, LabError> {
    check_schema(client)?;
    let rows = client.query(
        "SELECT DISTINCT ON (strategy_hash) strategy_hash, sharpe_monthly
         FROM lab_run WHERE NOT is_holdout AND strategy_hash <> $1
         ORDER BY strategy_hash, run_id DESC",
        &[&hash],
    )?;
    let sharpes: Vec<f64> = rows
        .iter()
        .filter_map(|r| r.get::<_, Option<f64>>(1))
        .collect();
    let n = rows.len() + 1;
    let floor = if months > 0 { 1.0 / months as f64 } else { 0.0 };
    let sample = if sharpes.len() >= 2 {
        let sd = oe_lab::stats::stdev(&sharpes);
        sd * sd
    } else {
        0.0
    };
    Ok(TrialStats {
        n,
        sr_variance: sample.max(floor),
    })
}

/// Distinct strategies tried on the development window.
pub fn trial_count(client: &mut Client) -> Result<i64, LabError> {
    check_schema(client)?;
    Ok(client
        .query_one(
            "SELECT count(DISTINCT strategy_hash) FROM lab_run WHERE NOT is_holdout",
            &[],
        )?
        .get(0))
}

/// Holdout looks so far (all strategies) and whether `hash` has had its one.
pub fn holdout_looks(client: &mut Client, hash: &str) -> Result<(i64, bool), LabError> {
    check_schema(client)?;
    let r = client.query_one(
        "SELECT count(*), coalesce(bool_or(strategy_hash = $1), false)
         FROM lab_run WHERE is_holdout",
        &[&hash],
    )?;
    Ok((r.get(0), r.get(1)))
}

#[derive(Debug, Clone)]
pub struct StoredRun {
    pub run_id: i64,
    pub strategy_hash: String,
    pub method: String,
    pub run_at: String,
    pub price_end: String,
    pub window_start: String,
    pub window_end: String,
    pub is_holdout: bool,
    pub trial_number: Option<i32>,
    pub result: String,
}

fn stored_run(r: &postgres::Row) -> StoredRun {
    StoredRun {
        run_id: r.get(0),
        strategy_hash: r.get(1),
        method: r.get(2),
        run_at: r.get(3),
        price_end: r.get(4),
        window_start: r.get(5),
        window_end: r.get(6),
        is_holdout: r.get(7),
        trial_number: r.get(8),
        result: r.get(9),
    }
}

const RUN_COLS: &str = "run_id, strategy_hash, method, run_at::text, price_end::text,
    window_start::text, window_end::text, is_holdout, trial_number, result::text";

/// The latest run of a strategy, development or holdout.
pub fn latest_run(
    client: &mut Client,
    hash: &str,
    holdout: bool,
) -> Result<Option<StoredRun>, LabError> {
    check_schema(client)?;
    Ok(client
        .query_opt(
            &format!(
                "SELECT {RUN_COLS} FROM lab_run
                 WHERE strategy_hash = $1 AND is_holdout = $2 ORDER BY run_id DESC LIMIT 1"
            ),
            &[&hash, &holdout],
        )?
        .map(|r| stored_run(&r)))
}

/// Records a run (append-only). A holdout run is refused if the strategy
/// already had its one look; the check and the insert share a lock.
#[allow(clippy::too_many_arguments)]
pub fn record_run(
    client: &mut Client,
    strategy_hash: &str,
    price_end: Date,
    window: (Date, Date),
    is_holdout: bool,
    sharpe_monthly: f64,
    result_json: &str,
) -> Result<StoredRun, LabError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.execute("SELECT pg_advisory_xact_lock(hashtext('lab_run'))", &[])?;
    if is_holdout {
        let used: bool = tx
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM lab_run WHERE strategy_hash = $1 AND is_holdout)",
                &[&strategy_hash],
            )?
            .get(0);
        if used {
            return Err(LabError::Refused(
                "this strategy has already had its one holdout look; change it and it becomes a new strategy (and a new trial)".into(),
            ));
        }
    }
    let trial: Option<i32> = if is_holdout {
        None
    } else {
        let n: i64 = tx
            .query_one(
                "SELECT count(DISTINCT strategy_hash) FROM lab_run
                 WHERE NOT is_holdout AND strategy_hash <> $1",
                &[&strategy_hash],
            )?
            .get(0);
        Some(n as i32 + 1)
    };
    let sharpe = if sharpe_monthly.is_finite() {
        Some(sharpe_monthly)
    } else {
        None
    };
    let row = tx.query_one(
        &format!(
            "INSERT INTO lab_run (strategy_hash, method, price_end, window_start, window_end,
                                  is_holdout, trial_number, sharpe_monthly, result)
             VALUES ($1, $2, $3::text::date, $4::text::date, $5::text::date, $6, $7, $8, $9::text::jsonb)
             RETURNING {RUN_COLS}"
        ),
        &[
            &strategy_hash,
            &METHOD,
            &price_end.to_string(),
            &window.0.to_string(),
            &window.1.to_string(),
            &is_holdout,
            &trial,
            &sharpe,
            &result_json,
        ],
    )?;
    let run = stored_run(&row);
    tx.commit()?;
    Ok(run)
}

// --------------------------------------------------------------- backtests

/// The development and holdout windows for a price file ending on `end`.
pub fn windows(end: Date) -> Result<(oe_lab::Window, oe_lab::Window), LabError> {
    let first = parse_day(FIRST_SIGNAL_DAY)?;
    let holdout = parse_day(HOLDOUT_START)?;
    Ok((
        oe_lab::Window {
            start: first,
            end: holdout.add_days(-1),
        },
        oe_lab::Window {
            start: holdout,
            end,
        },
    ))
}

/// Runs, stores and returns one backtest. The development window never reads
/// a price after its last day (trades still open then are left out as "too
/// recent"); the holdout is refused unless the strategy has a development run
/// and has not had its look.
pub fn run_backtest(
    client: &mut Client,
    st: &Strategy,
    json_text: &str,
    holdout: bool,
) -> Result<(StoredRun, oe_lab::Backtest), LabError> {
    check_schema(client)?;
    let hash = st.hash();
    if oe_lab::strategy::is_congress(&st.family) {
        let built = last_signal_build(client)?;
        if !built.is_some_and(|b| b.1) {
            return Err(LabError::Refused(
                "official.* signals are built only with `oe lab signals --congress` (personal use, ADR 0018)".into(),
            ));
        }
    }
    let end = price_end(client)?
        .ok_or_else(|| LabError::Refused("no prices: run `oe prices-import` first".into()))?;
    let (dev, hold) = windows(end)?;
    let window = if holdout { hold } else { dev };
    if holdout {
        let (_, used) = holdout_looks(client, &hash)?;
        if used {
            return Err(LabError::Refused(
                "this strategy has already had its one holdout look".into(),
            ));
        }
        if latest_run(client, &hash, false)?.is_none() {
            return Err(LabError::Refused(
                "run the development backtest first (a holdout look comes after it)".into(),
            ));
        }
    }
    let inputs = load_inputs(client, &families_of(st), window.start)?;
    // A window with no signals of the family is not a try: refuse before anything
    // is recorded (the 13D data, for one, starts after the development window).
    let in_window = inputs
        .signals
        .iter()
        .filter(|s| s.family == st.family && s.known_on >= window.start && s.known_on <= window.end)
        .count();
    if in_window == 0 {
        let first: Option<String> = client
            .query_one(
                "SELECT min(known_on)::text FROM lab_signal WHERE family = $1",
                &[&st.family],
            )?
            .get(0);
        return Err(LabError::Refused(format!(
            "no `{}` signals fall in the {} window ({} to {}); the first one is {}. Nothing was run or recorded.{}",
            st.family,
            if holdout { "holdout" } else { "development" },
            window.start,
            window.end,
            first.unwrap_or_else(|| "missing (run `oe lab signals`)".into()),
            if holdout {
                ""
            } else {
                " A family whose data starts after the development window can only be judged on the holdout or on forward paper trading."
            }
        )));
    }
    save_strategy(client, st, json_text)?;
    let months = (window.start.days_until(window.end) / 30).max(1) as usize;
    let trials = trial_stats(client, &hash, months)?;
    let params = oe_lab::BacktestParams::standard(window, trials);
    let bt = oe_lab::backtest(&inputs, st, &params);
    let result = oe_lab::result_json(&bt, trials);
    let run = record_run(
        client,
        &hash,
        end,
        (window.start, window.end),
        holdout,
        bt.sharpe_monthly,
        &result,
    )?;
    Ok((run, bt))
}

/// What the tier rules read out of a stored result.
pub fn evidence_of(result_json: &str) -> Option<oe_lab::Evidence> {
    let j = json::parse(result_json).ok()?;
    let num = |a: &str, b: &str| j.get(a)?.get(b)?.as_f64();
    Some(oe_lab::Evidence {
        excess_placebo_lo: num("excess_placebo", "lo")?,
        excess_placebo_mean: num("excess_placebo", "mean")?,
        deflated_sharpe: j.get("deflated_sharpe")?.as_f64().unwrap_or(f64::NAN),
        unpriceable_share: j.get("unpriceable_share")?.as_f64()?,
    })
}

/// Did a stored run make at least one trade? Unreadable results count as no.
pub fn run_made_trades(result_json: &str) -> bool {
    json::parse(result_json)
        .ok()
        .and_then(|j| j.get("headline")?.get("trades")?.as_f64())
        .is_some_and(|n| n > 0.0)
}

/// Lightweight headline figures of a strategy's latest development run,
/// extracted in SQL without transferring multi-megabyte equity curves.
#[derive(Debug, Clone)]
pub struct DevRunSummary {
    pub window_start: Option<String>,
    pub window_end: Option<String>,
    pub ann_return: Option<f64>,
    pub spy_ann_return: Option<f64>,
    pub trades: Option<f64>,
    pub excess_mean: Option<f64>,
    pub excess_lo: Option<f64>,
    pub excess_hi: Option<f64>,
    pub deflated_sharpe: Option<f64>,
    pub unpriceable_share: Option<f64>,
}

/// One strategy row with its lightweight dev/holdout summaries for `/v1/lab`.
#[derive(Debug, Clone)]
pub struct StrategyOverview {
    pub row: StrategyRow,
    pub dev: Option<DevRunSummary>,
    pub holdout_present: bool,
    pub holdout: Option<DevRunSummary>,
}

/// Lists every strategy with its latest development & holdout headline numbers
/// extracted directly in PostgreSQL JSONB (avoids pulling ~2 MB per strategy).
pub fn list_strategy_overviews(client: &mut Client) -> Result<Vec<StrategyOverview>, LabError> {
    check_schema(client)?;
    let rows = client.query(
        "SELECT s.hash, s.name, s.created_at::text, s.json,
                (SELECT count(*) FROM lab_run r WHERE r.strategy_hash = s.hash AND NOT r.is_holdout),
                (SELECT count(*) FROM lab_run r WHERE r.strategy_hash = s.hash AND r.is_holdout),
                EXISTS (SELECT 1 FROM lab_frozen z WHERE z.strategy_hash = s.hash),
                d.run_id IS NOT NULL,
                d.result->'window'->>'start',
                d.result->'window'->>'end',
                (d.result->'headline'->>'ann_return')::float8,
                (d.result->'spy'->>'ann_return')::float8,
                (d.result->'headline'->>'trades')::float8,
                (d.result->'excess_placebo'->>'mean')::float8,
                (d.result->'excess_placebo'->>'lo')::float8,
                (d.result->'excess_placebo'->>'hi')::float8,
                (d.result->>'deflated_sharpe')::float8,
                (d.result->>'unpriceable_share')::float8,
                h.run_id IS NOT NULL,
                (h.result->'headline'->>'trades')::float8,
                (h.result->'excess_placebo'->>'mean')::float8,
                (h.result->'excess_placebo'->>'lo')::float8,
                (h.result->'excess_placebo'->>'hi')::float8,
                (h.result->>'deflated_sharpe')::float8,
                (h.result->>'unpriceable_share')::float8
         FROM lab_strategy s
         LEFT JOIN LATERAL (
             SELECT run_id, result FROM lab_run r
             WHERE r.strategy_hash = s.hash AND NOT r.is_holdout
             ORDER BY r.run_id DESC LIMIT 1
         ) d ON true
         LEFT JOIN LATERAL (
             SELECT run_id, result FROM lab_run r
             WHERE r.strategy_hash = s.hash AND r.is_holdout
             ORDER BY r.run_id DESC LIMIT 1
         ) h ON true
         ORDER BY s.created_at DESC, s.hash",
        &[],
    )?;
    Ok(rows
        .iter()
        .map(|r| {
            let row = StrategyRow {
                hash: r.get(0),
                name: r.get(1),
                created_at: r.get(2),
                json: r.get(3),
                dev_runs: r.get(4),
                holdout_runs: r.get(5),
                frozen: r.get(6),
            };
            let has_dev: bool = r.get(7);
            let dev = has_dev.then(|| DevRunSummary {
                window_start: r.get(8),
                window_end: r.get(9),
                ann_return: r.get(10),
                spy_ann_return: r.get(11),
                trades: r.get(12),
                excess_mean: r.get(13),
                excess_lo: r.get(14),
                excess_hi: r.get(15),
                deflated_sharpe: r.get(16),
                unpriceable_share: r.get(17),
            });
            let holdout_present: bool = r.get(18);
            let holdout = holdout_present.then(|| DevRunSummary {
                window_start: None,
                window_end: None,
                ann_return: None,
                spy_ann_return: None,
                trades: r.get(19),
                excess_mean: r.get(20),
                excess_lo: r.get(21),
                excess_hi: r.get(22),
                deflated_sharpe: r.get(23),
                unpriceable_share: r.get(24),
            });
            StrategyOverview {
                row,
                dev,
                holdout_present,
                holdout,
            }
        })
        .collect())
}

impl DevRunSummary {
    pub fn to_evidence(&self) -> Option<oe_lab::Evidence> {
        Some(oe_lab::Evidence {
            excess_placebo_lo: self.excess_lo?,
            excess_placebo_mean: self.excess_mean?,
            deflated_sharpe: self.deflated_sharpe.unwrap_or(f64::NAN),
            unpriceable_share: self.unpriceable_share?,
        })
    }
}

/// Computes a strategy's tier from pre-fetched summaries (and checks forward
/// paper trading only when frozen + holdout passed).
pub fn tier_from_overview(
    client: &mut Client,
    ov: &StrategyOverview,
) -> Result<oe_lab::Tier, LabError> {
    let dev = ov
        .dev
        .as_ref()
        .filter(|d| d.trades.is_some_and(|t| t > 0.0))
        .and_then(DevRunSummary::to_evidence);
    // A spent holdout look that produced no qualifying evidence (0 trades or NaN)
    // must retire the strategy rather than leaving it at T1.
    let hold = if ov.holdout_present {
        Some(
            ov.holdout
                .as_ref()
                .and_then(DevRunSummary::to_evidence)
                .unwrap_or(oe_lab::Evidence {
                    excess_placebo_lo: f64::NEG_INFINITY,
                    excess_placebo_mean: f64::NEG_INFINITY,
                    deflated_sharpe: 0.0,
                    unpriceable_share: 1.0,
                }),
        )
    } else {
        None
    };
    let forward = if ov.row.frozen && hold.is_some() {
        forward_summary(client, &ov.row.hash)?.map(|x| x.0)
    } else {
        None
    };
    Ok(oe_lab::evidence_tier(
        dev.as_ref(),
        hold.as_ref(),
        ov.row.frozen,
        forward.as_ref(),
        false,
    ))
}

/// A strategy's tier from its stored runs.
pub fn tier_of(client: &mut Client, hash: &str) -> Result<oe_lab::Tier, LabError> {
    // A run that made no trades proves nothing: it stays at T0.
    let dev = latest_run(client, hash, false)?
        .filter(|r| run_made_trades(&r.result))
        .and_then(|r| evidence_of(&r.result));
    let hold_row = latest_run(client, hash, true)?;
    let hold = hold_row.map(|r| {
        evidence_of(&r.result).unwrap_or(oe_lab::Evidence {
            excess_placebo_lo: f64::NEG_INFINITY,
            excess_placebo_mean: f64::NEG_INFINITY,
            deflated_sharpe: 0.0,
            unpriceable_share: 1.0,
        })
    });
    let frozen = frozen_strategies(client)?
        .iter()
        .any(|f| f.strategy_hash == hash);
    let forward = if frozen && hold.is_some() {
        forward_summary(client, hash)?.map(|x| x.0)
    } else {
        None
    };
    Ok(oe_lab::evidence_tier(
        dev.as_ref(),
        hold.as_ref(),
        frozen,
        forward.as_ref(),
        false,
    ))
}

// ------------------------------------------------------------ freeze & paper

#[derive(Debug, Clone)]
pub struct FrozenRow {
    pub strategy_hash: String,
    pub name: String,
    pub method: String,
    pub frozen_at: String,
    pub freeze_sha256: String,
}

pub fn freeze_strategy(
    client: &mut Client,
    st: &Strategy,
    freeze_sha256: &str,
) -> Result<FrozenRow, LabError> {
    check_schema(client)?;
    let hash = st.hash();
    let dev = latest_run(client, &hash, false)?;
    if dev.is_none() {
        return Err(LabError::Refused(
            "a strategy is frozen only after a development backtest (tier T1)".into(),
        ));
    }
    let r = client.query_opt(
        "INSERT INTO lab_frozen (strategy_hash, name, method, freeze_sha256)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (strategy_hash) DO NOTHING
         RETURNING strategy_hash, name, method, frozen_at::text, freeze_sha256",
        &[&hash, &st.name, &METHOD, &freeze_sha256],
    )?;
    match r {
        Some(r) => Ok(FrozenRow {
            strategy_hash: r.get(0),
            name: r.get(1),
            method: r.get(2),
            frozen_at: r.get(3),
            freeze_sha256: r.get(4),
        }),
        None => Err(LabError::Refused("this strategy is already frozen".into())),
    }
}

pub fn frozen_strategies(client: &mut Client) -> Result<Vec<FrozenRow>, LabError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT strategy_hash, name, method, frozen_at::text, freeze_sha256
             FROM lab_frozen ORDER BY frozen_at",
            &[],
        )?
        .iter()
        .map(|r| FrozenRow {
            strategy_hash: r.get(0),
            name: r.get(1),
            method: r.get(2),
            frozen_at: r.get(3),
            freeze_sha256: r.get(4),
        })
        .collect())
}

/// One candidate to log in the paper book.
#[derive(Debug, Clone)]
pub struct PaperPick {
    pub reference: String,
    pub issuer_cik: i64,
    pub known_on: String,
    pub receipt: Option<String>,
    pub rank_value: f64,
}

#[derive(Debug, Clone)]
pub struct PaperRow {
    pub seq: i64,
    pub reference: String,
    pub issuer_cik: i64,
    pub known_on: String,
    pub receipt: Option<String>,
    pub rank_value: Option<f64>,
    pub logged_at: String,
    pub prev_hash: String,
    pub row_hash: String,
}

fn paper_hash(
    prev: &str,
    hash: &str,
    seq: i64,
    reference: &str,
    issuer: i64,
    known_on: &str,
    logged_at: &str,
) -> String {
    sha256_hex(
        format!("{prev}|{hash}|{seq}|{reference}|{issuer}|{known_on}|{logged_at}").as_bytes(),
    )
}

/// Logs the picks not yet in the strategy's book, continuing its hash chain.
/// Returns how many were added.
pub fn append_paper(
    client: &mut Client,
    strategy_hash: &str,
    picks: &[PaperPick],
) -> Result<usize, LabError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext('lab_paper:' || $1))",
        &[&strategy_hash],
    )?;
    let frozen: bool = tx
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM lab_frozen WHERE strategy_hash = $1)",
            &[&strategy_hash],
        )?
        .get(0);
    if !frozen {
        return Err(LabError::Refused(
            "only a frozen strategy has a paper book".into(),
        ));
    }
    let logged: std::collections::HashSet<String> = tx
        .query(
            "SELECT ref FROM lab_paper WHERE strategy_hash = $1",
            &[&strategy_hash],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let (mut seq, mut prev): (i64, String) = match tx.query_opt(
        "SELECT seq, row_hash FROM lab_paper WHERE strategy_hash = $1 ORDER BY seq DESC LIMIT 1",
        &[&strategy_hash],
    )? {
        Some(r) => (r.get(0), r.get(1)),
        None => (0, GENESIS.to_string()),
    };
    let logged_at: String = tx
        .query_one(
            "SELECT to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
            &[],
        )?
        .get(0);
    let mut added = 0;
    let mut seen = std::collections::HashSet::new();
    for p in picks {
        if logged.contains(&p.reference) || !seen.insert(p.reference.clone()) {
            continue;
        }
        seq += 1;
        let row_hash = paper_hash(
            &prev,
            strategy_hash,
            seq,
            &p.reference,
            p.issuer_cik,
            &p.known_on,
            &logged_at,
        );
        tx.execute(
            "INSERT INTO lab_paper (strategy_hash, seq, ref, issuer_cik, known_on, receipt,
                                    rank_value, logged_at, prev_hash, row_hash)
             VALUES ($1, $2, $3, $4, $5::text::date, $6, $7, $8, $9, $10)",
            &[
                &strategy_hash,
                &seq,
                &p.reference,
                &p.issuer_cik,
                &p.known_on,
                &p.receipt,
                &(if p.rank_value.is_finite() {
                    Some(p.rank_value)
                } else {
                    None
                }),
                &logged_at,
                &prev,
                &row_hash,
            ],
        )?;
        prev = row_hash;
        added += 1;
    }
    tx.commit()?;
    Ok(added)
}

pub fn paper_book(client: &mut Client, strategy_hash: &str) -> Result<Vec<PaperRow>, LabError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT seq, ref, issuer_cik, known_on::text, receipt, rank_value, logged_at,
                    prev_hash, row_hash
             FROM lab_paper WHERE strategy_hash = $1 ORDER BY seq",
            &[&strategy_hash],
        )?
        .iter()
        .map(|r| PaperRow {
            seq: r.get(0),
            reference: r.get(1),
            issuer_cik: r.get(2),
            known_on: r.get(3),
            receipt: r.get(4),
            rank_value: r.get(5),
            logged_at: r.get(6),
            prev_hash: r.get(7),
            row_hash: r.get(8),
        })
        .collect())
}

/// Checks a strategy's chain: every row's hash and its link to the one before.
pub fn verify_paper_chain(
    client: &mut Client,
    strategy_hash: &str,
) -> Result<Vec<String>, LabError> {
    let rows = paper_book(client, strategy_hash)?;
    let mut problems = Vec::new();
    let mut prev = GENESIS.to_string();
    for (i, r) in rows.iter().enumerate() {
        if r.seq != i as i64 + 1 {
            problems.push(format!("row {} has seq {}", i + 1, r.seq));
        }
        if r.prev_hash != prev {
            problems.push(format!(
                "seq {}: prev_hash does not match the row before",
                r.seq
            ));
        }
        let h = paper_hash(
            &r.prev_hash,
            strategy_hash,
            r.seq,
            &r.reference,
            r.issuer_cik,
            &r.known_on,
            &r.logged_at,
        );
        if h != r.row_hash {
            problems.push(format!("seq {}: row_hash does not match the row", r.seq));
        }
        prev = r.row_hash.clone();
    }
    Ok(problems)
}

// -------------------------------------------------------------- paper marks

#[derive(Debug, Clone)]
pub struct PaperMark {
    pub reference: String,
    pub issuer_cik: i64,
    pub known_on: String,
    pub receipt: Option<String>,
    pub logged_at: String,
    pub entry_date: Option<String>,
    pub entry_close: Option<f64>,
    pub exit_date: Option<String>,
    pub last_date: Option<String>,
    pub last_close: Option<f64>,
    pub spy_return: Option<f64>,
    pub late: bool,
}

/// Is a pick on time: logged before the entry day's US Eastern market close
/// (4:00 PM ET)? Falls back to date-only comparison if no time component exists.
fn on_time(logged_at: &str, entry: Option<Date>) -> bool {
    let Some(e) = entry else {
        return true; // no entry close yet: it cannot have been seen
    };
    // Parse Postgres `YYYY-MM-DD HH:MM:SS...+00` or RFC3339 `YYYY-MM-DDTHH:MM:SSZ`
    // into US Eastern date & hour when a time is present.
    let norm = logged_at.trim().replace(' ', "T");
    let utc_str = if norm.ends_with("+00") {
        format!("{}Z", &norm[..norm.len() - 3])
    } else if norm.ends_with("+00:00") {
        format!("{}Z", &norm[..norm.len() - 6])
    } else {
        norm
    };
    if let Some(et_day) = oe_core::us_eastern_date(&utc_str) {
        if et_day < e {
            return true;
        }
        if et_day > e {
            return false;
        }
        // Same US Eastern day: require strictly before 16:00 ET (market close).
        // Estimate Eastern offset from UTC date vs ET date and DST rules via
        // `us_eastern_date`: parse UTC hour; if UTC date > ET date, UTC is
        // 00:00..04:59 (19:00..23:59 ET, already after close!).
        if let Some(utc_day) = utc_str.get(..10).and_then(|d| d.parse::<Date>().ok()) {
            if utc_day > et_day {
                return false;
            }
            if let Some(utc_hour) = utc_str.get(11..13).and_then(|h| h.parse::<u32>().ok()) {
                // EST is UTC-5 (close 21:00 UTC), EDT is UTC-4 (close 20:00 UTC);
                // check DST using month/day boundary via us_eastern_date at 04:30Z.
                let probe = format!("{et_day}T04:30:00Z");
                let offset = if oe_core::us_eastern_date(&probe) == Some(et_day) {
                    4
                } else {
                    5
                };
                return utc_hour < 16 + offset;
            }
        }
        return true;
    }
    match logged_at.get(..10).and_then(|d| d.parse::<Date>().ok()) {
        Some(l) => l <= e,
        None => true,
    }
}

/// Rebuilds the marks of a strategy's paper book from the prices, and returns
/// them. Prices older than 10 days (relative to the last signal day we know of
/// nothing; to `today`) are not marked: the caller checks that.
pub fn rebuild_marks(client: &mut Client, strategy_hash: &str) -> Result<Vec<PaperMark>, LabError> {
    let book = paper_book(client, strategy_hash)?;
    let Some(row) = find_strategy(client, strategy_hash)? else {
        return Err(LabError::Refused("unknown strategy".into()));
    };
    let st = Strategy::from_json(&row.json).map_err(|e| LabError::Refused(e.to_string()))?;
    let first = book
        .iter()
        .map(|b| b.known_on.clone())
        .min()
        .and_then(|d| d.parse::<Date>().ok())
        .unwrap_or_else(|| epoch().add_days(19000));
    let inputs = load_inputs(client, &[], first.add_days(-30))?;
    let hold = st.portfolio.hold_trading_days as usize;
    let mut out = Vec::new();
    for b in &book {
        let known: Date = parse_day(&b.known_on)?;
        let series = inputs.prices.get(&b.issuer_cik);
        let mut m = PaperMark {
            reference: b.reference.clone(),
            issuer_cik: b.issuer_cik,
            known_on: b.known_on.clone(),
            receipt: b.receipt.clone(),
            logged_at: b.logged_at.clone(),
            entry_date: None,
            entry_close: None,
            exit_date: None,
            last_date: None,
            last_close: None,
            spy_return: None,
            late: false,
        };
        if let Some(s) = series {
            if let Some(ei) = s.first_after(known) {
                if s.days[ei] <= known.add_days(10) {
                    let li = s.len() - 1;
                    let exit_i = (ei + hold).min(li);
                    m.entry_date = Some(s.days[ei].to_string());
                    m.entry_close = Some(s.close[ei]);
                    m.last_date = Some(s.days[exit_i].to_string());
                    m.last_close = Some(s.close[exit_i]);
                    if ei + hold <= li {
                        m.exit_date = Some(s.days[ei + hold].to_string());
                    }
                    m.late = !on_time(&b.logged_at, Some(s.days[ei]));
                    let spy = &inputs.spy;
                    if let (Some(a), Some(z)) = (
                        spy.last_at_or_before(s.days[ei]),
                        spy.last_at_or_before(s.days[exit_i]),
                    ) {
                        m.spy_return = Some(spy.close[z] / spy.close[a] - 1.0);
                    }
                }
            }
        }
        out.push(m);
    }
    let mut tx = client.transaction()?;
    tx.execute(
        "DELETE FROM lab_paper_mark WHERE strategy_hash = $1",
        &[&strategy_hash],
    )?;
    for m in &out {
        let exit_close = m.exit_date.as_ref().and(m.last_close);
        tx.execute(
            "INSERT INTO lab_paper_mark (strategy_hash, ref, entry_date, entry_close, exit_date,
                 exit_close, last_date, last_close, spy_return, late)
             VALUES ($1, $2, $3::text::date, $4, $5::text::date, $6, $7::text::date, $8, $9, $10)",
            &[
                &strategy_hash,
                &m.reference,
                &m.entry_date,
                &m.entry_close,
                &m.exit_date,
                &exit_close,
                &m.last_date,
                &m.last_close,
                &m.spy_return,
                &m.late,
            ],
        )?;
    }
    tx.commit()?;
    Ok(out)
}

/// The forward record of a frozen strategy: its paper picks that were logged
/// on time, run through the same engine (and placebo) from the freeze day to
/// the end of the price file.
pub fn forward_summary(
    client: &mut Client,
    strategy_hash: &str,
) -> Result<Option<(oe_lab::Forward, oe_lab::Backtest)>, LabError> {
    check_schema(client)?;
    let Some(frozen) = frozen_strategies(client)?
        .into_iter()
        .find(|f| f.strategy_hash == strategy_hash)
    else {
        return Ok(None);
    };
    let Some(row) = find_strategy(client, strategy_hash)? else {
        return Ok(None);
    };
    let st = Strategy::from_json(&row.json).map_err(|e| LabError::Refused(e.to_string()))?;
    let end = price_end(client)?.ok_or_else(|| LabError::Refused("no prices".into()))?;
    let start = parse_day(frozen.frozen_at.get(..10).unwrap_or("2100-01-01"))?;
    if start >= end {
        return Ok(None);
    }
    let book = paper_book(client, strategy_hash)?;
    if book.is_empty() {
        return Ok(None);
    }
    let mut inputs = load_inputs(client, &families_of(&st), start.add_days(-30))?;
    let logged: HashMap<&str, &PaperRow> = book.iter().map(|b| (b.reference.as_str(), b)).collect();
    // Keep non-primary families intact so `combine` strategies still see their
    // confirming signals during forward paper-book evaluation.
    inputs.signals.retain(|s| {
        if s.family != st.family {
            return true;
        }
        logged.get(s.reference.as_str()).is_some_and(|b| {
            let entry = inputs
                .prices
                .get(&s.issuer_cik)
                .and_then(|p| p.first_after(s.known_on))
                .map(|i| inputs.prices[&s.issuer_cik].days[i]);
            on_time(&b.logged_at, entry)
        })
    });
    let window = oe_lab::Window { start, end };
    let months = (start.days_until(end) / 30).max(1) as usize;
    let trials = trial_stats(client, strategy_hash, months)?;
    let params = oe_lab::BacktestParams::standard(window, trials);
    let bt = oe_lab::backtest(&inputs, &st, &params);
    let fwd = oe_lab::Forward {
        months: start.days_until(end) as f64 / 30.4,
        closed_positions: bt.headline.metrics.trades,
        excess_placebo_lo: bt.excess_placebo.lo,
        excess_placebo_mean: bt.excess_placebo.mean,
    };
    Ok(Some((fwd, bt)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_with_no_trades_does_not_count_as_tested() {
        assert!(run_made_trades(r#"{"headline":{"trades":12}}"#));
        assert!(!run_made_trades(r#"{"headline":{"trades":0}}"#));
        assert!(!run_made_trades(r#"{"headline":{}}"#));
        assert!(!run_made_trades("not json"));
    }

    #[test]
    fn the_paper_hash_changes_with_every_field() {
        let a = paper_hash(GENESIS, "h", 1, "r", 5, "2026-01-02", "t");
        assert_eq!(a, paper_hash(GENESIS, "h", 1, "r", 5, "2026-01-02", "t"));
        for b in [
            paper_hash("x", "h", 1, "r", 5, "2026-01-02", "t"),
            paper_hash(GENESIS, "g", 1, "r", 5, "2026-01-02", "t"),
            paper_hash(GENESIS, "h", 2, "r", 5, "2026-01-02", "t"),
            paper_hash(GENESIS, "h", 1, "s", 5, "2026-01-02", "t"),
            paper_hash(GENESIS, "h", 1, "r", 6, "2026-01-02", "t"),
            paper_hash(GENESIS, "h", 1, "r", 5, "2026-01-03", "t"),
            paper_hash(GENESIS, "h", 1, "r", 5, "2026-01-02", "u"),
        ] {
            assert_ne!(a, b);
        }
    }

    #[test]
    fn families_include_the_combine_rule() {
        let st = Strategy::from_json(
            r#"{"grammar":1,"name":"c","signal":{"family":"insider.buy"},
            "combine":{"within_days":30,"require_families":["insider.buy","activist.new_13d"],"min_count":2},
            "portfolio":{"max_positions":5,"hold_trading_days":21}}"#,
        )
        .unwrap();
        let f = families_of(&st);
        assert_eq!(f.len(), 2);
        assert!(f.contains(&"activist.new_13d".to_string()));
    }
}
