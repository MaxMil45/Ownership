//! JSON for the `/v1/votes/*` endpoints (ADR 0021): how funds and 13F
//! managers voted, as filed. Funds and managers are separate figures.

use super::json::{opt_str, str_array};
use oe_alerts::render::json_string;
use oe_store::npx::{
    CompanyVotes, FilerVote, FilerVotes, Group, Matter, MatterVotes, Meeting, SeasonCoverage,
    Tally, Voter,
};

/// What every answer says about where the figures come from.
pub(crate) const VOTES_NOTE: &str = "Votes as filed on Form N-PX from the 2024 season on, only for companies matched to the SEC's list and only from the filings loaded. Funds report every vote; institutional managers report only say-on-pay votes, and the two are never added. Categories and wordings are the filers' own.";

fn list<T>(items: &[T], one: impl Fn(&T) -> String) -> String {
    format!("[{}]", items.iter().map(one).collect::<Vec<_>>().join(","))
}

fn num(x: f64) -> String {
    if x.is_finite() {
        x.to_string()
    } else {
        "0".into()
    }
}

fn opt_bool(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "true",
        Some(false) => "false",
        None => "null",
    }
}

/// `counts` false for a group of matters, whose report counts cannot be added.
fn tally(t: &Tally, counts: bool) -> String {
    let n = |v: i32| {
        if counts {
            v.to_string()
        } else {
            "null".into()
        }
    };
    format!(
        "{{\"reports\":{},\"reports_against\":{},\"reports_against_mgmt\":{},\"for\":{},\"against\":{},\"abstain\":{},\"withhold\":{},\"other\":{},\"with_mgmt\":{},\"against_mgmt\":{}}}",
        n(t.reports),
        n(t.reports_against),
        n(t.reports_against_mgmt),
        num(t.for_),
        num(t.against),
        num(t.abstain),
        num(t.withhold),
        num(t.other),
        num(t.with_mgmt),
        num(t.against_mgmt)
    )
}

fn some_tally(t: &Option<Tally>) -> String {
    t.as_ref().map_or_else(|| "null".into(), |t| tally(t, true))
}

fn matter(m: &Matter) -> String {
    let categories: Vec<String> = m.categories.iter().map(|c| c.to_string()).collect();
    format!(
        "{{\"matter_id\":{},\"wording\":{},\"categories\":{},\"by_holder\":{},\"group\":{},\"funds\":{},\"managers\":{}}}",
        m.matter_no,
        json_string(&m.wording),
        str_array(&categories),
        opt_bool(m.by_holder),
        json_string(m.group),
        some_tally(&m.funds),
        some_tally(&m.managers)
    )
}

fn group(g: &Group) -> String {
    format!(
        "{{\"group\":{},\"matters\":{},\"funds\":{},\"managers\":{}}}",
        json_string(g.group),
        g.matters,
        tally(&g.funds, false),
        tally(&g.managers, false)
    )
}

fn meeting(m: &Meeting) -> String {
    format!(
        "{{\"date\":{},\"fund_reports\":{},\"manager_reports\":{},\"groups\":{},\"matters\":{},\"matters_total\":{}}}",
        json_string(&m.date),
        m.fund_reports,
        m.manager_reports,
        list(&m.groups, group),
        list(&m.matters, matter),
        m.matters_total
    )
}

fn season(s: &SeasonCoverage) -> String {
    format!(
        "{{\"season\":{},\"fund_reports\":{},\"manager_reports\":{},\"last_filed\":{}}}",
        s.season,
        s.fund_reports,
        s.manager_reports,
        json_string(&s.last_filed)
    )
}

fn ints(v: &[i32]) -> String {
    list(v, |x| x.to_string())
}

pub(crate) fn company_votes_json(v: &CompanyVotes, coverage: &[SeasonCoverage]) -> String {
    format!(
        "{{\"cik\":{},\"name\":{},\"note\":{},\"coverage\":{},\"seasons\":{},\"season\":{},\"meetings\":{}}}",
        v.cik,
        opt_str(v.name.as_deref()),
        json_string(VOTES_NOTE),
        list(coverage, season),
        ints(&v.seasons),
        v.season.map_or_else(|| "null".into(), |s| s.to_string()),
        list(&v.meetings, meeting)
    )
}

