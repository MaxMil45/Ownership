//! Market-wide list of open-market insider trades (the "insider trades"
//! screener, `GET /v1/insider-trades`).
//!
//! One row per filing + reporting owner + code: the open-market buys (P, not
//! disposed) and sales (S, not acquired) of non-derivative securities that
//! the ledger holds now (an amended row once, never the one it replaced),
//! summed. Rows with typo dates (after the filing, or more than a year before
//! it) are left out as in [`crate::trade_marks`]; implausible amounts are not
//! added to the value, so a typed-in price can never top a "biggest buys"
//! list. Nothing here is a recommendation: it lists what was filed.
//!
//! A row is `suspect` (probably a typo in the filing; listed, but its value
//! is left out of value sorting and the dollar filters) for one of three
//! reasons, checked in this order (the numbering is the order):
//! 1. `shares_over_outstanding`: its shares exceed the company's latest
//!    known share count (`issuer_shares`, newest quarter on or before the
//!    filing date), or the shares owned after exceed 1.5 times it.
//! 2. `implausible_rows`: its value is at least $10 million but some of the
//!    filing's rows were left out of the value as impossible amounts (so the
//!    rest of its figures are doubtful too, e.g. share counts and prices in
//!    different units).
//! 3. `price_far_from_company`: its value is at least $10 million and, with
//!    at least 3 other priced open-market P/S rows of the same company from
//!    other filings accepted in the 365 days before this one, its average
//!    price is over 5 times or under 0.2 times their median price.
//! 4. `price_far_from_market`: its value is at least $10 million, the
//!    company has a price series from the local price file that passed its own
//!    check (`issuer_price_series.status = 'ok'`; for rows of $100 million or
//!    more also a series marked `mismatch`, where the company's filed prices
//!    disagree with the market), and the close on or up to 7
//!    calendar days (about 5 trading days) before its last trade day is over
//!    3 times above or below its average price (the adjusted close, as
//!    `price_daily` holds no unadjusted one yet). With no price file loaded
//!    this never applies. Prices are read, never stored or sent anywhere.
//! 5. `unverifiable_size`: its value is over $1 billion and no check had
//!    anything to compare with (no share count, fewer than 3 prices, no
//!    market close).
//!
//! A trade reported by several filings (each joint owner can file a copy that
//! lists the same owners) is one row: same company, side, trade days, shares,
//! value and owner set, counted once, with every owner listed.

use crate::db::{check_schema, StoreError};
use oe_core::{MAX_PLAUSIBLE_PRICE, MAX_PLAUSIBLE_ROW_VALUE};
use postgres::Client;
use std::collections::HashMap;

/// Largest page the JSON endpoint serves.
pub const MAX_PAGE: i64 = 200;
/// Most rows the CSV download holds.
pub const MAX_CSV_ROWS: i64 = 10_000;
/// How many days back an unset `since` goes.
pub const DEFAULT_DAYS: i64 = 30;

/// Which trades.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Side {
    Buy,
    Sell,
    #[default]
    Both,
}

impl Side {
    pub fn parse(s: &str) -> Option<Side> {
        match s {
            "buy" => Some(Side::Buy),
            "sell" => Some(Side::Sell),
            "both" => Some(Side::Both),
            _ => None,
        }
    }
    fn code(self) -> Option<&'static str> {
        match self {
            Side::Buy => Some("P"),
            Side::Sell => Some("S"),
            Side::Both => None,
        }
    }
}

/// Who the insider is, as the filing says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoleGroup {
    Ceo,
    Cfo,
    Officer,
    Director,
    TenPercent,
}

impl RoleGroup {
    pub const ALL: [RoleGroup; 5] = [
        RoleGroup::Ceo,
        RoleGroup::Cfo,
        RoleGroup::Officer,
        RoleGroup::Director,
        RoleGroup::TenPercent,
    ];
    pub fn name(self) -> &'static str {
        match self {
            RoleGroup::Ceo => "ceo",
            RoleGroup::Cfo => "cfo",
            RoleGroup::Officer => "officer",
            RoleGroup::Director => "director",
            RoleGroup::TenPercent => "ten_percent",
        }
    }
    pub fn parse(s: &str) -> Option<RoleGroup> {
        RoleGroup::ALL.into_iter().find(|g| g.name() == s)
    }
}

