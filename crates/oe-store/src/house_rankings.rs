//! Rankings of the trades House members reported (migration
//! `0011_house_transactions`, committees from `0006_officials`). Everything
//! here is read from stored rows at query time; nothing is derived or stored.
//!
//! What the numbers are: reported trades, up to 45 days late, in ranges. They
//! say nothing about why anyone traded. A committee filter selects members who
//! sit on a committee at the date of the one stored snapshot, not when they
//! traded. Use is limited by 5 U.S.C. 13107 (no commercial use).

use crate::db::{check_schema, StoreError};
use crate::profile::sic_division;
use postgres::types::ToSql;
use postgres::Client;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The most companies one answer lists.
pub const MAX_RANK_LIMIT: usize = 100;

/// Which side of the market a ranking is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RankSide {
    #[default]
    Buy,
    Sale,
}

/// How companies are ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RankOrder {
    /// Distinct members on that side, then trades. Not dominated by one very
    /// active trader.
    #[default]
    Members,
    Trades,
    /// The sum of the ranges' lower ends, the only amount that is certain.
    Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RankingFilter {
    pub since: Option<String>,
    pub until: Option<String>,
    pub side: RankSide,
    pub order: RankOrder,
    /// `self`, `spouse`, `joint` or `child`.
    pub owner: Option<String>,
    /// A committee or subcommittee id; members seated on it at the snapshot.
    pub committee: Option<String>,
    /// One SIC division letter (`A`..`J`) or `?` for no industry code.
    pub sector: Option<String>,
    pub limit: usize,
}

/// The SQL test for whose account a trade is in, or None for an unknown word.
pub fn owner_clause(owner: &str) -> Option<&'static str> {
    match owner {
        "self" => Some("t.owner IS NULL"),
        "spouse" => Some("t.owner = 'SP'"),
        "joint" => Some("t.owner = 'JT'"),
        "child" => Some("t.owner = 'DC'"),
        _ => None,
    }
}

/// The SQL test for a member being seated on the committee `?` at the latest
/// stored snapshot (the committee itself or any of its subcommittees). It
/// needs the member's id as `l.bioguide_id`; `?` becomes `$n`.
pub(crate) const COMMITTEE_CLAUSE: &str =
    "l.bioguide_id IN (SELECT m.bioguide_id FROM committee_membership m
                       JOIN committee c USING (committee_id)
                       WHERE m.taken_on = (SELECT max(taken_on) FROM committee_membership)
                         AND (c.committee_id = ? OR c.parent_id = ?))";

/// One stored trade row as the rankings read it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawTrade {
    pub doc_id: String,
    pub line_no: i32,
    pub bioguide: Option<String>,
    pub member: String,
    pub owner: Option<String>,
    pub asset: String,
    pub ticker: Option<String>,
    pub tx_type: String,
    pub tx_date: String,
    pub amount: String,
    pub amount_min: Option<i64>,
    pub amount_max: Option<i64>,
    pub issuer_cik: Option<i64>,
    pub filed_on: Option<String>,
}

impl RawTrade {
    fn is_buy(&self) -> bool {
        self.tx_type == "P"
    }
}

/// Rows that did not enter the ranking, by why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeftOut {
    /// No company could be named: no ticker, no CIK (bonds, funds, ...).
    pub no_company: u64,
    /// Dated after the report that lists them.
    pub after_report: u64,
    /// Exchanges are neither buys nor sales.
    pub exchanges: u64,
    /// The report is not linked to a member.
    pub not_linked: u64,
}

/// Trades merged across reports: for each identical (member, account, asset,
/// type, date, amount) take the largest number in any single report, not the
/// sum. Several identical lines inside one report stay separate trades.
/// Returns the trades with their counts and how many repeats were merged.
pub fn merge_repeats(rows: Vec<RawTrade>) -> (Vec<(RawTrade, u32)>, u64) {
    type Key = (
        Option<String>,
        Option<String>,
        String,
        String,
        String,
        String,
    );
    let mut index: HashMap<Key, usize> = HashMap::new();
    let mut groups: Vec<(RawTrade, BTreeMap<String, u32>)> = Vec::new();
    let mut total = 0u64;
    for r in rows {
        total += 1;
        let key: Key = (
            r.bioguide.clone(),
            r.owner.clone(),
            r.asset.trim().to_lowercase(),
            r.tx_type.clone(),
            r.tx_date.clone(),
            r.amount.clone(),
        );
        let doc = r.doc_id.clone();
        match index.get(&key) {
            Some(&i) => *groups[i].1.entry(doc).or_insert(0) += 1,
            None => {
                index.insert(key, groups.len());
                let mut docs = BTreeMap::new();
                docs.insert(doc, 1);
                groups.push((r, docs));
            }
        }
    }
    let out: Vec<(RawTrade, u32)> = groups
        .into_iter()
        .map(|(r, docs)| (r, docs.values().copied().max().unwrap_or(1)))
        .collect();
    let kept: u64 = out.iter().map(|(_, n)| u64::from(*n)).sum();
    (out, total - kept)
}

const NAME_STOP: &[&str] = &[
    "THE",
    "A",
    "AN",
    "OF",
    "AND",
    "INC",
    "INCORPORATED",
    "CORP",
    "CORPORATION",
    "CO",
    "COMPANY",
    "LTD",
    "LIMITED",
    "LLC",
    "LP",
    "PLC",
    "HOLDINGS",
    "HOLDING",
    "GROUP",
    "NEW",
    "CLASS",
    "COMMON",
    "STOCK",
    "ADR",
    "ETF",
    "TRUST",
    "FUND",
];

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_uppercase())
        .collect()
}

