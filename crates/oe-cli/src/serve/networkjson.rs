//! JSON for GET /v1/network, /v1/network/interlocks and /v1/network/leaders.

use super::json::opt_str;
use oe_alerts::render::{json_number, json_string};
use oe_store::{Interlocks, Leaders, Network};

pub(crate) fn network_json(n: &Network) -> String {
    let nodes: Vec<String> = n
        .nodes
        .iter()
        .map(|x| {
            format!(
                "{{\"id\":{},\"kind\":{},\"label\":{},\"ticker\":{},\"cik\":{},\"summary\":{},\"depth\":{},\"more\":{}}}",
                json_string(&x.id),
                json_string(x.kind),
                json_string(&x.label),
                opt_str(x.ticker.as_deref()),
                x.cik.map_or_else(|| "null".to_string(), |c| c.to_string()),
                json_string(&x.summary),
                x.depth,
                x.more.map_or_else(|| "null".to_string(), |m| m.to_string()),
            )
        })
        .collect();
    let edges: Vec<String> = n
        .edges
        .iter()
        .map(|e| {
            format!(
                "{{\"from\":{},\"to\":{},\"kind\":{},\"label\":{},\"why\":{},\"on\":{},\"since\":{},\"accession\":{},\"url\":{},\"weight\":{}}}",
                json_string(&e.from),
                json_string(&e.to),
                json_string(&e.kind),
                json_string(&e.label),
                json_string(&e.why),
                opt_str(e.on.as_deref()),
                opt_str(e.since.as_deref()),
                opt_str(e.accession.as_deref()),
                opt_str(e.url.as_deref()),
                json_number(Some(e.weight)),
            )
        })
        .collect();
    format!(
        "{{\"network\":{{\"center\":{},\"depth\":{},\"all_time\":{},\"as_of\":{},\"period_13f\":{},\"truncated\":{},\"node_limit_hit\":{},\"nodes\":[{}],\"edges\":[{}]}}}}",
        json_string(&n.center),
        n.depth,
        n.all_time,
        json_string(&n.as_of),
        opt_str(n.period_13f.as_deref()),
        n.truncated,
        n.node_limit_hit,
        nodes.join(","),
        edges.join(",")
    )
}

pub(crate) fn interlocks_json(i: &Interlocks) -> String {
    let list: Vec<String> = i
        .interlocks
        .iter()
        .map(|c| {
            let people: Vec<String> = c
                .people
                .iter()
                .map(|p| {
                    format!(
                        "{{\"investor_id\":{},\"name\":{},\"role_here\":{},\"role_there\":{},\"here_on\":{},\"there_on\":{},\"here_accession\":{},\"here_url\":{},\"there_accession\":{},\"there_url\":{}}}",
                        json_string(&p.investor_id),
                        json_string(&p.name),
                        json_string(&p.role_here),
                        json_string(&p.role_there),
                        json_string(&p.here_on),
                        json_string(&p.there_on),
                        json_string(&p.here_accession),
                        json_string(&p.here_url),
                        json_string(&p.there_accession),
                        json_string(&p.there_url),
                    )
                })
                .collect();
            format!(
                "{{\"cik\":{},\"name\":{},\"ticker\":{},\"people\":[{}]}}",
                c.cik,
                json_string(&c.name),
                opt_str(c.ticker.as_deref()),
                people.join(",")
            )
        })
        .collect();
    format!(
        "{{\"interlocks\":{{\"cik\":{},\"name\":{},\"ticker\":{},\"as_of\":{},\"board_people\":{},\"companies\":[{}]}}}}",
        i.cik,
        json_string(&i.name),
        opt_str(i.ticker.as_deref()),
        json_string(&i.as_of),
        i.board_people,
        list.join(",")
    )
}

pub(crate) fn leaders_json(l: &Leaders) -> String {
    let people: Vec<String> = l
        .people
        .iter()
        .map(|p| {
            let cs: Vec<String> = p
                .companies
                .iter()
                .map(|c| {
                    format!(
                        "{{\"cik\":{},\"name\":{},\"ticker\":{},\"role\":{},\"on\":{}}}",
                        c.cik,
                        json_string(&c.name),
                        opt_str(c.ticker.as_deref()),
                        json_string(&c.role),
                        json_string(&c.on)
                    )
                })
                .collect();
            format!(
                "{{\"investor_id\":{},\"name\":{},\"companies_total\":{},\"companies\":[{}]}}",
                json_string(&p.investor_id),
                json_string(&p.name),
                p.companies_total,
                cs.join(",")
            )
        })
        .collect();
    let companies: Vec<String> = l
        .companies
        .iter()
        .map(|c| {
            format!(
                "{{\"cik\":{},\"name\":{},\"ticker\":{},\"connected\":{},\"shared_people\":{}}}",
                c.cik,
                json_string(&c.name),
                opt_str(c.ticker.as_deref()),
                c.connected,
                c.shared_people
            )
        })
        .collect();
    format!(
        "{{\"leaders\":{{\"as_of\":{},\"multi_board_people\":{},\"people\":[{}],\"companies\":[{}]}}}}",
        json_string(&l.as_of),
        l.multi_board_people,
        people.join(","),
        companies.join(",")
    )
}
