//! One company as the ledger sees it (GET /v1/company): its name and
//! ticker as filed, its insiders and their roles, its latest open-market
//! trades and its daily buying and selling.

use crate::db::{check_schema, StoreError};
use crate::people::Receipt;
use oe_core::{MAX_PLAUSIBLE_PRICE, MAX_PLAUSIBLE_ROW_VALUE};
use postgres::Client;

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyInsider {
    pub owner_cik: i64,
    pub name: String,
    pub director: bool,
    pub officer: bool,
    pub ten_percent_owner: bool,
    pub other: bool,
    /// Officer titles as filed.
    pub titles: Vec<String>,
    pub first_on: String,
    pub last_on: String,
    pub filings: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyTrade {
    pub transaction_date: String,
    pub code: String,
    pub owner_name: String,
    pub shares: Option<f64>,
    pub price: Option<f64>,
    pub receipt: Receipt,
}

/// A name the company had before.
#[derive(Debug, Clone, PartialEq)]
pub struct FormerNameRow {
    pub name: String,
    pub from_on: Option<String>,
    pub to_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Company {
    pub cik: i64,
    pub name: String,
    pub ticker: Option<String>,
    /// Earlier names, newest first.
    pub former_names: Vec<FormerNameRow>,
    pub filings: i64,
    pub first_on: Option<String>,
    pub last_on: Option<String>,
    /// Most recent first, at most 30.
    pub insiders: Vec<CompanyInsider>,
    /// Latest open-market buys (P) and sales (S), at most 20.
    pub trades: Vec<CompanyTrade>,
    /// Per US Eastern day: (day, buy value, buys, sell value, sells), plausible
    /// amounts only, as in `flow_by_day`.
    pub flow: Vec<(String, f64, i64, f64, i64)>,
}

const DAY: &str = "(f.accepted_at AT TIME ZONE 'America/New_York')::date";

/// `None` if the ledger has no Form 3/4/5 for this company.
pub fn company(client: &mut Client, cik: i64) -> Result<Option<Company>, StoreError> {
    check_schema(client)?;
    let head = client.query_one(
        &format!(
            "SELECT (array_agg(i.issuer_name ORDER BY f.accepted_at DESC))[1],
                    (array_agg(i.ticker ORDER BY f.accepted_at DESC) FILTER (WHERE i.ticker IS NOT NULL))[1],
                    count(*), min({DAY})::text, max({DAY})::text
             FROM ownership_issuer i JOIN filing f USING (accession)
             WHERE i.issuer_cik = $1"
        ),
        &[&cik],
    )?;
    let filings: i64 = head.get(2);
    if filings == 0 {
        // No Forms 3/4/5 (a foreign issuer, an ETF trust): the SEC's list
        // may still name it, so its funds' holdings have a page.
        let listed = client.query_opt(
            "SELECT min(name), string_agg(ticker, ' ' ORDER BY ticker) FROM sec_company WHERE cik = $1
             HAVING count(*) > 0",
            &[&cik],
        )?;
        let former = former_names(client, cik)?;
        // Not on the list either: the directory knows it from the funds that
        // report holding it (a delisted or renamed company).
        let listed = match listed {
            Some(r) => Some((r.get::<_, String>(0), r.get::<_, Option<String>>(1))),
            None => client
                .query_opt(
                    "SELECT name, ticker FROM issuer_directory WHERE cik = $1",
                    &[&cik],
                )?
                .map(|r| (r.get(0), r.get(1))),
        };
        return Ok(listed.map(|(name, tickers)| Company {
            cik,
            name,
            ticker: tickers.and_then(|t| t.split(' ').next().map(str::to_string)),
            former_names: former,
            filings: 0,
            first_on: None,
            last_on: None,
            insiders: Vec::new(),
            trades: Vec::new(),
            flow: Vec::new(),
        }));
    }
    let insiders = client
        .query(
            &format!(
                "SELECT r.owner_cik,
                        (array_agg(r.owner_name ORDER BY f.accepted_at DESC))[1],
                        bool_or(r.is_director), bool_or(r.is_officer),
                        bool_or(r.is_ten_percent_owner), bool_or(r.is_other),
                        array_remove(array_agg(DISTINCT r.officer_title), NULL),
                        min({DAY})::text, max({DAY})::text, count(DISTINCT r.accession)
                 FROM ownership_issuer i
                 JOIN filing_owner_role r USING (accession)
                 JOIN filing f USING (accession)
                 WHERE i.issuer_cik = $1
                 GROUP BY r.owner_cik
                 ORDER BY max(f.accepted_at) DESC
                 LIMIT 30"
            ),
            &[&cik],
        )?
        .iter()
        .map(|r| CompanyInsider {
            owner_cik: r.get(0),
            name: r.get(1),
            director: r.get(2),
            officer: r.get(3),
            ten_percent_owner: r.get(4),
            other: r.get(5),
            titles: r.get(6),
            first_on: r.get(7),
            last_on: r.get(8),
            filings: r.get(9),
        })
        .collect();
    let trades = client
        .query(
            &format!(
                "SELECT t.transaction_date::text, t.code, coalesce(r.owner_name, ''),
                        t.shares::float8, t.price_per_share::float8,
                        f.accession, f.filer_cik, {DAY}::text, f.source
                 FROM insider_transaction t
                 JOIN filing f ON f.accession = t.accession
                 LEFT JOIN filing_owner_role r ON r.accession = t.accession AND r.position = 0
                 WHERE t.issuer_cik = $1 AND NOT t.is_derivative AND t.code IN ('P', 'S')
                   AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
                 ORDER BY f.accepted_at DESC, t.row_in_filing
                 LIMIT 20"
            ),
            &[&cik],
        )?
        .into_iter()
        .map(|r| {
            let accession: String = r.get(5);
            let filer: i64 = r.get(6);
            let source: &str = r.get(8);
            CompanyTrade {
                transaction_date: r.get(0),
                code: r.get(1),
                owner_name: r.get(2),
                shares: r.get(3),
                price: r.get(4),
                receipt: Receipt {
                    url: oe_edgar::filing_folder_url(filer as u64, &accession.replace('-', "")),
                    accession,
                    known_on: r.get(7),
                    filing_date_only: source == "bulk",
                },
            }
        })
        .collect();
    let flow = client
        .query(
            "SELECT (t.known_at AT TIME ZONE 'America/New_York')::date::text,
                    coalesce(sum(t.shares * t.price_per_share) FILTER (WHERE t.code = 'P'), 0)::float8,
                    count(*) FILTER (WHERE t.code = 'P'),
                    coalesce(sum(t.shares * t.price_per_share) FILTER (WHERE t.code = 'S'), 0)::float8,
                    count(*) FILTER (WHERE t.code = 'S')
             FROM insider_transaction t
             WHERE t.issuer_cik = $1 AND NOT t.is_derivative
               AND ((t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D')
                    OR (t.code = 'S' AND t.acquired_disposed IS DISTINCT FROM 'A'))
               AND coalesce(t.price_per_share <= $2::float8::numeric, true)
               AND coalesce(t.shares * t.price_per_share <= $3::float8::numeric, true)
               AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
             GROUP BY 1 ORDER BY 1",
            &[&cik, &MAX_PLAUSIBLE_PRICE, &MAX_PLAUSIBLE_ROW_VALUE],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4)))
        .collect();
    Ok(Some(Company {
        cik,
        name: head.get(0),
        ticker: head.get(1),
        former_names: former_names(client, cik)?,
        filings,
        first_on: head.get(3),
        last_on: head.get(4),
        insiders,
        trades,
        flow,
    }))
}

/// The names a company had before, newest first.
pub fn former_names(client: &mut Client, cik: i64) -> Result<Vec<FormerNameRow>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT name, from_on::text, to_on::text FROM issuer_alias WHERE cik = $1
             ORDER BY to_on DESC NULLS LAST, name",
            &[&cik],
        )?
        .iter()
        .map(|r| FormerNameRow {
            name: r.get(0),
            from_on: r.get(1),
            to_on: r.get(2),
        })
        .collect())
}