/// The first word of a company name that is not a legal ending or filler.
pub fn first_significant_word(name: &str) -> Option<String> {
    words(name)
        .into_iter()
        .find(|w| w.len() >= 2 && !NAME_STOP.contains(&w.as_str()))
}

/// Whether a ticker list's company name fits the asset text of a trade. A
/// ticker can be reused by another company, so the list's CIK is accepted
/// only when the first significant word of its name is a word of the asset,
/// or the asset's neighbouring words written together (EXXONMOBIL = Exxon
/// Mobil).
pub fn name_agrees(sec_name: &str, asset: &str) -> bool {
    let Some(first) = first_significant_word(sec_name) else {
        return false;
    };
    let tokens = words(asset);
    (0..tokens.len()).any(|i| word_at(&tokens, i, &first))
}

/// Whether the asset text begins with the company's name. Stricter than
/// [`name_agrees`]: it decides when the list may replace a stored CIK (GOOG
/// was stored under Google Inc., now Alphabet; but an old "GCI Liberty" is not
/// today's "Liberty Capital", which took over its ticker).
pub fn name_leads(sec_name: &str, asset: &str) -> bool {
    first_significant_word(sec_name).is_some_and(|first| word_at(&words(asset), 0, &first))
}

/// Whether `first` is the word at `i`, or up to three words from there
/// written together.
fn word_at(tokens: &[String], i: usize, first: &str) -> bool {
    let mut joined = String::new();
    for t in tokens.iter().skip(i).take(3) {
        joined.push_str(t);
        if joined.len() >= first.len() {
            break;
        }
    }
    joined == first
}

/// Tickers written as in the SEC list: upper case, `.` as `-`.
pub fn list_ticker(t: &str) -> String {
    t.trim().to_ascii_uppercase().replace('.', "-")
}

/// SEC ticker list entries whose ticker belongs to exactly one company.
#[derive(Debug, Clone, Default)]
pub struct SecIndex {
    by_ticker: HashMap<String, (i64, String)>,
}

impl SecIndex {
    /// From `(ticker, cik, name)` rows; a ticker on two companies is dropped.
    pub fn from_rows(rows: &[(String, i64, String)]) -> SecIndex {
        let mut seen: HashMap<String, Vec<(i64, String)>> = HashMap::new();
        for (t, cik, name) in rows {
            let v = seen.entry(list_ticker(t)).or_default();
            if !v.iter().any(|(c, _)| c == cik) {
                v.push((*cik, name.clone()));
            }
        }
        SecIndex {
            by_ticker: seen
                .into_iter()
                .filter(|(_, v)| v.len() == 1)
                .map(|(t, mut v)| (t, v.remove(0)))
                .collect(),
        }
    }

    fn get(&self, ticker: &str) -> Option<&(i64, String)> {
        self.by_ticker.get(&list_ticker(ticker))
    }
}

/// A trade with its company decided.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub raw: RawTrade,
    pub n: u32,
    pub cik: Option<i64>,
    /// `cik:<n>` or `ticker:<T>`.
    pub key: String,
}

/// The CIK of a trade: the stored one, unless the ticker list's single company
/// for the ticker leads the asset text (the stored one is then a predecessor);
/// with none stored, the list's company when its name fits.
pub fn company_cik(
    stored: Option<i64>,
    ticker: Option<&str>,
    asset: &str,
    sec: &SecIndex,
) -> Option<i64> {
    let listed = ticker.and_then(|t| sec.get(t));
    match (stored, listed) {
        (Some(_), Some((cik, name))) if name_leads(name, asset) => Some(*cik),
        (Some(stored), _) => Some(stored),
        (None, Some((cik, name))) if name_agrees(name, asset) => Some(*cik),
        _ => None,
    }
}

fn trade_cik(raw: &RawTrade, sec: &SecIndex) -> Option<i64> {
    company_cik(raw.issuer_cik, raw.ticker.as_deref(), &raw.asset, sec)
}

/// The whole SEC ticker list, to link the trades of a report load.
pub fn sec_ticker_index(client: &mut Client) -> Result<SecIndex, StoreError> {
    check_schema(client)?;
    let rows: Vec<(String, i64, String)> = client
        .query("SELECT ticker, cik, name FROM sec_company", &[])?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    Ok(SecIndex::from_rows(&rows))
}

/// The company of each trade: its CIK (see `company_cik`), else the ticker alone. Trades with
/// neither are counted in the second value and left out.
pub fn resolve_companies(trades: Vec<(RawTrade, u32)>, sec: &SecIndex) -> (Vec<Resolved>, u64) {
    let mut out = Vec::with_capacity(trades.len());
    let mut none = 0u64;
    for (raw, n) in trades {
        let ticker = raw
            .ticker
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());
        let cik = trade_cik(&raw, sec);
        let key = match (cik, ticker) {
            (Some(c), _) => format!("cik:{c}"),
            (None, Some(t)) => format!("ticker:{}", list_ticker(t)),
            (None, None) => {
                none += u64::from(n);
                continue;
            }
        };
        out.push(Resolved { raw, n, cik, key });
    }
    (out, none)
}

