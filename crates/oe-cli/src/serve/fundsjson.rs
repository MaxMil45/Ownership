//! The Funds pages: `GET /v1/holdings/managers`, `/v1/holdings/compare` (and
//! its CSV) and `/v1/holdings/moves` (and `/positions`): the query strings,
//! checked, and the answers as JSON.

use super::http::{is_date, query_params};
use super::json::opt_str;
use oe_alerts::render::{json_number, json_string};
use oe_store::{
    CompanyMove, CompareRow, CompareSort, CompareView, ManagerList, ManagerSort, MoveFilter,
    MoveKind, MovePeriod, MovesPage, PositionMove, QuarterCompare,
};

/// `?q=` (optional), `sort=value|positions|name`, `limit`, `offset`.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ManagersQuery {
    pub text: Option<String>,
    pub sort: ManagerSort,
    pub limit: i64,
    pub offset: i64,
}

/// `?cik=` (the manager), `from=`, `to=` (quarter ends), `kind=`, `q=`,
/// `sort=`, `order=asc|desc`, `limit`, `offset`.
#[derive(Debug, PartialEq)]
pub(crate) struct CompareQuery {
    pub cik: i64,
    pub from: Option<String>,
    pub to: Option<String>,
    pub view: CompareView,
    pub limit: usize,
    pub offset: usize,
}

fn number<T>(v: &str, name: &str, range: std::ops::RangeInclusive<T>) -> Result<T, String>
where
    T: std::str::FromStr + PartialOrd + std::fmt::Display + Copy,
{
    v.parse()
        .ok()
        .filter(|n| range.contains(n))
        .ok_or_else(|| format!("{name} must be {} to {}", range.start(), range.end()))
}

fn quarter(v: &str, name: &str) -> Result<String, String> {
    if is_date(v) {
        Ok(v.to_string())
    } else {
        Err(format!("{name} must be YYYY-MM-DD"))
    }
}

fn text(v: &str) -> Result<String, String> {
    if v.chars().count() > 100 {
        return Err("q must be at most 100 characters".into());
    }
    Ok(v.to_string())
}

/// The non-empty parameters.
fn params(query: &str) -> Result<Vec<(String, String)>, String> {
    Ok(query_params(query)?
        .into_iter()
        .map(|(k, v)| (k, v.trim().to_string()))
        .filter(|(_, v)| !v.is_empty())
        .collect())
}

pub(crate) fn managers_query(query: &str) -> Result<ManagersQuery, String> {
    let mut f = ManagersQuery {
        limit: 50,
        ..ManagersQuery::default()
    };
    for (k, v) in params(query)? {
        match k.as_str() {
            "q" => f.text = Some(text(&v)?),
            "sort" => {
                f.sort = ManagerSort::parse(&v).ok_or("sort must be value, positions or name")?
            }
            "limit" => f.limit = number(&v, "limit", 1..=100)?,
            "offset" => f.offset = number(&v, "offset", 0..=100_000)?,
            other => return Err(format!("unknown parameter {other:?}")),
        }
    }
    Ok(f)
}

/// The most rows of a comparison in one answer; the CSV has them all.
pub(crate) const COMPARE_PAGE_MAX: usize = 500;

pub(crate) fn compare_query(query: &str, csv: bool) -> Result<CompareQuery, String> {
    let mut f = CompareQuery {
        cik: 0,
        from: None,
        to: None,
        view: CompareView::default(),
        limit: if csv { usize::MAX } else { 50 },
        offset: 0,
    };
    let mut order = None;
    for (k, v) in params(query)? {
        match k.as_str() {
            "cik" => f.cik = number(&v, "cik", 1..=i64::MAX)?,
            "from" => f.from = Some(quarter(&v, "from")?),
            "to" => f.to = Some(quarter(&v, "to")?),
            "kind" => {
                for word in v.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                    let kind = MoveKind::parse(word).ok_or(
                        "kind must be a comma-separated list of new, added, trimmed, closed, unchanged, not_comparable",
                    )?;
                    if !f.view.kinds.contains(&kind) {
                        f.view.kinds.push(kind);
                    }
                }
            }
            "q" => f.view.text = Some(text(&v)?),
            "sort" => {
                f.view.sort = CompareSort::parse(&v).ok_or(
                    "sort must be size, traded, value_from, value_to, value_change, share_change or company",
                )?
            }
            "order" => {
                order = Some(match v.as_str() {
                    "asc" => true,
                    "desc" => false,
                    _ => return Err("order must be asc or desc".into()),
                })
            }
            "limit" if !csv => f.limit = number(&v, "limit", 1..=COMPARE_PAGE_MAX)?,
            "offset" if !csv => f.offset = number(&v, "offset", 0..=1_000_000)?,
            other => return Err(format!("unknown parameter {other:?}")),
        }
    }
    if f.cik == 0 {
        return Err("expected ?cik=<the manager's CIK>".into());
    }
    // Names go up from A; figures go down from the largest.
    f.view.ascending = order.unwrap_or(f.view.sort == CompareSort::Company);
    Ok(f)
}

