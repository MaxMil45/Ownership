//! What surrounds a company beyond its insiders (GET /v1/company/context):
//! its industry and peers, the size of its balance sheet and income as filed,
//! whether it was delisted or went bankrupt, its 8-K items of the last three
//! years, and company-level lists of proxy fights, Form 144 notices and
//! Rule 10b5-1 plans. Facts as filed, each with its receipt; never why.

use crate::company::{former_names, FormerNameRow};
use crate::db::{check_schema, StoreError};
use crate::people::Receipt;
use crate::profile::sic_division;
use crate::registry::name_key;
use postgres::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Rows kept per company-level list (`total` counts them all).
pub const LIST_LIMIT: usize = 20;
/// Peers listed.
pub const PEER_LIMIT: usize = 12;
/// Most 8-K filings listed (the last three years; `total` counts them all).
pub const EIGHT_K_LIMIT: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Industry {
    pub sic: String,
    pub description: String,
    pub division: String,
    pub division_name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub cik: i64,
    pub name: String,
    pub ticker: Option<String>,
    /// 13F managers holding it in the latest complete quarter.
    pub managers: Option<i64>,
    /// Latest share count on file.
    pub shares: Option<f64>,
}

/// One value as the company filed it.
#[derive(Debug, Clone, PartialEq)]
pub struct FinItem {
    /// The us-gaap tag the value came from (a fallback tag is named as such).
    pub concept: String,
    /// `year`, `quarter` or `balance` (a balance-sheet date).
    pub kind: String,
    pub period_start: Option<String>,
    pub period_end: String,
    pub filed: String,
    pub value: f64,
    pub receipt: Receipt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FinMetric {
    pub key: String,
    pub label: String,
    /// The most recent period of any kind.
    pub latest: Option<FinItem>,
    /// The latest full fiscal year (an income figure) or fiscal-year-end
    /// balance (a balance-sheet figure).
    pub annual: Option<FinItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnnualPoint {
    pub period_end: String,
    pub revenue: Option<f64>,
    pub revenue_concept: Option<String>,
    pub net_income: Option<f64>,
    pub net_income_concept: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SharesFact {
    pub shares: f64,
    pub period: String,
    pub as_of: String,
    pub concept: String,
    pub receipt: Receipt,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Financials {
    pub metrics: Vec<FinMetric>,
    /// Up to five full fiscal years, oldest first.
    pub annual: Vec<AnnualPoint>,
    pub shares_outstanding: Option<SharesFact>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatusEvent {
    /// `bankruptcy`, `delisting`, `listing_notice` or `deregistration`.
    pub kind: String,
    pub label: String,
    pub known_on: String,
    pub form: String,
    pub item: String,
    pub receipt: Receipt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EightK {
    pub form: String,
    pub known_on: String,
    pub items: Vec<EightKItem>,
    pub receipt: Receipt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EightKItem {
    pub item: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContestRow {
    pub form: String,
    pub known_on: String,
    pub filers: Vec<String>,
    pub receipt: Receipt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Form144Row {
    pub notice_date: Option<String>,
    pub filed_on: String,
    pub seller: String,
    pub investor_id: Option<String>,
    pub relationships: Vec<String>,
    pub classes: Vec<crate::Form144Class>,
    pub receipt: Receipt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanRow {
    pub filed_on: String,
    pub report_type: Option<String>,
    pub period_end: Option<String>,
    pub person: Option<String>,
    pub title: Option<String>,
    pub investor_id: Option<String>,
    pub adopted: bool,
    pub terminated: bool,
    pub rule_10b5_1: bool,
    pub adoption_date: Option<String>,
    pub termination_date: Option<String>,
    pub receipt: Receipt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyContext {
    pub cik: i64,
    pub industry: Option<Industry>,
    pub peers: Vec<Peer>,
    /// Companies with the same industry code (the peers are the top of them).
    pub peers_total: i64,
    /// `managers` (ranked by 13F managers holding them in `peers_period`),
    /// `shares` or `none`.
    pub peers_basis: String,
    pub peers_period: Option<String>,
    pub former_names: Vec<FormerNameRow>,
    pub financials: Financials,
    pub status: Vec<StatusEvent>,
    /// Set for a bankruptcy report, or a Form 25 / Form 15 after which the
    /// company stopped filing (see [`status_badge`]).
    pub badge: Option<StatusBadge>,
    pub eight_k: Vec<EightK>,
    pub eight_k_total: i64,
    pub contests: Vec<ContestRow>,
    pub contests_total: i64,
    pub form144: Vec<Form144Row>,
    pub form144_total: i64,
    pub plans: Vec<PlanRow>,
    pub plans_total: i64,
}

// ---------------------------------------------------------------- pure parts

/// The plain-words name of an 8-K item number (all items of Form 8-K,
/// 1.01 to 9.01). An unknown number reads "Other item".
pub fn eight_k_item_name(item: &str) -> &'static str {
    match item.trim() {
        "1.01" => "Signed an important agreement",
        "1.02" => "Ended an important agreement",
        "1.03" => "Bankruptcy or receivership",
        "1.04" => "Mine safety: shutdown or violations",
        "1.05" => "Cybersecurity incident",
        "2.01" => "Completed a purchase or sale of assets",
        "2.02" => "Reported results (earnings)",
        "2.03" => "Took on a significant debt or obligation",
        "2.04" => "A debt became due early or grew",
        "2.05" => "Costs of closing or exiting a business",
        "2.06" => "Large asset write-down (impairment)",
        "3.01" => "Stock exchange listing notice or transfer",
        "3.02" => "Sold shares outside a public offering",
        "3.03" => "Changed the rights of shareholders",
        "4.01" => "Changed its outside auditor",
        "4.02" => "Past financial statements should not be relied on",
        "5.01" => "Change in control of the company",
        "5.02" => "Directors or officers left, joined or got new pay terms",
        "5.03" => "Changed its charter or bylaws, or its fiscal year",
        "5.04" => "Employee plan trading pause",
        "5.05" => "Changed or waived its code of ethics",
        "5.06" => "Change in shell company status",
        "5.07" => "Shareholder vote results",
        "5.08" => "Deadline for director nominations",
        "6.01" => "Asset-backed securities: information material",
        "6.02" => "Asset-backed securities: new servicer or trustee",
        "6.03" => "Asset-backed securities: change in credit support",
        "6.04" => "Asset-backed securities: missed payment",
        "6.05" => "Asset-backed securities: updated disclosure",
        "6.06" => "Asset-backed securities: static pool data",
        "7.01" => "Disclosure to all investors (Regulation FD)",
        "8.01" => "Other events the company chose to report",
        "9.01" => "Attached financial statements or exhibits",
        _ => "Other item",
    }
}

/// How a row of `delisting` reads: `(kind, plain label)`. A Form 25 or an
/// Item 3.01 can concern one class of securities (a warrant or a note), not
/// the common stock; the label says what was filed, not what it means.
pub fn status_kind(form: &str, item: &str) -> (&'static str, &'static str) {
    let f = form.trim();
    if item.trim() == "1.03" {
        return (
            "bankruptcy",
            "8-K Item 1.03: bankruptcy or receivership reported",
        );
    }
    if item.trim() == "3.01" {
        return (
            "listing_notice",
            "8-K Item 3.01: notice about its stock exchange listing",
        );
    }
    if f.starts_with("25") {
        return (
            "delisting",
            "Form 25: removal of a class of securities from an exchange",
        );
    }
    if f.starts_with("15") {
        return (
            "deregistration",
            "Form 15: asked the SEC to end its reporting duty",
        );
    }
    ("delisting", "Delisting-related filing")
}

/// One filed number, before its receipt is built.
#[derive(Debug, Clone, PartialEq)]
pub struct FactRow {
    pub concept: String,
    /// Length of the period in days; `None` for a balance-sheet date.
    pub days: Option<i32>,
    pub period_start: Option<String>,
    pub period_end: String,
    pub filed: String,
    pub value: f64,
    pub accession: String,
}

struct MetricDef {
    key: &'static str,
    label: &'static str,
    flow: bool,
    /// Tags in order of preference; the first one the company filed for a
    /// period is used for that period and named in the item.
    concepts: &'static [&'static str],
}

/// The concepts shown. Revenue falls back across the tags companies have used
/// (before and after ASC 606). Cash falls back to the line that includes
/// restricted cash. The tags in use are always named in the result.
const METRICS: &[MetricDef] = &[
    MetricDef {
        key: "revenue",
        label: "Revenue",
        flow: true,
        concepts: REVENUE_CONCEPTS,
    },
    MetricDef {
        key: "net_income",
        label: "Net income",
        flow: true,
        concepts: NET_INCOME_CONCEPTS,
    },
    MetricDef {
        key: "total_assets",
        label: "Total assets",
        flow: false,
        concepts: &["Assets"],
    },
    MetricDef {
        key: "total_liabilities",
        label: "Total liabilities",
        flow: false,
        concepts: &["Liabilities"],
    },
    MetricDef {
        key: "cash",
        label: "Cash",
        flow: false,
        concepts: &[
            "CashAndCashEquivalentsAtCarryingValue",
            "CashCashEquivalentsRestrictedCashAndRestrictedCashEquivalents",
        ],
    },
    MetricDef {
        key: "equity",
        label: "Shareholders' equity",
        flow: false,
        concepts: &[
            "StockholdersEquity",
            "StockholdersEquityIncludingPortionAttributableToNoncontrollingInterest",
        ],
    },
];

pub const REVENUE_CONCEPTS: &[&str] = &[
    "Revenues",
    "RevenueFromContractWithCustomerExcludingAssessedTax",
    "RevenueFromContractWithCustomerIncludingAssessedTax",
    "SalesRevenueNet",
    "SalesRevenueGoodsNet",
];
pub const NET_INCOME_CONCEPTS: &[&str] = &["NetIncomeLoss", "ProfitLoss"];

/// Every tag the context reads from `financial_fact`.
fn all_concepts() -> Vec<&'static str> {
    METRICS
        .iter()
        .flat_map(|m| m.concepts.iter().copied())
        .collect()
}

fn is_year(days: i32) -> bool {
    (350..=380).contains(&days)
}

fn is_quarter(days: i32) -> bool {
    (80..=100).contains(&days)
}

/// The best fact of each period: for every `(start, end)` the preferred tag
/// that has one. Never mixes two tags inside one period.
fn per_period<'a>(rows: &'a [FactRow], concepts: &[&str]) -> Vec<&'a FactRow> {
    let mut best: BTreeMap<(Option<&str>, &str), (usize, &FactRow)> = BTreeMap::new();
    for r in rows {
        let Some(rank) = concepts.iter().position(|c| *c == r.concept) else {
            continue;
        };
        let key = (r.period_start.as_deref(), r.period_end.as_str());
        match best.get(&key) {
            Some((have, _)) if *have <= rank => {}
            _ => {
                best.insert(key, (rank, r));
            }
        }
    }
    best.into_values().map(|(_, r)| r).collect()
}

/// Latest and fiscal-year figures per concept plus up to five fiscal years of
/// revenue and net income, from the facts as first filed. `cik` only builds
/// the receipts' folder links.
pub fn summarize_financials(cik: i64, rows: &[FactRow]) -> (Vec<FinMetric>, Vec<AnnualPoint>) {
    let item = |r: &FactRow, kind: &str| FinItem {
        concept: r.concept.clone(),
        kind: kind.to_string(),
        period_start: r.period_start.clone(),
        period_end: r.period_end.clone(),
        filed: r.filed.clone(),
        value: r.value,
        receipt: Receipt {
            accession: r.accession.clone(),
            url: oe_edgar::filing_folder_url(cik as u64, &r.accession.replace('-', "")),
            known_on: r.filed.clone(),
            filing_date_only: true,
        },
    };
    // Fiscal year ends: the end of any full-year income figure.
    let mut year_ends: BTreeSet<&str> = BTreeSet::new();
    for m in METRICS.iter().filter(|m| m.flow) {
        for r in per_period(rows, m.concepts) {
            if r.days.is_some_and(is_year) {
                year_ends.insert(r.period_end.as_str());
            }
        }
    }
    let mut metrics = Vec::new();
    let mut annual_by_key: HashMap<&str, BTreeMap<String, (f64, String)>> = HashMap::new();
    for m in METRICS {
        let periods = per_period(rows, m.concepts);
        let (latest, annual) = if m.flow {
            let latest_year = periods
                .iter()
                .filter(|r| r.days.is_some_and(is_year))
                .max_by(|a, b| a.period_end.cmp(&b.period_end));
            let latest_q = periods
                .iter()
                .filter(|r| r.days.is_some_and(is_quarter))
                .max_by(|a, b| a.period_end.cmp(&b.period_end));
            let latest = match (latest_year, latest_q) {
                (Some(y), Some(q)) if q.period_end > y.period_end => Some(item(q, "quarter")),
                (Some(y), _) => Some(item(y, "year")),
                (None, Some(q)) => Some(item(q, "quarter")),
                (None, None) => None,
            };
            let map = annual_by_key.entry(m.key).or_default();
            for r in periods.iter().filter(|r| r.days.is_some_and(is_year)) {
                map.insert(r.period_end.clone(), (r.value, r.concept.clone()));
            }
            (latest, latest_year.map(|y| item(y, "year")))
        } else {
            let latest = periods
                .iter()
                .filter(|r| r.days.is_none())
                .max_by(|a, b| a.period_end.cmp(&b.period_end));
            let annual = periods
                .iter()
                .filter(|r| r.days.is_none() && year_ends.contains(r.period_end.as_str()))
                .max_by(|a, b| a.period_end.cmp(&b.period_end));
            (
                latest.map(|r| item(r, "balance")),
                annual.map(|r| item(r, "balance")),
            )
        };
        metrics.push(FinMetric {
            key: m.key.to_string(),
            label: m.label.to_string(),
            latest,
            annual,
        });
    }
    let empty = BTreeMap::new();
    let rev = annual_by_key.get("revenue").unwrap_or(&empty);
    let net = annual_by_key.get("net_income").unwrap_or(&empty);
    let mut ends: Vec<&String> = rev.keys().chain(net.keys()).collect();
    ends.sort();
    ends.dedup();
    let skip = ends.len().saturating_sub(5);
    let annual = ends
        .into_iter()
        .skip(skip)
        .map(|e| AnnualPoint {
            period_end: e.clone(),
            revenue: rev.get(e).map(|x| x.0),
            revenue_concept: rev.get(e).map(|x| x.1.clone()),
            net_income: net.get(e).map(|x| x.0),
            net_income_concept: net.get(e).map(|x| x.1.clone()),
        })
        .collect();
    (metrics, annual)
}

/// The status shown as a badge in the page header.
#[derive(Debug, Clone, PartialEq)]
pub struct StatusBadge {
    pub kind: String,
    pub label: String,
    pub known_on: String,
    pub receipt: Receipt,
}

/// Days of quiet after a Form 25 or Form 15 before it reads as "stopped
/// filing". A company that keeps filing 8-Ks later than this is still
/// reporting (the form concerned one class of securities, or a successor
/// took over the CIK).
pub const QUIET_AFTER_DELISTING_DAYS: i32 = 30;
/// A Form 25 or Form 15 is only read as the end once this many days have
/// passed: a company can keep filing for a while after one.
pub const WAIT_AFTER_DELISTING_DAYS: i32 = 90;

/// The one status worth a badge: the newest bankruptcy report (Item 1.03);
/// else the newest Form 25 or Form 15 that is at least
/// [`WAIT_AFTER_DELISTING_DAYS`] days old (before `today`) and after which the
/// company filed no 8-K more than [`QUIET_AFTER_DELISTING_DAYS`] days later
/// (`latest_8k` is the date of its newest 8-K, if any). Listing notices
/// (Item 3.01) never get one.
pub fn status_badge(
    status: &[StatusEvent],
    latest_8k: Option<&str>,
    today: &str,
) -> Option<StatusBadge> {
    let pick = |s: &StatusEvent| StatusBadge {
        kind: s.kind.clone(),
        label: s.label.clone(),
        known_on: s.known_on.clone(),
        receipt: s.receipt.clone(),
    };
    if let Some(b) = status
        .iter()
        .filter(|s| s.kind == "bankruptcy")
        .max_by(|a, b| a.known_on.cmp(&b.known_on))
    {
        return Some(pick(b));
    }
    let latest = status
        .iter()
        .filter(|s| s.kind == "delisting" || s.kind == "deregistration")
        .max_by(|a, b| a.known_on.cmp(&b.known_on))?;
    let f = latest.known_on.parse::<oe_core::Date>().ok()?;
    if f.days_until(today.parse::<oe_core::Date>().ok()?) < WAIT_AFTER_DELISTING_DAYS {
        return None;
    }
    if let Some(last) = latest_8k {
        let l = last.parse::<oe_core::Date>().ok()?;
        if f.days_until(l) > QUIET_AFTER_DELISTING_DAYS {
            return None;
        }
    }
    Some(pick(latest))
}

// ------------------------------------------------------------------ database

fn folder(cik: i64, accession: &str) -> String {
    oe_edgar::filing_folder_url(cik as u64, &accession.replace('-', ""))
}

fn receipt(cik: i64, accession: String, known_on: String, date_only: bool) -> Receipt {
    Receipt {
        url: folder(cik, &accession),
        accession,
        known_on,
        filing_date_only: date_only,
    }
}

const DAY: &str = "(f.accepted_at AT TIME ZONE 'America/New_York')::date::text";

/// The context of company `cik`. Empty lists where nothing is loaded; never
/// an error for an unknown company (the caller decides about 404).
pub fn company_context(client: &mut Client, cik: i64) -> Result<CompanyContext, StoreError> {
    check_schema(client)?;
    let mut ctx = CompanyContext {
        cik,
        industry: None,
        peers: Vec::new(),
        peers_total: 0,
        peers_basis: "none".into(),
        peers_period: None,
        former_names: former_names(client, cik)?,
        financials: Financials::default(),
        status: Vec::new(),
        badge: None,
        eight_k: Vec::new(),
        eight_k_total: 0,
        contests: Vec::new(),
        contests_total: 0,
        form144: Vec::new(),
        form144_total: 0,
        plans: Vec::new(),
        plans_total: 0,
    };

    // Industry and peers.
    if let Some(r) = client.query_opt(
        "SELECT sic, sic_description FROM issuer_sic WHERE cik = $1 AND sic <> ''",
        &[&cik],
    )? {
        let sic: String = r.get(0);
        let (letter, name) = sic_division(&sic);
        ctx.industry = Some(Industry {
            description: r.get(1),
            division: letter.to_string(),
            division_name: name.to_string(),
            sic: sic.clone(),
        });
        ctx.peers_total = client
            .query_one(
                "SELECT count(*) FROM issuer_sic s JOIN issuer_directory d ON d.cik = s.cik
                 WHERE s.sic = $1 AND s.cik <> $2",
                &[&sic, &cik],
            )?
            .get(0);
        let period = crate::latest_complete_period(client)?;
        ctx.peers_period = period.clone();
        let rows = client.query(
            "WITH cand AS (
                 SELECT s.cik, d.name, d.ticker FROM issuer_sic s JOIN issuer_directory d ON d.cik = s.cik
                 WHERE s.sic = $1 AND s.cik <> $2),
             held AS (
                 SELECT p.issuer_cik AS cik, count(DISTINCT p.filer_cik) AS managers
                 FROM f13_position p
                 WHERE $3::text IS NOT NULL AND p.period = $3::text::date
                   AND p.issuer_cik IN (SELECT cik FROM cand)
                   AND p.put_call IS NULL AND p.share_type = 'SH' AND NOT p.shares_suspect
                 GROUP BY p.issuer_cik),
             sh AS (
                 SELECT DISTINCT ON (issuer_cik) issuer_cik AS cik, shares
                 FROM issuer_shares WHERE issuer_cik IN (SELECT cik FROM cand)
                 ORDER BY issuer_cik, period DESC)
             SELECT c.cik, c.name, c.ticker, h.managers, sh.shares
             FROM cand c LEFT JOIN held h ON h.cik = c.cik LEFT JOIN sh ON sh.cik = c.cik
             ORDER BY h.managers DESC NULLS LAST, sh.shares DESC NULLS LAST, c.name
             LIMIT $4",
            &[&sic, &cik, &period, &(PEER_LIMIT as i64)],
        )?;
        ctx.peers = rows
            .iter()
            .map(|r| Peer {
                cik: r.get(0),
                name: r.get(1),
                ticker: r.get(2),
                managers: r.get(3),
                shares: r.get(4),
            })
            .collect();
        ctx.peers_basis = if ctx.peers.iter().any(|p| p.managers.is_some()) {
            "managers"
        } else if ctx.peers.iter().any(|p| p.shares.is_some()) {
            "shares"
        } else {
            "none"
        }
        .into();
    }

    // Financials as first filed.
    let concepts: Vec<&str> = all_concepts();
    let rows: Vec<FactRow> = client
        .query(
            "SELECT concept, (period_end - NULLIF(period_start, '')::date), NULLIF(period_start, ''),
                    period_end::text, filed::text, value, accession
             FROM financial_fact
             WHERE cik = $1 AND concept = ANY($2) AND period_end >= current_date - interval '7 years'",
            &[&cik, &concepts],
        )?
        .iter()
        .map(|r| FactRow {
            concept: r.get(0),
            days: r.get(1),
            period_start: r.get(2),
            period_end: r.get(3),
            filed: r.get(4),
            value: r.get(5),
            accession: r.get(6),
        })
        .collect();
    let (metrics, annual) = summarize_financials(cik, &rows);
    ctx.financials.metrics = metrics;
    ctx.financials.annual = annual;
    ctx.financials.shares_outstanding = client
        .query_opt(
            "SELECT shares, period::text, as_of::text, concept, accession FROM issuer_shares
             WHERE issuer_cik = $1 ORDER BY period DESC LIMIT 1",
            &[&cik],
        )?
        .map(|r| {
            let acc: String = r.get(4);
            let as_of: String = r.get(2);
            SharesFact {
                shares: r.get(0),
                period: r.get(1),
                as_of: as_of.clone(),
                concept: r.get(3),
                receipt: receipt(cik, acc, as_of, true),
            }
        });

    // Delisting, bankruptcy and similar filings.
    ctx.status = client
        .query(
            "SELECT known_on::text, form, item, accession FROM delisting
             WHERE issuer_cik = $1 ORDER BY known_on DESC, accession LIMIT 30",
            &[&cik],
        )?
        .iter()
        .map(|r| {
            let (known_on, form, item, acc): (String, String, String, String) =
                (r.get(0), r.get(1), r.get(2), r.get(3));
            let (kind, label) = status_kind(&form, &item);
            StatusEvent {
                kind: kind.into(),
                label: label.into(),
                receipt: receipt(cik, acc, known_on.clone(), true),
                known_on,
                form,
                item,
            }
        })
        .collect();

    // 8-K items of the last three years.
    ctx.eight_k_total = client
        .query_one(
            "SELECT count(DISTINCT accession) FROM issuer_filing_item
             WHERE issuer_cik = $1 AND form LIKE '8-K%' AND known_on >= current_date - interval '3 years'",
            &[&cik],
        )?
        .get(0);
    ctx.eight_k = client
        .query(
            "SELECT accession, min(form), known_on::text, array_agg(item ORDER BY item) FILTER (WHERE item <> '')
             FROM issuer_filing_item
             WHERE issuer_cik = $1 AND form LIKE '8-K%' AND known_on >= current_date - interval '3 years'
             GROUP BY accession, known_on
             ORDER BY known_on DESC, accession DESC LIMIT $2",
            &[&cik, &(EIGHT_K_LIMIT as i64)],
        )?
        .iter()
        .map(|r| {
            let acc: String = r.get(0);
            let items: Vec<String> = r.get::<_, Option<Vec<String>>>(3).unwrap_or_default();
            let known_on: String = r.get(2);
            EightK {
                form: r.get(1),
                items: items
                    .into_iter()
                    .map(|i| EightKItem {
                        name: eight_k_item_name(&i).into(),
                        item: i,
                    })
                    .collect(),
                receipt: receipt(cik, acc, known_on.clone(), true),
                known_on,
            }
        })
        .collect();

    let today: String = client.query_one("SELECT current_date::text", &[])?.get(0);
    ctx.badge = status_badge(
        &ctx.status,
        ctx.eight_k.first().map(|e| e.known_on.as_str()),
        &today,
    );

    // Proxy fights.
    ctx.contests_total = client
        .query_one(
            "SELECT count(*) FROM contest_filing WHERE subject_cik = $1",
            &[&cik],
        )?
        .get(0);
    ctx.contests = client
        .query(
            &format!(
                "SELECT c.accession, c.form, {DAY},
                        COALESCE((SELECT array_agg(x.name ORDER BY x.position) FROM contest_filer x
                                  WHERE x.accession = c.accession), '{{}}')
                 FROM contest_filing c JOIN filing f USING (accession)
                 WHERE c.subject_cik = $1
                 ORDER BY f.accepted_at DESC, c.accession LIMIT $2"
            ),
            &[&cik, &(LIST_LIMIT as i64)],
        )?
        .iter()
        .map(|r| {
            let acc: String = r.get(0);
            let known_on: String = r.get(2);
            ContestRow {
                form: r.get(1),
                receipt: receipt(cik, acc, known_on.clone(), false),
                known_on,
                filers: r.get(3),
            }
        })
        .collect();

    // Form 144 notices.
    ctx.form144_total = client
        .query_one(
            "SELECT count(*) FROM form144_notice WHERE issuer_cik = $1",
            &[&cik],
        )?
        .get(0);
    let notices = client.query(
        &format!(
            "SELECT n.accession, n.notice_date::text, {DAY}, n.seller_name, n.relationships, f.filer_cik
             FROM form144_notice n JOIN filing f USING (accession)
             WHERE n.issuer_cik = $1
             ORDER BY f.accepted_at DESC, n.accession LIMIT $2"
        ),
        &[&cik, &(LIST_LIMIT as i64)],
    )?;
    let accs: Vec<String> = notices.iter().map(|r| r.get(0)).collect();
    let mut classes: HashMap<String, Vec<crate::Form144Class>> = HashMap::new();
    for r in client.query(
        "SELECT accession, class_title, units::float8, aggregate_market_value::float8
         FROM form144_security WHERE accession = ANY($1) ORDER BY accession, position",
        &[&accs],
    )? {
        classes
            .entry(r.get(0))
            .or_default()
            .push(crate::Form144Class {
                class_title: r.get(1),
                units: r.get(2),
                market_value: r.get(3),
            });
    }
    let keys: Vec<String> = notices
        .iter()
        .map(|r| format!("f144:{cik}:{}", name_key(&r.get::<_, String>(3))))
        .collect();
    let ids = investor_ids(client, &keys)?;
    ctx.form144 = notices
        .iter()
        .zip(&keys)
        .map(|(r, key)| {
            let acc: String = r.get(0);
            let filer: i64 = r.get(5);
            let filed_on: String = r.get(2);
            Form144Row {
                notice_date: r.get(1),
                seller: r.get(3),
                investor_id: ids.get(key).cloned(),
                relationships: r.get(4),
                classes: classes.remove(&acc).unwrap_or_default(),
                receipt: receipt(filer, acc, filed_on.clone(), false),
                filed_on,
            }
        })
        .collect();

    // Rule 10b5-1 and other trading arrangements named in 10-Q / 10-K reports.
    ctx.plans_total = client
        .query_one(
            "SELECT count(*) FROM trading_arrangement WHERE registrant_cik = $1",
            &[&cik],
        )?
        .get(0);
    let plans = client.query(
        &format!(
            "SELECT t.accession, {DAY}, t.report_type, t.period_end::text, t.person, t.title,
                    t.rule_10b5_1_adopted OR t.non_rule_adopted,
                    t.rule_10b5_1_terminated OR t.non_rule_terminated,
                    t.rule_10b5_1_adopted OR t.rule_10b5_1_terminated,
                    t.adoption_date::text, t.termination_date::text
             FROM trading_arrangement t JOIN filing f USING (accession)
             WHERE t.registrant_cik = $1
             ORDER BY f.accepted_at DESC, t.accession, t.position LIMIT $2"
        ),
        &[&cik, &(LIST_LIMIT as i64)],
    )?;
    let keys: Vec<String> = plans
        .iter()
        .filter_map(|r| r.get::<_, Option<String>>(4))
        .map(|p| format!("i408:{cik}:{}", name_key(&p)))
        .collect();
    let ids = investor_ids(client, &keys)?;
    ctx.plans = plans
        .iter()
        .map(|r| {
            let acc: String = r.get(0);
            let person: Option<String> = r.get(4);
            let filed_on: String = r.get(1);
            PlanRow {
                investor_id: person
                    .as_ref()
                    .and_then(|p| ids.get(&format!("i408:{cik}:{}", name_key(p))).cloned()),
                report_type: r.get(2),
                period_end: r.get(3),
                title: r.get(5),
                adopted: r.get(6),
                terminated: r.get(7),
                rule_10b5_1: r.get(8),
                adoption_date: r.get(9),
                termination_date: r.get(10),
                receipt: receipt(cik, acc, filed_on.clone(), false),
                filed_on,
                person,
            }
        })
        .collect();
    Ok(ctx)
}

/// Registry ids for identity keys (`f144:<company>:<name key>`), when known.
fn investor_ids(
    client: &mut Client,
    keys: &[String],
) -> Result<HashMap<String, String>, StoreError> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(client
        .query(
            "SELECT identity_key, investor_id FROM identity WHERE identity_key = ANY($1)",
            &[&keys],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(concept: &str, start: Option<&str>, end: &str, days: Option<i32>, v: f64) -> FactRow {
        FactRow {
            concept: concept.into(),
            days,
            period_start: start.map(str::to_string),
            period_end: end.into(),
            filed: "2026-02-01".into(),
            value: v,
            accession: "0000000001-26-000001".into(),
        }
    }

    #[test]
    fn every_8k_item_from_1_01_to_9_01_has_a_plain_name() {
        let items = [
            "1.01", "1.02", "1.03", "1.04", "1.05", "2.01", "2.02", "2.03", "2.04", "2.05", "2.06",
            "3.01", "3.02", "3.03", "4.01", "4.02", "5.01", "5.02", "5.03", "5.04", "5.05", "5.06",
            "5.07", "5.08", "6.01", "6.02", "6.03", "6.04", "6.05", "6.06", "7.01", "8.01", "9.01",
        ];
        let mut names = BTreeSet::new();
        for i in items {
            let n = eight_k_item_name(i);
            assert_ne!(n, "Other item", "{i}");
            assert!(names.insert(n), "duplicate name for {i}");
        }
        assert_eq!(eight_k_item_name("9.99"), "Other item");
        assert_eq!(eight_k_item_name(" 2.02 "), "Reported results (earnings)");
    }

    #[test]
    fn status_kinds_follow_the_form_and_item() {
        assert_eq!(status_kind("8-K", "1.03").0, "bankruptcy");
        assert_eq!(status_kind("8-K/A", "1.03").0, "bankruptcy");
        assert_eq!(status_kind("8-K", "3.01").0, "listing_notice");
        assert_eq!(status_kind("25-NSE", "").0, "delisting");
        assert_eq!(status_kind("25", "").0, "delisting");
        assert_eq!(status_kind("15-12G", "").0, "deregistration");
        assert_eq!(status_kind("15F-12B", "").0, "deregistration");
    }

    #[test]
    fn revenue_uses_the_first_tag_filed_for_each_period_and_never_mixes_inside_one() {
        let rows = vec![
            // FY2023 filed under both tags: the preferred one wins.
            fact(
                "SalesRevenueNet",
                Some("2022-10-01"),
                "2023-09-30",
                Some(364),
                1.0,
            ),
            fact("Revenues", Some("2022-10-01"), "2023-09-30", Some(364), 2.0),
            // FY2024 only under the ASC 606 tag.
            fact(
                "RevenueFromContractWithCustomerExcludingAssessedTax",
                Some("2023-10-01"),
                "2024-09-30",
                Some(365),
                3.0,
            ),
            fact(
                "NetIncomeLoss",
                Some("2023-10-01"),
                "2024-09-30",
                Some(365),
                0.5,
            ),
            // A nine-month figure is neither a year nor a quarter: ignored.
            fact(
                "Revenues",
                Some("2024-10-01"),
                "2025-06-30",
                Some(272),
                99.0,
            ),
        ];
        let (metrics, annual) = summarize_financials(7, &rows);
        let rev = metrics.iter().find(|m| m.key == "revenue").unwrap();
        let latest = rev.latest.as_ref().unwrap();
        assert_eq!(latest.value, 3.0);
        assert_eq!(
            latest.concept,
            "RevenueFromContractWithCustomerExcludingAssessedTax"
        );
        assert_eq!(latest.kind, "year");
        assert_eq!(annual.len(), 2);
        assert_eq!(annual[0].revenue, Some(2.0));
        assert_eq!(annual[0].revenue_concept.as_deref(), Some("Revenues"));
        assert_eq!(annual[1].net_income, Some(0.5));
        assert_eq!(annual[0].net_income, None);
    }

    #[test]
    fn quarter_is_latest_only_when_newer_than_the_year_and_balance_follows_year_ends() {
        let rows = vec![
            fact(
                "NetIncomeLoss",
                Some("2025-01-01"),
                "2025-12-31",
                Some(364),
                10.0,
            ),
            fact(
                "NetIncomeLoss",
                Some("2026-01-01"),
                "2026-03-31",
                Some(89),
                4.0,
            ),
            fact("Assets", None, "2025-12-31", None, 100.0),
            fact("Assets", None, "2026-03-31", None, 120.0),
        ];
        let (m, _) = summarize_financials(7, &rows);
        let ni = m.iter().find(|x| x.key == "net_income").unwrap();
        assert_eq!(ni.latest.as_ref().unwrap().kind, "quarter");
        assert_eq!(ni.annual.as_ref().unwrap().value, 10.0);
        let a = m.iter().find(|x| x.key == "total_assets").unwrap();
        assert_eq!(a.latest.as_ref().unwrap().value, 120.0);
        assert_eq!(a.annual.as_ref().unwrap().period_end, "2025-12-31");
        // Nothing filed for liabilities: no item, not a zero.
        let l = m.iter().find(|x| x.key == "total_liabilities").unwrap();
        assert!(l.latest.is_none() && l.annual.is_none());
    }

    const T: &str = "2026-12-20";

    fn ev(kind: &str, on: &str) -> StatusEvent {
        StatusEvent {
            kind: kind.into(),
            label: kind.into(),
            known_on: on.into(),
            form: "25".into(),
            item: "".into(),
            receipt: Receipt {
                accession: "0000000001-26-000001".into(),
                url: "u".into(),
                known_on: on.into(),
                filing_date_only: true,
            },
        }
    }

    #[test]
    fn badge_needs_a_bankruptcy_or_a_company_that_went_quiet_after_a_delisting() {
        // Bankruptcy always counts, even with later 8-Ks.
        let b = status_badge(
            &[
                ev("bankruptcy", "2025-03-01"),
                ev("delisting", "2025-04-01"),
            ],
            Some("2026-01-01"),
            "2026-12-20",
        )
        .unwrap();
        assert_eq!(b.kind, "bankruptcy");
        // A Form 25 and the company kept filing 8-Ks a year later: no badge.
        assert!(status_badge(&[ev("delisting", "2024-04-01")], Some("2025-04-01"), T).is_none());
        // The last 8-K came within 30 days of the form: badge.
        assert_eq!(
            status_badge(&[ev("deregistration", "2024-04-01")], Some("2024-04-20"), T)
                .unwrap()
                .kind,
            "deregistration"
        );
        // Too recent to tell (under 90 days): no badge yet.
        assert!(status_badge(&[ev("delisting", "2026-11-09")], Some("2026-11-09"), T).is_none());
        // No 8-K in three years at all: badge.
        assert!(status_badge(&[ev("delisting", "2024-04-01")], None, T).is_some());
        // A listing notice alone never gets one.
        assert!(status_badge(&[ev("listing_notice", "2024-04-01")], None, T).is_none());
        assert!(status_badge(&[], None, T).is_none());
    }

    #[test]
    fn annual_series_keeps_the_last_five_years() {
        let rows: Vec<FactRow> = (2018..=2025)
            .map(|y| {
                fact(
                    "NetIncomeLoss",
                    Some(&format!("{y}-01-01")),
                    &format!("{y}-12-31"),
                    Some(364),
                    y as f64,
                )
            })
            .collect();
        let (_, annual) = summarize_financials(7, &rows);
        assert_eq!(annual.len(), 5);
        assert_eq!(annual[0].period_end, "2021-12-31");
        assert_eq!(annual[4].period_end, "2025-12-31");
    }
}
