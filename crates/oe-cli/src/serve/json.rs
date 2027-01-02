//! Hand-written JSON serializers for the local HTTP API.

use oe_alerts::render::{json_number, json_string};
use oe_store::{Lookup, PersonCard, Receipt};

pub(crate) fn opt_str(v: Option<&str>) -> String {
    v.map_or_else(|| "null".to_string(), json_string)
}

pub(crate) fn review_json(page: &oe_store::ReviewPage) -> String {
    let rules: Vec<String> = page
        .by_rule
        .iter()
        .map(|(r, n)| format!("{{\"rule\":{},\"open\":{n}}}", json_string(r)))
        .collect();
    let items: Vec<String> = page
        .items
        .iter()
        .map(|i| {
            let candidates: Vec<String> = i
                .candidates
                .iter()
                .map(|c| {
                    format!(
                        "{{\"investor_id\":{},\"anchor\":{},\"name\":{},\"kind\":{},\"filings\":{},\"first_on\":{},\"last_on\":{},\"detail\":{}}}",
                        json_string(&c.investor_id),
                        json_string(&c.anchor),
                        json_string(&c.display_name),
                        json_string(&c.kind),
                        c.filings,
                        opt_str(c.first_on.as_deref()),
                        opt_str(c.last_on.as_deref()),
                        opt_str(c.detail.as_deref())
                    )
                })
                .collect();
            format!(
                "{{\"id\":{},\"rule\":{},\"identity\":{},\"subject\":{},\"context\":{},\"note\":{},\"accession\":{},\"url\":{},\"candidates\":[{}]}}",
                i.item_id,
                json_string(&i.rule_id),
                json_string(&i.identity_key),
                json_string(&i.subject),
                json_string(&i.context),
                json_string(&i.note),
                opt_str(i.evidence_accession.as_deref()),
                opt_str(i.evidence_url.as_deref()),
                candidates.join(",")
            )
        })
        .collect();
    let history: Vec<String> = page
        .history
        .iter()
        .map(|d| {
            format!(
                "{{\"action\":{},\"identity_a\":{},\"name_a\":{},\"identity_b\":{},\"name_b\":{},\"proof\":{},\"proof_url\":{},\"reviewer\":{},\"decided_on\":{},\"note\":{},\"applied\":{},\"outcome\":{}}}",
                json_string(&d.action),
                json_string(&d.identity_a),
                json_string(&d.name_a),
                json_string(&d.identity_b),
                json_string(&d.name_b),
                json_string(&d.proof),
                opt_str(d.proof_url.as_deref()),
                json_string(&d.reviewer),
                json_string(&d.decided_on),
                json_string(&d.note),
                d.applied,
                json_string(&d.outcome)
            )
        })
        .collect();
    format!(
        "{{\"total\":{},\"rules\":[{}],\"built_at\":{},\"corrections_applied\":{},\"items\":[{}],\"history_total\":{},\"history\":[{}]}}",
        page.total,
        rules.join(","),
        opt_str(page.built_at.as_deref()),
        page.corrections_applied,
        items.join(","),
        page.history_total,
        history.join(",")
    )
}

pub(crate) fn notices_json(n: &oe_store::InvestorNotices) -> String {
    let f144: Vec<String> = n
        .form144
        .iter()
        .map(|i| {
            format!(
                "{{\"accession\":{},\"url\":{},\"company_cik\":{},\"company\":{},\"ticker\":{},\"notice_date\":{},\"filed_on\":{},\"class_title\":{},\"units\":{},\"market_value\":{},\"classes\":[{}],\"plan_adoption_dates\":{},\"relationships\":{}}}",
                json_string(&i.accession),
                json_string(&i.url),
                i.company_cik,
                json_string(&i.company_name),
                opt_str(i.ticker.as_deref()),
                opt_str(i.notice_date.as_deref()),
                opt_str(i.filed_on.as_deref()),
                opt_str(i.class_title.as_deref()),
                json_number(i.units),
                json_number(i.market_value),
                i.classes
                    .iter()
                    .map(|c| format!(
                        "{{\"class_title\":{},\"units\":{},\"market_value\":{}}}",
                        json_string(&c.class_title),
                        json_number(c.units),
                        json_number(c.market_value)
                    ))
                    .collect::<Vec<_>>()
                    .join(","),
                str_array(&i.plan_adoption_dates),
                str_array(&i.relationships)
            )
        })
        .collect();
    let plans: Vec<String> = n
        .plans
        .iter()
        .map(|i| {
            format!(
                "{{\"accession\":{},\"url\":{},\"company_cik\":{},\"company\":{},\"ticker\":{},\"report_type\":{},\"period_end\":{},\"filed_on\":{},\"title\":{},\"adopted\":{},\"terminated\":{},\"rule_10b5_1\":{},\"adoption_date\":{},\"termination_date\":{},\"securities_amount\":{},\"duration_days\":{}}}",
                json_string(&i.accession),
                json_string(&i.url),
                i.company_cik,
                json_string(&i.company_name),
                opt_str(i.ticker.as_deref()),
                opt_str(i.report_type.as_deref()),
                opt_str(i.period_end.as_deref()),
                opt_str(i.filed_on.as_deref()),
                opt_str(i.title.as_deref()),
                i.adopted,
                i.terminated,
                i.rule_10b5_1,
                opt_str(i.adoption_date.as_deref()),
                opt_str(i.termination_date.as_deref()),
                json_number(i.securities_amount),
                i.duration_days.map_or("null".to_string(), |d| d.to_string())
            )
        })
        .collect();
    format!(
        "{{\"form144_total\":{},\"form144\":[{}],\"plans_total\":{},\"plans\":[{}]}}",
        n.form144_total,
        f144.join(","),
        n.plans_total,
        plans.join(",")
    )
}

pub(crate) fn investor_json(v: &oe_store::InvestorView) -> String {
    let links: Vec<String> = v
        .links
        .iter()
        .map(|l| {
            format!(
                "{{\"identity\":{},\"rule\":{},\"tier\":{},\"evidence_url\":{},\"evidence_accession\":{},\"known_on\":{},\"note\":{}}}",
                json_string(&l.identity_key),
                json_string(&l.rule_id),
                json_string(&l.tier),
                opt_str(l.evidence_url.as_deref()),
                opt_str(l.evidence_accession.as_deref()),
                opt_str(l.known_on.as_deref()),
                json_string(&l.note)
            )
        })
        .collect();
    let ids: Vec<String> = v
        .identities
        .iter()
        .map(|(k, kinds)| {
            format!(
                "{{\"key\":{},\"kinds\":{}}}",
                json_string(k),
                json_string(kinds)
            )
        })
        .collect();
    let names: Vec<String> = v
        .aliases
        .iter()
        .map(|(n, s, f, t)| {
            format!(
                "{{\"name\":{},\"source\":{},\"from\":{},\"to\":{}}}",
                json_string(n),
                json_string(s),
                opt_str(f.as_deref()),
                opt_str(t.as_deref())
            )
        })
        .collect();
    let rels: Vec<String> = v
        .relationships
        .iter()
        .map(|r| {
            format!(
                "{{\"id\":{},\"name\":{},\"kind\":{},\"rule\":{},\"evidence_accession\":{},\"evidence_url\":{},\"filings\":{},\"first_on\":{},\"last_on\":{},\"other_is_parent\":{}}}",
                json_string(&r.other_id),
                json_string(&r.other_name),
                json_string(&r.kind),
                json_string(&r.rule_id),
                json_string(&r.evidence_accession),
                opt_str(r.evidence_url.as_deref()),
                r.filings,
                opt_str(r.first_on.as_deref()),
                opt_str(r.last_on.as_deref()),
                r.other_is_parent
                    .map_or("null".to_string(), |b| b.to_string())
            )
        })
        .collect();
    format!(
        "{{\"investor\":{{\"id\":{},\"redirected_from\":{},\"kind\":{},\"kind_by\":{},\"name\":{},\"first_on\":{},\"last_on\":{},\"filings\":{},\"identities\":[{}],\"links\":[{}],\"aliases\":[{}],\"relationships\":[{}]}}}}",
        json_string(&v.investor_id),
        opt_str(v.redirected_from.as_deref()),
        json_string(&v.kind),
        json_string(&v.kind_by),
        json_string(&v.display_name),
        opt_str(v.first_on.as_deref()),
        opt_str(v.last_on.as_deref()),
        v.filings,
        ids.join(","),
        links.join(","),
        names.join(","),
        rels.join(",")
    )
}

pub(crate) fn str_array(v: &[String]) -> String {
    let items: Vec<String> = v.iter().map(|s| json_string(s)).collect();
    format!("[{}]", items.join(","))
}

pub(crate) fn receipt_json(r: &Receipt) -> String {
    format!(
        "{{\"accession\":{},\"url\":{},\"known_on\":{},\"filing_date_only\":{}}}",
        json_string(&r.accession),
        json_string(&r.url),
        json_string(&r.known_on),
        r.filing_date_only
    )
}