/// What one side of a company or sector adds up to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SideFigures {
    pub trades: u64,
    pub members: u64,
    pub low: i64,
    pub high: i64,
    /// A top band without an upper end (or a missing amount) is in the
    /// total, so `high` is "at least".
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankMember {
    pub bioguide: String,
    pub name: String,
    pub trades: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyRank {
    pub key: String,
    pub cik: Option<i64>,
    /// The ticker reported most.
    pub ticker: Option<String>,
    /// Every ticker reported for it (GOOGL, GOOG), most trades first.
    pub tickers: Vec<String>,
    pub name: String,
    /// SIC division letter, or `?`.
    pub sector: String,
    pub sector_name: String,
    pub sic_description: Option<String>,
    pub buy: SideFigures,
    pub sale: SideFigures,
    pub latest: Option<String>,
    pub top_buyers: Vec<RankMember>,
    pub top_sellers: Vec<RankMember>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectorRank {
    pub letter: String,
    pub name: String,
    pub companies: u64,
    pub buy: SideFigures,
    pub sale: SideFigures,
}

#[derive(Default)]
struct SideAcc {
    trades: u64,
    low: i64,
    high: i64,
    open: bool,
    members: BTreeMap<String, (String, u64)>,
}

impl SideAcc {
    fn add(&mut self, r: &Resolved) {
        let n = u64::from(r.n);
        self.trades += n;
        let k = i64::from(r.n);
        match r.raw.amount_min {
            Some(lo) => {
                self.low += lo * k;
                self.high += r.raw.amount_max.unwrap_or(lo) * k;
                self.open |= r.raw.amount_max.is_none();
            }
            None => self.open = true,
        }
        if let Some(b) = &r.raw.bioguide {
            let e = self
                .members
                .entry(b.clone())
                .or_insert_with(|| (r.raw.member.clone(), 0));
            e.1 += n;
        }
    }

    fn figures(&self) -> SideFigures {
        SideFigures {
            trades: self.trades,
            members: self.members.len() as u64,
            low: self.low,
            high: self.high,
            open: self.open,
        }
    }

    fn top(&self) -> Vec<RankMember> {
        let mut v: Vec<RankMember> = self
            .members
            .iter()
            .map(|(b, (n, t))| RankMember {
                bioguide: b.clone(),
                name: n.clone(),
                trades: *t,
            })
            .collect();
        v.sort_by(|a, b| {
            b.trades
                .cmp(&a.trades)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.bioguide.cmp(&b.bioguide))
        });
        v.truncate(3);
        v
    }
}

#[derive(Default)]
struct CompAcc {
    cik: Option<i64>,
    tickers: BTreeMap<String, u64>,
    asset_hint: String,
    buy: SideAcc,
    sale: SideAcc,
    latest: Option<String>,
}

/// A trade's asset text without its trailing ` (TICK) [ST]`.
pub fn asset_name(asset: &str) -> String {
    let mut s = asset.trim();
    if let Some(i) = s.rfind('[') {
        s = s[..i].trim_end();
    }
    if s.ends_with(')') {
        if let Some(i) = s.rfind('(') {
            if i > 0 {
                s = s[..i].trim_end();
            }
        }
    }
    s.to_string()
}

/// Every company with figures for both sides, and the sector summary. The
/// buys and sales of the companies add up to those of the sectors.
pub fn aggregate(
    trades: &[Resolved],
    names: &HashMap<i64, String>,
    sics: &HashMap<i64, (String, String)>,
) -> (Vec<CompanyRank>, Vec<SectorRank>) {
    let mut by: BTreeMap<String, CompAcc> = BTreeMap::new();
    for r in trades {
        let c = by.entry(r.key.clone()).or_default();
        c.cik = r.cik;
        // The shortest text: a page footer the PDF reader glued on only adds to it.
        let hint = asset_name(&r.raw.asset);
        if c.asset_hint.is_empty() || (!hint.is_empty() && hint.len() < c.asset_hint.len()) {
            c.asset_hint = hint;
        }
        if let Some(t) = r.raw.ticker.as_deref().filter(|t| !t.trim().is_empty()) {
            *c.tickers.entry(t.trim().to_ascii_uppercase()).or_insert(0) += u64::from(r.n);
        }
        if r.raw.is_buy() {
            c.buy.add(r);
        } else {
            c.sale.add(r);
        }
        if c.latest.as_deref() < Some(r.raw.tx_date.as_str()) {
            c.latest = Some(r.raw.tx_date.clone());
        }
    }
    let mut companies = Vec::with_capacity(by.len());
    let mut sector_acc: BTreeMap<String, (String, u64, SideAcc, SideAcc)> = BTreeMap::new();
    for (key, c) in by {
        let (letter, sector_name) = match c.cik.and_then(|k| sics.get(&k)) {
            Some((sic, _)) => sic_division(sic),
            None => ("?", "No industry code on file"),
        };
        let mut by_use: Vec<(&String, &u64)> = c.tickers.iter().collect();
        by_use.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let tickers: Vec<String> = by_use.into_iter().map(|(t, _)| t.clone()).collect();
        let name = c
            .cik
            .and_then(|k| names.get(&k).cloned())
            .unwrap_or_else(|| c.asset_hint.clone());
        let s = sector_acc.entry(letter.to_string()).or_insert_with(|| {
            (
                sector_name.to_string(),
                0,
                SideAcc::default(),
                SideAcc::default(),
            )
        });
        s.1 += 1;
        merge_side(&mut s.2, &c.buy);
        merge_side(&mut s.3, &c.sale);
        companies.push(CompanyRank {
            key,
            cik: c.cik,
            ticker: tickers.first().cloned(),
            tickers,
            name,
            sector: letter.to_string(),
            sector_name: sector_name.to_string(),
            sic_description: c
                .cik
                .and_then(|k| sics.get(&k))
                .map(|(_, d)| d.clone())
                .filter(|d| !d.is_empty()),
            buy: c.buy.figures(),
            sale: c.sale.figures(),
            latest: c.latest.clone(),
            top_buyers: c.buy.top(),
            top_sellers: c.sale.top(),
        });
    }
    let sectors = sector_acc
        .into_iter()
        .map(|(letter, (name, companies, buy, sale))| SectorRank {
            letter,
            name,
            companies,
            buy: buy.figures(),
            sale: sale.figures(),
        })
        .collect();
    (companies, sectors)
}

fn merge_side(into: &mut SideAcc, from: &SideAcc) {
    into.trades += from.trades;
    into.low += from.low;
    into.high += from.high;
    into.open |= from.open;
    for (b, (name, n)) in &from.members {
        let e = into
            .members
            .entry(b.clone())
            .or_insert_with(|| (name.clone(), 0));
        e.1 += n;
    }
}

/// The companies of one side in the order asked for, after the sector filter:
/// (how many there are, the first `limit`). A company with no trade on the
/// side is not listed.
pub fn rank_companies(
    mut companies: Vec<CompanyRank>,
    f: &RankingFilter,
) -> (usize, Vec<CompanyRank>) {
    let side = |c: &CompanyRank| match f.side {
        RankSide::Buy => c.buy.clone(),
        RankSide::Sale => c.sale.clone(),
    };
    companies.retain(|c| side(c).trades > 0 && f.sector.as_ref().is_none_or(|s| &c.sector == s));
    companies.sort_by(|a, b| {
        let (x, y) = (side(a), side(b));
        let primary = match f.order {
            RankOrder::Members => y.members.cmp(&x.members).then(y.trades.cmp(&x.trades)),
            RankOrder::Trades => y.trades.cmp(&x.trades).then(y.members.cmp(&x.members)),
            RankOrder::Value => y.low.cmp(&x.low).then(y.members.cmp(&x.members)),
        };
        primary
            .then_with(|| y.trades.cmp(&x.trades))
            .then_with(|| y.low.cmp(&x.low))
            .then_with(|| a.key.cmp(&b.key))
    });
    let total = companies.len();
    companies.truncate(f.limit.clamp(1, MAX_RANK_LIMIT));
    (total, companies)
}

/// A ranking answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranking {
    pub filter: RankingFilter,
    /// Trades counted (after merging repeats, with their copies).
    pub counted: u64,
    /// Identical lines reported again in another report and counted once.
    pub repeats_merged: u64,
    pub left_out: LeftOut,
    pub total_buys: u64,
    pub total_sales: u64,
    pub companies_total: usize,
    pub companies: Vec<CompanyRank>,
    /// Under every filter but the sector one, so sectors can be compared.
    pub sectors: Vec<SectorRank>,
    /// Date of the committee snapshot (the only one stored), if any.
    pub committee_as_of: Option<String>,
}