/// Lower-case letters and digits, everything else one space:
/// "Co-CEO & President" -> "co ceo president". The SQL side does the same
/// with `regexp_replace`, so the filter and [`role_groups`] agree.
pub fn normalize_title(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn title_has(title: &str, phrases: &[&str]) -> bool {
    let padded = format!(" {} ", normalize_title(title));
    phrases.iter().any(|p| padded.contains(&format!(" {p} ")))
}

/// Phrases that make a title a chief executive's / chief financial officer's.
/// Also the source of the SQL regexes.
const CEO_PHRASES: &[&str] = &["ceo", "chief executive", "principal executive"];
const CFO_PHRASES: &[&str] = &["cfo", "chief financial", "principal financial"];

fn phrase_regex(phrases: &[&str]) -> String {
    format!("(^| )({})( |$)", phrases.join("|"))
}

pub fn is_ceo_title(title: &str) -> bool {
    title_has(title, CEO_PHRASES)
}

pub fn is_cfo_title(title: &str) -> bool {
    title_has(title, CFO_PHRASES)
}

/// Every group an insider belongs to (CEO and CFO come from the officer
/// title's words; "President" alone is an officer, not a CEO).
pub fn role_groups(
    is_director: bool,
    is_officer: bool,
    is_ten_percent: bool,
    title: Option<&str>,
) -> Vec<RoleGroup> {
    let mut out = Vec::new();
    let title = title.unwrap_or("");
    if is_ceo_title(title) {
        out.push(RoleGroup::Ceo);
    }
    if is_cfo_title(title) {
        out.push(RoleGroup::Cfo);
    }
    if is_officer {
        out.push(RoleGroup::Officer);
    }
    if is_director {
        out.push(RoleGroup::Director);
    }
    if is_ten_percent {
        out.push(RoleGroup::TenPercent);
    }
    out
}

/// How much the insider's holding changed, in percent of what they held
/// before: a buy of 1,000 that leaves 11,000 is +10%; a sale of 1,000 that
/// leaves 9,000 is 10% of what they had. `None` when the holding before a buy
/// was nothing or negative (a first purchase has no percentage) or an input
/// is missing.
pub fn pct_change(code: &str, shares: f64, after: Option<f64>) -> Option<f64> {
    let after = after?;
    if !(shares.is_finite() && after.is_finite()) || shares <= 0.0 {
        return None;
    }
    let before = match code {
        "P" => after - shares,
        "S" => after + shares,
        _ => return None,
    };
    if before > 0.0 {
        Some(shares / before * 100.0)
    } else {
        None
    }
}

/// Order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    #[default]
    Value,
    Filed,
    PctChange,
}