/// `?period=`, `kind=`, `by=managers|value`, `min_managers=`, `min_value=`,
/// `limit`, `offset`. `positions` allows only `new` and `added`, and neither
/// `by` nor `min_managers`.
pub(crate) fn moves_query(query: &str, positions: bool) -> Result<MoveFilter, String> {
    let mut f = MoveFilter::default();
    for (k, v) in params(query)? {
        match k.as_str() {
            "period" => f.period = Some(quarter(&v, "period")?),
            "kind" => {
                f.kind = match MoveKind::parse(&v) {
                    Some(k @ (MoveKind::New | MoveKind::Added)) => k,
                    Some(k @ (MoveKind::Trimmed | MoveKind::Closed)) if !positions => k,
                    _ if positions => return Err("kind must be new or added".into()),
                    _ => return Err("kind must be new, added, trimmed or closed".into()),
                }
            }
            "by" if !positions => {
                f.by_value = match v.as_str() {
                    "managers" => false,
                    "value" => true,
                    _ => return Err("by must be managers or value".into()),
                }
            }
            "min_managers" if !positions => {
                f.min_managers = number(&v, "min_managers", 0..=100_000)?
            }
            "min_value" => {
                f.min_value = v
                    .parse()
                    .ok()
                    .filter(|m: &f64| m.is_finite() && *m >= 0.0)
                    .ok_or("min_value must be a number of 0 or more")?
            }
            "limit" => f.limit = number(&v, "limit", 1..=200)?,
            "offset" => f.offset = number(&v, "offset", 0..=100_000)?,
            other => return Err(format!("unknown parameter {other:?}")),
        }
    }
    Ok(f)
}

fn num(v: f64) -> String {
    json_number(Some(v))
}

fn opt_int(v: Option<i64>) -> String {
    v.map_or("null".into(), |x| x.to_string())
}

fn strings(v: &[String]) -> String {
    format!(
        "[{}]",
        v.iter()
            .map(|s| json_string(s))
            .collect::<Vec<_>>()
            .join(",")
    )
}

pub(crate) fn managers_json(l: &ManagerList) -> String {
    let rows: Vec<String> = l
        .rows
        .iter()
        .map(|m| {
            format!(
                "{{\"cik\":{},\"name\":{},\"period\":{},\"positions\":{},\"value_usd\":{},\"quarters\":{}}}",
                m.filer_cik,
                json_string(&m.name),
                json_string(&m.period),
                m.positions,
                num(m.value_usd),
                m.quarters
            )
        })
        .collect();
    format!(
        "{{\"period\":{},\"total\":{},\"managers\":[{}]}}",
        opt_str(l.period.as_deref()),
        l.total,
        rows.join(",")
    )
}

fn compare_row(r: &CompareRow) -> String {
    format!(
        "{{\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"class_title\":{},\"class_before\":{},\"change\":{},\"shares_from\":{},\"shares_to\":{},\"value_from_usd\":{},\"value_to_usd\":{},\"value_change_usd\":{},\"share_change_pct\":{},\"split_factor\":{},\"traded_estimate_usd\":{},\"matched_by_name\":{}}}",
        opt_int(r.issuer_cik),
        json_string(&r.issuer_name),
        opt_str(r.ticker.as_deref()),
        json_string(&r.class_title),
        opt_str(r.class_before.as_deref()),
        json_string(r.kind.name()),
        json_number(r.shares_from),
        json_number(r.shares_to),
        json_number(r.value_from),
        json_number(r.value_to),
        num(r.value_change_usd),
        json_number(r.share_change_pct),
        json_number(r.split_factor),
        json_number(r.traded_usd),
        r.matched_by_name
    )
}

/// The comparison with one `page` of its rows; `total` rows match the view.
pub(crate) fn compare_json(c: &QuarterCompare, total: usize, page: &[CompareRow]) -> String {
    let quarters: Vec<String> = c
        .quarters
        .iter()
        .map(|q| {
            format!(
                "{{\"period\":{},\"positions\":{},\"value_usd\":{}}}",
                json_string(&q.period),
                q.positions,
                num(q.value_usd)
            )
        })
        .collect();
    let counts: Vec<String> = MoveKind::ALL
        .iter()
        .map(|k| {
            format!(
                "\"{}\":{}",
                k.name(),
                c.rows.iter().filter(|r| r.kind == *k).count()
            )
        })
        .collect();
    let unlinked: Vec<&CompareRow> = c.rows.iter().filter(|r| r.issuer_cik.is_none()).collect();
    let rows: Vec<String> = page.iter().map(compare_row).collect();
    format!(
        "{{\"compare\":{{\"cik\":{},\"name\":{},\"from\":{},\"to\":{},\"problem\":{},\"missing\":{},\"quarters\":[{}],\"splits_unchecked\":{},\"other_lines\":{},\"counts\":{{{}}},\"unlinked\":{{\"positions\":{},\"value_to_usd\":{}}},\"total\":{},\"rows\":[{}]}}}}",
        c.filer_cik,
        json_string(&c.name),
        opt_str(c.from.as_deref()),
        opt_str(c.to.as_deref()),
        opt_str(c.problem.map(|p| p.name())),
        strings(&c.missing),
        quarters.join(","),
        strings(&c.splits_unchecked),
        c.other_lines,
        counts.join(","),
        unlinked.len(),
        num(unlinked.iter().filter_map(|r| r.value_to).sum()),
        total,
        rows.join(",")
    )
}