pub(crate) fn card_json(c: &PersonCard) -> String {
    let roles: Vec<String> = c
        .roles
        .iter()
        .map(|r| {
            format!(
                "{{\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"director\":{},\"officer\":{},\"ten_percent_owner\":{},\"other\":{},\"titles\":{},\"first_on\":{},\"last_on\":{},\"filings\":{}}}",
                r.issuer_cik,
                json_string(&r.issuer_name),
                opt_str(r.ticker.as_deref()),
                r.director,
                r.officer,
                r.ten_percent_owner,
                r.other,
                str_array(&r.titles),
                json_string(&r.first_on),
                json_string(&r.last_on),
                r.filings
            )
        })
        .collect();
    let trades: Vec<String> = c
        .trades
        .iter()
        .map(|t| {
            let value = match (t.shares, t.price) {
                (Some(s), Some(p)) if oe_core::plausible_amounts(Some(p), Some(s * p)) => {
                    Some(s * p)
                }
                _ => None,
            };
            format!(
                "{{\"transaction_date\":{},\"code\":{},\"shares\":{},\"price\":{},\"value\":{},\"issuer_name\":{},\"ticker\":{},\"receipt\":{}}}",
                json_string(&t.transaction_date),
                json_string(&t.code),
                json_number(t.shares),
                json_number(t.price),
                json_number(value),
                json_string(&t.issuer_name),
                opt_str(t.ticker.as_deref()),
                receipt_json(&t.receipt)
            )
        })
        .collect();
    let holdings: Vec<String> = c
        .holdings
        .iter()
        .map(|h| {
            format!(
                "{{\"issuer_cik\":{},\"issuer_name\":{},\"class_title\":{},\"submission_type\":{},\"percent\":{},\"receipt\":{}}}",
                h.issuer_cik,
                json_string(&h.issuer_name),
                json_string(&h.class_title),
                json_string(&h.submission_type),
                json_number(h.percent),
                receipt_json(&h.receipt)
            )
        })
        .collect();
    let contests: Vec<String> = c
        .contests
        .iter()
        .map(|k| {
            format!(
                "{{\"subject_name\":{},\"form\":{},\"receipt\":{}}}",
                json_string(&k.subject_name),
                json_string(&k.form),
                receipt_json(&k.receipt)
            )
        })
        .collect();
    let official = match &c.official {
        None => "null".to_string(),
        Some(o) => {
            let committees: Vec<String> = o
                .committees
                .iter()
                .map(|(name, title, as_of)| {
                    format!(
                        "{{\"name\":{},\"title\":{},\"as_of\":{}}}",
                        json_string(name),
                        opt_str(title.as_deref()),
                        json_string(as_of)
                    )
                })
                .collect();
            let recent: Vec<String> = o
                .recent
                .iter()
                .map(|(filed, doc, scanned, url)| {
                    format!(
                        "{{\"filed_on\":{},\"doc_id\":{},\"scanned\":{scanned},\"url\":{}}}",
                        json_string(filed),
                        json_string(doc),
                        json_string(url)
                    )
                })
                .collect();
            format!(
                "{{\"bioguide\":{},\"name\":{},\"terms\":{},\"committees\":[{}],\"reports\":{},\"scanned_reports\":{},\"first_filed\":{},\"last_filed\":{},\"recent_reports\":[{}],\"use_limits\":{}}}",
                json_string(&o.bioguide),
                json_string(&o.name),
                str_array(&o.terms),
                committees.join(","),
                o.reports,
                o.scanned_reports,
                opt_str(o.first_filed.as_deref()),
                opt_str(o.last_filed.as_deref()),
                recent.join(","),
                json_string(
                    "House financial disclosure reports may not be used commercially (5 U.S.C. 13107)."
                )
            )
        }
    };
    let rel_summary = c.relationships.as_ref().map_or_else(
        || "null".to_string(),
        |r| {
            format!(
                "{{\"total\":{},\"reports_for\":{},\"reported_by\":{},\"group_member\":{},\"joint_filer\":{},\"co_reporter\":{},\"parent_name\":{}}}",
                r.total,
                r.reports_for,
                r.reported_by,
                r.group_member,
                r.joint_filer,
                r.co_reporter,
                opt_str(r.parent_name.as_deref())
            )
        },
    );
    let shown_keys = &c.linked_keys[..c.linked_keys.len().min(oe_store::MAX_LINKED_KEYS)];
    format!(
        "{{\"key\":{},\"investor_id\":{},\"investor_kind\":{},\"redirected_from\":{},\"linked_keys\":{},\"linked_total\":{},\"display_name\":{},\"kinds\":{},\"other_names\":{},\"filings\":{},\"first_on\":{},\"last_on\":{},\"exact\":{},\"roles\":[{}],\"trades\":[{}],\"holdings\":[{}],\"contests\":[{}],\"official\":{},\"fund\":{},\"relationships\":{}}}",
        json_string(&c.key),
        opt_str(c.investor_id.as_deref()),
        opt_str(c.investor_kind.as_deref()),
        opt_str(c.redirected_from.as_deref()),
        str_array(shown_keys),
        c.linked_total,
        json_string(&c.display_name),
        str_array(&c.kinds),
        str_array(&c.other_names),
        c.filings,
        opt_str(c.first_on.as_deref()),
        opt_str(c.last_on.as_deref()),
        c.exact,
        roles.join(","),
        trades.join(","),
        holdings.join(","),
        contests.join(","),
        official,
        c.fund.as_ref().map_or_else(
            || "null".to_string(),
            |f| format!(
                "{{\"cik\":{},\"latest_period\":{},\"latest_filed_on\":{},\"positions\":{},\"value_usd\":{}}}",
                f.filer_cik,
                json_string(&f.latest_period),
                json_string(&f.latest_filed_on),
                f.positions,
                json_number(Some(f.value_usd))
            )
        ),
        rel_summary
    )
}

/// The answer of `POST /v1/match`: one entry per name or ticker that has
/// exactly one clear match.
pub fn match_json(m: &oe_store::PageMatches) -> String {
    let people: Vec<String> = m
        .people
        .iter()
        .map(|(text, card)| {
            format!(
                "{{\"text\":{},\"card\":{}}}",
                json_string(text),
                card_json(card)
            )
        })
        .collect();
    let companies: Vec<String> = m
        .companies
        .iter()
        .map(|c| {
            format!(
                "{{\"ticker\":{},\"cik\":{},\"name\":{}}}",
                json_string(&c.ticker),
                c.cik,
                json_string(&c.name)
            )
        })
        .collect();
    format!(
        "{{\"people\":[{}],\"companies\":[{}]}}",
        people.join(","),
        companies.join(",")
    )
}

/// The answer of `POST /v1/watchlist/new`.
pub fn watch_news_json(n: &oe_store::WatchNews) -> String {
    let strings =
        |v: &mut dyn Iterator<Item = &str>| v.map(json_string).collect::<Vec<_>>().join(",");
    let filing = |f: &oe_store::NewFiling| {
        let trades: Vec<String> = f
            .trades
            .iter()
            .map(|t| {
                format!(
                    "{{\"code\":{},\"derivative\":{},\"acquired_disposed\":{},\"rows\":{},\"shares\":{},\"price_min\":{},\"price_max\":{},\"price_missing\":{},\"first_trade\":{},\"last_trade\":{}}}",
                    json_string(&t.code),
                    t.derivative,
                    opt_str(t.acquired_disposed.as_deref()),
                    t.rows,
                    opt_num(t.shares),
                    opt_num(t.price_min),
                    opt_num(t.price_max),
                    t.price_missing,
                    json_string(&t.first_trade),
                    json_string(&t.last_trade),
                )
            })
            .collect();
        let notices: Vec<String> = f
            .notices
            .iter()
            .map(|c| {
                format!(
                    "{{\"class_title\":{},\"units\":{}}}",
                    json_string(&c.class_title),
                    opt_num(c.units)
                )
            })
            .collect();
        let house: Vec<String> = f
            .house
            .iter()
            .map(|t| {
                format!(
                    "{{\"tx_type\":{},\"asset\":{},\"amount\":{},\"tx_date\":{},\"owner\":{}}}",
                    json_string(&t.tx_type),
                    json_string(&t.asset),
                    json_string(&t.amount),
                    opt_str(t.tx_date.as_deref()),
                    opt_str(t.owner.as_deref()),
                )
            })
            .collect();
        format!(
            "{{\"id\":{},\"kind\":{},\"form\":{},\"amendment\":{},\"public_on\":{},\"filing_date_only\":{},\"url\":{},\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"who\":[{}],\"trades\":[{}],\"notices\":[{}],\"percent\":{},\"shares\":{},\"house\":[{}],\"read\":{}}}",
            json_string(&f.id),
            json_string(f.kind),
            json_string(&f.form),
            f.amendment,
            json_string(&f.public_on),
            f.filing_date_only,
            json_string(&f.url),
            f.issuer_cik.map_or("null".to_string(), |c| c.to_string()),
            opt_str(f.issuer_name.as_deref()),
            opt_str(f.ticker.as_deref()),
            strings(&mut f.who.iter().map(String::as_str)),
            trades.join(","),
            notices.join(","),
            opt_num(f.percent),
            opt_num(f.shares),
            house.join(","),
            f.read,
        )
    };
    let items: Vec<String> = n
        .items
        .iter()
        .map(|i| {
            format!(
                "{{\"key\":{},\"checked\":[{}],\"problem\":{},\"files_13f\":{},\"any_loaded\":{},\"first_look\":{},\"total\":{},\"rows\":[{}],\"recent\":[{}],\"markable\":{}}}",
                json_string(&i.key),
                strings(&mut i.checked.iter().copied()),
                opt_str(i.problem),
                i.files_13f,
                i.any_loaded,
                i.first_look,
                i.total,
                i.rows.iter().map(filing).collect::<Vec<_>>().join(","),
                strings(&mut i.recent.iter().map(String::as_str)),
                i.markable,
            )
        })
        .collect();
    format!(
        "{{\"read_at\":{},\"newest\":{{\"ownership\":{},\"form144\":{},\"schedule13\":{},\"contest\":{},\"house\":{}}},\"items\":[{}]}}",
        json_string(&n.read_at),
        opt_str(n.newest.ownership.as_deref()),
        opt_str(n.newest.form144.as_deref()),
        opt_str(n.newest.schedule13.as_deref()),
        opt_str(n.newest.contest.as_deref()),
        opt_str(n.newest.house.as_deref()),
        items.join(","),
    )
}