/// Companies found by a name they once had: (CIK, current name, ticker,
/// the former name that matched), at most `limit`, one per company. The
/// current name and ticker come from the SEC's ticker list or the events.
pub type FormerNameHit = (i64, String, Option<String>, String);

pub fn find_companies_by_former_name(
    client: &mut Client,
    text: &str,
    limit: i64,
) -> Result<Vec<FormerNameHit>, StoreError> {
    check_schema(client)?;
    let t = text.trim();
    if t.chars().count() < 3 {
        return Ok(Vec::new());
    }
    let pattern = format!("%{}%", crate::rows::escape_like(t));
    Ok(client
        .query(
            "SELECT cik, coalesce(cur, name) AS shown, ticker, name FROM (
                 SELECT DISTINCT ON (a.cik) a.cik, a.name,
                        (SELECT min(s.name) FROM sec_company s WHERE s.cik = a.cik) AS cur0,
                        coalesce((SELECT min(s.name) FROM sec_company s WHERE s.cik = a.cik),
                                 (SELECT min(e.issuer_name) FROM event_feed e WHERE e.issuer_cik = a.cik)) AS cur,
                        (SELECT min(s.ticker) FROM sec_company s WHERE s.cik = a.cik) AS ticker,
                        a.to_on
                 FROM issuer_alias a WHERE a.name ILIKE $1
                 ORDER BY a.cik, a.to_on DESC NULLS LAST
             ) x
             ORDER BY (cur0 IS NULL), shown LIMIT $2",
            &[&pattern, &limit],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect())
}