/// The whole pipeline over rows already read, with the ticker list and the
/// company names and industry codes looked up by `lookups`.
pub fn build_ranking(
    rows: Vec<RawTrade>,
    f: &RankingFilter,
    sec: &SecIndex,
    names: &HashMap<i64, String>,
    sics: &HashMap<i64, (String, String)>,
    committee_as_of: Option<String>,
) -> Ranking {
    let mut left = LeftOut::default();
    let mut kept = Vec::with_capacity(rows.len());
    for r in rows {
        if r.bioguide.is_none() {
            left.not_linked += 1;
        } else if r.tx_type == "E" {
            left.exchanges += 1;
        } else if r
            .filed_on
            .as_deref()
            .is_some_and(|d| r.tx_date.as_str() > d)
        {
            left.after_report += 1;
        } else {
            kept.push(r);
        }
    }
    let (merged, repeats_merged) = merge_repeats(kept);
    let (resolved, none) = resolve_companies(merged, sec);
    left.no_company = none;
    let counted: u64 = resolved.iter().map(|r| u64::from(r.n)).sum();
    let (companies, sectors) = aggregate(&resolved, names, sics);
    let total_buys = companies.iter().map(|c| c.buy.trades).sum();
    let total_sales = companies.iter().map(|c| c.sale.trades).sum();
    let (companies_total, companies) = rank_companies(companies, f);
    Ranking {
        filter: f.clone(),
        counted,
        repeats_merged,
        left_out: left,
        total_buys,
        total_sales,
        companies_total,
        companies,
        sectors,
        committee_as_of,
    }
}

