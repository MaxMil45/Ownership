//! JSON for `GET /v1/company/context` (industry, peers, financials as filed,
//! status, 8-K timeline and company-level lists).

use super::json::{opt_str, receipt_json, str_array};
use oe_alerts::render::{json_number, json_string};
use oe_store::{CompanyContext, FinItem};

fn list<T>(items: &[T], f: impl Fn(&T) -> String) -> String {
    items.iter().map(f).collect::<Vec<_>>().join(",")
}

fn fin_item(i: &Option<FinItem>) -> String {
    match i {
        None => "null".into(),
        Some(i) => format!(
            "{{\"concept\":{},\"kind\":{},\"period_start\":{},\"period_end\":{},\"filed\":{},\"value\":{},\"receipt\":{}}}",
            json_string(&i.concept),
            json_string(&i.kind),
            opt_str(i.period_start.as_deref()),
            json_string(&i.period_end),
            json_string(&i.filed),
            json_number(Some(i.value)),
            receipt_json(&i.receipt)
        ),
    }
}

pub(crate) fn context_json(c: &CompanyContext) -> String {
    let industry = match &c.industry {
        None => "null".to_string(),
        Some(i) => format!(
            "{{\"sic\":{},\"description\":{},\"division\":{},\"division_name\":{}}}",
            json_string(&i.sic),
            json_string(&i.description),
            json_string(&i.division),
            json_string(&i.division_name)
        ),
    };
    let peers = list(&c.peers, |p| {
        format!(
            "{{\"cik\":{},\"name\":{},\"ticker\":{},\"managers\":{},\"shares\":{}}}",
            p.cik,
            json_string(&p.name),
            opt_str(p.ticker.as_deref()),
            p.managers.map_or("null".into(), |m| m.to_string()),
            json_number(p.shares)
        )
    });
    let former = list(&c.former_names, |f| {
        format!(
            "{{\"name\":{},\"from\":{},\"to\":{}}}",
            json_string(&f.name),
            opt_str(f.from_on.as_deref()),
            opt_str(f.to_on.as_deref())
        )
    });
    let metrics = list(&c.financials.metrics, |m| {
        format!(
            "{{\"key\":{},\"label\":{},\"latest\":{},\"annual\":{}}}",
            json_string(&m.key),
            json_string(&m.label),
            fin_item(&m.latest),
            fin_item(&m.annual)
        )
    });
    let annual = list(&c.financials.annual, |a| {
        format!(
            "{{\"period_end\":{},\"revenue\":{},\"revenue_concept\":{},\"net_income\":{},\"net_income_concept\":{}}}",
            json_string(&a.period_end),
            json_number(a.revenue),
            opt_str(a.revenue_concept.as_deref()),
            json_number(a.net_income),
            opt_str(a.net_income_concept.as_deref())
        )
    });
    let shares = match &c.financials.shares_outstanding {
        None => "null".to_string(),
        Some(s) => format!(
            "{{\"shares\":{},\"period\":{},\"as_of\":{},\"concept\":{},\"receipt\":{}}}",
            json_number(Some(s.shares)),
            json_string(&s.period),
            json_string(&s.as_of),
            json_string(&s.concept),
            receipt_json(&s.receipt)
        ),
    };
    let status = list(&c.status, |s| {
        format!(
            "{{\"kind\":{},\"label\":{},\"known_on\":{},\"form\":{},\"item\":{},\"receipt\":{}}}",
            json_string(&s.kind),
            json_string(&s.label),
            json_string(&s.known_on),
            json_string(&s.form),
            json_string(&s.item),
            receipt_json(&s.receipt)
        )
    });
    let badge = match &c.badge {
        None => "null".to_string(),
        Some(b) => format!(
            "{{\"kind\":{},\"label\":{},\"known_on\":{},\"receipt\":{}}}",
            json_string(&b.kind),
            json_string(&b.label),
            json_string(&b.known_on),
            receipt_json(&b.receipt)
        ),
    };
    let eight_k = list(&c.eight_k, |e| {
        format!(
            "{{\"form\":{},\"known_on\":{},\"items\":[{}],\"receipt\":{}}}",
            json_string(&e.form),
            json_string(&e.known_on),
            list(&e.items, |i| format!(
                "{{\"item\":{},\"name\":{}}}",
                json_string(&i.item),
                json_string(&i.name)
            )),
            receipt_json(&e.receipt)
        )
    });
    let contests = list(&c.contests, |r| {
        format!(
            "{{\"form\":{},\"known_on\":{},\"filers\":{},\"receipt\":{}}}",
            json_string(&r.form),
            json_string(&r.known_on),
            str_array(&r.filers),
            receipt_json(&r.receipt)
        )
    });
    let form144 = list(&c.form144, |r| {
        format!(
            "{{\"notice_date\":{},\"filed_on\":{},\"seller\":{},\"investor_id\":{},\"relationships\":{},\"classes\":[{}],\"receipt\":{}}}",
            opt_str(r.notice_date.as_deref()),
            json_string(&r.filed_on),
            json_string(&r.seller),
            opt_str(r.investor_id.as_deref()),
            str_array(&r.relationships),
            list(&r.classes, |k| format!(
                "{{\"class_title\":{},\"units\":{},\"market_value\":{}}}",
                json_string(&k.class_title),
                json_number(k.units),
                json_number(k.market_value)
            )),
            receipt_json(&r.receipt)
        )
    });
    let plans = list(&c.plans, |r| {
        format!(
            "{{\"filed_on\":{},\"report_type\":{},\"period_end\":{},\"person\":{},\"title\":{},\"investor_id\":{},\"adopted\":{},\"terminated\":{},\"rule_10b5_1\":{},\"adoption_date\":{},\"termination_date\":{},\"receipt\":{}}}",
            json_string(&r.filed_on),
            opt_str(r.report_type.as_deref()),
            opt_str(r.period_end.as_deref()),
            opt_str(r.person.as_deref()),
            opt_str(r.title.as_deref()),
            opt_str(r.investor_id.as_deref()),
            r.adopted,
            r.terminated,
            r.rule_10b5_1,
            opt_str(r.adoption_date.as_deref()),
            opt_str(r.termination_date.as_deref()),
            receipt_json(&r.receipt)
        )
    });
    format!(
        "{{\"cik\":{},\"industry\":{industry},\"peers\":{{\"basis\":{},\"period\":{},\"total\":{},\"items\":[{peers}]}},\"former_names\":[{former}],\"financials\":{{\"metrics\":[{metrics}],\"annual\":[{annual}],\"shares_outstanding\":{shares}}},\"status\":[{status}],\"badge\":{badge},\"eight_k\":{{\"total\":{},\"filings\":[{eight_k}]}},\"contests\":{{\"total\":{},\"filings\":[{contests}]}},\"form144\":{{\"total\":{},\"notices\":[{form144}]}},\"plans\":{{\"total\":{},\"rows\":[{plans}]}}}}",
        c.cik,
        json_string(&c.peers_basis),
        opt_str(c.peers_period.as_deref()),
        c.peers_total,
        c.eight_k_total,
        c.contests_total,
        c.form144_total,
        c.plans_total
    )
}