/// Replaces the former names: (CIK, name, from, to), dates `YYYY-MM-DD`.
pub fn replace_issuer_aliases(
    client: &mut Client,
    rows: &[(i64, String, Option<String>, Option<String>)],
) -> Result<u64, StoreError> {
    check_schema(client)?;
    // The same names again (the usual case): leave the table as it is, so
    // the steps after this one see nothing changed.
    {
        let mut wanted = std::collections::HashMap::new();
        for (cik, name, from, to) in rows {
            if !name.trim().is_empty() {
                wanted
                    .entry((*cik, name.clone()))
                    .or_insert((from.clone(), to.clone()));
            }
        }
        let stored: std::collections::HashMap<(i64, String), (Option<String>, Option<String>)> =
            client
                .query(
                    "SELECT cik, name, from_on::text, to_on::text FROM issuer_alias",
                    &[],
                )?
                .iter()
                .map(|r| ((r.get(0), r.get(1)), (r.get(2), r.get(3))))
                .collect();
        if stored == wanted {
            return Ok(stored.len() as u64);
        }
    }
    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE issuer_alias")?;
    let mut n = 0u64;
    for (cik, name, from, to) in rows {
        if name.trim().is_empty() {
            continue;
        }
        n += tx.execute(
            "INSERT INTO issuer_alias (cik, name, from_on, to_on) VALUES ($1, $2, $3::text::date, $4::text::date)
             ON CONFLICT (cik, name) DO NOTHING",
            &[cik, name, from, to],
        )?;
    }
    tx.commit()?;
    Ok(n)
}

/// Companies to read former names for: every company of the SEC's ticker
/// list, the events and the industry codes.
pub fn issuers_for_aliases(client: &mut Client) -> Result<Vec<i64>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT cik FROM sec_company UNION SELECT cik FROM issuer_sic
             UNION SELECT issuer_cik FROM event_feed WHERE issuer_cik IS NOT NULL ORDER BY 1",
            &[],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