fn move_period(q: &MovePeriod) -> String {
    format!(
        "{{\"period\":{},\"prev_period\":{},\"managers_both\":{},\"managers_only_now\":{},\"managers_only_prev\":{},\"companies\":{},\"unlinked_positions\":{},\"unlinked_value_usd\":{},\"linked_value_usd\":{},\"suspect_left_out\":{},\"splits\":{},\"matched_by_name\":{}}}",
        json_string(&q.period),
        json_string(&q.prev_period),
        q.managers_both,
        q.managers_only_now,
        q.managers_only_prev,
        q.companies,
        q.unlinked_positions,
        num(q.unlinked_value_usd),
        num(q.linked_value_usd),
        q.suspect_left_out,
        q.splits,
        q.matched_by_name
    )
}

fn page<T>(p: &MovesPage<T>, row: impl Fn(&T) -> String) -> String {
    format!(
        "{{\"quarter\":{},\"periods\":{},\"total\":{},\"rows\":[{}]}}",
        p.quarter.as_ref().map_or("null".into(), move_period),
        strings(&p.periods),
        p.total,
        p.rows.iter().map(row).collect::<Vec<_>>().join(",")
    )
}

pub(crate) fn company_moves_json(p: &MovesPage<CompanyMove>) -> String {
    page(p, |c| {
        let largest = c.largest.as_ref().map_or("null".into(), |(cik, name)| {
            format!("{{\"cik\":{cik},\"name\":{}}}", json_string(name))
        });
        format!(
            "{{\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"holders_prev\":{},\"holders_now\":{},\"new_managers\":{},\"added_managers\":{},\"trimmed_managers\":{},\"closed_managers\":{},\"new_value_usd\":{},\"added_value_usd\":{},\"trimmed_value_usd\":{},\"closed_value_usd\":{},\"value_usd\":{},\"largest\":{},\"split_adjusted\":{}}}",
            c.issuer_cik,
            json_string(&c.issuer_name),
            opt_str(c.ticker.as_deref()),
            c.holders_prev,
            c.holders_now,
            c.new_n,
            c.added_n,
            c.trimmed_n,
            c.closed_n,
            num(c.new_value),
            num(c.added_value),
            num(c.trimmed_value),
            num(c.closed_value),
            num(c.value_now),
            largest,
            c.split_adjusted
        )
    })
}

pub(crate) fn position_moves_json(p: &MovesPage<PositionMove>) -> String {
    page(p, |m| {
        format!(
            "{{\"cik\":{},\"manager\":{},\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"value_prev_usd\":{},\"value_now_usd\":{},\"amount_usd\":{},\"split_adjusted\":{}}}",
            m.filer_cik,
            json_string(&m.manager),
            m.issuer_cik,
            json_string(&m.issuer_name),
            opt_str(m.ticker.as_deref()),
            num(m.value_prev),
            num(m.value_now),
            num(m.amount_usd),
            m.split_adjusted
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_are_checked() {
        let m = managers_query("q=berkshire+hath&sort=name&limit=10&offset=20").unwrap();
        assert_eq!(m.text.as_deref(), Some("berkshire hath"));
        assert_eq!((m.sort, m.limit, m.offset), (ManagerSort::Name, 10, 20));
        assert!(managers_query("limit=101").is_err());
        assert!(managers_query("sort=size").is_err());
        assert!(managers_query("x=1").is_err());

        let c = compare_query(
            "cik=5&from=2026-03-31&to=2026-06-30&kind=new,closed,new",
            false,
        )
        .unwrap();
        assert_eq!(c.view.kinds, [MoveKind::New, MoveKind::Closed]);
        assert_eq!(
            (c.view.sort, c.view.ascending, c.limit),
            (CompareSort::Size, false, 50)
        );
        assert!(
            compare_query("cik=5&sort=company", false)
                .unwrap()
                .view
                .ascending
        );
        assert!(
            !compare_query("cik=5&sort=company&order=desc", false)
                .unwrap()
                .view
                .ascending
        );
        assert!(compare_query("", false).is_err(), "a manager is needed");
        assert!(compare_query("cik=5&from=2026", false).is_err());
        assert!(compare_query("cik=5&kind=bought", false).is_err());
        assert!(compare_query("cik=5&limit=501", false).is_err());
        assert!(
            compare_query("cik=5&limit=5", true).is_err(),
            "the CSV has every row"
        );

        let f = moves_query("kind=closed&by=value&min_managers=20&min_value=1e9", false).unwrap();
        assert_eq!(
            (f.kind, f.by_value, f.min_managers, f.min_value),
            (MoveKind::Closed, true, 20, 1e9)
        );
        assert!(moves_query("kind=unchanged", false).is_err());
        assert!(moves_query("kind=closed", true).is_err());
        assert!(moves_query("by=value", true).is_err());
        assert!(moves_query("min_value=-1", false).is_err());
    }
}