pub fn lookup_json(l: &Lookup) -> String {
    match l {
        Lookup::NeedsAName => {
            "{\"result\":\"needs_a_name\",\"message\":\"give at least one full word of the name\",\"candidates\":[]}"
                .to_string()
        }
        Lookup::Many { total, cards } => {
            let items: Vec<String> = cards.iter().map(card_json).collect();
            let message = format!(
                "{total} people or funds have this one word in their name; showing the first {}. Add a first name or initial to narrow it down.",
                cards.len()
            );
            format!(
                "{{\"result\":\"found\",\"count\":{total},\"message\":{},\"candidates\":[{}]}}",
                json_string(&message),
                items.join(",")
            )
        }
        Lookup::Related { word, cards } => {
            let items: Vec<String> = cards.iter().map(card_json).collect();
            let message = format!(
                "No one has all of these words in their name; showing people named {word}. Filers are often listed under another first name or spelling, so check each one is the right person."
            );
            format!(
                "{{\"result\":\"found\",\"count\":{},\"message\":{},\"candidates\":[{}]}}",
                cards.len(),
                json_string(&message),
                items.join(",")
            )
        }
        Lookup::Found(cards) => {
            let items: Vec<String> = cards.iter().map(card_json).collect();
            let message = if cards.is_empty() {
                "No public ownership role found. (This says nothing about the person.)"
            } else {
                ""
            };
            format!(
                "{{\"result\":\"found\",\"count\":{},\"message\":{},\"candidates\":[{}]}}",
                cards.len(),
                json_string(message),
                items.join(",")
            )
        }
    }
}

/// The folder of a 13F filing on sec.gov: the receipt.
pub(crate) fn f13_receipt_url(filer_cik: i64, accession: &str) -> String {
    oe_edgar::filing_folder_url(filer_cik as u64, &accession.replace('-', ""))
}

pub(crate) fn manager_holdings_json(m: &oe_store::ManagerHoldings) -> String {
    let rows: Vec<String> = m
        .rows
        .iter()
        .map(|r| {
            format!(
                "{{\"issuer_cik\":{},\"issuer_name\":{},\"class_title\":{},\"put_call\":{},\"share_type\":{},\"shares\":{},\"value_usd\":{},\"prev_shares\":{},\"prev_value_usd\":{},\"pct_of_company\":{},\"shares_suspect\":{}}}",
                r.issuer_cik.map_or_else(|| "null".to_string(), |c| c.to_string()),
                json_string(&r.issuer_name),
                json_string(&r.class_title),
                opt_str(r.put_call.as_deref()),
                json_string(&r.share_type),
                json_number(Some(r.shares)),
                json_number(Some(r.value_usd)),
                json_number(r.prev_shares),
                json_number(r.prev_value_usd),
                json_number(r.pct_of_company),
                r.shares_suspect
            )
        })
        .collect();
    let periods: Vec<String> = m
        .periods
        .iter()
        .map(|(p, n, v)| {
            format!(
                "{{\"period\":{},\"positions\":{n},\"value_usd\":{}}}",
                json_string(p),
                json_number(Some(*v))
            )
        })
        .collect();
    format!(
        "{{\"fund\":{{\"cik\":{},\"name\":{},\"period\":{},\"prev_period\":{},\"filed_on\":{},\"receipt\":{},\"positions\":{},\"value_usd\":{},\"periods\":[{}],\"rows\":[{}]}}}}",
        m.filer_cik,
        json_string(&m.name),
        json_string(&m.period),
        opt_str(m.prev_period.as_deref()),
        json_string(&m.filed_on),
        json_string(&f13_receipt_url(m.filer_cik, &m.accession)),
        m.positions,
        json_number(Some(m.value_usd)),
        periods.join(","),
        rows.join(",")
    )
}

pub(crate) fn nport_receipt_url(registrant_cik: i64, accession: &str) -> String {
    oe_edgar::filing_folder_url(registrant_cik as u64, &accession.replace('-', ""))
}

pub(crate) fn company_funds_json(v: &oe_store::CompanyFunds) -> String {
    let rows: Vec<String> = v
        .rows
        .iter()
        .map(|r| {
            format!(
                "{{\"id\":{},\"name\":{},\"registrant_cik\":{},\"registrant\":{},\"report_date\":{},\"filed_on\":{},\"shares\":{},\"value_usd\":{},\"pct_of_fund\":{},\"net_assets\":{},\"receipt\":{}}}",
                json_string(&r.series_key),
                json_string(&r.series_name),
                r.registrant_cik,
                json_string(&r.registrant_name),
                json_string(&r.report_date),
                json_string(&r.filed_on),
                json_number(Some(r.shares)),
                json_number(Some(r.value_usd)),
                json_number(r.pct_of_fund),
                json_number(r.net_assets),
                json_string(&nport_receipt_url(r.registrant_cik, &r.accession))
            )
        })
        .collect();
    format!(
        "{{\"funds\":{{\"cik\":{},\"latest_report\":{},\"counted_from\":{},\"count\":{},\"shares\":{},\"value_usd\":{},\"short_funds\":{},\"short_shares\":{},\"outstanding\":{},\"rows\":[{}]}}}}",
        v.issuer_cik,
        json_string(&v.latest_report),
        json_string(&v.counted_from),
        v.funds,
        json_number(Some(v.shares)),
        json_number(Some(v.value_usd)),
        v.short_funds,
        json_number(Some(v.short_shares)),
        v.outstanding.as_ref().map_or_else(
            || "null".to_string(),
            |(s, d)| format!("{{\"shares\":{},\"as_of\":{}}}", json_number(Some(*s)), json_string(d))
        ),
        rows.join(",")
    )
}

pub(crate) fn fund_series_json(v: &oe_store::FundSeries) -> String {
    let rows: Vec<String> = v
        .rows
        .iter()
        .map(|r| {
            format!(
                "{{\"issuer_cik\":{},\"issuer_name\":{},\"title\":{},\"short\":{},\"shares\":{},\"value_usd\":{},\"pct_of_fund\":{},\"country\":{}}}",
                r.issuer_cik.map_or_else(|| "null".to_string(), |c| c.to_string()),
                json_string(&r.issuer_name),
                json_string(&r.title),
                r.short,
                json_number(Some(r.shares)),
                json_number(Some(r.value_usd)),
                json_number(r.pct_of_fund),
                opt_str(r.country.as_deref())
            )
        })
        .collect();
    let reports: Vec<String> = v
        .reports
        .iter()
        .map(|(d, n, h)| {
            format!(
                "{{\"report_date\":{},\"net_assets\":{},\"holdings\":{}}}",
                json_string(d),
                json_number(*n),
                h
            )
        })
        .collect();
    format!(
        "{{\"fund\":{{\"id\":{},\"series_id\":{},\"name\":{},\"registrant_cik\":{},\"registrant\":{},\"report_date\":{},\"filed_on\":{},\"net_assets\":{},\"holdings\":{},\"stock_value_usd\":{},\"receipt\":{},\"reports\":[{}],\"rows\":[{}]}}}}",
        json_string(&v.series_key),
        opt_str(v.series_id.as_deref()),
        json_string(&v.series_name),
        v.registrant_cik,
        json_string(&v.registrant_name),
        json_string(&v.report_date),
        json_string(&v.filed_on),
        json_number(v.net_assets),
        v.holdings,
        json_number(Some(v.stock_value_usd)),
        json_string(&nport_receipt_url(v.registrant_cik, &v.accession)),
        reports.join(","),
        rows.join(",")
    )
}

