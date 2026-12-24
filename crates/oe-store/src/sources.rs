//! Data health: for each source, how much is loaded, the newest item that
//! became public, when it was loaded, and whether it is behind; for each
//! derived view (events, registry, outcomes), whether it was built before the
//! newest data it reads.
//!
//! The judgement is plain arithmetic ([`freshness`], [`outdated`]) so it is
//! tested without a database; [`data_health`] only fetches the dates.

use crate::db::StoreError;
use oe_core::Date;
use postgres::Client;

/// Whether a source's newest item is as recent as the source usually is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// The newest item is at most `expect_days` old.
    Current,
    /// Older than that: an update may not have run, or a download failed.
    Behind,
    /// Nothing loaded.
    Empty,
}

impl Freshness {
    pub fn as_str(self) -> &'static str {
        match self {
            Freshness::Current => "current",
            Freshness::Behind => "behind",
            Freshness::Empty => "empty",
        }
    }
}

/// One source of filings or data.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceHealth {
    pub key: &'static str,
    pub label: &'static str,
    /// Items loaded (filings, reports, price days).
    pub rows: i64,
    /// US Eastern date the oldest and newest item became public.
    pub earliest: Option<String>,
    pub latest: Option<String>,
    /// When the newest item was loaded, UTC (`YYYY-MM-DDTHH:MM:SSZ`).
    pub loaded_at: Option<String>,
    /// The newest item may be this many days old and still count as current.
    pub expect_days: i32,
    pub state: Freshness,
    /// Days from `latest` to today (US Eastern).
    pub days_behind: Option<i32>,
    /// A fact about the source worked out from the data, such as the latest
    /// 13F quarter.
    pub detail: Option<String>,
    /// How late the source is by law or by publication, in words.
    pub lag: &'static str,
    /// What is and is not covered, in words.
    pub coverage: &'static str,
}

/// One derived view, rebuilt by a command from the loaded data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildHealth {
    pub key: &'static str,
    pub label: &'static str,
    /// UTC (`YYYY-MM-DDTHH:MM:SSZ`), `None` when never built.
    pub built_at: Option<String>,
    /// When the newest input it reads was loaded, UTC, same format.
    pub newest_input: Option<String>,
    /// Built before its newest input was loaded (or never built while
    /// there is input).
    pub outdated: bool,
    /// The command that rebuilds it.
    pub command: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DataHealth {
    /// Today, US Eastern.
    pub today: String,
    /// When these figures were worked out, UTC.
    pub checked_at: String,
    pub sources: Vec<SourceHealth>,
    pub builds: Vec<BuildHealth>,
}

/// `Current` when `latest` is at most `expect_days` before `today`.
pub fn freshness(
    rows: i64,
    latest: Option<Date>,
    today: Date,
    expect_days: i32,
) -> (Freshness, Option<i32>) {
    match latest {
        Some(d) if rows > 0 => {
            let behind = d.days_until(today).max(0);
            let state = if behind <= expect_days {
                Freshness::Current
            } else {
                Freshness::Behind
            };
            (state, Some(behind))
        }
        _ => (Freshness::Empty, None),
    }
}

/// True when a view was built before its newest input, or never built while
/// there is input. Both are UTC texts of the same fixed format, so they
/// compare as text.
pub fn outdated(built_at: Option<&str>, newest_input: Option<&str>) -> bool {
    match (built_at, newest_input) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(b), Some(i)) => b < i,
    }
}

/// A UTC timestamp as `YYYY-MM-DDTHH:MM:SSZ` in SQL.
fn utc(e: &str) -> String {
    format!("to_char(({e}) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')")
}

/// A filing's US Eastern acceptance date in SQL.
const EASTERN: &str = "(f.accepted_at AT TIME ZONE 'America/New_York')::date";

struct Spec {
    key: &'static str,
    label: &'static str,
    expect_days: i32,
    lag: &'static str,
    coverage: &'static str,
    /// Returns rows bigint, earliest text, latest text, loaded_at text,
    /// detail text.
    sql: String,
}