/// Companies whose name contains `prefix` (names starting with it first) or whose
/// ticker is it (case ignored), from the events and from the SEC's ticker
/// list (companies with no events too), most
/// filed-about first: for a company search box. At most `limit`.
pub fn find_companies(
    client: &mut Client,
    prefix: &str,
    limit: i64,
) -> Result<Vec<(i64, String, Option<String>)>, StoreError> {
    check_schema(client)?;
    let p = prefix.trim();
    if p.is_empty() {
        return Ok(Vec::new());
    }
    let prefix = format!("{}%", crate::rows::escape_like(p));
    // Anywhere in the name ("Platforms" finds "Meta Platforms"), once the
    // text is long enough not to match everything.
    let inside = if p.chars().count() >= 3 {
        format!("%{}%", crate::rows::escape_like(p))
    } else {
        prefix.clone()
    };
    Ok(client
        .query(
            "SELECT cik, name, ticker FROM (
                 SELECT DISTINCT ON (cik) cik, name, ticker, n, rank
                 FROM (
                     SELECT e.issuer_cik AS cik, e.issuer_name AS name, e.ticker,
                            count(*) OVER (PARTITION BY e.issuer_cik) AS n,
                            CASE WHEN upper(e.ticker) = upper($2) THEN 0
                                 WHEN e.issuer_name ILIKE $1 THEN 1
                                 ELSE 2 END AS rank
                     FROM event_feed e
                     WHERE e.issuer_cik IS NOT NULL
                       AND (e.issuer_name ILIKE $4 OR upper(e.ticker) = upper($2))
                     UNION ALL
                     SELECT s.cik, s.name, s.ticker, 0,
                            CASE WHEN upper(s.ticker) = upper($2) THEN 0
                                 WHEN s.name ILIKE $1 THEN 1
                                 ELSE 2 END
                     FROM sec_company s
                     WHERE s.name ILIKE $4 OR upper(s.ticker) = upper($2)
                     UNION ALL
                     SELECT d.cik, d.name, d.ticker, 0,
                            CASE WHEN upper(d.ticker) = upper($2) THEN 0
                                 WHEN d.name ILIKE $1 THEN 1
                                 ELSE 2 END
                     FROM issuer_directory d
                     WHERE d.name ILIKE $4 OR upper(d.ticker) = upper($2)
                 ) x
                 ORDER BY cik, rank, (ticker IS NULL), n DESC
             ) y
             ORDER BY rank, n DESC, name
             LIMIT $3",
            &[&prefix, &p, &limit, &inside],
        )?
        .iter()
        .map(|r| {
            (
                r.get(0),
                r.get::<_, Option<String>>(1).unwrap_or_default(),
                r.get(2),
            )
        })
        .collect())
}

/// What `replace_issuer_directory` stored, by source.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DirectoryCounts {
    pub forms345: u64,
    pub sec_list: u64,
    pub f13: u64,
}

/// Rebuilds the directory of every company the ledger or the funds know:
/// the latest name and ticker its own Forms 3/4/5 filed, else the ticker
/// list of the SEC, else the name funds filed for a linked holding.
pub fn replace_issuer_directory(client: &mut Client) -> Result<DirectoryCounts, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE issuer_directory")?;
    let forms345 = tx.execute(
        &format!(
            "INSERT INTO issuer_directory (cik, name, ticker, source, filings, last_on)
             SELECT i.issuer_cik,
                    (array_agg(i.issuer_name ORDER BY f.accepted_at DESC))[1],
                    (array_agg(i.ticker ORDER BY f.accepted_at DESC) FILTER (WHERE i.ticker IS NOT NULL))[1],
                    'forms345', count(*), max({DAY})
             FROM ownership_issuer i JOIN filing f USING (accession)
             GROUP BY i.issuer_cik"
        ),
        &[],
    )?;
    let sec_list = tx.execute(
        "INSERT INTO issuer_directory (cik, name, ticker, source)
         SELECT cik, min(name), min(ticker), 'sec_list' FROM sec_company
         WHERE cik NOT IN (SELECT cik FROM issuer_directory) GROUP BY cik",
        &[],
    )?;
    // Use a recursive loose index scan on `f13_position_issuer` instead of
    // sequentially scanning the 50M-row `f13_position` table.
    let f13 = tx.execute(
        "WITH RECURSIVE ciks(cik) AS (
             SELECT min(issuer_cik) FROM f13_position WHERE issuer_cik IS NOT NULL
             UNION ALL
             SELECT (SELECT min(p.issuer_cik) FROM f13_position p WHERE p.issuer_cik > c.cik)
             FROM ciks c WHERE c.cik IS NOT NULL
         )
         INSERT INTO issuer_directory (cik, name, source)
         SELECT c.cik, latest.issuer_name, 'f13'
         FROM ciks c
         JOIN LATERAL (
             SELECT p.issuer_name
             FROM f13_position p
             WHERE p.issuer_cik = c.cik AND btrim(p.issuer_name) <> ''
             ORDER BY p.period DESC, p.accession DESC
             LIMIT 1
         ) latest ON true
         WHERE c.cik IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM issuer_directory d WHERE d.cik = c.cik)",
        &[],
    )?;
    tx.commit()?;
    client.batch_execute("ANALYZE issuer_directory")?;
    Ok(DirectoryCounts {
        forms345,
        sec_list,
        f13,
    })
}