pub(crate) fn family_json(v: &oe_store::FamilyView) -> String {
    let who = |m: &oe_store::IncludedManager| {
        format!(
            "{{\"number\":{},\"cik\":{},\"name\":{}}}",
            m.sequence,
            m.cik.map_or_else(|| "null".to_string(), |c| c.to_string()),
            json_string(&m.name)
        )
    };
    let parts: Vec<String> = v
        .parts
        .iter()
        .map(|p| {
            format!(
                "{{\"managers\":{},\"who\":[{}],\"value_usd\":{},\"holdings\":{}}}",
                json_string(&p.managers),
                p.who.iter().map(who).collect::<Vec<_>>().join(","),
                json_number(Some(p.value_usd)),
                p.holdings
            )
        })
        .collect();
    format!(
        "{{\"family\":{{\"cik\":{},\"period\":{},\"total_value_usd\":{},\"own_value_usd\":{},\"listed\":{},\"receipt\":{},\"parts\":[{}]}}}}",
        v.filer_cik,
        json_string(&v.period),
        json_number(Some(v.total_value_usd)),
        json_number(Some(v.own_value_usd)),
        v.listed.len(),
        json_string(&f13_receipt_url(v.filer_cik, &v.accession)),
        parts.join(",")
    )
}

pub(crate) fn company_holders_json(h: &oe_store::CompanyHolders) -> String {
    let rows: Vec<String> = h
        .rows
        .iter()
        .map(|r| {
            format!(
                "{{\"cik\":{},\"name\":{},\"shares\":{},\"value_usd\":{},\"prev_shares\":{},\"filed_on\":{},\"has_members\":{},\"receipt\":{}}}",
                r.filer_cik,
                json_string(&r.name),
                json_number(Some(r.shares)),
                json_number(Some(r.value_usd)),
                json_number(r.prev_shares),
                json_string(&r.filed_on),
                r.has_members,
                json_string(&f13_receipt_url(r.filer_cik, &r.accession))
            )
        })
        .collect();
    let history: Vec<String> = h
        .history
        .iter()
        .map(|q| {
            format!(
                "{{\"period\":{},\"holders\":{},\"shares\":{},\"value_usd\":{},\"outstanding\":{}}}",
                json_string(&q.period),
                q.holders,
                json_number(Some(q.shares)),
                json_number(Some(q.value_usd)),
                json_number(q.outstanding)
            )
        })
        .collect();
    format!(
        "{{\"holders\":{{\"cik\":{},\"period\":{},\"prev_period\":{},\"count\":{},\"shares\":{},\"value_usd\":{},\"new_holders\":{},\"sold_out\":{},\"left_out\":{},\"outstanding\":{},\"history\":[{}],\"rows\":[{}]}}}}",
        h.issuer_cik,
        json_string(&h.period),
        opt_str(h.prev_period.as_deref()),
        h.holders,
        json_number(Some(h.shares)),
        json_number(Some(h.value_usd)),
        h.new_holders,
        h.sold_out,
        h.left_out,
        h.outstanding.as_ref().map_or_else(
            || "null".to_string(),
            |o| format!(
                "{{\"shares\":{},\"as_of\":{},\"concept\":{},\"receipt\":{}}}",
                json_number(Some(o.shares)),
                json_string(&o.as_of),
                json_string(&o.concept),
                json_string(&f13_receipt_url(h.issuer_cik, &o.accession))
            )
        ),
        history.join(","),
        rows.join(",")
    )
}

pub(crate) fn changes_json(cik: i64, quarters: &[oe_store::QuarterChange]) -> String {
    let movers = |v: &[oe_store::Mover]| -> String {
        let items: Vec<String> = v
            .iter()
            .map(|m| {
                format!(
                    "{{\"cik\":{},\"name\":{},\"before\":{},\"after\":{},\"family_size\":{}}}",
                    m.filer_cik,
                    json_string(&m.name),
                    json_number(Some(m.shares_before)),
                    json_number(Some(m.shares_after)),
                    m.family_size
                )
            })
            .collect();
        items.join(",")
    };
    let items: Vec<String> = quarters
        .iter()
        .map(|q| {
            format!(
                "{{\"period\":{},\"holders\":{},\"shares\":{},\"outstanding\":{},\"prev_period\":{},\"new_holders\":{},\"closed_holders\":{},\"increased\":{},\"decreased\":{},\"bought_shares\":{},\"sold_shares\":{},\"top_buyers\":[{}],\"top_sellers\":[{}]}}",
                json_string(&q.period),
                q.holders,
                json_number(Some(q.shares)),
                json_number(q.outstanding),
                opt_str(q.prev_period.as_deref()),
                q.new_holders,
                q.closed_holders,
                q.increased,
                q.decreased,
                json_number(Some(q.bought_shares)),
                json_number(Some(q.sold_shares)),
                movers(&q.top_buyers),
                movers(&q.top_sellers)
            )
        })
        .collect();
    format!(
        "{{\"changes\":{{\"cik\":{cik},\"quarters\":[{}]}}}}",
        items.join(",")
    )
}

pub(crate) fn manager_profile_json(p: &oe_store::ManagerProfile) -> String {
    let quarters: Vec<String> = p
        .quarters
        .iter()
        .map(|q| {
            let change = q.change.as_ref().map_or_else(
                || "null".to_string(),
                |c| {
                    format!(
                        "{{\"prev_period\":{},\"new_positions\":{},\"closed_positions\":{},\"added_to\":{},\"trimmed\":{},\"bought_usd\":{},\"sold_usd\":{},\"turnover_pct\":{}}}",
                        json_string(&c.prev_period),
                        c.new_positions,
                        c.closed_positions,
                        c.added_to,
                        c.trimmed,
                        json_number(Some(c.bought_usd)),
                        json_number(Some(c.sold_usd)),
                        json_number(Some(c.turnover_pct))
                    )
                },
            );
            format!(
                "{{\"period\":{},\"positions\":{},\"value_usd\":{},\"top1_pct\":{},\"top10_pct\":{},\"half_value_positions\":{},\"change\":{}}}",
                json_string(&q.period),
                q.positions,
                json_number(Some(q.value_usd)),
                json_number(Some(q.top1_pct)),
                json_number(Some(q.top10_pct)),
                q.half_value_positions,
                change
            )
        })
        .collect();
    let long_held: Vec<String> = p
        .long_held
        .iter()
        .map(|l| {
            format!(
                "{{\"issuer_cik\":{},\"issuer_name\":{},\"quarters\":{},\"value_usd\":{}}}",
                l.issuer_cik
                    .map_or_else(|| "null".to_string(), |c| c.to_string()),
                json_string(&l.issuer_name),
                l.quarters,
                json_number(Some(l.value_usd))
            )
        })
        .collect();
    let sectors: Vec<String> = p
        .sectors
        .iter()
        .map(|s| {
            format!(
                "{{\"division\":{},\"name\":{},\"value_usd\":{},\"pct\":{},\"prev_pct\":{}}}",
                json_string(&s.division),
                json_string(&s.name),
                json_number(Some(s.value_usd)),
                json_number(Some(s.pct)),
                json_number(s.prev_pct)
            )
        })
        .collect();
    let industries: Vec<String> = p
        .industries
        .iter()
        .map(|i| {
            format!(
                "{{\"description\":{},\"value_usd\":{},\"pct\":{}}}",
                json_string(&i.description),
                json_number(Some(i.value_usd)),
                json_number(Some(i.pct))
            )
        })
        .collect();
    format!(
        "{{\"profile\":{{\"cik\":{},\"period\":{},\"loaded_quarters\":{},\"sic_coverage_pct\":{},\"quarters\":[{}],\"long_held\":[{}],\"sectors\":[{}],\"industries\":[{}]}}}}",
        p.filer_cik,
        json_string(&p.period),
        p.loaded_quarters,
        json_number(Some(p.sic_coverage_pct)),
        quarters.join(","),
        long_held.join(","),
        sectors.join(","),
        industries.join(",")
    )
}

pub(crate) fn holder_view_json(v: &oe_store::HolderView) -> String {
    let rows: Vec<String> = v
        .rows
        .iter()
        .map(|l| {
            let sources: Vec<String> = l
                .sources
                .iter()
                .map(|s| {
                    format!(
                        "{{\"kind\":{},\"as_of\":{},\"filed_on\":{},\"shares\":{},\"percent\":{},\"detail\":{},\"receipt\":{},\"security_title\":{},\"not_repeated_in\":{},\"from_holding\":{}}}",
                        json_string(&s.kind),
                        json_string(&s.as_of),
                        json_string(&s.filed_on),
                        json_number(s.shares),
                        json_number(s.percent),
                        json_string(&s.detail),
                        json_string(&s.receipt),
                        opt_str(s.security_title.as_deref()),
                        opt_str(s.not_repeated_in.as_deref()),
                        if s.from_holding { "true" } else { "false" }
                    )
                })
                .collect();
            let ciks: Vec<String> = l.ciks.iter().map(|c| c.to_string()).collect();
            format!(
                "{{\"name\":{},\"ciks\":[{}],\"linked_by\":{},\"roles\":{},\"shares\":{},\"sources\":[{}]}}",
                json_string(&l.name),
                ciks.join(","),
                json_string(&l.linked_by),
                opt_str(l.roles.as_deref()),
                json_number(Some(l.shares)),
                sources.join(",")
            )
        })
        .collect();
    format!(
        "{{\"holders\":{{\"cik\":{},\"period\":{},\"outstanding\":{},\"total_lines\":{},\"managers_13f\":{},\"stakes_listed\":{},\"stakes_exited\":{},\"insiders_listed\":{},\"insider_filings\":{},\"insider_latest_filed_on\":{},\"insider_details_missing\":{},\"insider_amendments_held_back\":{},\"insider_amendments_ambiguous\":{},\"insider_amendments_unlinked\":{},\"rows\":[{}]}}}}",
        v.issuer_cik,
        opt_str(v.period.as_deref()),
        v.outstanding.as_ref().map_or_else(
            || "null".to_string(),
            |o| format!(
                "{{\"shares\":{},\"as_of\":{}}}",
                json_number(Some(o.shares)),
                json_string(&o.as_of)
            )
        ),
        v.total_lines,
        v.managers_13f,
        v.stakes_listed,
        v.stakes_exited,
        v.insiders_listed,
        v.insider_filings,
        opt_str(v.insider_latest_filed_on.as_deref()),
        v.insider_details_missing,
        v.insider_amendments_held_back,
        v.insider_amendments_ambiguous,
        v.insider_amendments_unlinked,
        rows.join(",")
    )
}

