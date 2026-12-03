//! Form 13F fund-position events:
//! * `fund.new_position@1` — a manager opens a material equity position.
//! * `fund.exit@1` — a manager no longer reports a material equity position.
//! * `fund.big_change@1` — a manager adds at least 50% or cuts at least 50%
//!   of an existing equity position (split-adjusted).
//!
//! Pure, standard-library only (ADR 0001). See the versioned specs in
//! `events/specs/fund.*.v1.md`.

use oe_core::{Cik, Date, MAX_PLAUSIBLE_PRICE};

pub const FUND_NEW_POSITION_RULE_ID: &str = "fund.new_position@1";
pub const FUND_EXIT_RULE_ID: &str = "fund.exit@1";
pub const FUND_BIG_CHANGE_RULE_ID: &str = "fund.big_change@1";

/// Default minimum dollar size of a new position, an exited position, or
/// the estimated dollar change of an add/cut.
pub const DEFAULT_MIN_VALUE_USD: f64 = 25_000_000.0;
/// Large-dollar override so mega-managers (e.g. $300B+ books) taking or
/// moving a $250M+ stake still surface even below 1% of their portfolio.
pub const DEFAULT_MIN_LARGE_VALUE_USD: f64 = 250_000_000.0;
/// Default minimum share of the manager's 13F equity portfolio (percent).
pub const DEFAULT_MIN_PORTFOLIO_PCT: f64 = 1.0;
/// Default minimum share of the company's shares outstanding (percent),
/// applied only to single-class issuers so multi-class sums are not inflated.
pub const DEFAULT_MIN_COMPANY_PCT: f64 = 2.0;
/// Minimum split-adjusted share increase for `fund.big_change@1` (percent).
pub const DEFAULT_MIN_ADD_PCT: f64 = 50.0;
/// Minimum split-adjusted share cut for `fund.big_change@1` (percent).
pub const DEFAULT_MIN_CUT_PCT: f64 = 50.0;

/// Single-company position above $1 trillion is not plausible as filed.
pub const MAX_PLAUSIBLE_POSITION_USD: f64 = 1e12;

/// Suppress company-wide entries or exits when at least this fraction of a
/// company's holders enter or exit in the same quarter (reincorporation,
/// acquisition, spin-off, IPO, or newly linked issuer).
pub const COMPANY_CHURN_LIMIT: f64 = 0.30;
/// Minimum holder count before the 30% churn ratio applies (0 holders on
/// either side is always suppressed separately).
pub const MIN_HOLDERS_FOR_CHURN: u32 = 5;

/// Suppress a manager's entries and exits when its total linked equity
/// portfolio value or position count moves by more than this fraction in one
/// quarter (COMBINATION report restructuring or partial filing).
pub const FILER_RESTRUCTURE_RATIO: f64 = 0.50;
/// Only apply the position-count jump check to managers with at least this
/// many linked positions in the previous quarter, so a tiny 3-stock fund
/// opening a 2nd or 5th stock is not suppressed.
pub const MIN_POSITIONS_FOR_COUNT_CHECK: u32 = 10;

/// Thresholds for the three `fund.*@1` rules. Changing a default is a new
/// rule version (`@2`).
#[derive(Debug, Clone, PartialEq)]
pub struct FundPositionParams {
    pub min_value_usd: f64,
    pub min_large_value_usd: f64,
    pub min_portfolio_pct: f64,
    pub min_company_pct: f64,
    pub min_add_pct: f64,
    pub min_cut_pct: f64,
}

impl Default for FundPositionParams {
    fn default() -> Self {
        Self {
            min_value_usd: DEFAULT_MIN_VALUE_USD,
            min_large_value_usd: DEFAULT_MIN_LARGE_VALUE_USD,
            min_portfolio_pct: DEFAULT_MIN_PORTFOLIO_PCT,
            min_company_pct: DEFAULT_MIN_COMPANY_PCT,
            min_add_pct: DEFAULT_MIN_ADD_PCT,
            min_cut_pct: DEFAULT_MIN_CUT_PCT,
        }
    }
}

/// Which kind of change happened between two consecutive quarters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FundAction {
    NewPosition,
    Exit,
    Added,
    Cut,
}

