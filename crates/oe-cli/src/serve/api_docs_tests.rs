//! Contract tests verifying `docs/api-v1.md` matches the live `/v1` router,
//! error status codes, JSON serializers, and CSV exports in `oe serve`.

use super::auth::{check, Config, Decision};
use super::fundsjson::{company_moves_json, compare_json, managers_json, position_moves_json};
use super::handlers::{Shared, Worker, V1_ROUTES};
use super::http::{parse_head, Request, Response};
use super::json::*;
use oe_edgar::json::Json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const API_DOCS: &str = include_str!("../../../../docs/api-v1.md");

/// Extracts every `### \`METHOD /v1/...\`` section heading and its markdown body.
fn parse_doc_endpoints(doc: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let mut current: Option<(String, String, String)> = None;
    for line in doc.replace('\r', "").lines() {
        if let Some(rest) = line.strip_prefix("### `") {
            if let Some(sig) = rest.strip_suffix('`') {
                if let Some((method, path)) = sig.split_once(' ') {
                    if path.starts_with("/v1/") {
                        if let Some(prev) = current.take() {
                            out.push(prev);
                        }
                        current = Some((method.to_string(), path.to_string(), String::new()));
                        continue;
                    }
                }
            }
        }
        if line.starts_with("## ") || line.starts_with("---") {
            if let Some(prev) = current.take() {
                out.push(prev);
            }
            continue;
        }
        if let Some((_, _, ref mut body)) = current {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some(prev) = current.take() {
        out.push(prev);
    }
    out
}

fn has_identifier(haystack: &str, ident: &str) -> bool {
    let bytes = haystack.as_bytes();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(ident) {
        let abs = start + pos;
        let left_ok = abs == 0 || !is_id(bytes[abs - 1]);
        let right_ok = abs + ident.len() == bytes.len() || !is_id(bytes[abs + ident.len()]);
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn collect_json_keys(v: &Json, out: &mut BTreeSet<String>) {
    match v {
        Json::Object(pairs) => {
            for (k, val) in pairs {
                out.insert(k.clone());
                collect_json_keys(val, out);
            }
        }
        Json::Array(items) => {
            for item in items {
                collect_json_keys(item, out);
            }
        }
        _ => {}
    }
}

fn test_worker(app_dir: Option<PathBuf>) -> Worker {
    let shared = Arc::new(Shared {
        cfg: Config {
            port: 8730,
            token: "a".repeat(64),
            allowed_origins: vec!["http://localhost:5173".into()],
            app_dir,
            login_code: "b".repeat(32),
            session: "f".repeat(64),
        },
        database_url: None,
        cache: Mutex::new(HashMap::new()),
        login_codes: Mutex::new(vec!["b".repeat(32)]),
    });
    Worker {
        shared,
        client: None,
    }
}

fn bare_req(method: &str, path: &str) -> Request {
    Request {
        method: method.into(),
        path: path.into(),
        query: String::new(),
        headers: vec![("host".into(), "127.0.0.1:8730".into())],
        body: Vec::new(),
    }
}

#[test]
fn documented_routes_match_server_and_router_dispatch() {
    let documented = parse_doc_endpoints(API_DOCS);
    assert!(
        !documented.is_empty(),
        "docs/api-v1.md must list /v1 endpoints"
    );

    let mut doc_set: BTreeSet<(String, String)> = BTreeSet::new();
    for (m, p, _) in &documented {
        assert!(
            doc_set.insert((m.clone(), p.clone())),
            "duplicate endpoint heading in docs/api-v1.md: {m} {p}"
        );
    }
    let server_set: BTreeSet<(String, String)> = V1_ROUTES
        .iter()
        .map(|(m, p)| ((*m).to_string(), (*p).to_string()))
        .collect();
    assert_eq!(
        doc_set.len(),
        V1_ROUTES.len(),
        "V1_ROUTES has duplicate entries or does not match docs/api-v1.md"
    );
    let missing_in_docs: Vec<_> = server_set.difference(&doc_set).collect();
    let extra_in_docs: Vec<_> = doc_set.difference(&server_set).collect();
    assert!(
        missing_in_docs.is_empty() && extra_in_docs.is_empty(),
        "docs/api-v1.md and V1_ROUTES differ.\nMissing from docs: {missing_in_docs:?}\nExtra in docs: {extra_in_docs:?}"
    );

    // Every documented route must dispatch in Worker::route without 404 "no such endpoint" or 405,
    // and calling it with the wrong HTTP method must return 405.
    let mut worker = test_worker(None);
    for (method, path) in &server_set {
        let r = worker.route(&bare_req(method, path));
        let body = String::from_utf8_lossy(&r.body);
        assert!(
            !(r.status == 404 && body.contains("no such endpoint")),
            "route {method} {path} fell through to 404 no such endpoint"
        );
        assert_ne!(
            r.status, 405,
            "route {method} {path} returned 405 for its own method"
        );

        let wrong_method = if method == "GET" { "POST" } else { "GET" };
        let r_wrong = worker.route(&bare_req(wrong_method, path));
        assert_eq!(
            r_wrong.status, 405,
            "route {path} with wrong method {wrong_method} must return 405, got {}",
            r_wrong.status
        );
    }

    let unknown = worker.route(&bare_req("GET", "/v1/does-not-exist"));
    assert_eq!(unknown.status, 404);
    assert!(String::from_utf8_lossy(&unknown.body).contains("no such endpoint"));

    // Verify /v1/health response keys directly.
    let health = worker.route(&bare_req("GET", "/v1/health"));
    assert_eq!(health.status, 200);
    let parsed = oe_edgar::json::parse(std::str::from_utf8(&health.body).unwrap()).unwrap();
    assert_eq!(parsed.get("ok"), Some(&Json::Bool(true)));
    assert_eq!(
        parsed.get("service").and_then(Json::as_str),
        Some("ownership-engine")
    );
    assert_eq!(
        parsed.get("version").and_then(Json::as_str),
        Some(env!("CARGO_PKG_VERSION"))
    );

    // Verify /v1/app-link returns 404 when no app_dir and 200 {"login": ...} when set.
    let no_app = worker.route(&bare_req("GET", "/v1/app-link"));
    assert_eq!(no_app.status, 404);
    let mut with_app = test_worker(Some(PathBuf::from(".")));
    let app_link_resp = with_app.route(&bare_req("GET", "/v1/app-link"));
    assert_eq!(app_link_resp.status, 200);
    let link_json =
        oe_edgar::json::parse(std::str::from_utf8(&app_link_resp.body).unwrap()).unwrap();
    assert!(link_json
        .get("login")
        .and_then(Json::as_str)
        .is_some_and(|s| s.starts_with("/login?code=")));
}

#[test]
fn documented_error_status_codes_and_envelopes_match_server() {
    for code in [
        "200", "204", "303", "400", "401", "403", "404", "405", "413", "415", "500", "503",
    ] {
        assert!(
            API_DOCS.contains(&format!("| `{code}` |")),
            "status code {code} missing from Errors and Status Codes table in docs/api-v1.md"
        );
    }

    // Standard JSON error envelope always has {"error": "..."}.
    let err = Response::error(400, "example");
    let parsed = oe_edgar::json::parse(std::str::from_utf8(&err.body).unwrap()).unwrap();
    assert_eq!(parsed.get("error").and_then(Json::as_str), Some("example"));

    // Auth rejects unauthenticated non-health /v1 endpoints with 401 and bad hosts with 403.
    let w = test_worker(None);
    let bad_host = parse_head("GET /v1/health HTTP/1.1\r\nHost: evil.example:8730").unwrap();
    assert!(matches!(
        check(&bad_host, &w.shared.cfg),
        Decision::Reject(403, _)
    ));
    let unauth = parse_head("GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1:8730").unwrap();
    assert!(matches!(
        check(&unauth, &w.shared.cfg),
        Decision::Reject(401, _)
    ));
}

fn sample_receipt() -> oe_store::Receipt {
    oe_store::Receipt {
        accession: "0000320193-26-000001".into(),
        url: "https://www.sec.gov/Archives/edgar/data/320193/000032019326000001/".into(),
        known_on: "2026-11-18".into(),
        filing_date_only: false,
    }
}

fn sample_card() -> oe_store::PersonCard {
    oe_store::PersonCard {
        key: "cik:1".into(),
        investor_id: Some("inv:cik:1".into()),
        investor_kind: Some("person".into()),
        redirected_from: Some("inv:cik:0".into()),
        linked_keys: vec!["cik:1".into()],
        linked_total: 1,
        display_name: "Example Person".into(),
        kinds: vec!["insider".into()],
        other_names: vec!["Person, Example".into()],
        filings: 5,
        first_on: Some("2020-01-01".into()),
        last_on: Some("2026-11-18".into()),
        exact: true,
        roles: vec![oe_store::InsiderRole {
            issuer_cik: 320193,
            issuer_name: "Example Corp".into(),
            ticker: Some("EXMP".into()),
            director: true,
            officer: true,
            ten_percent_owner: false,
            other: false,
            titles: vec!["CEO".into()],
            first_on: "2020-01-01".into(),
            last_on: "2026-11-18".into(),
            filings: 5,
        }],
        trades: vec![oe_store::Trade {
            transaction_date: "2026-11-17".into(),
            code: "P".into(),
            shares: Some(1000.0),
            price: Some(100.0),
            issuer_name: "Example Corp".into(),
            ticker: Some("EXMP".into()),
            receipt: sample_receipt(),
        }],
        holdings: vec![oe_store::Holding {
            issuer_cik: 320193,
            issuer_name: "Example Corp".into(),
            class_title: "Common Stock".into(),
            submission_type: "SCHEDULE 13D".into(),
            percent: Some(6.5),
            receipt: sample_receipt(),
        }],
        contests: vec![oe_store::ContestFiling {
            subject_name: "Example Corp".into(),
            form: "DFAN14A".into(),
            receipt: sample_receipt(),
        }],
        official: Some(oe_store::OfficialSummary {
            bioguide: "P000197".into(),
            name: "Example Member".into(),
            terms: vec!["Rep. CA-11 (2023-2025)".into()],
            committees: vec![(
                "Ways and Means".into(),
                Some("Member".into()),
                "2026-01-01".into(),
            )],
            reports: 2,
            scanned_reports: 0,
            first_filed: Some("2024-01-01".into()),
            last_filed: Some("2026-01-01".into()),
            recent: vec![(
                "2026-01-01".into(),
                "20000001".into(),
                false,
                "https://disclosures-clerk.house.gov/public_disc/ptr-pdfs/2026/20000001.pdf".into(),
            )],
        }),
        fund: Some(oe_store::FundSummary {
            filer_cik: 1,
            latest_period: "2026-06-30".into(),
            latest_filed_on: "2026-08-14".into(),
            positions: 10,
            value_usd: 1_000_000.0,
        }),
        relationships: Some(oe_store::RelationshipSummary {
            total: 2,
            reports_for: 1,
            reported_by: 0,
            group_member: 1,
            joint_filer: 0,
            co_reporter: 0,
            parent_name: Some("Parent LLC".into()),
        }),
    }
}

#[test]
fn serialized_json_fields_and_csv_headers_are_documented_in_api_v1_md() {
    let sections: BTreeMap<String, String> = parse_doc_endpoints(API_DOCS)
        .into_iter()
        .map(|(_, path, body)| (path, body))
        .collect();
    // Shared shapes section covers Receipt, Alert, PersonCard, FlowDay.
    let shared_doc = API_DOCS.split("## Endpoints").next().unwrap_or(API_DOCS);

    let check_payload = |endpoint: &str, json_text: &str| {
        let parsed = oe_edgar::json::parse(json_text).unwrap_or_else(|e| {
            panic!("serializer for {endpoint} emitted invalid JSON: {e}\n{json_text}")
        });
        let mut keys = BTreeSet::new();
        collect_json_keys(&parsed, &mut keys);
        let section = sections
            .get(endpoint)
            .unwrap_or_else(|| panic!("missing section for {endpoint} in docs/api-v1.md"));
        for k in keys {
            let documented = has_identifier(section, &k) || has_identifier(shared_doc, &k);
            assert!(
                documented,
                "JSON key `{k}` emitted by {endpoint} is not documented in docs/api-v1.md"
            );
        }
    };

    check_payload(
        "/v1/status",
        &status_json(oe_store::Status {
            filings: 1,
            bulk_filings: 1,
            amendment_filings: 0,
            joint_filings: 0,
            amendments_loaded: 0,
            amendments_held_back: 0,
            amendments_ambiguous: 0,
            amendments_waiting: 0,
            transactions: 1,
            transactions_known_now: 1,
            form144_notices: 1,
            schedule13_filings: 1,
            contest_filings: 1,
            trading_arrangements: 1,
            earliest_accepted: Some("2015-01-01".into()),
            latest_accepted: Some("2026-12-01".into()),
            migrations: vec!["0001_init".into()],
        }),
    );

    {
        let receipt = oe_store::Receipt {
            accession: "0000000010-26-000001".into(),
            url: "https://www.sec.gov/Archives/edgar/data/10/000000001026000001/".into(),
            known_on: "2026-02-02".into(),
            filing_date_only: false,
        };
        let row = oe_store::AsOfRow {
            id: 1,
            accession: "0000000010-26-000001".into(),
            row_in_filing: 0,
            owner_cik: 10,
            owner_name: Some("Doe Jane".into()),
            derivative: false,
            transaction_date: "2026-01-30".into(),
            code: "P".into(),
            shares: Some(100.0),
            price: Some(10.0),
            acquired_disposed: Some("A".into()),
            shares_after: Some(1000.0),
            direct_indirect: Some("D".into()),
            form_type: "4".into(),
            known_at: "2026-02-02T20:00:00Z".into(),
            supersedes_id: None,
            receipt: receipt.clone(),
        };
        let point = oe_store::HoldingPoint {
            shares: 1000.0,
            transaction_date: "2026-01-30".into(),
            receipt: receipt.clone(),
        };
        check_payload(
            "/v1/filing",
            &filing_json(&oe_store::FilingView {
                accession: "0000000010-26-000001".into(),
                form_type: "4".into(),
                kind: "ownership",
                filer_cik: 10,
                accepted_at: Some("2026-02-02T20:00:00Z".into()),
                accepted_time_et: Some("15:00:00".into()),
                known_on: "2026-02-02".into(),
                filing_date_only: false,
                source: "xml".into(),
                source_url: "https://www.sec.gov/".into(),
                fetched_at: Some("2026-02-03T00:00:00Z".into()),
                raw_sha256: Some("ab".into()),
                url: "https://www.sec.gov/".into(),
                issuer_cik: Some(99),
                issuer_name: Some("Example Inc".into()),
                ticker: Some("EX".into()),
                owners: vec![oe_store::FilingOwner {
                    cik: 10,
                    name: "Doe Jane".into(),
                    roles: "director".into(),
                }],
                rows: vec![oe_store::FilingLine {
                    row: row.clone(),
                    replaces: Some((row.clone(), vec!["shares"])),
                    replaced_by: None,
                }],
                held_rows: vec![row.clone()],
                amends: Some(oe_store::AmendmentRef {
                    amendment: receipt.clone(),
                    form_type: "4/A".into(),
                    original_accession: Some("0000000010-26-000000".into()),
                    replaces_accession: None,
                    outcome: "held_back".into(),
                    reason: "does not restate".into(),
                }),
                amended_by: vec![],
                comparisons: vec![oe_store::AmendmentComparison {
                    earlier: oe_store::VersionRef {
                        receipt: receipt.clone(),
                        form_type: "4".into(),
                        accepted_time_et: Some("15:00:00".into()),
                    },
                    later: oe_store::VersionRef {
                        receipt: receipt.clone(),
                        form_type: "4/A".into(),
                        accepted_time_et: Some("10:00:00".into()),
                    },
                    reason: "restates 1 row(s)".into(),
                    changed: vec![oe_store::RowChange {
                        before: row.clone(),
                        after: row.clone(),
                        changed: vec!["shares"],
                    }],
                    unchanged: 0,
                    added: vec![row.clone()],
                    not_repeated: vec![row.clone()],
                }],
                sections: vec![oe_store::Section {
                    title: "Notice".into(),
                    columns: vec!["Field".into()],
                    rows: vec![vec!["x".into()]],
                }],
                events: vec![oe_store::EventRef {
                    key: "k".into(),
                    rule_id: "insider.cluster_buy@1".into(),
                    known_on: Some("2026-02-02".into()),
                    headline: "h".into(),
                }],
            }),
        );
        check_payload(
            "/v1/company/as-of",
            &as_of_json(&oe_store::CompanyAsOf {
                issuer_cik: 99,
                as_of: "2026-02-10".into(),
                window_from: "2025-02-11".into(),
                cutoff: "2026-02-11T05:00:00Z".into(),
                then_total: 1,
                then_rows: vec![row.clone()],
                late_total: 1,
                corrections_total: 1,
                holdings_total: 1,
                comparison: oe_store::Comparison {
                    late: vec![row.clone()],
                    corrections: vec![oe_store::AsOfCorrection {
                        before: row.clone(),
                        after: row.clone(),
                        changed: vec!["shares"],
                    }],
                    restated_unchanged: 0,
                    holdings: vec![oe_store::HoldingChange {
                        owner_cik: 10,
                        owner_name: Some("Doe Jane".into()),
                        direct_indirect: Some("D".into()),
                        then: Some(point.clone()),
                        now: Some(point),
                    }],
                    holdings_same: 0,
                },
                held_back_total: 1,
                held_back: vec![oe_store::HeldBack {
                    amendment: receipt.clone(),
                    original_accession: Some("0000000010-26-000001".into()),
                    outcome: "held_back".into(),
                    reason: "does not restate the report".into(),
                }],
                stakes_then_total: 1,
                stakes_changes_total: 1,
                stakes: oe_store::StakeComparison {
                    then: vec![oe_store::StakePoint {
                        holder_name: "Alpha Fund LP".into(),
                        holder_cik: Some(10),
                        reporting_persons: 2,
                        submission_type: "SCHEDULE 13D".into(),
                        schedule: "D".into(),
                        class_title: "Common Stock".into(),
                        event_date: Some("2026-01-20".into()),
                        shares: Some(600_000.0),
                        percent: Some(6.0),
                        days_after_event: Some(3),
                        receipt: receipt.clone(),
                    }],
                    exited_then: 0,
                    changes: vec![oe_store::StakeChange {
                        holder_name: "Alpha Fund LP".into(),
                        holder_cik: Some(10),
                        then: Some(oe_store::StakePoint {
                            holder_name: "Alpha Fund LP".into(),
                            holder_cik: Some(10),
                            reporting_persons: 2,
                            submission_type: "SCHEDULE 13D".into(),
                            schedule: "D".into(),
                            class_title: "Common Stock".into(),
                            event_date: Some("2026-01-20".into()),
                            shares: Some(600_000.0),
                            percent: Some(6.0),
                            days_after_event: Some(3),
                            receipt: receipt.clone(),
                        }),
                        now: oe_store::StakePoint {
                            holder_name: "Alpha Fund LP".into(),
                            holder_cik: Some(10),
                            reporting_persons: 2,
                            submission_type: "SCHEDULE 13D/A".into(),
                            schedule: "D".into(),
                            class_title: "Common Stock".into(),
                            event_date: Some("2026-02-09".into()),
                            shares: Some(920_000.0),
                            percent: Some(9.2),
                            days_after_event: Some(2),
                            receipt,
                        },
                        kind: "changed",
                    }],
                    unchanged: 0,
                    undated_after: 0,
                },
            }),
        );
    }

    check_payload(
        "/v1/sources",
        &data_health_json(&oe_store::DataHealth {
            today: "2026-12-11".into(),
            checked_at: "2026-12-11T15:00:00Z".into(),
            sources: vec![oe_store::SourceHealth {
                key: "form345",
                label: "Insider trades",
                rows: 1,
                earliest: Some("2015-01-02".into()),
                latest: Some("2026-12-10".into()),
                loaded_at: Some("2026-12-11T14:00:00Z".into()),
                expect_days: 4,
                state: oe_store::Freshness::Current,
                days_behind: Some(1),
                detail: Some("latest quarter 2026-06-30".into()),
                lag: "two business days",
                coverage: "from 2015",
            }],
            builds: vec![oe_store::BuildHealth {
                key: "events",
                label: "Events list",
                built_at: Some("2026-12-11T15:00:00Z".into()),
                newest_input: Some("2026-12-11T14:00:00Z".into()),
                outdated: false,
                command: "oe events-build",
            }],
        }),
    );

    check_payload(
        "/v1/flow",
        &flow_json(
            &[oe_store::FlowDay {
                day: "2026-11-18".into(),
                buy_value: 100.0,
                buys: 1,
                sell_value: 50.0,
                sells: 1,
            }],
            0,
        ),
    );

    check_payload(
        "/v1/events/counts",
        &counts_json(&[("2026-11-18".into(), "insider.cluster_buy@1".into(), 2)]),
    );

    let sample_trade = oe_store::InsiderTrade {
        accession: "0000320193-26-000001".into(),
        filed: "2026-11-18".into(),
        first_trade: "2026-11-17".into(),
        last_trade: "2026-11-17".into(),
        issuer_cik: 320193,
        issuer_name: "Example Corp".into(),
        ticker: Some("EXMP".into()),
        owner_cik: 1,
        owner_name: "Example Person".into(),
        investor_id: Some("inv:cik:1".into()),
        is_director: true,
        is_officer: true,
        is_ten_percent: false,
        is_other: false,
        officer_title: Some("CEO".into()),
        roles: vec![oe_store::RoleGroup::Ceo],
        code: "P".into(),
        shares: 1000.0,
        priced_shares: 1000.0,
        avg_price: Some(100.0),
        value: Some(100_000.0),
        shares_after: Some(11_000.0),
        pct_change: Some(10.0),
        plan: Some(false),
        amended: false,
        suspect: false,
        suspect_reason: None,
        owners: vec![oe_store::TradeOwner {
            cik: 1,
            name: "Example Person".into(),
            investor_id: Some("inv:cik:1".into()),
            is_director: true,
            is_officer: true,
            is_ten_percent: false,
            is_other: false,
            officer_title: Some("CEO".into()),
            roles: vec![oe_store::RoleGroup::Ceo],
        }],
        filing_date_only: false,
    };
    check_payload(
        "/v1/insider-trades",
        &insider_trades_json(
            &oe_store::InsiderTradePage {
                total: 1,
                since: "2026-10-19".into(),
                rows: vec![sample_trade.clone()],
            },
            50,
            0,
        ),
    );
    let trades_hdr = oe_store::insider_trades_csv(&[sample_trade])
        .lines()
        .next()
        .unwrap()
        .to_string();
    assert!(
        sections["/v1/insider-trades.csv"].contains(&trades_hdr),
        "insider-trades.csv header not documented verbatim in docs/api-v1.md:\n{trades_hdr}"
    );

    // Alert JSON embedded inside /v1/events
    let sample_alert = oe_alerts::Alert {
        key: "insider.cluster_buy@1|320193|2026-11-18".into(),
        rule_id: "insider.cluster_buy@1",
        amount_usd: Some(500_000.0),
        percent: Some(1.5),
        known_on: oe_core::Date::from_ymd(2026, 11, 18),
        fresh_on: None,
        issuer_cik: Some(oe_core::Cik(320193)),
        issuer_name: Some("Example Corp".into()),
        ticker: Some("EXMP".into()),
        headline: "Cluster buy".into(),
        details: vec!["detail".into()],
        people: vec![oe_alerts::Person {
            cik: Some(oe_core::Cik(1)),
            name: "Example Person".into(),
            investor_id: Some("inv:cik:1".into()),
        }],
        receipts: vec![oe_alerts::Receipt {
            accession: "0000320193-26-000001".into(),
            form: Some("4".into()),
            url: "https://www.sec.gov/Archives/edgar/data/320193/000032019326000001/".into(),
        }],
        buyers_by_day: vec![(oe_core::Date::from_ymd(2026, 11, 18).unwrap(), 3)],
    };
    check_payload("/v1/events", &oe_alerts::render::json(&sample_alert));

    check_payload(
        "/v1/lookup",
        &lookup_json(&oe_store::Lookup::Found(vec![sample_card()])),
    );
    check_payload("/v1/lookup", &lookup_json(&oe_store::Lookup::NeedsAName));
    check_payload(
        "/v1/match",
        &match_json(&oe_store::PageMatches {
            people: vec![("Jane Q. Doe".into(), sample_card())],
            companies: vec![oe_store::CompanyMatch {
                ticker: "ACME".into(),
                cik: 1,
                name: "Acme Corp".into(),
            }],
        }),
    );
    check_payload(
        "/v1/watchlist/new",
        &watch_news_json(&oe_store::WatchNews {
            read_at: "2026-12-25T14:08:15.123456Z".into(),
            newest: Default::default(),
            items: vec![oe_store::PinNews {
                key: "company:99".into(),
                checked: vec!["ownership"],
                rows: vec![oe_store::NewFiling {
                    id: "0000000010-26-000001".into(),
                    kind: "ownership",
                    form: "4/A".into(),
                    amendment: true,
                    who: vec!["Doe Jane".into(), "Doe \"Joint\" Trust".into()],
                    trades: vec![oe_store::NewTrade {
                        code: "P".into(),
                        derivative: false,
                        acquired_disposed: Some("A".into()),
                        rows: 2,
                        shares: Some(100.0),
                        price_min: Some(1.5),
                        price_max: None,
                        price_missing: true,
                        first_trade: "2026-12-01".into(),
                        last_trade: "2026-12-02".into(),
                    }],
                    notices: vec![oe_store::NewNotice {
                        class_title: "Common".into(),
                        units: None,
                    }],
                    house: vec![oe_store::NewHouseTrade {
                        tx_type: "P".into(),
                        asset: "Example Co".into(),
                        amount: "$1,001 - $15,000".into(),
                        tx_date: None,
                        owner: Some("SP".into()),
                    }],
                    ..Default::default()
                }],
                recent: vec!["0000000010-26-000001".into()],
                ..Default::default()
            }],
        }),
    );
    check_payload(
        "/v1/investor/card",
        &format!("{{\"card\":{}}}", card_json(&sample_card())),
    );

    check_payload(
        "/v1/company",
        &company_json(&oe_store::Company {
            cik: 320193,
            name: "Example Corp".into(),
            ticker: Some("EXMP".into()),
            former_names: vec![oe_store::FormerNameRow {
                name: "Old Corp".into(),
                from_on: Some("2010-01-01".into()),
                to_on: Some("2020-01-01".into()),
            }],
            filings: 5,
            first_on: Some("2020-01-01".into()),
            last_on: Some("2026-11-18".into()),
            insiders: vec![oe_store::CompanyInsider {
                owner_cik: 1,
                name: "Example Person".into(),
                director: true,
                officer: false,
                ten_percent_owner: false,
                other: false,
                titles: vec!["Director".into()],
                first_on: "2020-01-01".into(),
                last_on: "2026-11-18".into(),
                filings: 2,
            }],
            trades: vec![oe_store::CompanyTrade {
                transaction_date: "2026-11-17".into(),
                code: "P".into(),
                owner_name: "Example Person".into(),
                shares: Some(100.0),
                price: Some(50.0),
                receipt: sample_receipt(),
            }],
            flow: vec![("2026-11-17".into(), 5000.0, 1, 0.0, 0)],
        }),
    );

    check_payload(
        "/v1/company/context",
        &super::contextjson::context_json(&{
            let item = |kind: &str| oe_store::FinItem {
                concept: "Assets".into(),
                kind: kind.into(),
                period_start: None,
                period_end: "2026-09-26".into(),
                filed: "2026-11-03".into(),
                value: 404.5e9,
                receipt: sample_receipt(),
            };
            oe_store::CompanyContext {
                cik: 320193,
                industry: Some(oe_store::Industry {
                    sic: "3571".into(),
                    description: "Electronic Computers".into(),
                    division: "D".into(),
                    division_name: "Manufacturing".into(),
                }),
                peers: vec![oe_store::Peer {
                    cik: 2,
                    name: "Peer Corp".into(),
                    ticker: Some("PEER".into()),
                    managers: Some(100),
                    shares: Some(1e9),
                }],
                peers_total: 20,
                peers_basis: "managers".into(),
                peers_period: Some("2026-06-30".into()),
                former_names: vec![oe_store::FormerNameRow {
                    name: "Old Corp".into(),
                    from_on: None,
                    to_on: Some("2020-01-01".into()),
                }],
                financials: oe_store::Financials {
                    metrics: vec![oe_store::FinMetric {
                        key: "total_assets".into(),
                        label: "Total assets".into(),
                        latest: Some(item("balance")),
                        annual: Some(item("balance")),
                    }],
                    annual: vec![oe_store::AnnualPoint {
                        period_end: "2026-09-26".into(),
                        revenue: Some(1.0),
                        revenue_concept: Some("Revenues".into()),
                        net_income: Some(0.5),
                        net_income_concept: Some("NetIncomeLoss".into()),
                    }],
                    shares_outstanding: Some(oe_store::SharesFact {
                        shares: 1.5e10,
                        period: "2026-06-30".into(),
                        as_of: "2026-07-17".into(),
                        concept: "dei:EntityCommonStockSharesOutstanding".into(),
                        receipt: sample_receipt(),
                    }),
                },
                badge: Some(oe_store::StatusBadge {
                    kind: "delisting".into(),
                    label: "Form 25".into(),
                    known_on: "2026-01-02".into(),
                    receipt: sample_receipt(),
                }),
                status: vec![oe_store::StatusEvent {
                    kind: "delisting".into(),
                    label: "Form 25".into(),
                    known_on: "2026-01-02".into(),
                    form: "25".into(),
                    item: "".into(),
                    receipt: sample_receipt(),
                }],
                eight_k: vec![oe_store::EightK {
                    form: "8-K".into(),
                    known_on: "2026-11-01".into(),
                    items: vec![oe_store::EightKItem {
                        item: "2.02".into(),
                        name: "Reported results (earnings)".into(),
                    }],
                    receipt: sample_receipt(),
                }],
                eight_k_total: 1,
                contests: vec![oe_store::ContestRow {
                    form: "DFAN14A".into(),
                    known_on: "2026-03-01".into(),
                    filers: vec!["Activist LP".into()],
                    receipt: sample_receipt(),
                }],
                contests_total: 1,
                form144: vec![oe_store::Form144Row {
                    notice_date: Some("2026-05-01".into()),
                    filed_on: "2026-05-01".into(),
                    seller: "Example Person".into(),
                    investor_id: Some("inv:cik:1".into()),
                    relationships: vec!["Officer".into()],
                    classes: vec![oe_store::Form144Class {
                        class_title: "Common".into(),
                        units: Some(100.0),
                        market_value: Some(5000.0),
                    }],
                    receipt: sample_receipt(),
                }],
                form144_total: 1,
                plans: vec![oe_store::PlanRow {
                    filed_on: "2026-05-02".into(),
                    report_type: Some("10-Q".into()),
                    period_end: Some("2026-03-31".into()),
                    person: Some("Example Person".into()),
                    title: Some("CEO".into()),
                    investor_id: None,
                    adopted: true,
                    terminated: false,
                    rule_10b5_1: true,
                    adoption_date: Some("2026-02-01".into()),
                    termination_date: None,
                    receipt: sample_receipt(),
                }],
                plans_total: 1,
            }
        }),
    );

    check_payload(
        "/v1/trades",
        &marks_json(&[oe_store::TradeMark {
            day: "2026-11-17".into(),
            issuer_cik: 320193,
            issuer_name: "Example Corp".into(),
            ticker: Some("EXMP".into()),
            owner_cik: 1,
            owner_name: "Example Person".into(),
            code: "P".into(),
            trades: 1,
            shares: 100.0,
            value: 5000.0,
            priced_shares: 100.0,
            plan_trades: 0,
            plan_known: 1,
            receipt: sample_receipt(),
        }]),
    );

    check_payload(
        "/v1/history",
        &history_json(
            &oe_store::PriceStatus {
                imported_at: Some("2026-11-25".into()),
                source: Some("stooq.zip".into()),
                symbols: 10,
                first_day: Some("2014-01-02".into()),
                last_day: Some("2026-11-24".into()),
                series_ok: 8,
                series_mismatch: 1,
                series_unchecked: 1,
                outcomes: 100,
                benchmark: true,
            },
            &[oe_store::OutcomeSummary {
                kind: "event".into(),
                family: "insider.cluster_buy".into(),
                count: 10,
                horizons: vec![oe_store::HorizonStats {
                    days: 252,
                    n: 10,
                    median_return: Some(0.1),
                    median_excess: Some(0.02),
                    mean_excess: Some(0.03),
                    share_up: Some(0.6),
                    share_beat: Some(0.5),
                }],
            }],
        ),
    );

    check_payload(
        "/v1/history/insiders",
        &records_json(&[oe_store::InsiderRecord {
            owner_cik: 1,
            name: "Example Person".into(),
            buys: 12,
            measured: 10,
            months: 8,
            companies: 2,
            median_return_12m: Some(0.1),
            median_excess_12m: Some(0.02),
            shrunk_excess_12m: Some(0.01),
            ci_low_12m: Some(-0.05),
            ci_high_12m: Some(0.07),
            share_beat_12m: Some(0.5),
            last_buy: Some("2026-01-01".into()),
        }]),
    );

    check_payload(
        "/v1/history/extremes",
        &outcomes_json(&[oe_store::OutcomeRow {
            kind: "event".into(),
            reference: "k".into(),
            family: "insider.cluster_buy".into(),
            issuer_cik: 320193,
            issuer_name: "Example Corp".into(),
            ticker: Some("EXMP".into()),
            owner_cik: Some(1),
            traded_on: Some("2025-01-02".into()),
            known_on: "2025-01-03".into(),
            value: Some(500_000.0),
            entry_day: "2025-01-06".into(),
            returns: [
                Some(0.01),
                Some(0.02),
                Some(0.03),
                Some(0.04),
                Some(0.0),
                Some(0.0),
                Some(0.0),
                Some(0.0),
            ],
        }]),
    );

    check_payload(
        "/v1/holdings/fund",
        &manager_holdings_json(&oe_store::ManagerHoldings {
            filer_cik: 1067983,
            name: "Example Fund".into(),
            period: "2026-06-30".into(),
            prev_period: Some("2026-03-31".into()),
            filed_on: "2026-08-14".into(),
            accession: "0001067983-26-000001".into(),
            positions: 1,
            value_usd: 1_000_000.0,
            periods: vec![("2026-06-30".into(), 1, 1_000_000.0)],
            rows: vec![oe_store::PositionRow {
                issuer_cik: Some(320193),
                issuer_name: "Example Corp".into(),
                class_title: "COM".into(),
                put_call: None,
                share_type: "SH".into(),
                shares: 10_000.0,
                value_usd: 1_000_000.0,
                prev_shares: Some(8_000.0),
                prev_value_usd: Some(800_000.0),
                pct_of_company: Some(1.0),
                shares_suspect: false,
            }],
        }),
    );

    let move_quarter = oe_store::MovePeriod {
        period: "2026-06-30".into(),
        prev_period: "2026-03-31".into(),
        managers_both: 2,
        managers_only_now: 1,
        managers_only_prev: 0,
        companies: 1,
        unlinked_positions: 1,
        unlinked_value_usd: 1.0,
        linked_value_usd: 2.0,
        suspect_left_out: 0,
        splits: 0,
        matched_by_name: 0,
    };
    check_payload(
        "/v1/holdings/managers",
        &managers_json(&oe_store::ManagerList {
            period: Some("2026-06-30".into()),
            total: 1,
            rows: vec![oe_store::ManagerListRow {
                filer_cik: 1067983,
                name: "Example Fund".into(),
                period: "2026-06-30".into(),
                positions: 3,
                value_usd: 1_000_000.0,
                quarters: 2,
            }],
        }),
    );

    let compare_row = oe_store::CompareRow {
        issuer_cik: Some(320193),
        issuer_name: "Example Corp".into(),
        ticker: Some("EXMP".into()),
        class_title: "COM".into(),
        class_before: Some("COM SHS".into()),
        matched_by_name: false,
        shares_from: Some(100.0),
        value_from: Some(1_000.0),
        shares_to: Some(150.0),
        value_to: Some(1_600.0),
        kind: oe_store::MoveKind::Added,
        split_factor: Some(2.0),
        share_change_pct: Some(50.0),
        value_change_usd: 600.0,
        traded_usd: Some(533.0),
    };
    let comparison = oe_store::QuarterCompare {
        filer_cik: 1067983,
        name: "Example Fund".into(),
        quarters: vec![oe_store::ManagerQuarter {
            period: "2026-06-30".into(),
            positions: 1,
            value_usd: 1_600.0,
        }],
        from: Some("2026-03-31".into()),
        to: Some("2026-06-30".into()),
        problem: None,
        missing: Vec::new(),
        splits_unchecked: Vec::new(),
        other_lines: 0,
        rows: vec![compare_row.clone()],
    };
    check_payload(
        "/v1/holdings/compare",
        &compare_json(&comparison, 1, std::slice::from_ref(&compare_row)),
    );
    let compare_hdr = oe_store::compare_csv(&comparison, &[&compare_row])
        .lines()
        .next()
        .unwrap()
        .to_string();
    assert!(
        sections["/v1/holdings/compare.csv"].contains(&compare_hdr),
        "compare.csv header not documented verbatim in docs/api-v1.md:\n{compare_hdr}"
    );

    check_payload(
        "/v1/holdings/moves",
        &company_moves_json(&oe_store::MovesPage {
            quarter: Some(move_quarter.clone()),
            periods: vec!["2026-06-30".into()],
            total: 1,
            rows: vec![oe_store::CompanyMove {
                issuer_cik: 320193,
                issuer_name: "Example Corp".into(),
                ticker: Some("EXMP".into()),
                holders_prev: 1,
                holders_now: 2,
                new_n: 1,
                added_n: 0,
                trimmed_n: 0,
                closed_n: 0,
                new_value: 1.0,
                added_value: 0.0,
                trimmed_value: 0.0,
                closed_value: 0.0,
                value_now: 2.0,
                largest: Some((1067983, "Example Fund".into())),
                split_adjusted: false,
            }],
        }),
    );
    check_payload(
        "/v1/holdings/moves/positions",
        &position_moves_json(&oe_store::MovesPage {
            quarter: Some(move_quarter),
            periods: vec!["2026-06-30".into()],
            total: 1,
            rows: vec![oe_store::PositionMove {
                filer_cik: 1067983,
                manager: "Example Fund".into(),
                issuer_cik: 320193,
                issuer_name: "Example Corp".into(),
                ticker: None,
                value_prev: 0.0,
                value_now: 5.0,
                amount_usd: 5.0,
                split_adjusted: false,
            }],
        }),
    );

    check_payload(
        "/v1/holdings/company",
        &company_holders_json(&oe_store::CompanyHolders {
            issuer_cik: 320193,
            period: "2026-06-30".into(),
            prev_period: Some("2026-03-31".into()),
            holders: 1,
            shares: 10_000.0,
            value_usd: 1_000_000.0,
            new_holders: 0,
            sold_out: 0,
            left_out: 0,
            outstanding: Some(oe_store::Outstanding {
                shares: 1_000_000.0,
                as_of: "2026-06-30".into(),
                concept: "dei:EntityCommonStockSharesOutstanding".into(),
                accession: "0000320193-26-000001".into(),
            }),
            history: vec![oe_store::HolderQuarter {
                period: "2026-06-30".into(),
                holders: 1,
                shares: 10_000.0,
                value_usd: 1_000_000.0,
                outstanding: Some(1_000_000.0),
            }],
            rows: vec![oe_store::HolderRow {
                filer_cik: 1067983,
                name: "Example Fund".into(),
                shares: 10_000.0,
                value_usd: 1_000_000.0,
                prev_shares: Some(8_000.0),
                filed_on: "2026-08-14".into(),
                accession: "0001067983-26-000001".into(),
                has_members: true,
            }],
        }),
    );

    check_payload(
        "/v1/holdings/changes",
        &changes_json(
            320193,
            &[oe_store::QuarterChange {
                period: "2026-06-30".into(),
                holders: 10,
                shares: 100_000.0,
                outstanding: Some(1_000_000.0),
                prev_period: Some("2026-03-31".into()),
                new_holders: 1,
                closed_holders: 1,
                increased: 2,
                decreased: 2,
                bought_shares: 5_000.0,
                sold_shares: 3_000.0,
                top_buyers: vec![oe_store::Mover {
                    filer_cik: 1067983,
                    name: "Buyer Fund".into(),
                    shares_before: 1000.0,
                    shares_after: 6000.0,
                    family_size: 3,
                }],
                top_sellers: vec![oe_store::Mover {
                    filer_cik: 1067984,
                    name: "Seller Fund".into(),
                    shares_before: 4000.0,
                    shares_after: 1000.0,
                    family_size: 1,
                }],
            }],
        ),
    );

    check_payload(
        "/v1/holdings/profile",
        &manager_profile_json(&oe_store::ManagerProfile {
            filer_cik: 1067983,
            period: "2026-06-30".into(),
            loaded_quarters: 4,
            sic_coverage_pct: 95.0,
            quarters: vec![oe_store::QuarterStat {
                period: "2026-06-30".into(),
                positions: 10,
                value_usd: 1_000_000.0,
                top1_pct: 20.0,
                top10_pct: 100.0,
                half_value_positions: 3,
                change: Some(oe_store::Change {
                    prev_period: "2026-03-31".into(),
                    new_positions: 1,
                    closed_positions: 1,
                    added_to: 2,
                    trimmed: 2,
                    bought_usd: 100_000.0,
                    sold_usd: 80_000.0,
                    turnover_pct: 8.0,
                }),
            }],
            long_held: vec![oe_store::LongHeld {
                issuer_cik: Some(320193),
                issuer_name: "Example Corp".into(),
                quarters: 4,
                value_usd: 200_000.0,
            }],
            sectors: vec![oe_store::SectorShare {
                division: "D".into(),
                name: "Manufacturing".into(),
                value_usd: 500_000.0,
                pct: 50.0,
                prev_pct: Some(48.0),
            }],
            industries: vec![oe_store::IndustryShare {
                description: "Electronic Computers".into(),
                value_usd: 500_000.0,
                pct: 50.0,
            }],
        }),
    );

    check_payload(
        "/v1/holdings/family",
        &family_json(&oe_store::FamilyView {
            filer_cik: 1067983,
            period: "2026-06-30".into(),
            accession: "0001067983-26-000001".into(),
            total_value_usd: 1_000_000.0,
            own_value_usd: 400_000.0,
            listed: vec![oe_store::IncludedManager {
                sequence: 1,
                cik: Some(1067984),
                name: "Sub Manager".into(),
            }],
            parts: vec![oe_store::FamilyPart {
                managers: "1".into(),
                who: vec![oe_store::IncludedManager {
                    sequence: 1,
                    cik: Some(1067984),
                    name: "Sub Manager".into(),
                }],
                value_usd: 600_000.0,
                holdings: 5,
            }],
        }),
    );

    check_payload(
        "/v1/holders",
        &holder_view_json(&oe_store::HolderView {
            issuer_cik: 320193,
            period: Some("2026-06-30".into()),
            outstanding: Some(oe_store::Outstanding {
                shares: 1_000_000.0,
                as_of: "2026-06-30".into(),
                concept: "dei:EntityCommonStockSharesOutstanding".into(),
                accession: "0000320193-26-000001".into(),
            }),
            total_lines: 1,
            managers_13f: 1,
            stakes_listed: 0,
            stakes_exited: 0,
            insiders_listed: 0,
            insider_filings: 4,
            insider_latest_filed_on: Some("2026-05-01".into()),
            insider_details_missing: 0,
            insider_amendments_held_back: 1,
            insider_amendments_ambiguous: 0,
            insider_amendments_unlinked: 0,
            rows: vec![oe_store::HolderLine {
                name: "Example Fund".into(),
                ciks: vec![1067983],
                linked_by: "cik".into(),
                roles: Some("10% Owner".into()),
                shares: 10_000.0,
                sources: vec![oe_store::HolderSource {
                    kind: "13f".into(),
                    as_of: "2026-06-30".into(),
                    filed_on: "2026-08-14".into(),
                    shares: Some(10_000.0),
                    percent: Some(1.0),
                    detail: "13F".into(),
                    receipt: "https://www.sec.gov/Archives/edgar/data/1067983/000106798326000001/"
                        .into(),
                    security_title: None,
                    not_repeated_in: None,
                    from_holding: false,
                }],
            }],
        }),
    );

    check_payload(
        "/v1/network",
        &super::networkjson::network_json(&oe_store::Network {
            center: "inv:cik:1".into(),
            depth: 1,
            all_time: false,
            as_of: "2026-12-20".into(),
            period_13f: Some("2026-09-30".into()),
            nodes: vec![oe_store::NetNode {
                id: "co:2".into(),
                kind: "company",
                label: "Example Corp".into(),
                ticker: Some("EXM".into()),
                cik: Some(2),
                summary: "Director · Ann".into(),
                depth: 1,
                more: Some(3),
            }],
            edges: vec![oe_store::NetEdge {
                from: "inv:cik:1".into(),
                to: "co:2".into(),
                kind: "director".into(),
                label: "Director".into(),
                why: "The latest Form 4 ticks Director.".into(),
                on: Some("2026-06-01".into()),
                since: Some("2025-01-01".into()),
                accession: Some("0000000001-26-000001".into()),
                url: Some("https://www.sec.gov/Archives/edgar/data/1/000000000126000001/".into()),
                weight: 0.85,
            }],
            truncated: 3,
            node_limit_hit: false,
        }),
    );

    check_payload(
        "/v1/network/interlocks",
        &super::networkjson::interlocks_json(&oe_store::Interlocks {
            cik: 1,
            name: "Example Corp".into(),
            ticker: Some("EXM".into()),
            as_of: "2026-12-20".into(),
            board_people: 5,
            interlocks: vec![oe_store::Interlock {
                cik: 2,
                name: "Other Corp".into(),
                ticker: None,
                people: vec![oe_store::SharedRole {
                    investor_id: "inv:cik:9".into(),
                    name: "Ann".into(),
                    role_here: "Director".into(),
                    role_there: "CFO".into(),
                    here_on: "2026-01-01".into(),
                    there_on: "2026-02-01".into(),
                    here_accession: "0000000001-26-000001".into(),
                    here_url: "https://www.sec.gov/".into(),
                    there_accession: "0000000002-26-000001".into(),
                    there_url: "https://www.sec.gov/".into(),
                }],
            }],
        }),
    );

    check_payload(
        "/v1/network/leaders",
        &super::networkjson::leaders_json(&oe_store::Leaders {
            as_of: "2026-12-20".into(),
            multi_board_people: 2,
            people: vec![oe_store::LeaderPerson {
                investor_id: "inv:cik:9".into(),
                name: "Ann".into(),
                companies_total: 2,
                companies: vec![oe_store::LeaderCompany {
                    cik: 1,
                    name: "Example Corp".into(),
                    ticker: Some("EXM".into()),
                    role: "Director".into(),
                    on: "2026-01-01".into(),
                }],
            }],
            companies: vec![oe_store::LeaderCompanyRow {
                cik: 1,
                name: "Example Corp".into(),
                ticker: None,
                connected: 3,
                shared_people: 2,
            }],
        }),
    );

    check_payload(
        "/v1/funds/company",
        &company_funds_json(&oe_store::CompanyFunds {
            issuer_cik: 320193,
            latest_report: "2026-06-30".into(),
            counted_from: "2026-03-31".into(),
            funds: 1,
            shares: 5_000.0,
            value_usd: 500_000.0,
            short_funds: 0,
            short_shares: 0.0,
            outstanding: Some((1_000_000.0, "2026-06-30".into())),
            rows: vec![oe_store::FundRow {
                series_key: "S000004310".into(),
                series_name: "Example Index Fund".into(),
                registrant_cik: 100,
                registrant_name: "Example Trust".into(),
                report_date: "2026-06-30".into(),
                filed_on: "2026-08-15".into(),
                shares: 5_000.0,
                value_usd: 500_000.0,
                pct_of_fund: Some(2.0),
                net_assets: Some(25_000_000.0),
                accession: "0000000100-26-000001".into(),
            }],
        }),
    );

    check_payload(
        "/v1/funds/series",
        &fund_series_json(&oe_store::FundSeries {
            series_key: "S000004310".into(),
            series_id: Some("S000004310".into()),
            series_name: "Example Index Fund".into(),
            registrant_cik: 100,
            registrant_name: "Example Trust".into(),
            report_date: "2026-06-30".into(),
            filed_on: "2026-08-15".into(),
            accession: "0000000100-26-000001".into(),
            net_assets: Some(25_000_000.0),
            holdings: 1,
            stock_value_usd: 500_000.0,
            reports: vec![("2026-06-30".into(), Some(25_000_000.0), 1)],
            rows: vec![oe_store::SeriesHolding {
                issuer_cik: Some(320193),
                issuer_name: "Example Corp".into(),
                title: "Common Stock".into(),
                short: false,
                shares: 5_000.0,
                value_usd: 500_000.0,
                pct_of_fund: Some(2.0),
                country: Some("US".into()),
            }],
        }),
    );

    check_payload(
        "/v1/investor",
        &investor_json(&oe_store::InvestorView {
            investor_id: "inv:cik:1".into(),
            redirected_from: None,
            kind: "person".into(),
            kind_by: "form4".into(),
            display_name: "Example Person".into(),
            first_on: Some("2020-01-01".into()),
            last_on: Some("2026-11-18".into()),
            filings: 5,
            identities: vec![("cik:1".into(), "insider".into())],
            links: vec![oe_store::registry::Link2 {
                identity_key: "cik:1".into(),
                rule_id: "registry.same_cik@1".into(),
                tier: "A".into(),
                evidence_url: None,
                evidence_accession: None,
                known_on: Some("2020-01-01".into()),
                note: "same CIK".into(),
            }],
            aliases: vec![(
                "Example Person".into(),
                "form4".into(),
                Some("2020-01-01".into()),
                Some("2026-11-18".into()),
            )],
            relationships: vec![oe_store::registry::RelationView {
                other_id: "inv:cik:2".into(),
                other_name: "Other Fund".into(),
                kind: "joint_filer".into(),
                rule_id: "registry.joint_filer@1".into(),
                evidence_accession: "0000320193-26-000001".into(),
                evidence_url: Some("https://www.sec.gov/".into()),
                filings: 2,
                first_on: Some("2025-01-01".into()),
                last_on: Some("2026-01-01".into()),
                other_is_parent: Some(false),
            }],
        }),
    );

    check_payload(
        "/v1/company/washington",
        &crate::serve::washingtonjson::washington_json(&washington_sample()),
    );

    let tally = oe_store::npx::Tally {
        reports: 2,
        for_: 10.0,
        ..Default::default()
    };
    let matter = oe_store::npx::Matter {
        matter_no: 1,
        wording: "Say on pay".into(),
        categories: vec!["SECTION 14A SAY-ON-PAY VOTES"],
        by_holder: Some(false),
        group: "say_on_pay",
        funds: Some(tally.clone()),
        managers: None,
    };
    check_payload(
        "/v1/votes/company",
        &crate::serve::votesjson::company_votes_json(
            &oe_store::CompanyVotes {
                cik: 99,
                name: Some("Example Corp".into()),
                seasons: vec![2026],
                season: Some(2026),
                meetings: vec![oe_store::npx::summarise_meeting(
                    "2026-05-14".into(),
                    2,
                    0,
                    vec![matter],
                    25,
                )],
            },
            &[oe_store::SeasonCoverage {
                season: 2026,
                fund_reports: 1,
                manager_reports: 1,
                last_filed: "2026-08-31".into(),
            }],
        ),
    );
    check_payload(
        "/v1/votes/matter",
        &crate::serve::votesjson::matter_votes_json(&oe_store::MatterVotes {
            matter_no: 1,
            cik: 99,
            name: Some("Example Corp".into()),
            meeting_date: "2026-05-14".into(),
            wording: "Say on pay".into(),
            voters_total: 1,
            voters: vec![oe_store::npx::Voter {
                filer_cik: 1100,
                filer_name: "Example Trust".into(),
                kind: "fund".into(),
                series_id: Some("S000000001".into()),
                series_name: Some("Example ETF".into()),
                for_: 10.0,
                against: 0.0,
                abstain: 0.0,
                withhold: 0.0,
                other: 0.0,
                against_mgmt: 0.0,
                with_mgmt: 10.0,
                mgmt_unknown: false,
                known_on: "2026-08-20".into(),
                url: "https://www.sec.gov/".into(),
            }],
        }),
    );
    let vote = oe_store::npx::FilerVote {
        matter_no: 1,
        cik: 99,
        name: Some("Example Corp".into()),
        date: "2026-05-14".into(),
        wording: "Say on pay".into(),
        for_: 0.0,
        against: 10.0,
        abstain: 0.0,
        withhold: 0.0,
        other: 0.0,
        against_mgmt: 10.0,
        with_mgmt: 0.0,
    };
    check_payload(
        "/v1/votes/fund",
        &format!(
            "{{\"votes\":{}}}",
            crate::serve::votesjson::filer_votes_json(&oe_store::FilerVotes {
                filer_cik: 1100,
                filer_name: "Example Trust".into(),
                kind: "fund".into(),
                series_id: Some("S000000001".into()),
                series_name: Some("Example ETF".into()),
                seasons: vec![2026],
                season: 2026,
                meetings_total: 1,
                matters_total: 1,
                against_mgmt_total: 1,
                meetings: vec![oe_store::npx::FilerMeeting {
                    cik: 99,
                    name: Some("Example Corp".into()),
                    ticker: Some("EXM".into()),
                    date: "2026-05-14".into(),
                    matters: 1,
                    against_mgmt_matters: 1,
                }],
                against_mgmt: vec![vote.clone()],
                company: vec![vote],
                filings: vec![oe_store::npx::FilerReport {
                    url: "https://www.sec.gov/".into(),
                    filed_on: "2026-08-20".into(),
                    amendment: false,
                    mgmt_unknown: false,
                }],
            })
        ),
    );

    check_payload(
        "/v1/company/private-raises",
        &private_raises_json(&oe_store::PrivateRaises {
            cik: 99,
            offerings_total: 1,
            offerings: vec![oe_store::PrivateOffering {
                accession: "0000000001-26-000001".into(),
                url: "https://www.sec.gov/".into(),
                file_number: Some("021-100001".into()),
                filed_on: "2026-09-30".into(),
                first_filed_on: "2026-09-01".into(),
                statements: 2,
                submission_type: "D/A".into(),
                issuer_name: "Example Corp".into(),
                entity_type: Some("Corporation".into()),
                industry_group: Some("Other".into()),
                fund_type: None,
                exemptions: vec!["06b".into()],
                first_sale_on: Some("2026-09-01".into()),
                total_offering: Some(5_000_000.0),
                total_offering_indefinite: false,
                amount_sold: Some(1_000_000.0),
                remaining: None,
                remaining_indefinite: true,
                investors: Some(12),
                minimum_investment: Some(25_000.0),
                related: vec![oe_store::RelatedPersonOut {
                    name: "Jane Doe".into(),
                    relationships: vec!["Director".into()],
                    clarification: Some("Chair".into()),
                    investor_id: Some("inv:cik:1".into()),
                }],
            }],
            years: vec![oe_store::YearTotal {
                year: 2026,
                offerings: 1,
                amount_sold: 1_000_000.0,
                amount_offered: 5_000_000.0,
            }],
        }),
    );

    check_payload(
        "/v1/investor/form-d",
        &investor_form_d_json(&oe_store::InvestorFormD {
            total: 1,
            roles: vec![oe_store::FormDRole {
                accession: "0000000001-26-000001".into(),
                url: "https://www.sec.gov/".into(),
                issuer_cik: 99,
                issuer_name: "Example Corp".into(),
                file_number: None,
                filed_on: "2026-09-30".into(),
                name_as_filed: "Jane Doe".into(),
                relationships: vec!["Promoter".into()],
                clarification: None,
                total_offering: None,
                total_offering_indefinite: true,
                amount_sold: Some(1.0),
                first_sale_on: None,
            }],
        }),
    );

    check_payload(
        "/v1/investor/notices",
        &notices_json(&oe_store::InvestorNotices {
            form144_total: 1,
            form144: vec![oe_store::Form144Item {
                accession: "0000320193-26-000002".into(),
                url: "https://www.sec.gov/".into(),
                company_cik: 320193,
                company_name: "Example Corp".into(),
                ticker: Some("EXMP".into()),
                notice_date: Some("2026-11-18".into()),
                filed_on: Some("2026-11-18".into()),
                class_title: Some("Common".into()),
                units: Some(1000.0),
                market_value: Some(100_000.0),
                classes: vec![oe_store::Form144Class {
                    class_title: "Common".into(),
                    units: Some(1000.0),
                    market_value: Some(100_000.0),
                }],
                plan_adoption_dates: vec!["2026-01-01".into()],
                relationships: vec!["Officer".into()],
            }],
            plans_total: 1,
            plans: vec![oe_store::PlanItem {
                accession: "0000320193-26-000003".into(),
                url: "https://www.sec.gov/".into(),
                company_cik: 320193,
                company_name: "Example Corp".into(),
                ticker: Some("EXMP".into()),
                report_type: Some("10-Q".into()),
                period_end: Some("2026-09-30".into()),
                filed_on: Some("2026-11-01".into()),
                title: Some("CEO".into()),
                adopted: true,
                terminated: false,
                rule_10b5_1: true,
                adoption_date: Some("2026-08-01".into()),
                termination_date: None,
                securities_amount: Some(10_000.0),
                duration_days: Some(365),
            }],
        }),
    );

    check_payload(
        "/v1/review",
        &review_json(&oe_store::ReviewPage {
            total: 1,
            by_rule: vec![("registry.f144_near_name@1".into(), 1)],
            built_at: Some("2026-12-01T00:00:00Z".into()),
            corrections_applied: 1,
            items: vec![oe_store::ReviewEntry {
                item_id: 1,
                rule_id: "registry.f144_near_name@1".into(),
                identity_key: "f144:320193:JONES".into(),
                subject: "Jones".into(),
                context: "Example Corp".into(),
                note: "near name".into(),
                evidence_accession: Some("0000320193-26-000001".into()),
                evidence_url: Some("https://www.sec.gov/".into()),
                candidates: vec![oe_store::ReviewCandidate {
                    investor_id: "inv:cik:1".into(),
                    anchor: "cik:1".into(),
                    display_name: "Jones, J.".into(),
                    kind: "person".into(),
                    filings: 2,
                    first_on: Some("2025-01-01".into()),
                    last_on: Some("2026-01-01".into()),
                    detail: Some("Officer".into()),
                }],
            }],
            history_total: 1,
            history: vec![oe_store::ReviewDecision {
                seq: 1,
                action: "link".into(),
                identity_a: "f144:320193:JONES".into(),
                name_a: "Jones".into(),
                identity_b: "cik:1".into(),
                name_b: "Jones, J.".into(),
                proof: "0000320193-26-000001".into(),
                proof_url: Some("https://www.sec.gov/".into()),
                reviewer: "alice".into(),
                decided_on: "2026-12-01".into(),
                note: "same person".into(),
                applied: true,
                outcome: "linked".into(),
            }],
        }),
    );

    check_payload(
        "/v1/officials/trades",
        &official_trades_json(
            1,
            &oe_store::OfficialTradeFilter {
                limit: 50,
                offset: 0,
                ..Default::default()
            },
            &[oe_store::OfficialTrade {
                bioguide: Some("P000197".into()),
                member: "Example Member".into(),
                doc_id: "20000001".into(),
                line_no: 1,
                filed_on: Some("2026-01-05".into()),
                report_url: "https://disclosures-clerk.house.gov/".into(),
                owner: Some("SP".into()),
                asset: "Example Corp".into(),
                ticker: Some("EXMP".into()),
                asset_type: Some("ST".into()),
                tx_type: "P".into(),
                tx_date: Some("2026-01-02".into()),
                amount: "$15,001 - $50,000".into(),
                amount_min: Some(15001),
                amount_max: Some(50000),
                description: None,
                issuer_cik: Some(320193),
            }],
        ),
    );

    check_payload(
        "/v1/officials/active",
        &activity_json(&[oe_store::MemberActivity {
            bioguide: "P000197".into(),
            name: "Example Member".into(),
            trades: 5,
            buys: 3,
            sales: 2,
            low_total: 50_000,
            high_total: 100_000,
            first_trade: Some("2025-01-01".into()),
            last_trade: Some("2026-01-01".into()),
            top_tickers: vec!["EXMP".into()],
        }]),
    );

    let side = |trades, members, low, high, open| oe_store::SideFigures {
        trades,
        members,
        low,
        high,
        open,
    };
    check_payload(
        "/v1/officials/rankings",
        &super::rankingsjson::ranking_json(&oe_store::Ranking {
            filter: oe_store::RankingFilter {
                since: Some("2025-01-01".into()),
                until: Some("2025-12-31".into()),
                owner: Some("spouse".into()),
                committee: Some("HSAG".into()),
                sector: Some("D".into()),
                limit: 25,
                ..Default::default()
            },
            counted: 3,
            repeats_merged: 1,
            left_out: oe_store::LeftOut {
                no_company: 1,
                after_report: 2,
                exchanges: 3,
                not_linked: 4,
            },
            total_buys: 2,
            total_sales: 1,
            companies_total: 1,
            companies: vec![oe_store::CompanyRank {
                key: "cik:320193".into(),
                cik: Some(320193),
                ticker: Some("EXMP".into()),
                tickers: vec!["EXMP".into()],
                name: "Example Corp".into(),
                sector: "D".into(),
                sector_name: "Manufacturing".into(),
                sic_description: Some("Electronic computers".into()),
                buy: side(2, 2, 2002, 30000, true),
                sale: side(1, 1, 1001, 15000, false),
                latest: Some("2025-05-01".into()),
                top_buyers: vec![oe_store::RankMember {
                    bioguide: "P000197".into(),
                    name: "Example Member".into(),
                    trades: 2,
                }],
                top_sellers: vec![],
            }],
            sectors: vec![oe_store::SectorRank {
                letter: "D".into(),
                name: "Manufacturing".into(),
                companies: 1,
                buy: side(2, 2, 2002, 30000, true),
                sale: side(1, 1, 1001, 15000, false),
            }],
            committee_as_of: Some("2026-11-24".into()),
        }),
    );
    check_payload(
        "/v1/officials/committees",
        &super::rankingsjson::committee_choices_json(&oe_store::CommitteeChoices {
            as_of: Some("2026-11-24".into()),
            committees: vec![oe_store::CommitteeChoice {
                id: "HSAG".into(),
                name: "House Committee on Agriculture".into(),
                chamber: "house".into(),
                members: 50,
                traded: 7,
            }],
        }),
    );
    let seat = |id: &str, parent: Option<&str>| oe_store::Seat {
        id: id.into(),
        parent_id: parent.map(str::to_string),
        chamber: "house".into(),
        name: "Example".into(),
        title: Some("Chair".into()),
        rank: Some(1),
        side: Some("majority".into()),
    };
    // The member form shares the section with the list form.
    check_payload(
        "/v1/officials/committees",
        &super::rankingsjson::member_committees_json(&oe_store::MemberCommittees {
            bioguide: "P000197".into(),
            as_of: Some("2026-11-24".into()),
            committees: oe_store::nest_seats(vec![
                seat("HSAG", None),
                seat("HSAG03", Some("HSAG")),
            ]),
        }),
    );

    let sample_model_run = oe_store::StoredModelRun {
        run_id: 1,
        model_id: "insider.next_buyer@1".into(),
        track: 1,
        method: "model_method@1".into(),
        spec_sha256: "abc".into(),
        ledger_date: Some("2026-12-01".into()),
        price_end: None,
        train_start: Some("2019-01-01".into()),
        train_end: Some("2024-12-31".into()),
        lockbox_start: "2025-01-01".into(),
        lockbox_end: "2026-10-31".into(),
        lockbox_opened: true,
        survivors_only: false,
        no_live_edge: true,
        verdict: "kill".into(),
        metrics_json: "{}".into(),
        reliability_json: "[]".into(),
        weights_json: "{}".into(),
        ran_at: "2026-12-05T00:00:00Z".into(),
    };
    check_payload(
        "/v1/models",
        &models_list_json(std::slice::from_ref(&sample_model_run)),
    );
    check_payload("/v1/models/run", &model_run_json(&sample_model_run));
    check_payload(
        "/v1/research",
        &research_json(
            Some(
                r#"{"schema":"oe.research_ui.v1","study":"s","spec_sha256":"a","k_comparisons":23,"draws":1000,"started":"t","finished":"t","hardware":"L4","gates":{"min_lift":0.015,"max_ece":0.02,"max_cox_abs_intercept":0.2},"targets":[{"target":"next_buyer","question":"q","short":"s","model_id":"m","export_rows":2,"export_positives":1,"scored_rows":1,"scored_positives":1,"issuers":1,"first_year":2019,"last_year":2024,"decision":"d","candidate_arm":"r2_filings","drivers_arm":"r2_all","drivers":[{"feature":"f","share":0.5}],"rows":[{"arm":"base","arm_label":"b","learner":"lgbm_free","learner_label":"l","hypothesis":"reference","features":5,"vs_base":{"skill":0.0,"low":0.0,"high":0.0},"vs_r1":null,"roc_auc":0.7,"ece":0.01,"ece_low":0.01,"ece_high":0.02,"cox_intercept":0.0,"cox_slope":1.0,"positive_years_vs_base":1,"positive_years_vs_r1":1,"years_required":1,"graduates":false,"per_year":[{"year":2019,"cases":1,"positives":1,"skill_vs_base":0.0,"skill_vs_r1":0.0}],"reliability":[{"bin":1,"cases":1,"predicted":0.5,"observed":0.5}]}]}]}"#,
            ),
            &[r#"{"schema":"oe.forward_status.v1","model_id":"m","method":"x","spec_sha256":"a","artifact_sha256":"b","trained_through":"2026-09-01","train_rows":1,"train_positives":1,"horizon_days":30,"lockbox_start":"2026-11-01","lockbox_end":"2027-10-31","ready_after":"2027-11-30","ledger_date":"2026-12-04","opened":false,"cases":1,"issuers":1,"resolved":0,"pending":1,"by_month":[{"month":"2026-11","cases":1,"resolved":0}]}"#.to_string()],
        ),
    );
    check_payload(
        "/v1/models/score",
        &model_scores_json(&[oe_store::StoredModelScore {
            run_id: 1,
            model_id: "insider.next_buyer@1".into(),
            case_ref: "case-1".into(),
            issuer_cik: 320193,
            known_on: "2026-11-01".into(),
            split: "lockbox".into(),
            prob: 0.25,
            ci_low: 0.15,
            ci_high: 0.35,
            base_rate: 0.20,
            similar_n: 50,
            receipts_json: "[]".into(),
        }]),
    );

    // Verify StudyRun + StudyFigure JSON keys and CSV headers against /v1/studies*.
    let sample_study_run = oe_store::StudyRun {
        run_id: 1,
        study_id: "insider.buy_by_role@1".into(),
        method: "method@1".into(),
        cluster: None,
        comparisons: 1,
        spec_sha256: "abc".into(),
        ledger_date: None,
        price_end: "2026-11-24".into(),
        run_at: "2026-12-04T00:00:00Z".into(),
        draws: 100,
        seed: 1,
        seconds: 1.0,
        survivors_only: true,
        figures: vec![oe_store::Figure {
            scenario: Some("delist_-100".into()),
            kind: oe_store::FigureKind::Group,
            grp: "ceo".into(),
            horizon: 252,
            counts: oe_store::Counts::default(),
            median_m: Some(0.01),
            m_range: Some(oe_store::Range {
                lo: -0.02,
                hi: 0.04,
                adj_lo: -0.03,
                adj_hi: 0.05,
            }),
            share_beat: Some(0.5),
            share_range: None,
            median_x: Some(0.01),
            median_r: Some(0.05),
            median_sector_m: Some(0.0),
            sector_n: 10,
            ended_median_r63: None,
            ended_r63_n: 0,
            clusters: 5,
            top_cluster_share: Some(0.1),
        }],
        cases: Vec::new(),
    };
    check_payload(
        "/v1/studies",
        &crate::studyjson::run_json(&oe_store::STUDIES[0], &sample_study_run),
    );

    let fig_hdr = crate::studycmd::figures_csv(&sample_study_run)
        .lines()
        .next()
        .unwrap()
        .to_string();
    assert!(
        sections["/v1/studies/figures.csv"].contains(&fig_hdr),
        "figures.csv header not documented verbatim in docs/api-v1.md:\n{fig_hdr}"
    );
    let case_hdr = crate::studycmd::cases_csv(&sample_study_run)
        .lines()
        .next()
        .unwrap()
        .to_string();
    assert!(
        sections["/v1/studies/cases.csv"].contains(&case_hdr),
        "cases.csv header not documented verbatim in docs/api-v1.md:\n{case_hdr}"
    );

    // Verify /v1/lab* serializer keys against docs/api-v1.md.
    let sample_row = oe_store::lab::StrategyRow {
        hash: "a".repeat(64),
        name: "demo".into(),
        created_at: "2026-12-14".into(),
        json: "{}".into(),
        dev_runs: 1,
        holdout_runs: 0,
        frozen: false,
    };
    let sample_dev = oe_store::lab::DevRunSummary {
        window_start: Some("2016-01-01".into()),
        window_end: Some("2024-12-13".into()),
        ann_return: Some(0.05),
        spy_ann_return: Some(0.10),
        trades: Some(40.0),
        excess_mean: Some(-0.02),
        excess_lo: Some(-0.08),
        excess_hi: Some(0.04),
        deflated_sharpe: Some(0.5),
        unpriceable_share: Some(0.1),
    };
    check_payload(
        "/v1/lab",
        &super::labjson::lab_json(
            Some("2026-12-11"),
            4,
            0,
            20,
            &[super::labjson::StrategyLine {
                row: &sample_row,
                tier: "T1",
                family: "insider.cluster_buy".into(),
                dev: Some(&sample_dev),
            }],
        ),
    );
    check_payload(
        "/v1/lab/strategy",
        &super::labjson::strategy_json(
            &sample_row,
            "T1",
            &Some(oe_store::lab::StoredRun {
                run_id: 1,
                strategy_hash: "a".repeat(64),
                method: "lab_method@1".into(),
                run_at: "2026-12-14".into(),
                price_end: "2026-12-11".into(),
                window_start: "2016-01-01".into(),
                window_end: "2024-12-13".into(),
                is_holdout: false,
                trial_number: Some(1),
                result: "{}".into(),
            }),
            &None,
            0,
            &[],
        ),
    );
    check_payload(
        "/v1/lab/recommendations",
        &super::labjson::recommendations_json(&oe_store::lab_recommend::Recommendations {
            as_of: "2026-12-11".into(),
            price_end: "2026-12-11".into(),
            price_age_days: 1,
            stale: false,
            heading: "Heading".into(),
            sentence: oe_store::lab_recommend::SENTENCE,
            frozen_strategies: 1,
            trials: 4,
            holdout_looks: 0,
            rows: vec![oe_store::lab_recommend::Recommendation {
                issuer_cik: 320193,
                name: Some("Apple Inc.".into()),
                ticker: Some("AAPL".into()),
                picks: vec![oe_store::lab_recommend::PickBy {
                    strategy: "demo".into(),
                    hash: "a".repeat(64),
                    tier: oe_lab::Tier::T1,
                    family: "insider.cluster_buy".into(),
                    known_on: "2026-12-10".into(),
                    receipt: "0001-26-000001".into(),
                    rank_value: 100.0,
                    last_close: 200.0,
                    change_since_entry: Some(0.01),
                    excess_lo: Some(-0.05),
                    excess_mean: Some(-0.01),
                    excess_hi: Some(0.03),
                    deflated_sharpe: Some(0.5),
                    from_holdout: false,
                    forward: None,
                    frozen: false,
                    small_band: false,
                    unpriceable_share: Some(0.1),
                }],
                best_tier: oe_lab::Tier::T1,
                evidence: vec!["History".into()],
                against: vec![oe_store::lab_recommend::Flag {
                    severity: "warn",
                    text: "flag".into(),
                }],
                serious: false,
            }],
            caveats: vec!["caveat".into()],
        }),
    );
}

fn washington_sample() -> oe_store::Washington {
    let report = oe_store::CurrentReport {
        uuid: "11111111-1111-1111-1111-111111111111".into(),
        filing_type: "Q1".into(),
        year: 2026,
        quarter: 1,
        known_on: "2026-04-10".into(),
        registrant: "Example Firm".into(),
        client: "Example Corp".into(),
        income: Some(20_000.0),
        expenses: None,
        lobbyists: 2,
        covered_positions: 1,
        url: "https://lda.gov/filings/public/filing/x/print/".into(),
        issues: vec![("TAX".into(), "Taxation".into())],
    };
    let lobbying = oe_store::summarize_lobbying(
        vec![oe_store::LoadedPeriod {
            year: 2026,
            quarter: 1,
            read_on: "2026-05-01".into(),
        }],
        Some("2026-05-01".into()),
        vec![report],
    );
    oe_store::Washington {
        cik: 99,
        lobbying,
        contracts: Some(oe_store::Contracts {
            loaded: true,
            fetched_on: Some("2026-12-21".into()),
            years: vec![oe_store::FiscalYear {
                year: 2027,
                amount: 1.0,
                unfinished: true,
            }],
            agencies: vec![("Department of Defense".into(), 1.0)],
            recipients: vec![oe_store::ContractRecipient {
                id: "aaa-P".into(),
                uei: Some("EXAMPLEUEI01".into()),
                name: "EXAMPLE CORP".into(),
                level: "P".into(),
            }],
        }),
    }
}

#[test]
fn watchlist_pins_are_checked_before_the_database_is_asked() {
    let pins =
        |body: &str| super::handlers::watch_pins(&oe_edgar::json::parse(body).expect("test JSON"));
    let ok = pins(
        r#"{"items":[{"key":"company:99","kind":"company","cik":99,"since":null},
            {"key":"i","kind":"investor","id":"inv:cik:10","since":"2026-12-25T14:08:15.123456Z",
             "seen":["0000000010-26-000001","20000001"]}]}"#,
    )
    .unwrap();
    assert_eq!(ok[0].id, oe_store::PinId::Company(99));
    assert_eq!((ok[0].since.as_deref(), ok[0].seen.len()), (None, 0));
    assert_eq!(ok[1].since.as_deref(), Some("2026-12-25T14:08:15.123456Z"));
    assert_eq!(ok[1].seen.len(), 2);

    // A marker that cannot be read is refused, never taken as "seen" or "none".
    for bad in [
        r#"{}"#,
        r#"{"items":[]}"#,
        r#"{"items":[{"key":"a","kind":"company","cik":-1}]}"#,
        r#"{"items":[{"key":"a","kind":"company","cik":1.5}]}"#,
        r#"{"items":[{"key":"a","kind":"investor"}]}"#,
        r#"{"items":[{"key":"a","kind":"name","id":"Doe"}]}"#,
        r#"{"items":[{"key":"a","kind":"company","cik":1,"since":"yesterday"}]}"#,
        r#"{"items":[{"key":"a","kind":"company","cik":1,"since":"2026-12-25T25:08:15.123456Z"}]}"#,
        r#"{"items":[{"key":"a","kind":"company","cik":1,"since":5}]}"#,
        r#"{"items":[{"key":"a","kind":"company","cik":1,"seen":"x"}]}"#,
        r#"{"items":[{"key":"a","kind":"company","cik":1,"seen":["x' OR 1"]}]}"#,
    ] {
        assert!(pins(bad).is_err(), "{bad}");
    }
    let nine = [r#"{"key":"a","kind":"company","cik":1}"#; 9].join(",");
    assert!(pins(&format!("{{\"items\":[{nine}]}}")).is_err());
}