fn filing_spec(from: &str, count: &str) -> String {
    format!(
        "SELECT {count}, min({EASTERN})::text, max({EASTERN})::text, {}, NULL::text FROM {from}",
        utc("max(f.fetched_at)")
    )
}

fn specs() -> Vec<Spec> {
    vec![
        Spec {
            key: "form345",
            label: "Insider trades (Forms 3, 4, 5)",
            expect_days: 4,
            lag: "An insider files a Form 4 within two business days of the trade.",
            coverage: "From 2015 (the SEC's quarterly data sets), then each day's filings.",
            sql: filing_spec(
                "filing f WHERE f.form_type IN ('3', '4', '5', '3/A', '4/A', '5/A')",
                "count(*)",
            ),
        },
        Spec {
            key: "form144",
            label: "Planned sales (Form 144)",
            expect_days: 4,
            lag: "Filed when the sell order is placed, before the sale.",
            coverage: "Structured filings from 2023; earlier ones were on paper or text.",
            sql: filing_spec(
                "form144_notice n JOIN filing f USING (accession)",
                "count(*)",
            ),
        },
        Spec {
            key: "schedule13",
            label: "Large holders (Schedules 13D and 13G)",
            expect_days: 7,
            lag: "13D within 5 business days of passing 5%; 13G within 5 business days \
                  or 45 days after the quarter, depending on the holder.",
            coverage: "XML filings from 2024-12-23; older ones are text and are not read.",
            sql: filing_spec(
                "schedule13_filing s JOIN filing f USING (accession)",
                "count(*)",
            ),
        },
        Spec {
            key: "proxy",
            label: "Proxy contests",
            expect_days: 14,
            lag: "Filed as a contest goes on; weeks can pass without one.",
            coverage: "Contest filings from the daily indexes; the filing's header only \n                       (who filed against whom).",
            sql: filing_spec(
                "contest_filing c JOIN filing f USING (accession)",
                "count(*)",
            ),
        },
        Spec {
            key: "item408",
            label: "Trading plans (10-Q / 10-K Item 408)",
            expect_days: 14,
            lag: "In the 10-Q or 10-K for the quarter a plan was adopted or ended, \
                  so up to about three months late.",
            coverage: "Tagged reports from late 2023; only reports with an adoption or \
                       termination are kept.",
            sql: filing_spec(
                "trading_arrangement a JOIN filing f USING (accession)",
                "count(DISTINCT f.accession)",
            ),
        },
        Spec {
            key: "form13f",
            label: "Fund managers' holdings (13F)",
            expect_days: 120,
            lag: "Managers file up to 45 days after each quarter end, and the SEC \
                  publishes the data sets every three months after that.",
            coverage: "The quarterly data sets loaded with oe bulk-13f; positions are \
                       snapshots at the quarter end, not current holdings.",
            sql: format!(
                "SELECT count(*), min(filed_on)::text, max(filed_on)::text, \
                 (SELECT {} FROM f13_data_set), \
                 'latest quarter ' || max(period)::text FROM f13_filing",
                utc("max(loaded_at)")
            ),
        },
        Spec {
            key: "nport",
            label: "Mutual fund holdings (N-PORT)",
            expect_days: 150,
            lag: "Funds report monthly; only each quarter's last month is made public, \
                  60 days after it.",
            coverage: "The quarterly data sets loaded with oe bulk-nport.",
            sql: format!(
                "SELECT count(*), min(filed_on)::text, max(filed_on)::text, \
                 (SELECT {} FROM nport_data_set), \
                 'latest report date ' || max(report_date)::text FROM nport_filing",
                utc("max(loaded_at)")
            ),
        },
        Spec {
            key: "npx",
            label: "Proxy voting records (Form N-PX)",
            expect_days: 45,
            lag: "Filed by 31 August for the meetings of the twelve months to 30 June; \
                  few arrive at other times.",
            coverage: "Structured filings from the 2024 season loaded with oe npx; only \
                       votes on companies matched to the SEC's list. Managers report \
                       say-on-pay votes only.",
            sql: format!(
                "SELECT count(*), min(filed_on)::text, max(filed_on)::text, {}, \
                 'latest season ' || extract(year FROM max(period))::text FROM npx_filing",
                utc("max(loaded_at)")
            ),
        },
        Spec {
            key: "house",
            label: "House members' trade reports",
            expect_days: 21,
            lag: "A member reports a trade within 45 days; recesses leave gaps.",
            coverage: "Periodic transaction reports from 2013; scanned paper reports are \
                       listed but not read.",
            sql: format!(
                "SELECT count(*), min(filed_on)::text, max(filed_on)::text, {}, \
                 (SELECT count(*) FROM house_report_read)::text || ' reports read' \
                 FROM house_report WHERE filing_type = 'P'",
                utc("max(first_seen_at)")
            ),
        },
        Spec {
            key: "lobbying",
            label: "Lobbying reports (LDA)",
            expect_days: 100,
            lag: "Due 20 days after each quarter ends; amendments arrive later.",
            coverage: "Only the years and quarters swept with oe lda-reports, then what \
                       was posted since; clients are matched by exact name.",
            sql: format!(
                "SELECT count(*), min(known_on)::text, max(known_on)::text, {}, \
                 (SELECT count(*) FROM (SELECT DISTINCT year, period FROM lda_sweep \
                  WHERE complete AND period IS NOT NULL) p)::text || ' quarter(s) read in full' \
                 FROM lda_report",
                utc("max(loaded_at)")
            ),
        },
        Spec {
            key: "contracts",
            label: "Federal contracts (USAspending)",
            expect_days: 45,
            lag: "Refetched at most once every 30 days; defense data is published about \
                  90 days late.",
            coverage: "Companies whose name matches a parent or stand-alone recipient; \
                       totals as the service revises them.",
            sql: format!(
                "SELECT count(*), min(fetched_on)::text, max(fetched_on)::text, \
                 (SELECT {} FROM contract_run WHERE complete), NULL::text FROM contract_recipient",
                utc("max(finished_at)")
            ),
        },
        Spec {
            key: "prices",
            label: "Market prices (your own file)",
            expect_days: 5,
            lag: "Not downloaded by oe: they are as recent as the last file you imported.",
            coverage: "Bring-your-own daily closes (ADR 0003); used only for the history \
                       pages.",
            sql: format!(
                "SELECT coalesce(sum(days), 0)::bigint, min(first_day)::text, \
                 max(last_day)::text, {}, NULL::text FROM \
                 (SELECT * FROM price_import ORDER BY imported_at DESC LIMIT 1) p",
                utc("max(imported_at)")
            ),
        },
    ]
}