/// One manager's quarter-to-quarter position in one linked company (long
/// common shares only, summed across share classes, neither quarter marked
/// `shares_suspect`). Both `prev_period` and `period` must come from actual
/// `13F HOLDINGS REPORT` or `13F COMBINATION REPORT` filings (not `13F NOTICE`).
#[derive(Debug, Clone, PartialEq)]
pub struct FundPositionChange {
    pub filer_cik: Cik,
    pub filer_name: String,
    /// Canonical investor id from the registry, if built.
    pub investor_id: Option<String>,
    pub issuer_cik: Cik,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub period: Date,
    pub prev_period: Date,
    /// Latest `filed_on` across the current quarter's base report and every
    /// position row used from either quarter (point-in-time, ADR 0002).
    pub known_on: Date,
    /// US Eastern date the current quarter's 13F data set was loaded, for
    /// alert freshness on quarterly bulk loads.
    pub loaded_on: Option<Date>,
    /// Current quarter's base 13F accession (original or restatement).
    pub accession: String,
    /// Any `NEW HOLDINGS` amendment accessions that carry this holding in
    /// `period` (empty when the base report carries it).
    pub amendment_accessions: Vec<String>,
    /// Previous quarter's base 13F accession (for exits and big changes).
    pub prev_accession: Option<String>,
    /// Any `NEW HOLDINGS` amendment accessions that carried this holding in
    /// `prev_period`.
    pub prev_amendment_accessions: Vec<String>,
    pub shares_before: f64,
    pub shares_after: f64,
    pub value_before: f64,
    pub value_after: f64,
    /// Manager's total valid linked+unlinked equity (SH, non-suspect) 13F
    /// portfolio value in each quarter.
    pub portfolio_before: f64,
    pub portfolio_after: f64,
    /// Manager's count of distinct linked equity issuers in each quarter.
    pub positions_before: u32,
    pub positions_after: u32,
    /// True if the manager's included `other_managers` list in `f13_other_manager`
    /// changed between `prev_period` and `period`.
    pub included_managers_changed: bool,
    pub shares_outstanding_before: Option<f64>,
    pub shares_outstanding_after: Option<f64>,
    /// True when the issuer has more than one distinct share-class
    /// `security_key` in either quarter (disables the `min_company_pct`
    /// materiality branch so summed classes are not compared to one class's
    /// outstanding count).
    pub multi_class: bool,
    /// Company-wide holder counts across all managers (used to detect
    /// delistings/acquisitions where `after == 0` and newly listed/linked
    /// issuers where `before == 0`).
    pub company_holders_before: u32,
    pub company_holders_after: u32,
    /// Company-wide holder counts restricted to managers who filed holdings
    /// or combination reports in BOTH quarters (the denominator for the 30%
    /// churn guard, matching `company_new_holders` and `company_exited_holders`).
    pub company_both_holders_before: u32,
    pub company_both_holders_after: u32,
    pub company_new_holders: u32,
    pub company_exited_holders: u32,
    /// Market-median `shares_after / shares_before` across all common holders
    /// of this issuer when >= 5 common holders exist and median is outside
    /// `[0.85, 1.15]` (apparent stock split or reverse split).
    pub split_factor: Option<f64>,
    /// Split-adjusted market price ratio (`1 + stock return`):
    /// `median((value_after / shares_after) / (value_before / shares_before)) * split_factor.unwrap_or(1.0)`
    /// across all common holders of this issuer when >= 5 common holders exist.
    pub market_price_ratio: Option<f64>,
}

/// One emitted fund-position event.
#[derive(Debug, Clone, PartialEq)]
pub struct FundPositionEvent {
    pub rule_id: &'static str,
    pub action: FundAction,
    pub filer_cik: Cik,
    pub filer_name: String,
    pub investor_id: Option<String>,
    pub issuer_cik: Cik,
    pub issuer_name: String,
    pub ticker: Option<String>,
    pub period: Date,
    pub prev_period: Date,
    pub known_on: Date,
    pub loaded_on: Option<Date>,
    pub accession: String,
    /// Additional receipts: `(accession, form label)`, e.g. `13F-HR/A` or
    /// `13F-HR, previous quarter`.
    pub extra_receipts: Vec<(String, String)>,
    pub shares_before: f64,
    pub shares_after: f64,
    pub value_before: f64,
    pub value_after: f64,
    /// Dollar size of the event: `value_after` for new, `value_before` for
    /// exit, `|shares_after - adj_before| * price_after` for add/cut.
    pub amount_usd: f64,
    /// Weight in the manager's 13F equity portfolio (after for new/add,
    /// before for exit/cut).
    pub portfolio_pct: Option<f64>,
    /// Share of the company's shares outstanding (after for new/add/cut,
    /// before for exit).
    pub pct_of_company: Option<f64>,
    /// Split-adjusted percent change in shares (for `fund.big_change@1` only).
    pub share_change_pct: Option<f64>,
    pub split_adjusted: bool,
}