/// Replaces the list of fund trusts: (CIK, number of fund series).
pub fn replace_fund_trusts(client: &mut Client, rows: &[(i64, i32)]) -> Result<u64, StoreError> {
    check_schema(client)?;
    let mut wanted: Vec<(i64, i32)> = rows.to_vec();
    wanted.sort_unstable();
    let stored: Vec<(i64, i32)> = client
        .query(
            "SELECT cik, series FROM sec_fund_trust ORDER BY cik, series",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    if stored == wanted {
        return Ok(stored.len() as u64);
    }
    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE sec_fund_trust")?;
    let mut n = 0u64;
    {
        let mut w = tx.copy_in("COPY sec_fund_trust (cik, series) FROM STDIN")?;
        for (cik, series) in rows {
            std::io::Write::write_all(&mut w, format!("{cik}\t{series}\n").as_bytes())?;
            n += 1;
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(n)
}

/// Replaces the SEC's ticker list (`company_tickers.json`), in one
/// transaction: (CIK, ticker, name) rows. Returns the rows stored.
pub fn replace_sec_companies(
    client: &mut Client,
    rows: &[(i64, String, String)],
    source: &str,
    sha256: &str,
) -> Result<u64, StoreError> {
    check_schema(client)?;
    // The same file as the last load: nothing to replace.
    let last: Option<String> = client
        .query_opt(
            "SELECT file_sha256 FROM sec_company_load ORDER BY loaded_at DESC LIMIT 1",
            &[],
        )?
        .map(|r| r.get(0));
    if last.as_deref() == Some(sha256) {
        let n: i64 = client
            .query_one("SELECT count(*) FROM sec_company", &[])?
            .get(0);
        return Ok(n as u64);
    }
    let mut tx = client.transaction()?;
    tx.batch_execute("TRUNCATE sec_company")?;
    let mut n = 0u64;
    {
        let mut w = tx.copy_in("COPY sec_company (cik, ticker, name) FROM STDIN")?;
        let mut seen = std::collections::HashSet::new();
        for (cik, ticker, name) in rows {
            let t = ticker.trim();
            if t.is_empty() || name.trim().is_empty() || !seen.insert((*cik, t.to_string())) {
                continue;
            }
            std::io::Write::write_all(
                &mut w,
                format!(
                    "{cik}\t{}\t{}\n",
                    crate::rows::copy_field(t),
                    crate::rows::copy_field(name.trim())
                )
                .as_bytes(),
            )?;
            n += 1;
        }
        w.finish()?;
    }
    tx.execute(
        "INSERT INTO sec_company_load (source, rows, file_sha256) VALUES ($1, $2, $3)",
        &[&source, &(n as i32), &sha256],
    )?;
    tx.commit()?;
    Ok(n)
}

/// Whose trades [`trade_marks`] returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TradesOf {
    /// Every insider of this company.
    Issuer(i64),
    /// This reporting owner, at every company (joint filings included).
    Owner(i64),
}

/// One insider's open-market buys (P) or sales (S) of one company on one
/// day, summed: a point on the price chart and the unit the summaries count.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeMark {
    /// Transaction date, `YYYY-MM-DD`.
    pub day: String,
    pub issuer_cik: i64,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub owner_cik: i64,
    pub owner_name: String,
    /// `P` or `S`.
    pub code: String,
    pub trades: i64,
    pub shares: f64,
    /// Shares × price of the rows whose amounts are plausible (0 if none).
    pub value: f64,
    /// Shares behind `value`, so `value / priced_shares` is the average price.
    pub priced_shares: f64,
    /// Rows from filings with the Rule 10b5-1 box ticked / with the box at
    /// all (it exists from April 2023).
    pub plan_trades: i64,
    pub plan_known: i64,
    /// The first filing reporting them.
    pub receipt: Receipt,
}

/// Every open-market buy and sale, as the ledger holds them now (amended rows
/// once), grouped by day, owner and code, oldest first. Transaction dates
/// after the filing or more than a year before it are typos as filed and
/// left out, as in [`crate::ledger_purchases`].
pub fn trade_marks(client: &mut Client, of: TradesOf) -> Result<Vec<TradeMark>, StoreError> {
    check_schema(client)?;
    let (join, filter, id) = match of {
        TradesOf::Issuer(c) => ("", "t.issuer_cik = $1", c),
        TradesOf::Owner(c) => (
            "JOIN filing_owner fo ON fo.accession = t.accession AND fo.owner_cik = $1",
            "true",
            c,
        ),
    };
    let owner = match of {
        TradesOf::Issuer(_) => "t.owner_cik",
        TradesOf::Owner(_) => "$1::bigint",
    };
    let sql = format!(
        "WITH r AS (
             SELECT t.transaction_date AS day, t.issuer_cik, {owner} AS owner_cik, t.code,
                    t.shares, t.price_per_share AS price, t.plan_10b5_1,
                    (t.price_per_share IS NOT NULL AND t.shares IS NOT NULL
                     AND t.price_per_share > 0
                     AND t.price_per_share <= $2::float8::numeric
                     AND t.shares * t.price_per_share <= $3::float8::numeric) AS priced,
                    f.accession, f.filer_cik, f.source, f.accepted_at,
                    i.issuer_name, i.ticker, ro.owner_name
             FROM insider_transaction t
             {join}
             JOIN filing f ON f.accession = t.accession
             LEFT JOIN ownership_issuer i ON i.accession = t.accession
             LEFT JOIN filing_owner_role ro ON ro.accession = t.accession AND ro.owner_cik = {owner}
             WHERE {filter} AND NOT t.is_derivative
               AND ((t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D')
                    OR (t.code = 'S' AND t.acquired_disposed IS DISTINCT FROM 'A'))
               AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
               AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
               AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
         )
         SELECT day::text, issuer_cik,
                coalesce((array_agg(issuer_name ORDER BY accepted_at DESC) FILTER (WHERE issuer_name IS NOT NULL))[1], ''),
                (array_agg(ticker ORDER BY accepted_at DESC) FILTER (WHERE ticker IS NOT NULL))[1],
                owner_cik,
                coalesce((array_agg(owner_name ORDER BY accepted_at DESC) FILTER (WHERE owner_name IS NOT NULL))[1], ''),
                code, count(*),
                coalesce(sum(shares), 0)::float8,
                coalesce(sum(shares * price) FILTER (WHERE priced), 0)::float8,
                coalesce(sum(shares) FILTER (WHERE priced), 0)::float8,
                count(*) FILTER (WHERE plan_10b5_1), count(*) FILTER (WHERE plan_10b5_1 IS NOT NULL),
                (array_agg(accession ORDER BY accepted_at, accession))[1],
                (array_agg(filer_cik ORDER BY accepted_at, accession))[1],
                (array_agg(source ORDER BY accepted_at, accession))[1],
                (min(accepted_at) AT TIME ZONE 'America/New_York')::date::text
         FROM r
         GROUP BY day, issuer_cik, owner_cik, code
         ORDER BY day, issuer_cik, owner_cik, code"
    );
    Ok(client
        .query(&sql, &[&id, &MAX_PLAUSIBLE_PRICE, &MAX_PLAUSIBLE_ROW_VALUE])?
        .into_iter()
        .map(|r| {
            let accession: String = r.get(13);
            let filer: i64 = r.get(14);
            let source: &str = r.get(15);
            TradeMark {
                day: r.get(0),
                issuer_cik: r.get(1),
                issuer_name: r.get(2),
                ticker: r.get(3),
                owner_cik: r.get(4),
                owner_name: r.get(5),
                code: r.get(6),
                trades: r.get(7),
                shares: r.get(8),
                value: r.get(9),
                priced_shares: r.get(10),
                plan_trades: r.get(11),
                plan_known: r.get(12),
                receipt: Receipt {
                    url: oe_edgar::filing_folder_url(filer as u64, &accession.replace('-', "")),
                    accession,
                    known_on: r.get(16),
                    filing_date_only: source == "bulk",
                },
            }
        })
        .collect())
}