fn voter(v: &Voter) -> String {
    format!(
        "{{\"filer_cik\":{},\"filer_name\":{},\"kind\":{},\"series_id\":{},\"series_name\":{},\"for\":{},\"against\":{},\"abstain\":{},\"withhold\":{},\"other\":{},\"against_mgmt\":{},\"with_mgmt\":{},\"mgmt_unknown\":{},\"known_on\":{},\"url\":{}}}",
        v.filer_cik,
        json_string(&v.filer_name),
        json_string(&v.kind),
        opt_str(v.series_id.as_deref()),
        opt_str(v.series_name.as_deref()),
        num(v.for_),
        num(v.against),
        num(v.abstain),
        num(v.withhold),
        num(v.other),
        num(v.against_mgmt),
        num(v.with_mgmt),
        v.mgmt_unknown,
        json_string(&v.known_on),
        json_string(&v.url)
    )
}

pub(crate) fn matter_votes_json(m: &MatterVotes) -> String {
    format!(
        "{{\"matter_id\":{},\"cik\":{},\"name\":{},\"meeting_date\":{},\"wording\":{},\"note\":{},\"voters_total\":{},\"voters\":{}}}",
        m.matter_no,
        m.cik,
        opt_str(m.name.as_deref()),
        json_string(&m.meeting_date),
        json_string(&m.wording),
        json_string(VOTES_NOTE),
        m.voters_total,
        list(&m.voters, voter)
    )
}

fn filer_vote(v: &FilerVote) -> String {
    format!(
        "{{\"matter_id\":{},\"cik\":{},\"name\":{},\"date\":{},\"wording\":{},\"for\":{},\"against\":{},\"abstain\":{},\"withhold\":{},\"other\":{},\"against_mgmt\":{},\"with_mgmt\":{}}}",
        v.matter_no,
        v.cik,
        opt_str(v.name.as_deref()),
        json_string(&v.date),
        json_string(&v.wording),
        num(v.for_),
        num(v.against),
        num(v.abstain),
        num(v.withhold),
        num(v.other),
        num(v.against_mgmt),
        num(v.with_mgmt)
    )
}

pub(crate) fn filer_votes_json(v: &FilerVotes) -> String {
    let meetings = list(&v.meetings, |m| {
        format!(
            "{{\"cik\":{},\"name\":{},\"ticker\":{},\"date\":{},\"matters\":{},\"against_mgmt_matters\":{}}}",
            m.cik,
            opt_str(m.name.as_deref()),
            opt_str(m.ticker.as_deref()),
            json_string(&m.date),
            m.matters,
            m.against_mgmt_matters
        )
    });
    let filings = list(&v.filings, |f| {
        format!(
            "{{\"url\":{},\"filed_on\":{},\"amendment\":{},\"mgmt_unknown\":{}}}",
            json_string(&f.url),
            json_string(&f.filed_on),
            f.amendment,
            f.mgmt_unknown
        )
    });
    format!(
        "{{\"filer_cik\":{},\"filer_name\":{},\"kind\":{},\"series_id\":{},\"series_name\":{},\"note\":{},\"seasons\":{},\"season\":{},\"meetings_total\":{},\"matters_total\":{},\"against_mgmt_total\":{},\"meetings\":{},\"against_mgmt\":{},\"company\":{},\"filings\":{}}}",
        v.filer_cik,
        json_string(&v.filer_name),
        json_string(&v.kind),
        opt_str(v.series_id.as_deref()),
        opt_str(v.series_name.as_deref()),
        json_string(VOTES_NOTE),
        ints(&v.seasons),
        v.season,
        v.meetings_total,
        v.matters_total,
        v.against_mgmt_total,
        meetings,
        list(&v.against_mgmt, filer_vote),
        list(&v.company, filer_vote),
        filings
    )
}