/// The ranking from the database.
pub fn house_ranking(client: &mut Client, f: &RankingFilter) -> Result<Ranking, StoreError> {
    check_schema(client)?;
    let mut clauses: Vec<String> = vec!["t.tx_type IN ('P', 'S', 'S (partial)', 'E')".into()];
    let mut params: Vec<Box<dyn ToSql + Sync>> = Vec::new();
    if let Some(s) = &f.since {
        params.push(Box::new(s.clone()));
        clauses.push(format!("t.tx_date >= ${}::text::date", params.len()));
    }
    if let Some(u) = &f.until {
        params.push(Box::new(u.clone()));
        clauses.push(format!("t.tx_date <= ${}::text::date", params.len()));
    }
    if let Some(o) = &f.owner {
        clauses.push(
            owner_clause(o)
                .ok_or_else(|| {
                    StoreError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!("unknown owner {o:?}"),
                    ))
                })?
                .to_string(),
        );
    }
    if let Some(c) = &f.committee {
        params.push(Box::new(c.clone()));
        clauses.push(COMMITTEE_CLAUSE.replace('?', &format!("${}", params.len())));
    }
    let refs: Vec<&(dyn ToSql + Sync)> = params.iter().map(|b| b.as_ref()).collect();
    let rows: Vec<RawTrade> = client
        .query(
            &format!(
                "SELECT t.doc_id, t.line_no, l.bioguide_id,
                        coalesce(o.official_full, nullif(trim(coalesce(o.first_name, '') || ' ' || coalesce(o.last_name, '')), ''),
                                 trim(r.first_name || ' ' || r.last_name)),
                        t.owner, t.asset, t.ticker, t.tx_type, t.tx_date::text, t.amount,
                        t.amount_min, t.amount_max, t.issuer_cik, r.filed_on::text
                 FROM house_transaction t
                 JOIN house_report r USING (doc_id)
                 LEFT JOIN house_report_link l ON l.doc_id = t.doc_id
                 LEFT JOIN official o ON o.bioguide_id = l.bioguide_id
                 WHERE {}
                 ORDER BY t.doc_id, t.line_no",
                clauses.join(" AND ")
            ),
            &refs,
        )?
        .iter()
        .map(|r| RawTrade {
            doc_id: r.get(0),
            line_no: r.get(1),
            bioguide: r.get(2),
            member: r.get::<_, Option<String>>(3).unwrap_or_default(),
            owner: r.get(4),
            asset: r.get(5),
            ticker: r.get(6),
            tx_type: r.get(7),
            tx_date: r.get(8),
            amount: r.get(9),
            amount_min: r.get(10),
            amount_max: r.get(11),
            issuer_cik: r.get(12),
            filed_on: r.get(13),
        })
        .collect();

    // The SEC ticker list, for the tickers of these trades.
    let tickers: BTreeSet<String> = rows
        .iter()
        .filter_map(|r| r.ticker.as_deref())
        .map(list_ticker)
        .filter(|t| !t.is_empty())
        .collect();
    let tickers: Vec<String> = tickers.into_iter().collect();
    let sec_rows: Vec<(String, i64, String)> = client
        .query(
            "SELECT upper(replace(ticker, '.', '-')), cik, name FROM sec_company
             WHERE upper(replace(ticker, '.', '-')) = ANY($1)",
            &[&tickers],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let sec = SecIndex::from_rows(&sec_rows);

    // Companies named by a CIK: names and industry codes.
    let ciks: BTreeSet<i64> = rows.iter().filter_map(|r| trade_cik(r, &sec)).collect();
    let ciks: Vec<i64> = ciks.into_iter().collect();
    let mut names: HashMap<i64, String> = HashMap::new();
    for r in client.query(
        "SELECT cik, min(name) FROM sec_company WHERE cik = ANY($1) GROUP BY cik",
        &[&ciks],
    )? {
        names.insert(r.get(0), r.get(1));
    }
    for r in client.query(
        "SELECT cik, name FROM issuer_directory WHERE cik = ANY($1)",
        &[&ciks],
    )? {
        names.insert(r.get(0), r.get(1));
    }
    let sics: HashMap<i64, (String, String)> = client
        .query(
            "SELECT cik, sic, sic_description FROM issuer_sic WHERE cik = ANY($1)",
            &[&ciks],
        )?
        .iter()
        .map(|r| (r.get(0), (r.get(1), r.get(2))))
        .collect();
    let as_of: Option<String> = client
        .query_one("SELECT max(taken_on)::text FROM committee_membership", &[])?
        .get(0);
    Ok(build_ranking(rows, f, &sec, &names, &sics, as_of))
}

// ---- Committees ---------------------------------------------------------------

/// A top-level committee of the House (or a joint one), as a filter choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitteeChoice {
    pub id: String,
    pub name: String,
    pub chamber: String,
    /// Members seated on it (or one of its subcommittees) at the snapshot.
    pub members: i64,
    /// Of those, members with at least one stock trade read from a report.
    pub traded: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitteeChoices {
    pub as_of: Option<String>,
    pub committees: Vec<CommitteeChoice>,
}

/// One seat as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub id: String,
    pub parent_id: Option<String>,
    pub chamber: String,
    pub name: String,
    pub title: Option<String>,
    pub rank: Option<i32>,
    pub side: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberCommittee {
    pub seat: Seat,
    pub subcommittees: Vec<Seat>,
}

/// Seats grouped under their parent committees. A subcommittee whose parent
/// is not among the seats stands as its own entry.
pub fn nest_seats(seats: Vec<Seat>) -> Vec<MemberCommittee> {
    let ids: BTreeSet<String> = seats.iter().map(|s| s.id.clone()).collect();
    let mut top: Vec<MemberCommittee> = Vec::new();
    let mut subs: Vec<Seat> = Vec::new();
    for s in seats {
        match &s.parent_id {
            Some(p) if ids.contains(p) => subs.push(s),
            _ => top.push(MemberCommittee {
                seat: s,
                subcommittees: Vec::new(),
            }),
        }
    }
    let chamber_order = |c: &str| match c {
        "house" => 0,
        "joint" => 1,
        _ => 2,
    };
    top.sort_by(|a, b| {
        chamber_order(&a.seat.chamber)
            .cmp(&chamber_order(&b.seat.chamber))
            .then_with(|| a.seat.name.cmp(&b.seat.name))
            .then_with(|| a.seat.id.cmp(&b.seat.id))
    });
    subs.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    for s in subs {
        let p = s.parent_id.clone().unwrap_or_default();
        if let Some(t) = top.iter_mut().find(|t| t.seat.id == p) {
            t.subcommittees.push(s);
        }
    }
    top
}