fn quarter_months(d: Date) -> i32 {
    let (y, m, _) = d.ymd();
    y * 12 + m as i32
}

fn is_consecutive_quarter(prev: Date, curr: Date) -> bool {
    quarter_months(curr) - quarter_months(prev) == 3
}

fn plausible_pos(shares: f64, value: f64) -> bool {
    shares.is_finite()
        && value.is_finite()
        && shares > 0.0
        && value > 0.0
        && value <= MAX_PLAUSIBLE_POSITION_USD
        && (value / shares) <= MAX_PLAUSIBLE_PRICE
}

fn filer_restructured(c: &FundPositionChange) -> bool {
    if c.included_managers_changed {
        return true;
    }
    if c.portfolio_before > 0.0 {
        let low = c.portfolio_before * (1.0 - FILER_RESTRUCTURE_RATIO);
        let high = c.portfolio_before * (1.0 + FILER_RESTRUCTURE_RATIO);
        if c.portfolio_after < low || c.portfolio_after > high {
            return true;
        }
    }
    if c.positions_before >= MIN_POSITIONS_FOR_COUNT_CHECK {
        let prev = c.positions_before as f64;
        let curr = c.positions_after as f64;
        if curr < prev * (1.0 - FILER_RESTRUCTURE_RATIO)
            || curr > prev * (1.0 + FILER_RESTRUCTURE_RATIO)
        {
            return true;
        }
    }
    false
}

fn pct(part: f64, total: f64) -> Option<f64> {
    (total.is_finite() && total > 0.0 && part.is_finite() && part >= 0.0)
        .then(|| part / total * 100.0)
}

fn passes_materiality(
    amount_usd: f64,
    portfolio_pct: Option<f64>,
    company_pct_for_gate: Option<f64>,
    multi_class: bool,
    params: &FundPositionParams,
) -> bool {
    if !amount_usd.is_finite()
        || amount_usd < params.min_value_usd
        || amount_usd > MAX_PLAUSIBLE_POSITION_USD
    {
        return false;
    }
    let by_weight = portfolio_pct.is_some_and(|w| w >= params.min_portfolio_pct);
    let by_large = amount_usd >= params.min_large_value_usd;
    let by_company =
        !multi_class && company_pct_for_gate.is_some_and(|p| p >= params.min_company_pct);
    by_weight || by_large || by_company
}

fn collect_receipts(c: &FundPositionChange, include_prev: bool) -> (String, Vec<(String, String)>) {
    // Primary receipt: if the position in `period` came only from a NEW
    // HOLDINGS amendment (or was augmented by one), cite the amendment(s)
    // alongside the base filing so the reader sees every filing behind it.
    let primary = c.accession.clone();
    let mut extra = Vec::new();
    for a in &c.amendment_accessions {
        if a != &primary && !extra.iter().any(|(x, _)| x == a) {
            extra.push((a.clone(), "13F-HR/A".to_string()));
        }
    }
    if include_prev {
        if let Some(prev) = &c.prev_accession {
            if prev != &primary && !extra.iter().any(|(x, _)| x == prev) {
                extra.push((prev.clone(), "13F-HR, previous quarter".to_string()));
            }
        }
        for a in &c.prev_amendment_accessions {
            if a != &primary && !extra.iter().any(|(x, _)| x == a) {
                extra.push((a.clone(), "13F-HR/A, previous quarter".to_string()));
            }
        }
    }
    (primary, extra)
}