pub(crate) fn status_json(s: oe_store::Status) -> String {
    format!(
        "{{\"filings\":{},\"bulk_filings\":{},\"transactions\":{},\"transactions_known_now\":{},\"form144_notices\":{},\"schedule13_filings\":{},\"contest_filings\":{},\"trading_arrangements\":{},\"earliest_accepted\":{},\"latest_accepted\":{},\"migrations\":{}}}",
        s.filings,
        s.bulk_filings,
        s.transactions,
        s.transactions_known_now,
        s.form144_notices,
        s.schedule13_filings,
        s.contest_filings,
        s.trading_arrangements,
        opt_str(s.earliest_accepted.as_deref()),
        opt_str(s.latest_accepted.as_deref()),
        str_array(&s.migrations)
    )
}

fn opt_num(v: Option<f64>) -> String {
    json_number(v)
}

fn as_of_row_json(r: &oe_store::AsOfRow) -> String {
    format!(
        "{{\"id\":{},\"accession\":{},\"row\":{},\"owner_cik\":{},\"owner_name\":{},\"derivative\":{},\"transaction_date\":{},\"code\":{},\"shares\":{},\"price\":{},\"acquired_disposed\":{},\"shares_after\":{},\"direct_indirect\":{},\"form_type\":{},\"known_at\":{},\"receipt\":{}}}",
        r.id,
        json_string(&r.accession),
        r.row_in_filing,
        r.owner_cik,
        opt_str(r.owner_name.as_deref()),
        r.derivative,
        json_string(&r.transaction_date),
        json_string(&r.code),
        opt_num(r.shares),
        opt_num(r.price),
        opt_str(r.acquired_disposed.as_deref()),
        opt_num(r.shares_after),
        opt_str(r.direct_indirect.as_deref()),
        json_string(&r.form_type),
        json_string(&r.known_at),
        receipt_json(&r.receipt)
    )
}

fn holding_point_json(p: Option<&oe_store::HoldingPoint>) -> String {
    p.map_or("null".into(), |p| {
        format!(
            "{{\"shares\":{},\"transaction_date\":{},\"receipt\":{}}}",
            json_number(Some(p.shares)),
            json_string(&p.transaction_date),
            receipt_json(&p.receipt)
        )
    })
}

fn stake_point_json(p: &oe_store::StakePoint) -> String {
    format!(
        "{{\"holder_name\":{},\"holder_cik\":{},\"reporting_persons\":{},\"submission_type\":{},\"schedule\":{},\"class_title\":{},\"event_date\":{},\"shares\":{},\"percent\":{},\"days_after_event\":{},\"receipt\":{}}}",
        json_string(&p.holder_name),
        p.holder_cik.map_or("null".into(), |c| c.to_string()),
        p.reporting_persons,
        json_string(&p.submission_type),
        json_string(&p.schedule),
        json_string(&p.class_title),
        opt_str(p.event_date.as_deref()),
        opt_num(p.shares),
        opt_num(p.percent),
        p.days_after_event.map_or("null".into(), |d| d.to_string()),
        receipt_json(&p.receipt)
    )
}

