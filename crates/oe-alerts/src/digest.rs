//! The daily digest: every alert whose event became known on one US Eastern
//! day, grouped by kind, watchlist hits first, the largest amounts first in
//! each group. Pure: it only arranges alerts already built.

use crate::watchlist::Watchlist;
use crate::Alert;
use oe_core::Date;
use std::collections::HashSet;

/// Most lines shown for one kind before "and N more".
pub const MAX_PER_GROUP: usize = 25;

#[derive(Debug)]
pub struct Digest<'a> {
    pub day: Date,
    /// On the watchlist (empty without one), shown first.
    pub watched: Vec<&'a Alert>,
    /// `(title, alerts)` in a fixed order, only kinds with alerts.
    pub groups: Vec<(&'static str, Vec<&'a Alert>)>,
    /// Every distinct alert of the day.
    pub total: usize,
}

/// The kinds, in the order they appear: `(rule id prefix, title)`.
const KINDS: &[(&str, &str)] = &[
    ("insider.cluster_buy", "Insider cluster buys"),
    ("activist.new_13d", "New 13D filings"),
    (
        "activist.passive_to_active",
        "Passive to active (13G to 13D)",
    ),
    ("activist.proxy_contest", "Proxy contests"),
    ("insider.planned_sale", "Planned insider sales (Form 144)"),
    ("insider.plan_terminated", "Trading plans ended (Item 408)"),
    ("fund.", "Fund moves (13F)"),
    ("company.leadership_change", "Officers and directors (8-K)"),
];

fn kind_index(rule_id: &str) -> usize {
    KINDS
        .iter()
        .position(|(p, _)| rule_id.starts_with(p))
        .unwrap_or(KINDS.len())
}

fn by_amount(a: &&Alert, b: &&Alert) -> std::cmp::Ordering {
    b.amount_usd
        .unwrap_or(f64::NEG_INFINITY)
        .total_cmp(&a.amount_usd.unwrap_or(f64::NEG_INFINITY))
        .then_with(|| a.headline.cmp(&b.headline))
        .then_with(|| a.key.cmp(&b.key))
}

pub fn build<'a>(alerts: &'a [Alert], day: Date, watchlist: Option<&Watchlist>) -> Digest<'a> {
    let mut seen = HashSet::new();
    let mut watched = Vec::new();
    let mut by_kind: Vec<Vec<&Alert>> = vec![Vec::new(); KINDS.len() + 1];
    let mut total = 0;
    for a in alerts {
        if a.known_on != Some(day) || !seen.insert(a.key.as_str()) {
            continue;
        }
        total += 1;
        if watchlist.is_some_and(|w| w.matches(a)) {
            watched.push(a);
        } else {
            by_kind[kind_index(a.rule_id)].push(a);
        }
    }
    watched.sort_by(by_amount);
    let mut groups = Vec::new();
    for (i, mut list) in by_kind.into_iter().enumerate() {
        if list.is_empty() {
            continue;
        }
        list.sort_by(by_amount);
        let title = KINDS.get(i).map_or("Other events", |(_, t)| *t);
        groups.push((title, list));
    }
    Digest {
        day,
        watched,
        groups,
        total,
    }
}

pub fn subject(d: &Digest) -> String {
    format!(
        "Ownership digest {}: {} event{}{}",
        d.day,
        d.total,
        if d.total == 1 { "" } else { "s" },
        if d.watched.is_empty() {
            String::new()
        } else {
            format!(", {} on your watchlist", d.watched.len())
        }
    )
}

fn line(a: &Alert, out: &mut String) {
    out.push_str(&format!("  * {}\n", a.headline));
    if let Some(r) = a.receipts.first() {
        out.push_str(&format!("      {}\n", r.url));
    }
}

fn section(title: &str, list: &[&Alert], out: &mut String) {
    out.push_str(&format!("{title} ({})\n", list.len()));
    for a in list.iter().take(MAX_PER_GROUP) {
        line(a, out);
    }
    if list.len() > MAX_PER_GROUP {
        out.push_str(&format!(
            "  ... and {} more (see the app)\n",
            list.len() - MAX_PER_GROUP
        ));
    }
    out.push('\n');
}