struct BuildSpec {
    key: &'static str,
    label: &'static str,
    command: &'static str,
    built: String,
    input: String,
}

fn build_specs() -> Vec<BuildSpec> {
    let filings = "(SELECT max(fetched_at) FROM filing)";
    let f13 = "(SELECT max(loaded_at) FROM f13_data_set)";
    let house = "(SELECT max(first_seen_at) FROM house_report)";
    vec![
        BuildSpec {
            key: "events",
            label: "Events list",
            command: "oe events-build",
            built: utc("(SELECT max(built_at) FROM event_feed)"),
            input: utc(&format!("greatest({filings}, {f13})")),
        },
        BuildSpec {
            key: "registry",
            label: "Investor registry",
            command: "oe registry-build",
            built: utc("(SELECT max(built_at) FROM registry_build)"),
            input: utc(&format!("greatest({filings}, {f13}, {house})")),
        },
        BuildSpec {
            key: "outcomes",
            label: "What happened after (history)",
            command: "oe outcomes-build",
            built: utc("(SELECT max(built_at) FROM outcome_build)"),
            input: utc("greatest((SELECT max(imported_at) FROM price_import), \
                 (SELECT max(built_at) FROM event_feed))"),
        },
    ]
}

/// Works out the data health of every source and derived view.
pub fn data_health(client: &mut Client) -> Result<DataHealth, StoreError> {
    let head = client.query_one(
        format!(
            "SELECT (now() AT TIME ZONE 'America/New_York')::date::text, {}",
            utc("now()")
        )
        .as_str(),
        &[],
    )?;
    let today_text: String = head.get(0);
    let checked_at: String = head.get(1);
    // PostgreSQL's own date text always parses; fall back to the epoch only
    // to avoid a panic path.
    let today: Date = today_text
        .parse()
        .unwrap_or_else(|_| Date::from_ymd(1970, 1, 1).expect("valid date"));
    let mut sources = Vec::new();
    for s in specs() {
        let r = client.query_one(s.sql.as_str(), &[])?;
        let rows: i64 = r.get(0);
        let earliest: Option<String> = r.get(1);
        let latest: Option<String> = r.get(2);
        let (state, days_behind) = freshness(
            rows,
            latest.as_deref().and_then(|d| d.parse().ok()),
            today,
            s.expect_days,
        );
        sources.push(SourceHealth {
            key: s.key,
            label: s.label,
            rows,
            earliest,
            latest,
            loaded_at: r.get(3),
            expect_days: s.expect_days,
            state,
            days_behind,
            detail: r.get(4),
            lag: s.lag,
            coverage: s.coverage,
        });
    }
    let mut builds = Vec::new();
    for b in build_specs() {
        let r = client.query_one(format!("SELECT {}, {}", b.built, b.input).as_str(), &[])?;
        let built_at: Option<String> = r.get(0);
        let newest_input: Option<String> = r.get(1);
        builds.push(BuildHealth {
            key: b.key,
            label: b.label,
            outdated: outdated(built_at.as_deref(), newest_input.as_deref()),
            built_at,
            newest_input,
            command: b.command,
        });
    }
    Ok(DataHealth {
        today: today_text,
        checked_at,
        sources,
        builds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    #[test]
    fn a_source_is_current_up_to_its_expected_age() {
        let today = d("2026-12-11");
        assert_eq!(
            freshness(10, Some(d("2026-12-07")), today, 4),
            (Freshness::Current, Some(4))
        );
        assert_eq!(
            freshness(10, Some(d("2026-12-06")), today, 4),
            (Freshness::Behind, Some(5))
        );
        // A clock a day behind the data never gives a negative age.
        assert_eq!(
            freshness(10, Some(d("2026-12-12")), today, 4),
            (Freshness::Current, Some(0))
        );
    }

    #[test]
    fn nothing_loaded_is_empty_not_behind() {
        let today = d("2026-12-11");
        assert_eq!(freshness(0, None, today, 4), (Freshness::Empty, None));
        assert_eq!(
            freshness(0, Some(d("2020-01-01")), today, 4),
            (Freshness::Empty, None)
        );
    }

    #[test]
    fn a_view_built_before_its_newest_input_is_outdated() {
        let built = Some("2026-12-10T09:00:00Z");
        assert!(!outdated(built, Some("2026-12-10T08:59:59Z")));
        assert!(!outdated(built, Some("2026-12-10T09:00:00Z")));
        assert!(outdated(built, Some("2026-12-10T09:00:01Z")));
        assert!(outdated(None, Some("2026-12-10T09:00:00Z")));
        assert!(!outdated(None, None));
        assert!(!outdated(built, None));
    }

    #[test]
    fn every_source_and_view_has_a_unique_key_and_words() {
        let mut keys: Vec<&str> = specs().iter().map(|s| s.key).collect();
        keys.extend(build_specs().iter().map(|b| b.key));
        let n = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), n);
        for s in specs() {
            assert!(!s.lag.is_empty() && !s.coverage.is_empty() && s.expect_days > 0);
        }
    }
}