/// Evaluates one quarter-to-quarter change against `fund.new_position@1`,
/// `fund.exit@1` and `fund.big_change@1`.
pub fn detect_fund_position(
    c: &FundPositionChange,
    params: &FundPositionParams,
) -> Option<FundPositionEvent> {
    if !is_consecutive_quarter(c.prev_period, c.period) {
        return None;
    }

    // 1. New position
    if c.shares_before == 0.0 && c.shares_after > 0.0 {
        if filer_restructured(c) {
            return None;
        }
        if c.company_holders_before == 0 {
            return None;
        }
        if c.company_both_holders_after >= MIN_HOLDERS_FOR_CHURN
            && (c.company_new_holders as f64) / (c.company_both_holders_after as f64)
                >= COMPANY_CHURN_LIMIT
        {
            return None;
        }
        if !plausible_pos(c.shares_after, c.value_after) {
            return None;
        }
        let portfolio_pct = pct(c.value_after, c.portfolio_after);
        let pct_of_company = c
            .shares_outstanding_after
            .and_then(|o| pct(c.shares_after, o));
        if !passes_materiality(
            c.value_after,
            portfolio_pct,
            pct_of_company,
            c.multi_class,
            params,
        ) {
            return None;
        }
        let (accession, extra_receipts) = collect_receipts(c, false);
        return Some(FundPositionEvent {
            rule_id: FUND_NEW_POSITION_RULE_ID,
            action: FundAction::NewPosition,
            filer_cik: c.filer_cik,
            filer_name: c.filer_name.clone(),
            investor_id: c.investor_id.clone(),
            issuer_cik: c.issuer_cik,
            issuer_name: c.issuer_name.clone(),
            ticker: c.ticker.clone(),
            period: c.period,
            prev_period: c.prev_period,
            known_on: c.known_on,
            loaded_on: c.loaded_on,
            accession,
            extra_receipts,
            shares_before: 0.0,
            shares_after: c.shares_after,
            value_before: 0.0,
            value_after: c.value_after,
            amount_usd: c.value_after,
            portfolio_pct,
            pct_of_company,
            share_change_pct: None,
            split_adjusted: false,
        });
    }

    // 2. Exit (no longer reported)
    if c.shares_before > 0.0 && c.shares_after == 0.0 {
        if filer_restructured(c) {
            return None;
        }
        if c.company_holders_after == 0 {
            return None;
        }
        if c.company_both_holders_before >= MIN_HOLDERS_FOR_CHURN
            && (c.company_exited_holders as f64) / (c.company_both_holders_before as f64)
                >= COMPANY_CHURN_LIMIT
        {
            return None;
        }
        if !plausible_pos(c.shares_before, c.value_before) {
            return None;
        }
        let portfolio_pct = pct(c.value_before, c.portfolio_before);
        let pct_of_company = c
            .shares_outstanding_before
            .and_then(|o| pct(c.shares_before, o));
        if !passes_materiality(
            c.value_before,
            portfolio_pct,
            pct_of_company,
            c.multi_class,
            params,
        ) {
            return None;
        }
        let (accession, extra_receipts) = collect_receipts(c, true);
        return Some(FundPositionEvent {
            rule_id: FUND_EXIT_RULE_ID,
            action: FundAction::Exit,
            filer_cik: c.filer_cik,
            filer_name: c.filer_name.clone(),
            investor_id: c.investor_id.clone(),
            issuer_cik: c.issuer_cik,
            issuer_name: c.issuer_name.clone(),
            ticker: c.ticker.clone(),
            period: c.period,
            prev_period: c.prev_period,
            known_on: c.known_on,
            loaded_on: c.loaded_on,
            accession,
            extra_receipts,
            shares_before: c.shares_before,
            shares_after: 0.0,
            value_before: c.value_before,
            value_after: 0.0,
            amount_usd: c.value_before,
            portfolio_pct,
            pct_of_company,
            share_change_pct: None,
            split_adjusted: false,
        });
    }

    // 3. Big change (add >= min_add_pct or cut >= min_cut_pct, split-adjusted)
    if c.shares_before > 0.0 && c.shares_after > 0.0 {
        // Suppress combination-report restructurings (absorbing/dropping
        // included managers causes fake +50%/-50% changes across the book).
        if c.included_managers_changed {
            return None;
        }
        if !plausible_pos(c.shares_before, c.value_before)
            || !plausible_pos(c.shares_after, c.value_after)
        {
            return None;
        }
        let split = c.split_factor.filter(|f| f.is_finite() && *f > 0.0);
        let adj_before = c.shares_before * split.unwrap_or(1.0);
        let ratio = c.shares_after / adj_before;
        let add_floor = 1.0 + params.min_add_pct / 100.0;
        let cut_ceil = 1.0 - params.min_cut_pct / 100.0;
        let action = if ratio >= add_floor {
            FundAction::Added
        } else if ratio <= cut_ceil {
            FundAction::Cut
        } else {
            return None;
        };

        // Guard against mixed-class conversions (e.g. BRK.A -> BRK.B) and
        // unflagged stock splits: the position's value ratio, adjusted for
        // the market's median price move for that stock, must move in the
        // same direction as the share change.
        let val_ratio = c.value_after / c.value_before;
        match c.market_price_ratio.filter(|m| m.is_finite() && *m > 0.0) {
            Some(mpr) => {
                let real_val_ratio = val_ratio / mpr;
                match action {
                    FundAction::Added if real_val_ratio < 1.25 => return None,
                    FundAction::Cut if real_val_ratio > 0.75 => return None,
                    _ => {}
                }
            }
            None => {
                // Fewer than 5 common holders: skip if total value barely
                // moved despite a >=50% share jump/drop (classic unflagged split).
                if (0.75..=1.25).contains(&val_ratio) {
                    return None;
                }
            }
        }

        let price_after = c.value_after / c.shares_after;
        let amount_usd = (c.shares_after - adj_before).abs() * price_after;
        let (portfolio_pct, company_pct_gate, pct_of_company) = match action {
            FundAction::Added => {
                let p = c
                    .shares_outstanding_after
                    .and_then(|o| pct(c.shares_after, o));
                (pct(c.value_after, c.portfolio_after), p, p)
            }
            FundAction::Cut => {
                let p_before = c
                    .shares_outstanding_before
                    .and_then(|o| pct(c.shares_before, o));
                let p_after = c
                    .shares_outstanding_after
                    .and_then(|o| pct(c.shares_after, o));
                (pct(c.value_before, c.portfolio_before), p_before, p_after)
            }
            _ => unreachable!(),
        };
        if !passes_materiality(
            amount_usd,
            portfolio_pct,
            company_pct_gate,
            c.multi_class,
            params,
        ) {
            return None;
        }
        let (accession, extra_receipts) = collect_receipts(c, true);
        return Some(FundPositionEvent {
            rule_id: FUND_BIG_CHANGE_RULE_ID,
            action,
            filer_cik: c.filer_cik,
            filer_name: c.filer_name.clone(),
            investor_id: c.investor_id.clone(),
            issuer_cik: c.issuer_cik,
            issuer_name: c.issuer_name.clone(),
            ticker: c.ticker.clone(),
            period: c.period,
            prev_period: c.prev_period,
            known_on: c.known_on,
            loaded_on: c.loaded_on,
            accession,
            extra_receipts,
            shares_before: c.shares_before,
            shares_after: c.shares_after,
            value_before: c.value_before,
            value_after: c.value_after,
            amount_usd,
            portfolio_pct,
            pct_of_company,
            share_change_pct: Some((ratio - 1.0) * 100.0),
            split_adjusted: split.is_some(),
        });
    }

    None
}