pub fn render_text(d: &Digest) -> String {
    let mut out = format!("Ownership Engine digest for {}\n", d.day);
    if d.total == 0 {
        out.push_str("\nNo events became known on this day.\n");
        return out;
    }
    out.push_str(&format!(
        "{} event(s) became known on this day.\n\n",
        d.total
    ));
    if !d.watched.is_empty() {
        section("On your watchlist", &d.watched, &mut out);
    }
    for (title, list) in &d.groups {
        section(title, list, &mut out);
    }
    out.push_str(
        "Each line links to one of the SEC filings it rests on. Facts as filed, not advice.\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Receipt;

    fn day() -> Date {
        Date::from_ymd(2026, 12, 10).unwrap()
    }

    fn alert(key: &str, rule: &'static str, amount: Option<f64>, on: Date, ticker: &str) -> Alert {
        Alert {
            key: key.into(),
            rule_id: rule,
            amount_usd: amount,
            percent: None,
            known_on: Some(on),
            fresh_on: None,
            issuer_cik: None,
            issuer_name: None,
            ticker: Some(ticker.into()),
            headline: format!("{key} at {ticker}"),
            details: vec![],
            people: vec![],
            receipts: vec![Receipt {
                accession: "0000000000-26-000001".into(),
                form: Some("4".into()),
                url: "https://www.sec.gov/x/".into(),
            }],
            buyers_by_day: vec![],
        }
    }

    #[test]
    fn only_the_day_is_kept_grouped_largest_first_and_each_alert_once() {
        let other = day().add_days(-1);
        let alerts = vec![
            alert("small", "insider.planned_sale@2", Some(1.0e5), day(), "AAA"),
            alert("big", "insider.planned_sale@2", Some(9.0e6), day(), "BBB"),
            alert("none", "insider.planned_sale@2", None, day(), "CCC"),
            alert("buy", "insider.cluster_buy@1", Some(2.0e6), day(), "DDD"),
            alert("old", "insider.cluster_buy@1", Some(5.0e6), other, "EEE"),
            alert("big", "insider.planned_sale@2", Some(9.0e6), day(), "BBB"),
            alert("odd", "something.new@1", None, day(), "FFF"),
        ];
        let d = build(&alerts, day(), None);
        assert_eq!(d.total, 5);
        let titles: Vec<&str> = d.groups.iter().map(|g| g.0).collect();
        assert_eq!(
            titles,
            [
                "Insider cluster buys",
                "Planned insider sales (Form 144)",
                "Other events"
            ]
        );
        let sales: Vec<&str> = d.groups[1].1.iter().map(|a| a.key.as_str()).collect();
        assert_eq!(sales, ["big", "small", "none"]);
        let text = render_text(&d);
        assert!(text.contains("Insider cluster buys (1)"));
        assert!(text.contains("https://www.sec.gov/x/"));
        assert!(subject(&d).starts_with("Ownership digest 2026-12-10: 5 events"));
    }

    #[test]
    fn watchlist_hits_come_first_and_are_not_repeated_in_their_kind() {
        let alerts = vec![
            alert("a", "insider.cluster_buy@1", Some(1.0), day(), "WATCH"),
            alert("b", "insider.cluster_buy@1", Some(9.0), day(), "OTHER"),
        ];
        let w = Watchlist::parse("ticker WATCH\n").unwrap();
        let d = build(&alerts, day(), Some(&w));
        assert_eq!(d.watched.len(), 1);
        assert_eq!(d.groups[0].1.len(), 1);
        let text = render_text(&d);
        assert!(
            text.find("On your watchlist").unwrap() < text.find("Insider cluster buys").unwrap()
        );
        assert!(subject(&d).contains("1 on your watchlist"));
    }

    #[test]
    fn a_quiet_day_says_so_and_long_groups_are_cut() {
        let d = build(&[], day(), None);
        assert!(render_text(&d).contains("No events became known"));
        let many: Vec<Alert> = (0..40)
            .map(|i| {
                alert(
                    &format!("k{i}"),
                    "insider.planned_sale@2",
                    Some(i as f64),
                    day(),
                    "X",
                )
            })
            .collect();
        let text = render_text(&build(&many, day(), None));
        assert!(text.contains("... and 15 more"));
    }
}