fn changed_json(c: &[&'static str]) -> String {
    format!(
        "[{}]",
        c.iter()
            .map(|f| json_string(f))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn linked_row_json(v: Option<&(oe_store::AsOfRow, Vec<&'static str>)>) -> String {
    v.map_or("null".into(), |(r, c)| {
        format!(
            "{{\"row\":{},\"changed\":{}}}",
            as_of_row_json(r),
            changed_json(c)
        )
    })
}

fn amendment_ref_json(a: &oe_store::AmendmentRef) -> String {
    format!(
        "{{\"amendment\":{},\"form_type\":{},\"original_accession\":{},\"replaces_accession\":{},\"outcome\":{},\"reason\":{}}}",
        receipt_json(&a.amendment),
        json_string(&a.form_type),
        opt_str(a.original_accession.as_deref()),
        opt_str(a.replaces_accession.as_deref()),
        json_string(&a.outcome),
        json_string(&a.reason)
    )
}

fn version_ref_json(v: &oe_store::VersionRef) -> String {
    format!(
        "{{\"receipt\":{},\"form_type\":{},\"accepted_time_et\":{}}}",
        receipt_json(&v.receipt),
        json_string(&v.form_type),
        opt_str(v.accepted_time_et.as_deref())
    )
}

fn comparison_json(c: &oe_store::AmendmentComparison) -> String {
    let changed: Vec<String> = c
        .changed
        .iter()
        .map(|r| {
            format!(
                "{{\"before\":{},\"after\":{},\"changed\":{}}}",
                as_of_row_json(&r.before),
                as_of_row_json(&r.after),
                changed_json(&r.changed)
            )
        })
        .collect();
    let added: Vec<String> = c.added.iter().map(as_of_row_json).collect();
    let not_repeated: Vec<String> = c.not_repeated.iter().map(as_of_row_json).collect();
    format!(
        "{{\"earlier\":{},\"later\":{},\"reason\":{},\"changed\":[{}],\"unchanged\":{},\"added\":[{}],\"not_repeated\":[{}]}}",
        version_ref_json(&c.earlier),
        version_ref_json(&c.later),
        json_string(&c.reason),
        changed.join(","),
        c.unchanged,
        added.join(","),
        not_repeated.join(",")
    )
}

pub(crate) fn filing_json(v: &oe_store::FilingView) -> String {
    let owners: Vec<String> = v
        .owners
        .iter()
        .map(|o| {
            format!(
                "{{\"cik\":{},\"name\":{},\"roles\":{}}}",
                o.cik,
                json_string(&o.name),
                json_string(&o.roles)
            )
        })
        .collect();
    let rows: Vec<String> = v
        .rows
        .iter()
        .map(|l| {
            format!(
                "{{\"row\":{},\"replaces\":{},\"replaced_by\":{}}}",
                as_of_row_json(&l.row),
                linked_row_json(l.replaces.as_ref()),
                linked_row_json(l.replaced_by.as_ref())
            )
        })
        .collect();
    let held: Vec<String> = v.held_rows.iter().map(as_of_row_json).collect();
    let sections: Vec<String> = v
        .sections
        .iter()
        .map(|s| {
            let rows: Vec<String> = s.rows.iter().map(|r| str_array(r)).collect();
            format!(
                "{{\"title\":{},\"columns\":{},\"rows\":[{}]}}",
                json_string(&s.title),
                str_array(&s.columns),
                rows.join(",")
            )
        })
        .collect();
    let events: Vec<String> = v
        .events
        .iter()
        .map(|e| {
            format!(
                "{{\"key\":{},\"rule_id\":{},\"known_on\":{},\"headline\":{}}}",
                json_string(&e.key),
                json_string(&e.rule_id),
                opt_str(e.known_on.as_deref()),
                json_string(&e.headline)
            )
        })
        .collect();
    format!(
        "{{\"accession\":{},\"form_type\":{},\"kind\":{},\"filer_cik\":{},\"accepted_at\":{},\"accepted_time_et\":{},\"known_on\":{},\"filing_date_only\":{},\"source\":{},\"source_url\":{},\"fetched_at\":{},\"raw_sha256\":{},\"url\":{},\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"owners\":[{}],\"rows\":[{}],\"held_rows\":[{}],\"amends\":{},\"amended_by\":[{}],\"comparisons\":[{}],\"sections\":[{}],\"events\":[{}]}}",
        json_string(&v.accession),
        json_string(&v.form_type),
        json_string(v.kind),
        v.filer_cik,
        opt_str(v.accepted_at.as_deref()),
        opt_str(v.accepted_time_et.as_deref()),
        json_string(&v.known_on),
        v.filing_date_only,
        json_string(&v.source),
        json_string(&v.source_url),
        opt_str(v.fetched_at.as_deref()),
        opt_str(v.raw_sha256.as_deref()),
        json_string(&v.url),
        v.issuer_cik.map_or("null".into(), |c| c.to_string()),
        opt_str(v.issuer_name.as_deref()),
        opt_str(v.ticker.as_deref()),
        owners.join(","),
        rows.join(","),
        held.join(","),
        v.amends.as_ref().map_or("null".into(), amendment_ref_json),
        v.amended_by
            .iter()
            .map(amendment_ref_json)
            .collect::<Vec<_>>()
            .join(","),
        v.comparisons
            .iter()
            .map(comparison_json)
            .collect::<Vec<_>>()
            .join(","),
        sections.join(","),
        events.join(",")
    )
}

pub(crate) fn as_of_json(v: &oe_store::CompanyAsOf) -> String {
    let rows = |rs: &[oe_store::AsOfRow]| -> String {
        rs.iter().map(as_of_row_json).collect::<Vec<_>>().join(",")
    };
    let c = &v.comparison;
    let corrections: Vec<String> = c
        .corrections
        .iter()
        .map(|k| {
            format!(
                "{{\"before\":{},\"after\":{},\"changed\":[{}]}}",
                as_of_row_json(&k.before),
                as_of_row_json(&k.after),
                k.changed
                    .iter()
                    .map(|f| json_string(f))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        })
        .collect();
    let holdings: Vec<String> = c
        .holdings
        .iter()
        .map(|h| {
            format!(
                "{{\"owner_cik\":{},\"owner_name\":{},\"direct_indirect\":{},\"then\":{},\"now\":{}}}",
                h.owner_cik,
                opt_str(h.owner_name.as_deref()),
                opt_str(h.direct_indirect.as_deref()),
                holding_point_json(h.then.as_ref()),
                holding_point_json(h.now.as_ref())
            )
        })
        .collect();
    let held_back: Vec<String> = v
        .held_back
        .iter()
        .map(|b| {
            format!(
                "{{\"amendment\":{},\"original_accession\":{},\"outcome\":{},\"reason\":{}}}",
                receipt_json(&b.amendment),
                opt_str(b.original_accession.as_deref()),
                json_string(&b.outcome),
                json_string(&b.reason)
            )
        })
        .collect();
    let stakes_then: Vec<String> = v.stakes.then.iter().map(stake_point_json).collect();
    let stakes_changes: Vec<String> = v
        .stakes
        .changes
        .iter()
        .map(|ch| {
            format!(
                "{{\"holder_name\":{},\"holder_cik\":{},\"kind\":{},\"then\":{},\"now\":{}}}",
                json_string(&ch.holder_name),
                ch.holder_cik.map_or("null".into(), |c| c.to_string()),
                json_string(ch.kind),
                ch.then.as_ref().map_or("null".into(), stake_point_json),
                stake_point_json(&ch.now)
            )
        })
        .collect();
    let stakes = format!(
        "{{\"coverage_from\":{},\"then_total\":{},\"then\":[{}],\"exited_then\":{},\"changes_total\":{},\"changes\":[{}],\"unchanged\":{},\"undated_after\":{}}}",
        json_string(oe_store::SCHEDULE13_XML_START),
        v.stakes_then_total,
        stakes_then.join(","),
        v.stakes.exited_then,
        v.stakes_changes_total,
        stakes_changes.join(","),
        v.stakes.unchanged,
        v.stakes.undated_after
    );
    format!(
        "{{\"cik\":{},\"as_of\":{},\"window_from\":{},\"cutoff\":{},\"then_total\":{},\"then\":[{}],\"late_total\":{},\"late\":[{}],\"corrections_total\":{},\"corrections\":[{}],\"restated_unchanged\":{},\"holdings_total\":{},\"holdings\":[{}],\"holdings_same\":{},\"held_back_total\":{},\"held_back\":[{}],\"stakes\":{},\"list_cap\":{}}}",
        v.issuer_cik,
        json_string(&v.as_of),
        json_string(&v.window_from),
        json_string(&v.cutoff),
        v.then_total,
        rows(&v.then_rows),
        v.late_total,
        rows(&c.late),
        v.corrections_total,
        corrections.join(","),
        c.restated_unchanged,
        v.holdings_total,
        holdings.join(","),
        c.holdings_same,
        v.held_back_total,
        held_back.join(","),
        stakes,
        oe_store::as_of::LIST_CAP
    )
}

pub(crate) fn data_health_json(h: &oe_store::DataHealth) -> String {
    let sources: Vec<String> = h
        .sources
        .iter()
        .map(|s| {
            format!(
                "{{\"key\":{},\"label\":{},\"rows\":{},\"earliest\":{},\"latest\":{},\"loaded_at\":{},\"expect_days\":{},\"state\":{},\"days_behind\":{},\"detail\":{},\"lag\":{},\"coverage\":{}}}",
                json_string(s.key),
                json_string(s.label),
                s.rows,
                opt_str(s.earliest.as_deref()),
                opt_str(s.latest.as_deref()),
                opt_str(s.loaded_at.as_deref()),
                s.expect_days,
                json_string(s.state.as_str()),
                s.days_behind.map_or("null".into(), |d| d.to_string()),
                opt_str(s.detail.as_deref()),
                json_string(s.lag),
                json_string(s.coverage)
            )
        })
        .collect();
    let builds: Vec<String> = h
        .builds
        .iter()
        .map(|b| {
            format!(
                "{{\"key\":{},\"label\":{},\"built_at\":{},\"newest_input\":{},\"outdated\":{},\"command\":{}}}",
                json_string(b.key),
                json_string(b.label),
                opt_str(b.built_at.as_deref()),
                opt_str(b.newest_input.as_deref()),
                b.outdated,
                json_string(b.command)
            )
        })
        .collect();
    format!(
        "{{\"today\":{},\"checked_at\":{},\"sources\":[{}],\"builds\":[{}]}}",
        json_string(&h.today),
        json_string(&h.checked_at),
        sources.join(","),
        builds.join(",")
    )
}

pub(crate) fn official_trades_json(
    total: i64,
    f: &oe_store::OfficialTradeFilter,
    rows: &[oe_store::OfficialTrade],
) -> String {
    let items: Vec<String> = rows
        .iter()
        .map(|t| {
            format!(
                "{{\"bioguide\":{},\"member\":{},\"doc_id\":{},\"line_no\":{},\"filed_on\":{},\"report_url\":{},\"owner\":{},\"asset\":{},\"ticker\":{},\"asset_type\":{},\"tx_type\":{},\"tx_date\":{},\"amount\":{},\"amount_min\":{},\"amount_max\":{},\"description\":{},\"issuer_cik\":{}}}",
                opt_str(t.bioguide.as_deref()),
                json_string(&t.member),
                json_string(&t.doc_id),
                t.line_no,
                opt_str(t.filed_on.as_deref()),
                json_string(&t.report_url),
                opt_str(t.owner.as_deref()),
                json_string(&t.asset),
                opt_str(t.ticker.as_deref()),
                opt_str(t.asset_type.as_deref()),
                json_string(&t.tx_type),
                opt_str(t.tx_date.as_deref()),
                json_string(&t.amount),
                t.amount_min.map_or("null".into(), |v| v.to_string()),
                t.amount_max.map_or("null".into(), |v| v.to_string()),
                opt_str(t.description.as_deref()),
                t.issuer_cik.map_or("null".into(), |v| v.to_string())
            )
        })
        .collect();
    format!(
        "{{\"total\":{total},\"limit\":{},\"offset\":{},\"trades\":[{}],\"use_limits\":{}}}",
        f.limit,
        f.offset,
        items.join(","),
        json_string(
            "House financial disclosure reports may not be used commercially (5 U.S.C. 13107)."
        )
    )
}

pub(crate) fn activity_json(rows: &[oe_store::MemberActivity]) -> String {
    let items: Vec<String> = rows
        .iter()
        .map(|m| {
            format!(
                "{{\"bioguide\":{},\"name\":{},\"trades\":{},\"buys\":{},\"sales\":{},\"low_total\":{},\"high_total\":{},\"first_trade\":{},\"last_trade\":{},\"top_tickers\":{}}}",
                json_string(&m.bioguide),
                json_string(&m.name),
                m.trades,
                m.buys,
                m.sales,
                m.low_total,
                m.high_total,
                opt_str(m.first_trade.as_deref()),
                opt_str(m.last_trade.as_deref()),
                str_array(&m.top_tickers)
            )
        })
        .collect();
    format!("{{\"members\":[{}]}}", items.join(","))
}

pub(crate) fn horizon_json(h: &oe_store::HorizonStats) -> String {
    format!(
        "{{\"days\":{},\"n\":{},\"median_return\":{},\"median_excess\":{},\"mean_excess\":{},\"share_up\":{},\"share_beat\":{}}}",
        h.days,
        h.n,
        json_number(h.median_return),
        json_number(h.median_excess),
        json_number(h.mean_excess),
        json_number(h.share_up),
        json_number(h.share_beat)
    )
}

pub(crate) fn history_json(
    st: &oe_store::PriceStatus,
    groups: &[oe_store::OutcomeSummary],
) -> String {
    let gs: Vec<String> = groups
        .iter()
        .map(|g| {
            let hs: Vec<String> = g.horizons.iter().map(horizon_json).collect();
            format!(
                "{{\"kind\":{},\"family\":{},\"count\":{},\"horizons\":[{}]}}",
                json_string(&g.kind),
                json_string(&g.family),
                g.count,
                hs.join(",")
            )
        })
        .collect();
    format!(
        "{{\"prices\":{{\"imported_at\":{},\"source\":{},\"symbols\":{},\"first_day\":{},\"last_day\":{},\"series_ok\":{},\"series_mismatch\":{},\"series_unchecked\":{},\"outcomes\":{},\"benchmark\":{}}},\"groups\":[{}]}}",
        opt_str(st.imported_at.as_deref()),
        opt_str(st.source.as_deref().map(|s| s.rsplit(['/', '\\']).next().unwrap_or(s))),
        st.symbols,
        opt_str(st.first_day.as_deref()),
        opt_str(st.last_day.as_deref()),
        st.series_ok,
        st.series_mismatch,
        st.series_unchecked,
        st.outcomes,
        st.benchmark,
        gs.join(",")
    )
}

pub(crate) fn records_json(rows: &[oe_store::InsiderRecord]) -> String {
    let items: Vec<String> = rows
        .iter()
        .map(|r| {
            format!(
                "{{\"owner_cik\":{},\"name\":{},\"buys\":{},\"measured\":{},\"months\":{},\"companies\":{},\"median_return_12m\":{},\"median_excess_12m\":{},\"shrunk_excess_12m\":{},\"ci_low_12m\":{},\"ci_high_12m\":{},\"share_beat_12m\":{},\"last_buy\":{}}}",
                r.owner_cik,
                json_string(&r.name),
                r.buys,
                r.measured,
                r.months,
                r.companies,
                json_number(r.median_return_12m),
                json_number(r.median_excess_12m),
                json_number(r.shrunk_excess_12m),
                json_number(r.ci_low_12m),
                json_number(r.ci_high_12m),
                json_number(r.share_beat_12m),
                opt_str(r.last_buy.as_deref())
            )
        })
        .collect();
    format!(
        "{{\"caveat\":\"Past results, shrunk toward the average; not predictive.\",\"insiders\":[{}]}}",
        items.join(",")
    )
}

pub(crate) fn outcomes_json(rows: &[oe_store::OutcomeRow]) -> String {
    let items: Vec<String> = rows
        .iter()
        .map(|o| {
            let r: Vec<String> = o.returns.iter().map(|v| json_number(*v)).collect();
            format!(
                "{{\"kind\":{},\"ref\":{},\"family\":{},\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"owner_cik\":{},\"traded_on\":{},\"known_on\":{},\"value\":{},\"entry_day\":{},\"r\":[{}],\"x\":[{}]}}",
                json_string(&o.kind),
                json_string(&o.reference),
                json_string(&o.family),
                o.issuer_cik,
                json_string(&o.issuer_name),
                opt_str(o.ticker.as_deref()),
                o.owner_cik.map_or("null".to_string(), |c| c.to_string()),
                opt_str(o.traded_on.as_deref()),
                json_string(&o.known_on),
                json_number(o.value),
                json_string(&o.entry_day),
                r[..4].join(","),
                r[4..].join(",")
            )
        })
        .collect();
    format!("{{\"outcomes\":[{}]}}", items.join(","))
}

pub(crate) fn insider_trades_json(
    page: &oe_store::InsiderTradePage,
    limit: i64,
    offset: i64,
) -> String {
    let items: Vec<String> = page
        .rows
        .iter()
        .map(|t| {
            let roles: Vec<String> = t.roles.iter().map(|r| r.name().to_string()).collect();
            let plan = match t.plan {
                Some(b) => b.to_string(),
                None => "null".to_string(),
            };
            format!(
                "{{\"accession\":{},\"filed\":{},\"first_trade\":{},\"last_trade\":{},\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"owner_cik\":{},\"owner_name\":{},\"investor_id\":{},\"director\":{},\"officer\":{},\"ten_percent_owner\":{},\"other\":{},\"title\":{},\"roles\":{},\"code\":{},\"shares\":{},\"avg_price\":{},\"value\":{},\"shares_after\":{},\"pct_change\":{},\"plan\":{},\"amended\":{},\"suspect\":{},\"suspect_reason\":{},\"owners\":[{}],\"receipt\":{}}}",
                json_string(&t.accession),
                json_string(&t.filed),
                json_string(&t.first_trade),
                json_string(&t.last_trade),
                t.issuer_cik,
                json_string(&t.issuer_name),
                opt_str(t.ticker.as_deref()),
                t.owner_cik,
                json_string(&t.owner_name),
                opt_str(t.investor_id.as_deref()),
                t.is_director,
                t.is_officer,
                t.is_ten_percent,
                t.is_other,
                opt_str(t.officer_title.as_deref()),
                str_array(&roles),
                json_string(&t.code),
                json_number(Some(t.shares)),
                json_number(t.avg_price),
                json_number(t.value),
                json_number(t.shares_after),
                json_number(t.pct_change),
                plan,
                t.amended,
                t.suspect,
                opt_str(t.suspect_reason.as_deref()),
                t.owners
                    .iter()
                    .map(|o| {
                        let roles: Vec<String> =
                            o.roles.iter().map(|r| r.name().to_string()).collect();
                        format!(
                            "{{\"cik\":{},\"name\":{},\"investor_id\":{},\"director\":{},\"officer\":{},\"ten_percent_owner\":{},\"other\":{},\"title\":{},\"roles\":{}}}",
                            o.cik,
                            json_string(&o.name),
                            opt_str(o.investor_id.as_deref()),
                            o.is_director,
                            o.is_officer,
                            o.is_ten_percent,
                            o.is_other,
                            opt_str(o.officer_title.as_deref()),
                            str_array(&roles)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(","),
                receipt_json(&Receipt {
                    accession: t.accession.clone(),
                    url: oe_edgar::filing_folder_url(
                        t.issuer_cik as u64,
                        &t.accession.replace('-', ""),
                    ),
                    known_on: t.filed.clone(),
                    filing_date_only: t.filing_date_only,
                })
            )
        })
        .collect();
    format!(
        "{{\"total\":{},\"limit\":{},\"offset\":{},\"since\":{},\"trades\":[{}]}}",
        page.total,
        limit,
        offset,
        json_string(&page.since),
        items.join(",")
    )
}

pub(crate) fn marks_json(marks: &[oe_store::TradeMark]) -> String {
    let items: Vec<String> = marks
        .iter()
        .map(|m| {
            format!(
                "{{\"day\":{},\"issuer_cik\":{},\"issuer_name\":{},\"ticker\":{},\"owner_cik\":{},\"owner_name\":{},\"code\":{},\"trades\":{},\"shares\":{},\"value\":{},\"priced_shares\":{},\"plan_trades\":{},\"plan_known\":{},\"receipt\":{}}}",
                json_string(&m.day),
                m.issuer_cik,
                json_string(&m.issuer_name),
                opt_str(m.ticker.as_deref()),
                m.owner_cik,
                json_string(&m.owner_name),
                json_string(&m.code),
                m.trades,
                json_number(Some(m.shares)),
                json_number(Some(m.value)),
                json_number(Some(m.priced_shares)),
                m.plan_trades,
                m.plan_known,
                receipt_json(&m.receipt)
            )
        })
        .collect();
    format!("{{\"marks\":[{}]}}", items.join(","))
}

pub(crate) fn company_json(c: &oe_store::Company) -> String {
    let insiders: Vec<String> = c
        .insiders
        .iter()
        .map(|i| {
            format!(
                "{{\"owner_cik\":{},\"name\":{},\"director\":{},\"officer\":{},\"ten_percent_owner\":{},\"other\":{},\"titles\":{},\"first_on\":{},\"last_on\":{},\"filings\":{}}}",
                i.owner_cik,
                json_string(&i.name),
                i.director,
                i.officer,
                i.ten_percent_owner,
                i.other,
                str_array(&i.titles),
                json_string(&i.first_on),
                json_string(&i.last_on),
                i.filings
            )
        })
        .collect();
    let trades: Vec<String> = c
        .trades
        .iter()
        .map(|t| {
            let value = match (t.shares, t.price) {
                (Some(s), Some(p)) if oe_core::plausible_amounts(Some(p), Some(s * p)) => {
                    Some(s * p)
                }
                _ => None,
            };
            format!(
                "{{\"transaction_date\":{},\"code\":{},\"owner_name\":{},\"shares\":{},\"price\":{},\"value\":{},\"receipt\":{}}}",
                json_string(&t.transaction_date),
                json_string(&t.code),
                json_string(&t.owner_name),
                json_number(t.shares),
                json_number(t.price),
                json_number(value),
                receipt_json(&t.receipt)
            )
        })
        .collect();
    let days: Vec<String> = c
        .flow
        .iter()
        .map(|(day, bv, b, sv, s)| {
            format!(
                "{{\"day\":{},\"buy_value\":{},\"buys\":{b},\"sell_value\":{},\"sells\":{s}}}",
                json_string(day),
                json_number(Some(*bv)),
                json_number(Some(*sv))
            )
        })
        .collect();
    format!(
        "{{\"cik\":{},\"name\":{},\"ticker\":{},\"former_names\":[{}],\"filings\":{},\"first_on\":{},\"last_on\":{},\"insiders\":[{}],\"trades\":[{}],\"flow\":{{\"days\":[{}],\"implausible_rows_left_out\":0}}}}",
        c.cik,
        json_string(&c.name),
        opt_str(c.ticker.as_deref()),
        c.former_names
            .iter()
            .map(|f| format!(
                "{{\"name\":{},\"from\":{},\"to\":{}}}",
                json_string(&f.name),
                opt_str(f.from_on.as_deref()),
                opt_str(f.to_on.as_deref())
            ))
            .collect::<Vec<_>>()
            .join(","),
        c.filings,
        opt_str(c.first_on.as_deref()),
        opt_str(c.last_on.as_deref()),
        insiders.join(","),
        trades.join(","),
        days.join(",")
    )
}

pub(crate) fn counts_json(rows: &[(String, String, i64)]) -> String {
    let items: Vec<String> = rows
        .iter()
        .map(|(day, rule, n)| {
            format!(
                "{{\"day\":{},\"rule_id\":{},\"events\":{n}}}",
                json_string(day),
                json_string(rule)
            )
        })
        .collect();
    format!("{{\"counts\":[{}]}}", items.join(","))
}

pub(crate) fn flow_json(days: &[oe_store::FlowDay], left_out: i64) -> String {
    let items: Vec<String> = days
        .iter()
        .map(|d| {
            format!(
                "{{\"day\":{},\"buy_value\":{},\"buys\":{},\"sell_value\":{},\"sells\":{}}}",
                json_string(&d.day),
                json_number(Some(d.buy_value)),
                d.buys,
                json_number(Some(d.sell_value)),
                d.sells
            )
        })
        .collect();
    format!(
        "{{\"days\":[{}],\"implausible_rows_left_out\":{left_out}}}",
        items.join(",")
    )
}

pub(crate) fn model_run_json(r: &oe_store::StoredModelRun) -> String {
    format!(
        "{{\"run_id\":{},\"model_id\":{},\"track\":{},\"method\":{},\"spec_sha256\":{},\"ledger_date\":{},\"price_end\":{},\"train_start\":{},\"train_end\":{},\"lockbox_start\":{},\"lockbox_end\":{},\"lockbox_opened\":{},\"survivors_only\":{},\"no_live_edge\":{},\"verdict\":{},\"metrics\":{},\"reliability\":{},\"weights\":{},\"ran_at\":{}}}",
        r.run_id,
        json_string(&r.model_id),
        r.track,
        json_string(&r.method),
        json_string(&r.spec_sha256),
        opt_str(r.ledger_date.as_deref()),
        opt_str(r.price_end.as_deref()),
        opt_str(r.train_start.as_deref()),
        opt_str(r.train_end.as_deref()),
        json_string(&r.lockbox_start),
        json_string(&r.lockbox_end),
        r.lockbox_opened,
        r.survivors_only,
        r.no_live_edge,
        json_string(&r.verdict),
        r.metrics_json,
        r.reliability_json,
        r.weights_json,
        json_string(&r.ran_at),
    )
}

pub(crate) fn models_list_json(runs: &[oe_store::StoredModelRun]) -> String {
    let defs: Vec<String> = oe_store::MODELS
        .iter()
        .map(|d| {
            let latest = runs
                .iter()
                .find(|r| r.model_id == d.id())
                .map_or_else(|| "null".to_string(), model_run_json);
            format!(
                "{{\"model_id\":{},\"name\":{},\"version\":{},\"track\":{},\"method\":{},\"spec_sha256\":{},\"lockbox_start\":{},\"lockbox_end\":{},\"horizon_days\":{},\"survivors_only\":{},\"spec\":{},\"latest_run\":{}}}",
                json_string(&d.id()),
                json_string(d.name),
                d.version,
                d.track,
                json_string(d.method),
                json_string(&d.spec_sha256()),
                json_string(d.lockbox_start),
                json_string(d.lockbox_end),
                d.horizon_days,
                d.survivors_only,
                json_string(d.spec),
                latest,
            )
        })
        .collect();
    format!(
        "{{\"method\":{},\"caveat\":{},\"models\":[{}]}}",
        json_string(oe_store::MODEL_METHOD),
        json_string("What followed similar filings in the past; not a recommendation."),
        defs.join(","),
    )
}

pub(crate) fn model_scores_json(scores: &[oe_store::StoredModelScore]) -> String {
    let items: Vec<String> = scores
        .iter()
        .map(|s| {
            format!(
                "{{\"run_id\":{},\"model_id\":{},\"case_ref\":{},\"issuer_cik\":{},\"known_on\":{},\"split\":{},\"prob\":{},\"ci_low\":{},\"ci_high\":{},\"base_rate\":{},\"similar_n\":{},\"receipts\":{}}}",
                s.run_id,
                json_string(&s.model_id),
                json_string(&s.case_ref),
                s.issuer_cik,
                json_string(&s.known_on),
                json_string(&s.split),
                json_number(Some(s.prob)),
                json_number(Some(s.ci_low)),
                json_number(Some(s.ci_high)),
                json_number(Some(s.base_rate)),
                s.similar_n,
                s.receipts_json,
            )
        })
        .collect();
    format!(
        "{{\"caveat\":{},\"scores\":[{}]}}",
        json_string("What followed similar filings in the past; not a recommendation."),
        items.join(","),
    )
}

/// `GET /v1/research`: `{caveat, study: null | summary, forward: status[]}`; the
/// parts are already-validated JSON documents written by the research tools.
pub(crate) fn research_json(study: Option<&str>, forward: &[String]) -> String {
    format!(
        "{{\"caveat\":{},\"study\":{},\"forward\":[{}]}}",
        json_string("Research figures describe how well past filings predicted later filings. They are not returns, prices or advice."),
        study.unwrap_or("null"),
        forward.join(",")
    )
}

fn opt_int(v: Option<i32>) -> String {
    v.map_or_else(|| "null".to_string(), |x| x.to_string())
}

pub(crate) fn private_raises_json(p: &oe_store::PrivateRaises) -> String {
    let offerings: Vec<String> = p
        .offerings
        .iter()
        .map(|o| {
            let related: Vec<String> = o
                .related
                .iter()
                .map(|r| {
                    format!(
                        "{{\"name\":{},\"relationships\":{},\"clarification\":{},\"investor_id\":{}}}",
                        json_string(&r.name),
                        str_array(&r.relationships),
                        opt_str(r.clarification.as_deref()),
                        opt_str(r.investor_id.as_deref())
                    )
                })
                .collect();
            format!(
                "{{\"accession\":{},\"url\":{},\"file_number\":{},\"filed_on\":{},\"first_filed_on\":{},\"statements\":{},\"submission_type\":{},\"issuer_name\":{},\"entity_type\":{},\"industry_group\":{},\"fund_type\":{},\"exemptions\":{},\"first_sale_on\":{},\"total_offering\":{},\"total_offering_indefinite\":{},\"amount_sold\":{},\"remaining\":{},\"remaining_indefinite\":{},\"investors\":{},\"minimum_investment\":{},\"related\":[{}]}}",
                json_string(&o.accession),
                json_string(&o.url),
                opt_str(o.file_number.as_deref()),
                json_string(&o.filed_on),
                json_string(&o.first_filed_on),
                o.statements,
                json_string(&o.submission_type),
                json_string(&o.issuer_name),
                opt_str(o.entity_type.as_deref()),
                opt_str(o.industry_group.as_deref()),
                opt_str(o.fund_type.as_deref()),
                str_array(&o.exemptions),
                opt_str(o.first_sale_on.as_deref()),
                json_number(o.total_offering),
                o.total_offering_indefinite,
                json_number(o.amount_sold),
                json_number(o.remaining),
                o.remaining_indefinite,
                opt_int(o.investors),
                json_number(o.minimum_investment),
                related.join(",")
            )
        })
        .collect();
    let years: Vec<String> = p
        .years
        .iter()
        .map(|y| {
            format!(
                "{{\"year\":{},\"offerings\":{},\"amount_sold\":{},\"amount_offered\":{}}}",
                y.year,
                y.offerings,
                json_number(Some(y.amount_sold)),
                json_number(Some(y.amount_offered))
            )
        })
        .collect();
    format!(
        "{{\"cik\":{},\"offerings_total\":{},\"offerings\":[{}],\"years\":[{}]}}",
        p.cik,
        p.offerings_total,
        offerings.join(","),
        years.join(",")
    )
}

pub(crate) fn investor_form_d_json(f: &oe_store::InvestorFormD) -> String {
    let roles: Vec<String> = f
        .roles
        .iter()
        .map(|r| {
            format!(
                "{{\"accession\":{},\"url\":{},\"issuer_cik\":{},\"issuer_name\":{},\"file_number\":{},\"filed_on\":{},\"name_as_filed\":{},\"relationships\":{},\"clarification\":{},\"total_offering\":{},\"total_offering_indefinite\":{},\"amount_sold\":{},\"first_sale_on\":{}}}",
                json_string(&r.accession),
                json_string(&r.url),
                r.issuer_cik,
                json_string(&r.issuer_name),
                opt_str(r.file_number.as_deref()),
                json_string(&r.filed_on),
                json_string(&r.name_as_filed),
                str_array(&r.relationships),
                opt_str(r.clarification.as_deref()),
                json_number(r.total_offering),
                r.total_offering_indefinite,
                json_number(r.amount_sold),
                opt_str(r.first_sale_on.as_deref())
            )
        })
        .collect();
    format!("{{\"total\":{},\"roles\":[{}]}}", f.total, roles.join(","))
}