/// Evaluates every candidate change and returns qualifying events in a
/// deterministic order (`known_on`, `filer_cik`, `issuer_cik`, `rule_id`).
pub fn detect_fund_positions(
    changes: &[FundPositionChange],
    params: &FundPositionParams,
) -> Vec<FundPositionEvent> {
    let mut out: Vec<FundPositionEvent> = changes
        .iter()
        .filter_map(|c| detect_fund_position(c, params))
        .collect();
    out.sort_by(|a, b| {
        a.known_on
            .cmp(&b.known_on)
            .then_with(|| a.filer_cik.cmp(&b.filer_cik))
            .then_with(|| a.issuer_cik.cmp(&b.issuer_cik))
            .then_with(|| a.rule_id.cmp(b.rule_id))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn base_change() -> FundPositionChange {
        FundPositionChange {
            filer_cik: Cik(1_067_983),
            filer_name: "BERKSHIRE HATHAWAY INC".into(),
            investor_id: Some("inv:cik:1067983".into()),
            issuer_cik: Cik(320_193),
            issuer_name: "APPLE INC".into(),
            ticker: Some("AAPL".into()),
            period: d("2026-06-30"),
            prev_period: d("2026-03-31"),
            known_on: d("2026-08-14"),
            loaded_on: Some(d("2026-09-02")),
            accession: "0000950123-26-008001".into(),
            amendment_accessions: Vec::new(),
            prev_accession: Some("0000950123-26-004001".into()),
            prev_amendment_accessions: Vec::new(),
            shares_before: 0.0,
            shares_after: 500_000.0,
            value_before: 0.0,
            value_after: 100_000_000.0,
            portfolio_before: 5_000_000_000.0,
            portfolio_after: 5_000_000_000.0,
            positions_before: 30,
            positions_after: 31,
            included_managers_changed: false,
            shares_outstanding_before: Some(15_000_000_000.0),
            shares_outstanding_after: Some(15_000_000_000.0),
            multi_class: false,
            company_holders_before: 1000,
            company_holders_after: 1010,
            company_both_holders_before: 1000,
            company_both_holders_after: 1010,
            company_new_holders: 20,
            company_exited_holders: 10,
            split_factor: None,
            market_price_ratio: Some(1.05),
        }
    }

    #[test]
    fn new_position_fires_and_respects_guards() {
        let params = FundPositionParams::default();
        let c = base_change();
        let ev = detect_fund_position(&c, &params).unwrap();
        assert_eq!(ev.rule_id, FUND_NEW_POSITION_RULE_ID);
        assert_eq!(ev.action, FundAction::NewPosition);
        assert_eq!(ev.amount_usd, 100_000_000.0);
        assert!((ev.portfolio_pct.unwrap() - 2.0).abs() < 1e-6);

        // Non-consecutive quarter gap -> suppressed.
        let mut gap = c.clone();
        gap.prev_period = d("2025-12-31");
        assert!(detect_fund_position(&gap, &params).is_none());

        // Below 1% weight and below $250M and below 2% of company -> suppressed.
        let mut tiny_weight = c.clone();
        tiny_weight.portfolio_before = 50_000_000_000.0;
        tiny_weight.portfolio_after = 50_000_000_000.0; // $100M / $50B = 0.2%
        assert!(detect_fund_position(&tiny_weight, &params).is_none());

        // Large-dollar override ($250M+) passes even below 1% of mega-book.
        let mut mega = tiny_weight.clone();
        mega.value_after = 300_000_000.0;
        mega.shares_after = 1_500_000.0;
        assert!(detect_fund_position(&mega, &params).is_some());

        // Company-wide churn (>= 30% new holders, e.g. IPO/newly linked) -> suppressed.
        let mut ipo = c.clone();
        ipo.company_new_holders = 350;
        assert!(detect_fund_position(&ipo, &params).is_none());

        // Newly linked issuer (0 prior holders) -> suppressed.
        let mut newly_linked = c.clone();
        newly_linked.company_holders_before = 0;
        assert!(detect_fund_position(&newly_linked, &params).is_none());

        // Filer restructuring (included managers changed) -> suppressed.
        let mut rest = c.clone();
        rest.included_managers_changed = true;
        assert!(detect_fund_position(&rest, &params).is_none());

        // Filer value jumped >50% -> suppressed.
        let mut jumped = c.clone();
        jumped.portfolio_after = 8_000_000_000.0;
        assert!(detect_fund_position(&jumped, &params).is_none());
    }

    #[test]
    fn exit_fires_uses_prior_side_and_suppresses_delisting() {
        let params = FundPositionParams::default();
        let mut c = base_change();
        c.shares_before = 500_000.0;
        c.value_before = 100_000_000.0;
        c.shares_after = 0.0;
        c.value_after = 0.0;
        c.shares_outstanding_before = Some(20_000_000.0); // 2.5% of company
        let ev = detect_fund_position(&c, &params).unwrap();
        assert_eq!(ev.rule_id, FUND_EXIT_RULE_ID);
        assert_eq!(ev.action, FundAction::Exit);
        assert_eq!(ev.amount_usd, 100_000_000.0);
        assert!((ev.portfolio_pct.unwrap() - 2.0).abs() < 1e-6);
        assert!((ev.pct_of_company.unwrap() - 2.5).abs() < 1e-6);
        assert_eq!(ev.extra_receipts.len(), 1);

        // Delisted / acquired (0 holders after) -> suppressed.
        let mut delisted = c.clone();
        delisted.company_holders_after = 0;
        assert!(detect_fund_position(&delisted, &params).is_none());

        // Mass exit (>=30% exited) -> suppressed.
        let mut mass = c.clone();
        mass.company_exited_holders = 400;
        assert!(detect_fund_position(&mass, &params).is_none());
    }

    #[test]
    fn big_change_handles_adds_cuts_splits_and_class_conversions() {
        let params = FundPositionParams::default();
        // Genuine +60% add.
        let mut add = base_change();
        add.shares_before = 1_000_000.0;
        add.value_before = 100_000_000.0;
        add.shares_after = 1_600_000.0;
        add.value_after = 168_000_000.0; // price $100 -> $105 (mpr 1.05)
        let ev = detect_fund_position(&add, &params).unwrap();
        assert_eq!(ev.rule_id, FUND_BIG_CHANGE_RULE_ID);
        assert_eq!(ev.action, FundAction::Added);
        assert!((ev.share_change_pct.unwrap() - 60.0).abs() < 1e-6);
        assert!((ev.amount_usd - 63_000_000.0).abs() < 1.0); // 600k * $105

        // Combination-report restructuring suppresses big changes too.
        let mut rest_add = add.clone();
        rest_add.included_managers_changed = true;
        assert!(detect_fund_position(&rest_add, &params).is_none());

        // Genuine -60% cut when stock rose 3x: amount_usd ($180M) > value_before ($100M)!
        let mut cut = base_change();
        cut.shares_before = 1_000_000.0;
        cut.value_before = 100_000_000.0; // $100/sh
        cut.shares_after = 400_000.0;
        cut.value_after = 120_000_000.0; // $300/sh
        cut.market_price_ratio = Some(3.0);
        let ev = detect_fund_position(&cut, &params).unwrap();
        assert_eq!(ev.action, FundAction::Cut);
        assert!((ev.share_change_pct.unwrap() - (-60.0)).abs() < 1e-6);
        assert!((ev.amount_usd - 180_000_000.0).abs() < 1.0); // 600k * $300
        assert!((ev.portfolio_pct.unwrap() - 2.0).abs() < 1e-6); // before side

        // 10-for-1 stock split with no real trade -> suppressed.
        let mut split = base_change();
        split.shares_before = 1_000_000.0;
        split.value_before = 100_000_000.0;
        split.shares_after = 10_000_000.0;
        split.value_after = 105_000_000.0;
        split.split_factor = Some(10.0);
        split.market_price_ratio = Some(0.105);
        assert!(detect_fund_position(&split, &params).is_none());

        // 10-for-1 stock split WHERE manager ALSO cut 60% -> fires as -60% cut!
        let mut split_cut = split.clone();
        split_cut.shares_after = 4_000_000.0;
        split_cut.value_after = 42_000_000.0;
        // market_price_ratio is per-share price ratio (0.105), wait: real_val_ratio
        // compares value_after/value_before (0.42) against split-adjusted price move!
        // Note: SQL passes split-adjusted market_price_ratio = median((v2/v1) / (s2/s1) * split)
        // i.e. median total-value return per unchanged holder (1.05).
        split_cut.market_price_ratio = Some(1.05);
        let ev = detect_fund_position(&split_cut, &params).unwrap();
        assert_eq!(ev.action, FundAction::Cut);
        assert!(ev.split_adjusted);
        assert!((ev.share_change_pct.unwrap() - (-60.0)).abs() < 1e-6);

        // BRK.A -> BRK.B class conversion (1 -> 1500 shares, same value) -> suppressed!
        let mut conv = base_change();
        conv.shares_before = 200.0;
        conv.value_before = 120_000_000.0;
        conv.shares_after = 300_000.0;
        conv.value_after = 126_000_000.0;
        conv.market_price_ratio = Some(1.05);
        assert!(detect_fund_position(&conv, &params).is_none());

        // Thinly-held stock (<5 holders, no market_price_ratio) doing an unflagged 2-for-1 split -> suppressed!
        let mut thin_split = base_change();
        thin_split.shares_before = 1_000_000.0;
        thin_split.value_before = 100_000_000.0;
        thin_split.shares_after = 2_000_000.0;
        thin_split.value_after = 104_000_000.0;
        thin_split.market_price_ratio = None;
        assert!(detect_fund_position(&thin_split, &params).is_none());
    }

    #[test]
    fn multi_class_disables_company_percent_override() {
        let params = FundPositionParams::default();
        let mut c = base_change();
        c.portfolio_before = 20_000_000_000.0;
        c.portfolio_after = 20_000_000_000.0; // $100M = 0.5% of portfolio (< 1%)
        c.value_after = 100_000_000.0; // < $250M
        c.shares_after = 500_000.0;
        c.shares_outstanding_after = Some(10_000_000.0); // 5% of company (>= 2%)
        c.multi_class = false;
        assert!(detect_fund_position(&c, &params).is_some());
        c.multi_class = true;
        assert!(detect_fund_position(&c, &params).is_none());
    }
}
