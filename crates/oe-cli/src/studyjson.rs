//! The studies for `oe serve`: each study's spec in sections, its latest
//! stored run and figures, a page of its cases with receipt links, and the
//! two CSV downloads. Receipts and statuses only; no prices or returns.

use oe_alerts::render::{json_number, json_string};
use oe_store::{
    Figure, FigureKind, Range, StudyDef, StudyRun, METHOD, METHOD_V2, METHOD_V3, METHOD_V4, STUDIES,
};

/// A spec or method text as `(title, text)` sections: the lines before the
/// first `## ` heading carry the header, which the app shows from the
/// study's own fields.
fn sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.replace('\r', "").lines().skip(1) {
        if let Some(t) = line.strip_prefix("## ") {
            out.push((t.trim().to_string(), String::new()));
        } else if let Some((_, body)) = out.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    for (_, body) in &mut out {
        *body = body.trim().to_string();
    }
    out
}

fn sections_json(text: &str) -> String {
    let items: Vec<String> = sections(text)
        .iter()
        .map(|(t, b)| {
            format!(
                "{{\"title\":{},\"text\":{}}}",
                json_string(t),
                json_string(b)
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn range_json(r: Option<Range>) -> String {
    r.map_or("null".to_string(), |r| {
        format!(
            "[{},{},{},{}]",
            json_number(Some(r.lo)),
            json_number(Some(r.hi)),
            json_number(Some(r.adj_lo)),
            json_number(Some(r.adj_hi))
        )
    })
}

fn figure_json(f: &Figure, two_way: bool) -> String {
    let c = f.counts;
    format!(
        "{{\"scenario\":{},\"kind\":\"{}\",\"grp\":{},\"horizon\":{},\"population\":{},\"no_series\":{},\"not_in_file\":{},\"series_mismatch\":{},\"series_unchecked\":{},\"no_ticker\":{},\"no_entry\":{},\"too_recent\":{},\"ended\":{},\"delisted\":{},\"measured\":{},\"no_cell\":{},\"median_m\":{},\"m\":{},\"share_beat\":{},\"share\":{},\"median_x\":{},\"median_r\":{},\"median_sector_m\":{},\"sector_n\":{},\"ended_median_r63\":{},\"ended_r63_n\":{},\"clusters\":{},\"top_cluster_share\":{},\"finding\":{},\"concentrated\":{}}}",
        f.scenario.as_deref().map_or("null".to_string(), json_string),
        if f.kind == FigureKind::Group { "group" } else { "contrast" },
        json_string(&f.grp),
        f.horizon,
        c.population,
        c.no_series,
        c.not_in_file,
        c.series_mismatch,
        c.series_unchecked,
        c.no_ticker,
        c.no_entry,
        c.too_recent,
        c.ended,
        c.delisted,
        c.measured,
        c.no_cell,
        json_number(f.median_m),
        range_json(f.m_range),
        json_number(f.share_beat),
        range_json(f.share_range),
        json_number(f.median_x),
        json_number(f.median_r),
        json_number(f.median_sector_m),
        f.sector_n,
        json_number(f.ended_median_r63),
        f.ended_r63_n,
        if two_way { f.clusters.to_string() } else { "null".to_string() },
        if two_way { json_number(f.top_cluster_share) } else { "null".to_string() },
        f.is_finding(two_way),
        f.is_concentrated(two_way),
    )
}

pub(crate) fn run_json(def: &StudyDef, run: &StudyRun) -> String {
    let figure = |f: &Figure| figure_json(f, def.two_way());
    let figures: Vec<String> = run
        .figures
        .iter()
        .filter(|f| f.scenario.is_none())
        .map(figure)
        .collect();
    let sensitivity: Vec<String> = run
        .figures
        .iter()
        .filter(|f| f.scenario.is_some())
        .map(figure)
        .collect();
    format!(
        "{{\"run_id\":{},\"spec_matches\":{},\"spec_sha256\":{},\"ledger_date\":{},\"price_end\":{},\"run_at\":{},\"draws\":{},\"seed\":{},\"seconds\":{},\"survivors_only\":{},\"figures\":[{}],\"sensitivity\":[{}]}}",
        run.run_id,
        run.spec_sha256 == def.spec_sha256(),
        json_string(&run.spec_sha256),
        run.ledger_date
            .as_deref()
            .map_or("null".to_string(), json_string),
        json_string(&run.price_end),
        json_string(&run.run_at),
        run.draws,
        run.seed,
        json_number(Some(run.seconds)),
        run.survivors_only,
        figures.join(","),
        sensitivity.join(",")
    )
}

/// `GET /v1/studies`
pub fn studies_json(client: &mut oe_store::Client) -> Result<String, oe_store::StoreError> {
    let mut items = Vec::new();
    for def in STUDIES {
        let run = oe_store::latest_run(client, &def.id())?;
        let groups: Vec<String> = def.groups.iter().map(|g| json_string(g)).collect();
        let contrasts: Vec<String> = def
            .contrasts
            .iter()
            .map(|(a, b)| format!("[{},{}]", json_string(a), json_string(b)))
            .collect();
        items.push(format!(
            "{{\"id\":{},\"name\":{},\"version\":{},\"method\":{},\"cluster\":{},\"comparisons\":{},\"groups\":[{}],\"contrasts\":[{}],\"sections\":{},\"run\":{}}}",
            json_string(&def.id()),
            json_string(def.name),
            def.version,
            json_string(def.method),
            def.cluster.map_or("null".to_string(), json_string),
            def.comparisons(),
            groups.join(","),
            contrasts.join(","),
            sections_json(def.spec),
            run.as_ref()
                .map_or("null".to_string(), |r| run_json(def, r)),
        ));
    }
    let methods = [
        (METHOD, oe_store::study::METHOD_SPEC),
        (METHOD_V2, oe_store::study::METHOD_V2_SPEC),
        (METHOD_V3, oe_store::study::METHOD_V3_SPEC),
        (METHOD_V4, oe_store::study::METHOD_V4_SPEC),
    ]
    .iter()
    .map(|(id, text)| {
        format!(
            "{{\"id\":{},\"sections\":{}}}",
            json_string(id),
            sections_json(text)
        )
    })
    .collect::<Vec<_>>();
    Ok(format!(
        "{{\"studies\":[{}],\"methods\":[{}]}}",
        items.join(","),
        methods.join(",")
    ))
}

/// `GET /v1/studies/cases`
pub fn cases_json(
    client: &mut oe_store::Client,
    id: &str,
    group: Option<&str>,
    status: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<String, oe_store::StoreError> {
    let page = oe_store::study_cases(client, id, group, status, limit, offset)?;
    let rows: Vec<String> = page
        .rows
        .iter()
        .map(|r| {
            let c = &r.record;
            format!(
                "{{\"group\":{},\"kind\":{},\"ref\":{},\"issuer_cik\":{},\"issuer_name\":{},\"known_on\":{},\"entry_day\":{},\"status\":\"{}\",\"size_band\":{},\"receipt\":{},\"url\":{},\"cluster\":{}}}",
                json_string(&c.grp),
                json_string(&c.kind),
                json_string(&c.reference),
                c.issuer_cik.map_or("null".to_string(), |v| v.to_string()),
                r.issuer_name.as_deref().map_or("null".to_string(), json_string),
                json_string(&c.known_on),
                c.entry_day.as_deref().map_or("null".to_string(), json_string),
                c.status.as_str(),
                c.size_band.as_deref().map_or("null".to_string(), json_string),
                c.receipt.as_deref().map_or("null".to_string(), json_string),
                r.url.as_deref().map_or("null".to_string(), json_string),
                c.cluster.as_deref().map_or("null".to_string(), json_string),
            )
        })
        .collect();
    Ok(format!(
        "{{\"total\":{},\"limit\":{},\"offset\":{},\"cases\":[{}]}}",
        page.total,
        limit,
        offset,
        rows.join(",")
    ))
}

/// `GET /v1/studies/figures.csv` and `cases.csv`: the same text `oe study`
/// writes to `data/studies/`.
pub fn csv(
    client: &mut oe_store::Client,
    id: &str,
    cases: bool,
) -> Result<Option<String>, oe_store::StoreError> {
    let Some(mut run) = oe_store::latest_run(client, id)? else {
        return Ok(None);
    };
    if cases {
        run.cases = oe_store::all_cases(client, id)?;
        Ok(Some(crate::studycmd::cases_csv(&run)))
    } else {
        Ok(Some(crate::studycmd::figures_csv(&run)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_split_into_sections() {
        let s = sections(
            "# Study `a@1`\n\n**Method:** x\n\n## Question\n\nWhat?\n\n## Groups\n\n| a |\n",
        );
        assert_eq!(s.len(), 2);
        assert_eq!(s[0], ("Question".into(), "What?".into()));
        assert_eq!(s[1].0, "Groups");
        for d in STUDIES {
            let secs = sections(d.spec);
            assert!(secs.iter().any(|(t, _)| t == "Question"), "{}", d.id());
            assert!(
                secs.iter().any(|(t, _)| t.starts_with("Expected")),
                "{}",
                d.id()
            );
        }
    }
}