/// The House and joint committees to choose from.
pub fn house_committee_choices(client: &mut Client) -> Result<CommitteeChoices, StoreError> {
    check_schema(client)?;
    let as_of: Option<String> = client
        .query_one("SELECT max(taken_on)::text FROM committee_membership", &[])?
        .get(0);
    let committees = client
        .query(
            "WITH snap AS (SELECT max(taken_on) AS d FROM committee_membership),
                  traders AS (
                      SELECT DISTINCT l.bioguide_id FROM house_report_link l
                      JOIN house_transaction t USING (doc_id)
                      WHERE l.bioguide_id IS NOT NULL AND t.tx_type <> 'E'),
                  seated AS (
                      SELECT DISTINCT coalesce(c.parent_id, c.committee_id) AS top_id, m.bioguide_id
                      FROM committee_membership m JOIN committee c USING (committee_id), snap
                      WHERE m.taken_on = snap.d)
             SELECT c.committee_id, c.name, c.chamber, count(s.bioguide_id),
                    count(tr.bioguide_id)
             FROM committee c
             JOIN seated s ON s.top_id = c.committee_id
             LEFT JOIN traders tr ON tr.bioguide_id = s.bioguide_id
             WHERE c.parent_id IS NULL AND c.chamber IN ('house', 'joint')
             GROUP BY c.committee_id, c.name, c.chamber
             ORDER BY CASE c.chamber WHEN 'house' THEN 0 ELSE 1 END, c.name, c.committee_id",
            &[],
        )?
        .iter()
        .map(|r| CommitteeChoice {
            id: r.get(0),
            name: r.get(1),
            chamber: r.get(2),
            members: r.get(3),
            traded: r.get(4),
        })
        .collect();
    Ok(CommitteeChoices { as_of, committees })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberCommittees {
    pub bioguide: String,
    pub as_of: Option<String>,
    pub committees: Vec<MemberCommittee>,
}

/// One member's committees at the latest snapshot, subcommittees nested.
pub fn member_committees(
    client: &mut Client,
    bioguide: &str,
) -> Result<MemberCommittees, StoreError> {
    check_schema(client)?;
    let as_of: Option<String> = client
        .query_one("SELECT max(taken_on)::text FROM committee_membership", &[])?
        .get(0);
    let seats: Vec<Seat> = client
        .query(
            "SELECT c.committee_id, c.parent_id, c.chamber, c.name, m.title, m.rank, m.side
             FROM committee_membership m JOIN committee c USING (committee_id)
             WHERE m.bioguide_id = $1
               AND m.taken_on = (SELECT max(taken_on) FROM committee_membership)",
            &[&bioguide],
        )?
        .iter()
        .map(|r| Seat {
            id: r.get(0),
            parent_id: r.get(1),
            chamber: r.get(2),
            name: r.get(3),
            title: r.get::<_, Option<String>>(4).filter(|t| !t.is_empty()),
            rank: r.get(5),
            side: r.get(6),
        })
        .collect();
    Ok(MemberCommittees {
        bioguide: bioguide.to_string(),
        as_of,
        committees: nest_seats(seats),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tx(
        doc: &str,
        line: i32,
        who: &str,
        ticker: Option<&str>,
        kind: &str,
        day: &str,
    ) -> RawTrade {
        RawTrade {
            doc_id: doc.into(),
            line_no: line,
            bioguide: Some(who.into()),
            member: format!("Member {who}"),
            owner: None,
            asset: ticker.map_or("Treasury Bond".into(), |t| {
                format!("{t} Corp Common ({t}) [ST]")
            }),
            ticker: ticker.map(str::to_string),
            tx_type: kind.into(),
            tx_date: day.into(),
            amount: "$1,001 - $15,000".into(),
            amount_min: Some(1001),
            amount_max: Some(15000),
            issuer_cik: None,
            filed_on: Some("2026-12-01".into()),
        }
    }

    #[test]
    fn repeats_across_reports_count_once_but_lines_within_one_report_stay() {
        let a = tx("1", 1, "A", Some("EXA"), "P", "2026-05-01");
        let mut again = a.clone();
        again.doc_id = "2".into();
        let mut twin = a.clone();
        twin.line_no = 2;
        // Two identical lines in report 1, one more copy in report 2.
        let (out, merged) = merge_repeats(vec![a, twin, again]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1, 2, "the largest count in a single report");
        assert_eq!(merged, 1);
    }

    #[test]
    fn different_account_amount_or_date_is_a_different_trade() {
        let a = tx("1", 1, "A", Some("EXA"), "P", "2026-05-01");
        let mut b = a.clone();
        b.doc_id = "2".into();
        b.owner = Some("SP".into());
        let mut c = a.clone();
        c.doc_id = "3".into();
        c.amount = "$15,001 - $50,000".into();
        assert_eq!(merge_repeats(vec![a, b, c]).0.len(), 3);
    }

    #[test]
    fn the_first_significant_word_skips_fillers() {
        assert_eq!(
            first_significant_word("The Boeing Company").as_deref(),
            Some("BOEING")
        );
        assert_eq!(
            first_significant_word("ExxonMobil Holdings Corp").as_deref(),
            Some("EXXONMOBIL")
        );
        assert_eq!(first_significant_word("Inc."), None);
    }

    #[test]
    fn a_reused_ticker_is_accepted_only_when_the_name_fits_the_asset() {
        assert!(name_agrees(
            "ExxonMobil Holdings Corp",
            "Exxon Mobil Corporation (XOM) [ST]"
        ));
        assert!(name_agrees(
            "MEDTRONIC PLC",
            "Medtronic plc. Ordinary Shares (MDT) [ST]"
        ));
        assert!(!name_agrees(
            "Mid-Day Trading Inc",
            "Medtronic plc (MDT) [ST]"
        ));
        assert!(!name_agrees("", "anything"));
    }

    #[test]
    fn a_ticker_on_two_companies_is_not_resolved() {
        let sec = SecIndex::from_rows(&[
            ("ABC".into(), 1, "Abc Corp".into()),
            ("ABC".into(), 2, "Other Abc Inc".into()),
            ("BRK-B".into(), 3, "Berkshire Hathaway Inc".into()),
            ("BRK-B".into(), 3, "Berkshire Hathaway Inc".into()),
        ]);
        assert!(sec.get("abc").is_none());
        assert_eq!(sec.get("BRK.B").map(|x| x.0), Some(3));
    }

    #[test]
    fn companies_come_from_cik_then_list_then_ticker_and_none_are_counted() {
        let sec = SecIndex::from_rows(&[("MDT".into(), 7, "Medtronic plc".into())]);
        let mut with_cik = tx("1", 1, "A", Some("EXA"), "P", "2026-05-01");
        with_cik.issuer_cik = Some(5);
        let mut medtronic = tx("1", 2, "A", Some("MDT"), "P", "2026-05-01");
        medtronic.asset = "Medtronic plc Ordinary (MDT) [ST]".into();
        let mut reused = tx("1", 3, "A", Some("MDT"), "P", "2026-05-01");
        reused.asset = "Mid Day Mining (MDT) [ST]".into();
        let bond = tx("1", 4, "A", None, "P", "2026-05-01");
        let (out, none) = resolve_companies(
            vec![(with_cik, 1), (medtronic, 1), (reused, 1), (bond, 3)],
            &sec,
        );
        let keys: Vec<&str> = out.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["cik:5", "cik:7", "ticker:MDT"]);
        assert_eq!(none, 3, "counted with their copies");
    }

    #[test]
    fn open_bands_make_a_total_that_is_at_least() {
        let mut r = tx("1", 1, "A", Some("EXA"), "P", "2026-05-01");
        r.issuer_cik = Some(1);
        let mut big = r.clone();
        big.line_no = 2;
        big.amount_min = Some(50_000_001);
        big.amount_max = None;
        let (out, _) = resolve_companies(vec![(r, 1), (big, 1)], &SecIndex::default());
        let (cs, ss) = aggregate(&out, &HashMap::new(), &HashMap::new());
        assert_eq!(cs.len(), 1);
        let b = &cs[0].buy;
        assert_eq!(
            (b.trades, b.low, b.high, b.open),
            (2, 50_001_002, 50_015_001, true)
        );
        assert_eq!(ss.len(), 1);
        assert_eq!(ss[0].letter, "?", "no code on file is a group of its own");
    }

    #[test]
    fn sectors_add_up_to_the_companies() {
        let mut rows = Vec::new();
        for (i, (cik, who, kind)) in [(1, "A", "P"), (1, "B", "P"), (2, "A", "S"), (3, "B", "P")]
            .iter()
            .enumerate()
        {
            let mut r = tx(
                "1",
                i as i32,
                who,
                Some(&format!("T{cik}")),
                kind,
                "2026-05-01",
            );
            r.issuer_cik = Some(*cik);
            rows.push(r);
        }
        let sics: HashMap<i64, (String, String)> = [
            (1, ("3571".to_string(), "Computers".to_string())),
            (2, ("6021".to_string(), "Banks".to_string())),
        ]
        .into();
        let f = RankingFilter {
            limit: 10,
            ..Default::default()
        };
        let r = build_ranking(rows, &f, &SecIndex::default(), &HashMap::new(), &sics, None);
        let buys: u64 = r.sectors.iter().map(|s| s.buy.trades).sum();
        let sales: u64 = r.sectors.iter().map(|s| s.sale.trades).sum();
        assert_eq!((buys, sales), (r.total_buys, r.total_sales));
        assert_eq!((buys, sales), (3, 1));
        let letters: Vec<&str> = r.sectors.iter().map(|s| s.letter.as_str()).collect();
        assert_eq!(letters, ["?", "D", "H"]);
    }

    #[test]
    fn the_list_replaces_a_predecessor_but_not_a_company_that_reused_the_ticker() {
        let sec = SecIndex::from_rows(&[
            ("GOOG".into(), 2, "Alphabet Inc.".into()),
            ("GLIBA".into(), 4, "Liberty Capital Corp/NV".into()),
        ]);
        let trade = |ticker: &str, asset: &str, cik| {
            let mut r = tx("1", 1, "A", Some(ticker), "P", "2026-05-01");
            r.asset = asset.into();
            r.issuer_cik = Some(cik);
            trade_cik(&r, &sec)
        };
        assert_eq!(trade("GOOG", "alphabet Inc. - Class C (gOOg)", 1), Some(2));
        assert_eq!(trade("GOOG", "google INC Cl C (gOOg)", 1), Some(1));
        assert_eq!(trade("GLIBA", "gCI Liberty, Inc. (gLIBA)", 3), Some(3));
    }

    #[test]
    fn a_company_lists_every_ticker_it_was_reported_under() {
        let mut a = tx("1", 1, "A", Some("GOOGL"), "P", "2026-05-01");
        a.issuer_cik = Some(1);
        let mut b = a.clone();
        b.line_no = 2;
        b.tx_date = "2026-05-02".into();
        let mut c = a.clone();
        c.line_no = 3;
        c.ticker = Some("goog".into());
        c.tx_date = "2026-05-03".into();
        let (resolved, _) = resolve_companies(vec![(c, 1), (a, 1), (b, 1)], &SecIndex::default());
        let (companies, _) = aggregate(&resolved, &HashMap::new(), &HashMap::new());
        assert_eq!(companies.len(), 1);
        assert_eq!(companies[0].ticker.as_deref(), Some("GOOGL"));
        assert_eq!(companies[0].tickers, ["GOOGL", "GOOG"]);
    }

    #[test]
    fn rows_after_their_report_exchanges_unlinked_and_no_company_are_counted() {
        let ok = {
            let mut r = tx("1", 1, "A", Some("EXA"), "P", "2026-05-01");
            r.issuer_cik = Some(1);
            r
        };
        let mut late = ok.clone();
        late.line_no = 2;
        late.tx_date = "2026-12-02".into();
        let mut exch = ok.clone();
        exch.line_no = 3;
        exch.tx_type = "E".into();
        let mut unlinked = ok.clone();
        unlinked.line_no = 4;
        unlinked.bioguide = None;
        let bond = tx("1", 5, "A", None, "S", "2026-05-02");
        let f = RankingFilter {
            limit: 5,
            ..Default::default()
        };
        let r = build_ranking(
            vec![ok, late, exch, unlinked, bond],
            &f,
            &SecIndex::default(),
            &HashMap::new(),
            &HashMap::new(),
            None,
        );
        assert_eq!(
            r.left_out,
            LeftOut {
                no_company: 1,
                after_report: 1,
                exchanges: 1,
                not_linked: 1
            }
        );
        assert_eq!(r.counted, 1);
    }

    fn two_companies() -> Vec<CompanyRank> {
        let side = |trades, members, low| SideFigures {
            trades,
            members,
            low,
            high: low * 2,
            open: false,
        };
        let c = |key: &str, buy, sale, sector: &str| CompanyRank {
            key: key.into(),
            cik: None,
            ticker: Some(key.into()),
            tickers: vec![key.into()],
            name: key.into(),
            sector: sector.into(),
            sector_name: String::new(),
            sic_description: None,
            buy,
            sale,
            latest: None,
            top_buyers: vec![],
            top_sellers: vec![],
        };
        vec![
            // One very active trader: many trades, one member.
            c("busy", side(30, 1, 100), side(0, 0, 0), "D"),
            c("wide", side(5, 4, 50), side(2, 2, 9), "H"),
            c("rich", side(2, 2, 900), side(0, 0, 0), "D"),
            c("tie", side(5, 4, 50), side(0, 0, 0), "H"),
        ]
    }

    #[test]
    fn the_default_order_puts_many_members_before_one_busy_trader() {
        let f = RankingFilter {
            limit: 10,
            ..Default::default()
        };
        let (n, v) = rank_companies(two_companies(), &f);
        let keys: Vec<&str> = v.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(n, 4);
        assert_eq!(keys, ["tie", "wide", "rich", "busy"], "ties break by key");
        let by_trades = RankingFilter {
            order: RankOrder::Trades,
            ..f.clone()
        };
        assert_eq!(rank_companies(two_companies(), &by_trades).1[0].key, "busy");
        let by_value = RankingFilter {
            order: RankOrder::Value,
            ..f.clone()
        };
        assert_eq!(rank_companies(two_companies(), &by_value).1[0].key, "rich");
    }

    #[test]
    fn the_sale_side_and_the_sector_filter_narrow_the_list() {
        let sales = RankingFilter {
            side: RankSide::Sale,
            limit: 10,
            ..Default::default()
        };
        assert_eq!(rank_companies(two_companies(), &sales).0, 1);
        let sector = RankingFilter {
            sector: Some("D".into()),
            limit: 1,
            ..Default::default()
        };
        let (n, v) = rank_companies(two_companies(), &sector);
        assert_eq!((n, v.len()), (2, 1), "the total counts before the limit");
    }

    #[test]
    fn owner_words_map_to_one_test_each() {
        assert_eq!(owner_clause("self"), Some("t.owner IS NULL"));
        assert_eq!(owner_clause("child"), Some("t.owner = 'DC'"));
        assert_eq!(owner_clause("everyone"), None);
    }

    #[test]
    fn asset_names_lose_their_ticker_and_type() {
        assert_eq!(asset_name("Apple Inc. (AAPL) [ST]"), "Apple Inc.");
        assert_eq!(asset_name("US Treasury Bill"), "US Treasury Bill");
    }

    #[test]
    fn seats_nest_under_their_parent_committee() {
        let seat = |id: &str, parent: Option<&str>, name: &str, title: Option<&str>| Seat {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            chamber: "house".into(),
            name: name.into(),
            title: title.map(str::to_string),
            rank: Some(1),
            side: None,
        };
        let n = nest_seats(vec![
            seat("HSAG03", Some("HSAG"), "Nutrition", None),
            seat("HSAG", None, "Agriculture", Some("Chair")),
            seat("HSZZ01", Some("HSZZ"), "Orphan sub", None),
        ]);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].seat.id, "HSAG");
        assert_eq!(n[0].subcommittees.len(), 1);
        assert_eq!(n[1].seat.id, "HSZZ01", "no parent seat: stands alone");
    }
}
