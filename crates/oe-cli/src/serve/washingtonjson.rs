//! JSON for `GET /v1/company/washington` (ADR 0020): a company's lobbying
//! reports and federal contracts, as separate facts.

use super::json::{opt_str, str_array};
use oe_alerts::render::{json_number, json_string};
use oe_store::{Contracts, CurrentReport, Lobbying, Washington};

pub(crate) const SEPARATE_NOTE: &str = "These are separate public records. Nothing here links any trade to a contract or a lobbying report.";
/// The terms of LDA.gov require this statement.
pub(crate) const LDA_NOTICE: &str = "The Senate Office of Public Records cannot vouch for the data or analyses derived from these data after the data have been retrieved from LDA.gov.";
pub(crate) const CONTRACTS_NOTICE: &str = "Contract obligations as USAspending.gov totals them; it revises them at any time and groups businesses under a parent in its own way, which can lag behind sales and purchases. Defense contract data is published about 90 days late.";

fn status(loaded: bool, found: bool) -> &'static str {
    match (found, loaded) {
        (true, _) => "found",
        (false, true) => "none_found",
        (false, false) => "not_loaded",
    }
}

fn number(v: Option<f64>) -> String {
    json_number(v)
}

fn list<T>(items: &[T], one: impl Fn(&T) -> String) -> String {
    format!("[{}]", items.iter().map(one).collect::<Vec<_>>().join(","))
}

fn report(r: &CurrentReport) -> String {
    let url = if r.url.starts_with("https://lda.gov/") {
        r.url.clone()
    } else {
        format!("https://lda.gov/filings/public/filing/{}/print/", r.uuid)
    };
    let issues: Vec<String> = r.issues.iter().map(|(_, n)| n.clone()).collect();
    format!(
        "{{\"uuid\":{},\"url\":{},\"filing_type\":{},\"year\":{},\"quarter\":{},\"posted_on\":{},\"registrant\":{},\"client\":{},\"own\":{},\"amount\":{},\"lobbyists\":{},\"covered_positions\":{},\"issues\":{}}}",
        json_string(&r.uuid),
        json_string(&url),
        json_string(&r.filing_type),
        r.year,
        r.quarter,
        json_string(&r.known_on),
        json_string(&r.registrant),
        json_string(&r.client),
        r.is_own(),
        number(r.amount()),
        r.lobbyists,
        r.covered_positions,
        str_array(&issues)
    )
}

fn lobbying(l: &Lobbying) -> String {
    let periods = list(&l.periods, |p| {
        format!(
            "{{\"year\":{},\"quarter\":{},\"read_on\":{}}}",
            p.year,
            p.quarter,
            json_string(&p.read_on)
        )
    });
    let quarters = list(&l.quarters, |q| {
        format!(
            "{{\"year\":{},\"quarter\":{},\"own\":{},\"firms\":{},\"total\":{},\"basis\":{},\"own_reports\":{},\"firm_reports\":{},\"reports_without_amount\":{}}}",
            q.year,
            q.quarter,
            number(q.own),
            number(q.firms),
            number(q.total),
            json_string(q.basis.as_str()),
            q.own_reports,
            q.firm_reports,
            q.reports_without_amount
        )
    });
    let issues = list(&l.issues, |i| {
        format!(
            "{{\"code\":{},\"name\":{},\"reports\":{}}}",
            json_string(&i.code),
            json_string(&i.name),
            i.reports
        )
    });
    let firms = list(&l.firms, |f| {
        format!(
            "{{\"name\":{},\"reports\":{},\"income\":{}}}",
            json_string(&f.name),
            f.reports,
            number(f.income)
        )
    });
    format!(
        "{{\"status\":{},\"periods\":{periods},\"accessed_on\":{},\"quarters\":{quarters},\"issues\":{issues},\"firms\":{firms},\"latest\":{},\"client_names\":{},\"reports_total\":{},\"notice\":{}}}",
        json_string(status(!l.periods.is_empty(), l.reports_total > 0)),
        opt_str(l.accessed_on.as_deref()),
        list(&l.latest, report),
        str_array(&l.client_names),
        l.reports_total,
        json_string(LDA_NOTICE)
    )
}

fn contracts(c: &Contracts) -> String {
    let years = list(&c.years, |y| {
        format!(
            "{{\"fiscal_year\":{},\"amount\":{},\"unfinished\":{}}}",
            y.year,
            number(Some(y.amount)),
            y.unfinished
        )
    });
    let agencies = list(&c.agencies, |(name, amount)| {
        format!(
            "{{\"name\":{},\"amount\":{}}}",
            json_string(name),
            number(Some(*amount))
        )
    });
    let recipients = list(&c.recipients, |r| {
        format!(
            "{{\"name\":{},\"uei\":{},\"level\":{},\"url\":{}}}",
            json_string(&r.name),
            opt_str(r.uei.as_deref()),
            json_string(&r.level),
            json_string(&format!(
                "https://www.usaspending.gov/recipient/{}/latest",
                r.id
            ))
        )
    });
    format!(
        "{{\"status\":{},\"fetched_on\":{},\"years\":{years},\"agencies\":{agencies},\"recipients\":{recipients},\"notice\":{}}}",
        json_string(status(c.loaded, !c.recipients.is_empty())),
        opt_str(c.fetched_on.as_deref()),
        json_string(CONTRACTS_NOTICE)
    )
}

pub(crate) fn washington_json(w: &Washington) -> String {
    format!(
        "{{\"cik\":{},\"note\":{},\"lobbying\":{},\"contracts\":{}}}",
        w.cik,
        json_string(SEPARATE_NOTE),
        lobbying(&w.lobbying),
        w.contracts
            .as_ref()
            .map_or_else(|| "null".to_string(), contracts)
    )
}