impl Sort {
    pub fn parse(s: &str) -> Option<Sort> {
        match s {
            "value" => Some(Sort::Value),
            "filed" => Some(Sort::Filed),
            "pct_change" => Some(Sort::PctChange),
            _ => None,
        }
    }
    fn order(self) -> &'static str {
        match self {
            Sort::Value => "sv DESC NULLS LAST, known_at DESC, accession, owner_cik, code",
            Sort::Filed => "known_at DESC, sv DESC NULLS LAST, accession, owner_cik, code",
            Sort::PctChange => {
                "pct DESC NULLS LAST, value DESC NULLS LAST, accession, owner_cik, code"
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct InsiderTradeFilter {
    /// Filing date (US Eastern) from, `YYYY-MM-DD`; unset = the last 30 days.
    pub since: Option<String>,
    pub until: Option<String>,
    pub side: Side,
    /// A row matches when it is in any of these groups; empty = everyone.
    pub roles: Vec<RoleGroup>,
    pub min_value: Option<f64>,
    pub max_value: Option<f64>,
    pub ticker: Option<String>,
    pub issuer_cik: Option<i64>,
    pub exclude_plan: bool,
    pub sort: Sort,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TradeOwner {
    pub cik: i64,
    pub name: String,
    pub investor_id: Option<String>,
    pub is_director: bool,
    pub is_officer: bool,
    pub is_ten_percent: bool,
    pub is_other: bool,
    pub officer_title: Option<String>,
    pub roles: Vec<RoleGroup>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InsiderTrade {
    pub accession: String,
    /// US Eastern date the SEC accepted the filing.
    pub filed: String,
    pub first_trade: String,
    pub last_trade: String,
    pub issuer_cik: i64,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub owner_cik: i64,
    pub owner_name: String,
    pub investor_id: Option<String>,
    pub is_director: bool,
    pub is_officer: bool,
    pub is_ten_percent: bool,
    pub is_other: bool,
    pub officer_title: Option<String>,
    pub roles: Vec<RoleGroup>,
    /// `P` or `S`.
    pub code: String,
    pub shares: f64,
    /// Shares behind `value` (rows with plausible amounts).
    pub priced_shares: f64,
    pub avg_price: Option<f64>,
    pub value: Option<f64>,
    pub shares_after: Option<f64>,
    pub pct_change: Option<f64>,
    /// `Some(true)`: the filing ticks the Rule 10b5-1 box on a row;
    /// `Some(false)`: ticked-or-not is stated and it is not; `None`: the
    /// filing does not say (the box exists from April 2023).
    pub plan: Option<bool>,
    pub amended: bool,
    /// The trade is larger than the company's latest known share count before the
    /// filing, or leaves the insider with over 1.5 times that count: almost surely a
    /// typo in the filing. Its value is shown but left out of sorting and value
    /// filters. Unknown (false) when no share count is known for the company.
    pub suspect: bool,
    /// Why: `shares_over_outstanding`, `implausible_rows`, `price_far_from_company`, `price_far_from_market` or `unverifiable_size`.
    pub suspect_reason: Option<String>,
    /// Every reporting owner of the filing, the headline owner (`owner_cik` ...) first. A trade
    /// reported by several filings of one joint group is one row.
    pub owners: Vec<TradeOwner>,
    /// Bulk-loaded filing: only the filing date is known, not the time.
    pub filing_date_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InsiderTradePage {
    pub total: i64,
    /// The first filing day the list covers (the default is computed).
    pub since: String,
    pub rows: Vec<InsiderTrade>,
}

/// The trades, filtered and ordered.
pub fn insider_trades(
    client: &mut Client,
    f: &InsiderTradeFilter,
) -> Result<InsiderTradePage, StoreError> {
    check_schema(client)?;
    let since: String = match &f.since {
        Some(s) => s.clone(),
        None => client
            .query_one(
                "SELECT ((now() AT TIME ZONE 'America/New_York')::date - $1::int)::text",
                &[&(DEFAULT_DAYS as i32)],
            )?
            .get(0),
    };
    let has = |g: RoleGroup| f.roles.contains(&g);
    let sql = format!(
        "WITH b AS (
            SELECT t.accession, t.owner_cik, t.code, t.issuer_cik, t.transaction_date, t.row_in_filing,
                   t.shares, t.shares_after, t.direct_indirect, t.plan_10b5_1, t.known_at,
                   t.supersedes_id,
                   (t.price_per_share IS NOT NULL AND t.shares IS NOT NULL
                    AND t.price_per_share > 0
                    AND t.price_per_share <= $1::float8::numeric
                    AND t.shares * t.price_per_share <= $2::float8::numeric) AS priced,
                   t.price_per_share
            FROM insider_transaction t
            WHERE t.known_at >= ($3::text::date)::timestamp AT TIME ZONE 'America/New_York'
              AND ($4::text IS NULL
                   OR t.known_at < (($4::text::date + 1))::timestamp AT TIME ZONE 'America/New_York')
              AND NOT t.is_derivative
              AND (($5::text IS NULL OR $5::text = 'P') AND t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D'
                   OR ($5::text IS NULL OR $5::text = 'S') AND t.code = 'S' AND t.acquired_disposed IS DISTINCT FROM 'A')
              AND t.transaction_date <= (t.known_at AT TIME ZONE 'America/New_York')::date
              AND t.transaction_date >= (t.known_at AT TIME ZONE 'America/New_York')::date - 365
              AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
        ), r0 AS (
            SELECT accession, owner_cik, code, issuer_cik,
                   min(transaction_date) AS first_day, max(transaction_date) AS last_day,
                   sum(shares) AS shares,
                   sum(shares * price_per_share) FILTER (WHERE priced) AS value,
                   coalesce(sum(shares) FILTER (WHERE priced), 0) AS priced_shares,
                   (array_agg(shares_after ORDER BY transaction_date DESC, row_in_filing DESC))[1] AS after,
                   count(DISTINCT direct_indirect) AS holdings,
                   bool_or(plan_10b5_1) AS plan, count(plan_10b5_1) AS plan_known,
                   bool_or(supersedes_id IS NOT NULL) AS amended,
                   max(known_at) AS known_at
            FROM b
            GROUP BY accession, owner_cik, code, issuer_cik
        ), r1 AS (
            SELECT r0.*, (r0.known_at AT TIME ZONE 'America/New_York')::date AS filed_day,
                   coalesce((SELECT array_agg(fo.owner_cik ORDER BY fo.owner_cik)
                             FROM filing_owner fo WHERE fo.accession = r0.accession),
                            ARRAY[r0.owner_cik]) AS owner_set
            FROM r0
        ), r AS (
            -- One trade reported by several filings (each joint owner may file their own copy,
            -- listing the same owners): the same company, side, days, shares, value and owners.
            SELECT DISTINCT ON (issuer_cik, code, filed_day, first_day, last_day, shares, value, owner_set) *
            FROM r1
            ORDER BY issuer_cik, code, filed_day, first_day, last_day, shares, value, owner_set,
                     known_at, accession
        ), g0 AS (
            SELECT r.*, i.issuer_name, i.ticker,
                   ro.owner_name, ro.is_director, ro.is_officer, ro.is_ten_percent_owner,
                   ro.is_other, ro.officer_title,
                   ra.any_ceo, ra.any_cfo, ra.any_officer, ra.any_director, ra.any_ten,
                   so.shares AS outstanding, cp.n AS cmp_n, cp.med AS cmp_median, mk.px AS market_px,
                   CASE WHEN r.holdings <= 1 AND r.after IS NOT NULL AND r.shares > 0 THEN
                        CASE WHEN r.code = 'P' THEN
                             CASE WHEN r.after - r.shares > 0 THEN r.shares / (r.after - r.shares) * 100 END
                             ELSE CASE WHEN r.after + r.shares > 0 THEN r.shares / (r.after + r.shares) * 100 END
                        END
                   END AS pct
            FROM r
            LEFT JOIN ownership_issuer i ON i.accession = r.accession
            LEFT JOIN LATERAL (
                SELECT * FROM filing_owner_role x
                WHERE x.accession = r.accession AND x.owner_cik = r.owner_cik
                ORDER BY x.position LIMIT 1) ro ON true
            -- Any owner of the filing, for the role filters.
            LEFT JOIN LATERAL (
                SELECT bool_or(x.is_director) AS any_director, bool_or(x.is_officer) AS any_officer,
                       bool_or(x.is_ten_percent_owner) AS any_ten,
                       bool_or(regexp_replace(lower(coalesce(x.officer_title, '')), '[^a-z0-9]+', ' ', 'g') ~ $18::text) AS any_ceo,
                       bool_or(regexp_replace(lower(coalesce(x.officer_title, '')), '[^a-z0-9]+', ' ', 'g') ~ $19::text) AS any_cfo
                FROM filing_owner_role x WHERE x.accession = r.accession) ra ON true
            LEFT JOIN LATERAL (
                SELECT s.shares FROM issuer_shares s
                WHERE s.issuer_cik = r.issuer_cik
                  AND s.period <= (r.known_at AT TIME ZONE 'America/New_York')::date
                ORDER BY s.period DESC LIMIT 1) so ON true
            -- Only the large rows are checked against the company's own prices, and, when the
            -- local price file has a verified series for it, the market close (adjusted close
            -- unless an unadjusted one is loaded) on or just before the last trade day.
            LEFT JOIN LATERAL (
                SELECT coalesce(p.raw_close, p.close) AS px
                FROM issuer_price_series ps
                JOIN price_daily p ON p.symbol = ps.symbol
                WHERE r.value >= 1e7 AND ps.issuer_cik = r.issuer_cik
                  -- A 'mismatch' series (the company's filed prices disagree with the market)
                  -- is used only for rows of $100 million or more.
                  AND (ps.status = 'ok' OR (ps.status = 'mismatch' AND r.value >= 1e8))
                  AND p.day <= r.last_day AND p.day >= r.last_day - 7
                ORDER BY ps.status = 'ok' DESC, p.day DESC LIMIT 1) mk ON true
            LEFT JOIN LATERAL (
                SELECT count(*) AS n,
                       percentile_cont(0.5) WITHIN GROUP (ORDER BY c.price_per_share) AS med
                FROM insider_transaction c
                WHERE r.value >= 1e7
                  AND c.issuer_cik = r.issuer_cik
                  AND c.accession <> r.accession
                  AND c.transaction_date >= (r.known_at AT TIME ZONE 'America/New_York')::date - 400
                  AND c.transaction_date <= (r.known_at AT TIME ZONE 'America/New_York')::date
                  -- (+ 0 keeps the planner on the issuer index: the known_at index would read 400k rows per row)
                  AND c.known_at + interval '0' < r.known_at
                  AND c.known_at + interval '0' >= r.known_at - interval '365 days'
                  AND NOT c.is_derivative
                  AND ((c.code = 'P' AND c.acquired_disposed IS DISTINCT FROM 'D')
                       OR (c.code = 'S' AND c.acquired_disposed IS DISTINCT FROM 'A'))
                  AND c.price_per_share > 0 AND c.shares > 0
                  AND c.price_per_share <= $1::float8::numeric
                  AND c.shares * c.price_per_share <= $2::float8::numeric
                  AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = c.id)) cp ON true
        ), g1 AS (
            SELECT g0.*,
                   CASE WHEN outstanding IS NOT NULL AND (shares > outstanding OR after > outstanding * 1.5)
                             THEN 'shares_over_outstanding'
                        WHEN value >= 1e7 AND priced_shares < shares * 0.99
                             THEN 'implausible_rows'
                        WHEN value >= 1e7 AND coalesce(cmp_n, 0) >= 3 AND priced_shares > 0
                             AND (value / priced_shares > 5 * cmp_median
                                  OR value / priced_shares < 0.2 * cmp_median)
                             THEN 'price_far_from_company'
                        WHEN value >= 1e7 AND market_px IS NOT NULL AND priced_shares > 0
                             AND (value / priced_shares > 3 * market_px
                                  OR value / priced_shares < market_px / 3)
                             THEN 'price_far_from_market'
                        WHEN value > 1e9 AND outstanding IS NULL AND coalesce(cmp_n, 0) < 3
                             AND market_px IS NULL
                             THEN 'unverifiable_size'
                   END AS reason
            FROM g0
        ), g2 AS (
            SELECT *, (reason IS NOT NULL) AS suspect,
                   CASE WHEN reason IS NULL THEN value END AS sv
            FROM g1
        ), g AS (
            SELECT * FROM g2
            WHERE ($8::float8 IS NULL OR sv >= $8::float8)
              AND ($9::float8 IS NULL OR sv <= $9::float8)
              AND ($10::text IS NULL OR upper(ticker) = upper($10::text))
              AND ($11::bigint IS NULL OR issuer_cik = $11::bigint)
              AND NOT ($12::bool AND coalesce(plan, false))
        )
        SELECT accession, (known_at AT TIME ZONE 'America/New_York')::date::text,
               first_day::text, last_day::text, issuer_cik, coalesce(issuer_name, ''), ticker,
               owner_cik, coalesce(owner_name, ''),
               coalesce(is_director, false), coalesce(is_officer, false),
               coalesce(is_ten_percent_owner, false), coalesce(is_other, false), officer_title,
               code, shares::float8, priced_shares::float8, value::float8,
               after::float8, pct::float8,
               CASE WHEN plan THEN true WHEN plan_known > 0 THEN false END,
               amended, suspect, reason,
               owner_set,
               coalesce((SELECT fl.source = 'bulk' FROM filing fl WHERE fl.accession = g.accession), false),
               count(*) OVER ()
        FROM g
        WHERE (NOT $13::bool
               OR ($14::bool AND coalesce(any_ceo, false))
               OR ($15::bool AND coalesce(any_cfo, false))
               OR ($16::bool AND coalesce(any_officer, false))
               OR ($17::bool AND coalesce(any_director, false))
               OR ($20::bool AND coalesce(any_ten, false)))
        ORDER BY {order}
        LIMIT $6 OFFSET $7",
        order = f.sort.order()
    );
    let ceo_re = phrase_regex(CEO_PHRASES);
    let cfo_re = phrase_regex(CFO_PHRASES);
    let roles_any = !f.roles.is_empty();
    let (ceo, cfo, officer, director, ten) = (
        has(RoleGroup::Ceo),
        has(RoleGroup::Cfo),
        has(RoleGroup::Officer),
        has(RoleGroup::Director),
        has(RoleGroup::TenPercent),
    );
    let run = |client: &mut Client, limit: i64, offset: i64| {
        client.query(
            &sql,
            &[
                &MAX_PLAUSIBLE_PRICE,
                &MAX_PLAUSIBLE_ROW_VALUE,
                &since,
                &f.until,
                &f.side.code(),
                &limit,
                &offset,
                &f.min_value,
                &f.max_value,
                &f.ticker,
                &f.issuer_cik,
                &f.exclude_plan,
                &roles_any,
                &ceo,
                &cfo,
                &officer,
                &director,
                &ceo_re,
                &cfo_re,
                &ten,
            ],
        )
    };
    let rows = run(client, f.limit.clamp(1, MAX_CSV_ROWS), f.offset.max(0))?;
    let mut total = rows.first().map_or(0, |r| r.get::<_, i64>(26));
    if rows.is_empty() && f.offset > 0 {
        // A page past the end has no row to carry the count: ask for the first row.
        let first = run(client, 1, 0)?;
        total = first.first().map_or(0, |r| r.get::<_, i64>(26));
    }
    let mut out: Vec<InsiderTrade> = rows
        .iter()
        .map(|r| {
            let (dir, off, ten): (bool, bool, bool) = (r.get(9), r.get(10), r.get(11));
            let title: Option<String> = r.get(13);
            let shares: f64 = r.get(15);
            let priced_shares: f64 = r.get(16);
            let value: Option<f64> = r.get(17);
            let after: Option<f64> = r.get(18);
            let code: String = r.get(14);
            InsiderTrade {
                accession: r.get(0),
                filed: r.get(1),
                first_trade: r.get(2),
                last_trade: r.get(3),
                issuer_cik: r.get(4),
                issuer_name: r.get(5),
                ticker: r.get(6),
                owner_cik: r.get(7),
                owner_name: r.get(8),
                investor_id: None,
                is_director: dir,
                is_officer: off,
                is_ten_percent: ten,
                is_other: r.get(12),
                roles: role_groups(dir, off, ten, title.as_deref()),
                officer_title: title,
                pct_change: pct_change(&code, shares, after),
                code,
                shares,
                priced_shares,
                avg_price: value
                    .filter(|_| priced_shares > 0.0)
                    .map(|v| v / priced_shares),
                value,
                shares_after: after,
                plan: r.get(20),
                amended: r.get(21),
                suspect: r.get(22),
                suspect_reason: r.get(23),
                owners: Vec::new(),
                filing_date_only: r.get(25),
            }
        })
        .collect();
    // Owners of each filing: roles by accession, investor ids by CIK.
    let sets: Vec<Vec<i64>> = rows
        .iter()
        .map(|r| r.get::<_, Option<Vec<i64>>>(24).unwrap_or_default())
        .collect();
    let accessions: Vec<String> = out.iter().map(|t| t.accession.clone()).collect();
    let mut role_rows: HashMap<(String, i64), TradeOwner> = HashMap::new();
    let mut ciks: Vec<i64> = out.iter().map(|t| t.owner_cik).collect();
    ciks.extend(sets.iter().flatten().copied());
    if !accessions.is_empty() {
        for r in client.query(
            "SELECT accession, owner_cik, owner_name, is_director, is_officer, is_ten_percent_owner,
                    is_other, officer_title
             FROM filing_owner_role WHERE accession = ANY($1) ORDER BY accession, position DESC",
            &[&accessions],
        )? {
            let (dir, off, ten): (bool, bool, bool) = (r.get(3), r.get(4), r.get(5));
            let title: Option<String> = r.get(7);
            role_rows.insert(
                (r.get(0), r.get(1)),
                TradeOwner {
                    cik: r.get(1),
                    name: r.get(2),
                    investor_id: None,
                    is_director: dir,
                    is_officer: off,
                    is_ten_percent: ten,
                    is_other: r.get(6),
                    roles: role_groups(dir, off, ten, title.as_deref()),
                    officer_title: title,
                },
            );
        }
    }
    ciks.sort_unstable();
    ciks.dedup();
    let keys: Vec<String> = ciks.iter().map(|c| format!("cik:{c}")).collect();
    let found: HashMap<String, String> = if keys.is_empty() {
        HashMap::new()
    } else {
        client
            .query(
                "SELECT identity_key, investor_id FROM identity WHERE identity_key = ANY($1)",
                &[&keys],
            )?
            .into_iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect()
    };
    for (t, set) in out.iter_mut().zip(&sets) {
        let mut order = vec![t.owner_cik];
        order.extend(set.iter().copied().filter(|c| *c != t.owner_cik));
        t.owners = order
            .into_iter()
            .map(|cik| {
                let mut o = role_rows
                    .get(&(t.accession.clone(), cik))
                    .cloned()
                    .unwrap_or_else(|| TradeOwner {
                        cik,
                        name: format!("CIK {cik}"),
                        investor_id: None,
                        is_director: false,
                        is_officer: false,
                        is_ten_percent: false,
                        is_other: false,
                        officer_title: None,
                        roles: Vec::new(),
                    });
                o.investor_id = found.get(&format!("cik:{cik}")).cloned();
                o
            })
            .collect();
        t.investor_id = t.owners[0].investor_id.clone();
    }
    Ok(InsiderTradePage {
        total,
        since,
        rows: out,
    })
}

/// A spreadsheet cell: quoted when it holds a comma, quote, or line break,
/// and a text starting with `=`, `+`, `-` or `@` (or a tab / carriage
/// return) gets a `'` in front so a spreadsheet does not run it as a formula.
pub fn csv_cell(text: &str) -> String {
    let guarded = match text.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{text}"),
        _ => text.to_string(),
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

fn num(v: Option<f64>, decimals: usize) -> String {
    v.filter(|x| x.is_finite())
        .map(|x| format!("{x:.decimals$}"))
        .unwrap_or_default()
}

/// The list as CSV (header first). Numbers are written plain, so they stay
/// numbers (a leading minus in a number is never a text cell).
pub fn insider_trades_csv(rows: &[InsiderTrade]) -> String {
    let mut out = String::from(
        "filed,first_trade,last_trade,ticker,company,issuer_cik,insider,owner_cik,roles,title,side,shares,avg_price,value_usd,shares_after,pct_of_holding,plan_10b5_1,amended,suspect,suspect_reason,reporting_owners,accession\n",
    );
    for t in rows {
        let roles: Vec<&str> = t.roles.iter().map(|r| r.name()).collect();
        let cells = [
            csv_cell(&t.filed),
            csv_cell(&t.first_trade),
            csv_cell(&t.last_trade),
            csv_cell(t.ticker.as_deref().unwrap_or("")),
            csv_cell(&t.issuer_name),
            t.issuer_cik.to_string(),
            csv_cell(
                &t.owners
                    .iter()
                    .map(|o| o.name.as_str())
                    .collect::<Vec<_>>()
                    .join("; "),
            ),
            t.owner_cik.to_string(),
            csv_cell(&roles.join(" ")),
            csv_cell(t.officer_title.as_deref().unwrap_or("")),
            if t.code == "P" { "buy" } else { "sell" }.to_string(),
            num(Some(t.shares), 0),
            num(t.avg_price, 4),
            num(t.value, 0),
            num(t.shares_after, 0),
            num(t.pct_change, 2),
            match t.plan {
                Some(true) => "yes",
                Some(false) => "no",
                None => "",
            }
            .to_string(),
            if t.amended { "yes" } else { "no" }.to_string(),
            if t.suspect { "yes" } else { "no" }.to_string(),
            csv_cell(t.suspect_reason.as_deref().unwrap_or("")),
            t.owners.len().max(1).to_string(),
            csv_cell(&t.accession),
        ];
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_normalised_and_matched_by_words() {
        assert_eq!(normalize_title("Co-CEO & President"), "co ceo president");
        assert!(is_ceo_title("Chief Executive Officer"));
        assert!(is_ceo_title("President and CEO"));
        assert!(is_ceo_title("Co-CEO"));
        assert!(is_ceo_title("Principal Executive Officer"));
        assert!(!is_ceo_title("President"));
        assert!(!is_ceo_title("Vice President, Ceolite Sales"));
        assert!(is_cfo_title("EVP & CFO"));
        assert!(is_cfo_title("Chief Financial Officer"));
        assert!(is_cfo_title("Principal Financial and Accounting Officer"));
        assert!(!is_cfo_title("Chief Operating Officer"));
        assert!(!is_ceo_title(""));
    }

    #[test]
    fn role_groups_combine_flags_and_title() {
        assert_eq!(
            role_groups(true, true, false, Some("CEO")),
            vec![RoleGroup::Ceo, RoleGroup::Officer, RoleGroup::Director]
        );
        assert_eq!(
            role_groups(false, false, true, None),
            vec![RoleGroup::TenPercent]
        );
        assert!(role_groups(false, false, false, None).is_empty());
        assert_eq!(RoleGroup::parse("ten_percent"), Some(RoleGroup::TenPercent));
        assert_eq!(RoleGroup::parse("boss"), None);
    }

    #[test]
    fn sql_regexes_name_the_same_phrases() {
        assert_eq!(
            phrase_regex(CEO_PHRASES),
            "(^| )(ceo|chief executive|principal executive)( |$)"
        );
    }

    #[test]
    fn percent_change_is_of_the_holding_before() {
        // bought 1,000, now holds 11,000: held 10,000 before.
        assert_eq!(pct_change("P", 1_000.0, Some(11_000.0)), Some(10.0));
        // sold 1,000, now holds 9,000: held 10,000 before.
        assert_eq!(pct_change("S", 1_000.0, Some(9_000.0)), Some(10.0));
        // a first purchase has no percentage.
        assert_eq!(pct_change("P", 1_000.0, Some(1_000.0)), None);
        // sold everything: 100%.
        assert_eq!(pct_change("S", 500.0, Some(0.0)), Some(100.0));
        assert_eq!(pct_change("P", 1_000.0, None), None);
        assert_eq!(pct_change("A", 1_000.0, Some(5.0)), None);
        assert_eq!(pct_change("P", 0.0, Some(5.0)), None);
        assert_eq!(pct_change("P", f64::NAN, Some(5.0)), None);
    }

    #[test]
    fn csv_cells_are_quoted_and_cannot_start_a_formula() {
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_cell("Acme, Inc."), "\"Acme, Inc.\"");
        assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_cell("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(csv_cell("+1"), "'+1");
        assert_eq!(csv_cell("-2"), "'-2");
        assert_eq!(csv_cell("@cmd"), "'@cmd");
        assert_eq!(csv_cell("=A,B"), "\"'=A,B\"");
        assert_eq!(csv_cell("two\nlines"), "\"two\nlines\"");
        assert_eq!(csv_cell(""), "");
    }

    #[test]
    fn csv_rows_follow_the_header() {
        let t = InsiderTrade {
            accession: "0000000000-26-000001".into(),
            filed: "2026-12-01".into(),
            first_trade: "2026-11-30".into(),
            last_trade: "2026-11-30".into(),
            issuer_cik: 1,
            issuer_name: "=Evil, Co".into(),
            ticker: Some("EVL".into()),
            owner_cik: 2,
            owner_name: "Doe, Jane".into(),
            investor_id: None,
            is_director: false,
            is_officer: true,
            is_ten_percent: false,
            is_other: false,
            officer_title: Some("CEO".into()),
            roles: vec![RoleGroup::Ceo, RoleGroup::Officer],
            code: "P".into(),
            shares: 1000.0,
            priced_shares: 1000.0,
            avg_price: Some(12.5),
            value: Some(12_500.0),
            shares_after: Some(11_000.0),
            pct_change: Some(10.0),
            plan: Some(false),
            amended: false,
            suspect: false,
            suspect_reason: None,
            owners: vec![
                TradeOwner {
                    cik: 2,
                    name: "Doe, Jane".into(),
                    investor_id: None,
                    is_director: false,
                    is_officer: true,
                    is_ten_percent: false,
                    is_other: false,
                    officer_title: Some("CEO".into()),
                    roles: vec![RoleGroup::Ceo, RoleGroup::Officer],
                },
                TradeOwner {
                    cik: 3,
                    name: "Roe; Rick".into(),
                    investor_id: None,
                    is_director: true,
                    is_officer: false,
                    is_ten_percent: false,
                    is_other: false,
                    officer_title: None,
                    roles: vec![RoleGroup::Director],
                },
            ],
            filing_date_only: false,
        };
        let csv = insider_trades_csv(&[t]);
        let mut lines = csv.lines();
        let header = lines.next().unwrap();
        let row = lines.next().unwrap();
        assert_eq!(header.split(',').count(), 22);
        assert_eq!(
            row,
            "2026-12-01,2026-11-30,2026-11-30,EVL,\"'=Evil, Co\",1,\"Doe, Jane; Roe; Rick\",2,ceo officer,CEO,buy,1000,12.5000,12500,11000,10.00,no,no,no,,2,0000000000-26-000001"
        );
    }

    #[test]
    fn sides_and_sorts_parse() {
        assert_eq!(Side::parse("buy"), Some(Side::Buy));
        assert_eq!(Side::parse("x"), None);
        assert_eq!(Sort::parse("pct_change"), Some(Sort::PctChange));
        assert_eq!(Sort::parse("size"), None);
    }
}
