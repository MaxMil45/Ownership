//! Tests against a real PostgreSQL server. They are `#[ignore]`d so the normal
//! test run needs no database. To run them, point `OE_TEST_DATABASE_URL` at a
//! scratch database (each test makes its own schema and drops it afterwards, so
//! nothing else in the database is touched):
//!
//! ```powershell
//! $env:OE_TEST_DATABASE_URL = "postgres://user:password@localhost:5432/ownership_test"
//! cargo test -p oe-store --test postgres -- --ignored --test-threads=1
//! ```

use oe_store::{load_batch, migrate, prepare, status, Client, LinkReport, Prepared, Sidecar};
use std::path::PathBuf;

/// A connection whose search_path is a private schema, dropped on `finish`.
struct Scratch {
    client: Client,
    schema: String,
}

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let url = std::env::var("OE_TEST_DATABASE_URL")
            .expect("set OE_TEST_DATABASE_URL to run the PostgreSQL tests");
        let mut client = oe_store::connect(&url).expect("connect");
        let schema = format!("oe_test_{}_{tag}", std::process::id());
        client
            .batch_execute(&format!(
                "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}; SET search_path TO {schema}"
            ))
            .expect("make scratch schema");
        Scratch { client, schema }
    }

    fn finish(mut self) {
        self.client
            .batch_execute(&format!("DROP SCHEMA {} CASCADE", self.schema))
            .expect("drop scratch schema");
    }
}

fn real_fixtures() -> Vec<Prepared> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/form4/real");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "xml"))
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| {
            let xml = std::fs::read_to_string(p).unwrap();
            let meta = std::fs::read_to_string(p.with_extension("meta.txt")).unwrap();
            prepare(&xml, &Sidecar::parse(&meta)).unwrap()
        })
        .collect()
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn migrate_is_idempotent() {
    let mut s = Scratch::new("migrate");
    assert_eq!(
        migrate(&mut s.client).unwrap(),
        [
            "0001_init",
            "0002_amendments",
            "0003_bulk",
            "0004_link_index",
            "0005_other_forms",
            "0006_officials",
            "0007_people",
            "0008_event_feed",
            "0009_lookup_indexes",
            "0010_prices",
            "0011_house_transactions",
            "0012_13f",
            "0013_sec_companies",
            "0014_shares_outstanding",
            "0015_fund_trusts",
            "0016_issuer_sic",
            "0017_issuer_alias",
            "0018_registry",
            "0019_relationships",
            "0020_f13_other_manager",
            "0021_review_evidence",
            "0022_review_history",
            "0023_event_feed_investors",
            "0024_f13_event_cache",
            "0025_issuer_directory",
            "0026_f13_members",
            "0027_nport",
            "0028_studies",
            "0029_study_clusters",
            "0030_efficiency_and_method3",
            "0031_models",
            "0032_price_status_adjusted",
            "0033_study_scenario",
            "0034_outcome_build",
            "0035_link_override",
            "0036_distress_inputs",
            "0037_eight_k_document",
            "0038_forward_prediction",
            "0039_schedule13_text",
            "0040_schedule13_text_versions",
            "0041_step_stamp",
            "0042_lab",
            "0043_price_raw_close_index",
            "0044_open_market_index",
            "0045_form_d",
            "0046_washington",
            "0047_fund_moves",
            "0048_npx_votes",
            "0049_ownership_details"
        ]
    );
    assert!(
        migrate(&mut s.client).unwrap().is_empty(),
        "second run applies nothing"
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn loads_the_real_fixtures_and_a_repeat_changes_nothing() {
    let mut s = Scratch::new("load");
    migrate(&mut s.client).unwrap();
    let batch = real_fixtures();
    let expected_rows: u64 = batch.iter().map(|p| p.ledger_rows().len() as u64).sum();
    assert_eq!(expected_rows, 68);

    let first = load_batch(&mut s.client, &batch).unwrap();
    assert_eq!((first.filings_new, first.filings_existing), (25, 0));
    assert_eq!((first.rows_new, first.rows_existing), (expected_rows, 0));
    assert_eq!(first.amendment_rows, 17);
    assert!(first.changed_source.is_empty());
    // Of the five amendments only the NVIDIA Form 5/A has its original among
    // the fixtures: it restates both rows. The other four wait.
    assert_eq!(
        first.links,
        LinkReport {
            loaded: 1,
            rows_loaded: 2,
            held_back: 0,
            ambiguous: 0,
            waiting: 4
        }
    );

    let again = load_batch(&mut s.client, &batch).unwrap();
    assert_eq!((again.filings_new, again.filings_existing), (0, 25));
    assert_eq!((again.rows_new, again.rows_existing), (0, expected_rows));
    assert_eq!(
        again.links,
        LinkReport {
            waiting: 4,
            ..LinkReport::default()
        }
    );

    let st = status(&mut s.client).unwrap();
    assert_eq!(st.filings, 25);
    assert_eq!(st.amendment_filings, 5);
    assert_eq!(st.joint_filings, 2);
    assert_eq!(
        (
            st.amendments_loaded,
            st.amendments_held_back,
            st.amendments_ambiguous,
            st.amendments_waiting
        ),
        (1, 0, 0, 4)
    );
    // Two amendment rows joined the ledger and hide the two rows they replace.
    assert_eq!(st.transactions as u64, expected_rows + 2);
    assert_eq!(st.transactions_known_now as u64, expected_rows);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn stored_values_match_the_filing() {
    let mut s = Scratch::new("values");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();

    // Tesla 2026-04-21: disposition to the issuer, 96,000,000 shares at price 0,
    // from a filing accepted at 2026-04-23T... (UTC) per its sidecar.
    let row = s
        .client
        .query_one(
            "SELECT t.code, t.shares::text, t.price_per_share::text, t.issuer_cik,
                    t.known_at = f.accepted_at, f.form_type, length(f.raw_sha256)
             FROM insider_transaction t JOIN filing f USING (accession)
             WHERE t.accession = '0001104659-26-047678'",
            &[],
        )
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "D");
    assert_eq!(row.get::<_, String>(1), "96000000");
    assert_eq!(row.get::<_, String>(2), "0");
    assert_eq!(row.get::<_, i64>(3), 1_318_605);
    assert!(
        row.get::<_, bool>(4),
        "known_at is the filing's acceptance time"
    );
    assert_eq!(row.get::<_, String>(5), "4");
    assert_eq!(row.get::<_, i32>(6), 64);

    // Joint filing: filer is the first owner.
    let filer: i64 = s
        .client
        .query_one(
            "SELECT filer_cik FROM filing WHERE accession = '0001193125-26-445930'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(filer, 1_067_983);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn eastern_acceptance_times_are_converted_by_the_server_with_daylight_saving() {
    let mut s = Scratch::new("tz");
    migrate(&mut s.client).unwrap();
    let base = &real_fixtures()[0];
    let xml_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/form4/real/aapl_0001140361-26-038674.xml");
    let xml = std::fs::read_to_string(xml_path).unwrap();
    assert_eq!(base.filing.accession.len(), 20);

    // Summer (EDT, UTC-4) and winter (EST, UTC-5), same wall-clock time.
    for (accession, eastern, expected_utc) in [
        (
            "0000000001-26-000001",
            "2026-10-05T18:42:45",
            "2026-10-05 22:42:45",
        ),
        (
            "0000000001-26-000002",
            "2026-01-15T18:42:45",
            "2026-01-15 23:42:45",
        ),
    ] {
        let side = Sidecar {
            accession: Some(accession.into()),
            accepted_eastern: Some(eastern.into()),
            ..Sidecar::default()
        };
        let p = prepare(&xml, &side).unwrap();
        load_batch(&mut s.client, &[p]).unwrap();
        let got: String = s
            .client
            .query_one(
                "SELECT to_char(accepted_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') FROM filing WHERE accession = $1",
                &[&accession],
            )
            .unwrap()
            .get(0);
        assert_eq!(got, expected_utc, "{eastern}");
    }
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn the_ledger_is_append_only() {
    let mut s = Scratch::new("append");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    let update = s.client.batch_execute("UPDATE filing SET form_type = 'X'");
    assert!(update.is_err(), "UPDATE must be rejected by the trigger");
    let delete = s.client.batch_execute("DELETE FROM insider_transaction");
    assert!(delete.is_err(), "DELETE must be rejected by the trigger");
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn a_changed_source_is_reported_and_not_overwritten() {
    let mut s = Scratch::new("changed");
    migrate(&mut s.client).unwrap();
    let mut batch = real_fixtures();
    load_batch(&mut s.client, &batch).unwrap();

    let original = batch[0].filing.raw_sha256.clone();
    batch[0].filing.raw_sha256 = "0".repeat(64);
    let report = load_batch(&mut s.client, &batch).unwrap();
    assert_eq!(report.changed_source, [batch[0].filing.accession.clone()]);
    let stored: String = s
        .client
        .query_one(
            "SELECT raw_sha256 FROM filing WHERE accession = $1",
            &[&batch[0].filing.accession],
        )
        .unwrap()
        .get(0);
    assert_eq!(stored, original, "the stored hash is never rewritten");
    s.finish();
}

const FORM5: &str = "0001045810-25-000054";
const FORM5A: &str = "0001045810-25-000070";

fn fixture(name: &str) -> Prepared {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/form4/real")
        .join(name);
    let xml = std::fs::read_to_string(p.with_extension("xml")).unwrap();
    let meta = std::fs::read_to_string(p.with_extension("meta.txt")).unwrap();
    prepare(&xml, &Sidecar::parse(&meta)).unwrap()
}

/// A copy of a prepared filing under another accession number and time.
fn copy_as(p: &Prepared, accession: &str, accepted_at: &str) -> Prepared {
    let mut c = p.clone();
    c.filing.accession = accession.into();
    c.filing.accepted_at = accepted_at.into();
    c.filing.raw_sha256 = format!("{:0>64}", accession.replace('-', ""));
    for t in &mut c.transactions {
        t.accession = accession.into();
    }
    for d in &mut c.transaction_details {
        d.accession = accession.into();
    }
    for h in &mut c.holdings {
        h.accession = accession.into();
    }
    c
}

type Link = (String, Option<String>, Option<String>);

fn link(client: &mut Client, amendment: &str) -> Link {
    let r = client
        .query_one(
            "SELECT outcome, original_accession, replaces_accession
             FROM amendment_link WHERE amendment_accession = $1",
            &[&amendment],
        )
        .unwrap();
    (r.get(0), r.get(1), r.get(2))
}

/// The NVIDIA owner's rows visible at a moment, as `accession:row`.
fn visible(client: &mut Client, as_of: &str) -> Vec<String> {
    client
        .query(
            "SELECT accession || ':' || row_in_filing
             FROM insider_transaction_as_of($1::text::timestamptz)
             WHERE issuer_cik = 1045810 AND owner_cik = 1636665 ORDER BY 1",
            &[&as_of],
        )
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect()
}

fn rows_of(accession: &str) -> Vec<String> {
    vec![format!("{accession}:0"), format!("{accession}:1")]
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn a_linked_amendment_replaces_its_original_only_from_its_acceptance_on() {
    let mut s = Scratch::new("pit");
    migrate(&mut s.client).unwrap();
    load_batch(
        &mut s.client,
        &[
            fixture("nvda_0001045810-25-000054"),
            fixture("nvda_0001045810-25-000070"),
        ],
    )
    .unwrap();
    assert_eq!(
        link(&mut s.client, FORM5A),
        ("loaded".into(), Some(FORM5.into()), Some(FORM5.into()))
    );
    // Form 5 accepted 2025-03-12 22:58 UTC, the 5/A 2025-03-22 00:44 UTC.
    assert!(visible(&mut s.client, "2025-03-12 12:00:00+00").is_empty());
    assert_eq!(
        visible(&mut s.client, "2025-03-21 12:00:00+00"),
        rows_of(FORM5)
    );
    assert_eq!(
        visible(&mut s.client, "2026-01-01 00:00:00+00"),
        rows_of(FORM5A)
    );
    // Each amendment row points at the row in the same position.
    let pairs: Vec<(i32, i32)> = s
        .client
        .query(
            "SELECT n.row_in_filing, o.row_in_filing FROM insider_transaction n
             JOIN insider_transaction o ON o.id = n.supersedes_id
             WHERE n.accession = $1 AND o.accession = $2 ORDER BY 1",
            &[&FORM5A, &FORM5],
        )
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    assert_eq!(pairs, [(0, 0), (1, 1)]);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn an_amendment_loaded_before_its_original_waits_and_links_later() {
    let mut s = Scratch::new("wait");
    migrate(&mut s.client).unwrap();
    let first = load_batch(&mut s.client, &[fixture("nvda_0001045810-25-000070")]).unwrap();
    assert_eq!(first.links.waiting, 1);
    assert!(visible(&mut s.client, "2026-01-01 00:00:00+00").is_empty());
    let second = load_batch(&mut s.client, &[fixture("nvda_0001045810-25-000054")]).unwrap();
    assert_eq!((second.links.loaded, second.links.waiting), (1, 0));
    assert_eq!(
        visible(&mut s.client, "2026-01-01 00:00:00+00"),
        rows_of(FORM5A)
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn a_second_amendment_replaces_the_first_and_a_late_older_one_is_held_back() {
    let mut s = Scratch::new("chain");
    migrate(&mut s.client).unwrap();
    let form5 = fixture("nvda_0001045810-25-000054");
    let a1 = fixture("nvda_0001045810-25-000070");
    let a2 = copy_as(&a1, "0001045810-25-000099", "2025-04-01 12:00:00+00");
    // Accepted between a1 and a2, but loaded only after a2.
    let late = copy_as(&a1, "0001045810-25-000080", "2025-03-25 12:00:00+00");
    load_batch(&mut s.client, &[form5, a1, a2.clone()]).unwrap();
    assert_eq!(
        link(&mut s.client, &a2.filing.accession),
        ("loaded".into(), Some(FORM5.into()), Some(FORM5A.into()))
    );
    assert_eq!(
        visible(&mut s.client, "2025-03-30 00:00:00+00"),
        rows_of(FORM5A)
    );
    assert_eq!(
        visible(&mut s.client, "2026-01-01 00:00:00+00"),
        rows_of("0001045810-25-000099")
    );

    load_batch(&mut s.client, std::slice::from_ref(&late)).unwrap();
    assert_eq!(
        link(&mut s.client, &late.filing.accession),
        ("held_back".into(), Some(FORM5.into()), None)
    );
    assert_eq!(
        visible(&mut s.client, "2026-01-01 00:00:00+00"),
        rows_of("0001045810-25-000099"),
        "still exactly one version"
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn a_supplement_is_held_back_and_two_candidate_originals_are_ambiguous() {
    let form5 = fixture("nvda_0001045810-25-000054");

    let mut s = Scratch::new("held");
    migrate(&mut s.client).unwrap();
    let mut supplement = fixture("nvda_0001045810-25-000070");
    supplement.transactions.truncate(1); // reports only one of the two rows
    load_batch(&mut s.client, &[form5.clone(), supplement]).unwrap();
    assert_eq!(
        link(&mut s.client, FORM5A),
        ("held_back".into(), Some(FORM5.into()), None)
    );
    assert_eq!(
        visible(&mut s.client, "2026-01-01 00:00:00+00"),
        rows_of(FORM5),
        "the original stays visible"
    );
    s.finish();

    let mut s = Scratch::new("ambig");
    migrate(&mut s.client).unwrap();
    // A second Form 5 by the same owner for the same issuer on the same day.
    let twin = copy_as(&form5, "0001045810-25-000055", "2025-03-12 23:30:00+00");
    load_batch(
        &mut s.client,
        &[form5, twin, fixture("nvda_0001045810-25-000070")],
    )
    .unwrap();
    assert_eq!(
        link(&mut s.client, FORM5A),
        ("ambiguous".into(), None, None)
    );
    assert_eq!(visible(&mut s.client, "2026-01-01 00:00:00+00").len(), 4);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn joint_filings_store_every_owner() {
    let mut s = Scratch::new("owners");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    let owners = |client: &mut Client, accession: &str| -> Vec<i64> {
        client
            .query(
                "SELECT owner_cik FROM filing_owner WHERE accession = $1 ORDER BY position",
                &[&accession],
            )
            .unwrap()
            .iter()
            .map(|r| r.get(0))
            .collect()
    };
    assert_eq!(
        owners(&mut s.client, "0001193125-26-445930"),
        [1_067_983, 315_090]
    );
    assert_eq!(owners(&mut s.client, "0001104659-26-047678").len(), 1);
    s.finish();
}

/// The NVIDIA Form 5 as the quarterly data set gives it (filing date only).
fn bulk_form5(accession: &str, filing_date: &str) -> Prepared {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/form4/real/nvda_0001045810-25-000054.xml");
    let doc = oe_form4::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    let f = oe_bulk::BulkFiling {
        accession: accession.into(),
        filing_date: filing_date.parse().unwrap(),
        document: doc,
    };
    oe_store::prepare_bulk(&f, "https://www.sec.gov/files/test/2025q1_form345.zip").unwrap()
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn bulk_filings_load_link_and_never_count_as_changed() {
    let mut s = Scratch::new("bulk");
    migrate(&mut s.client).unwrap();
    // A bulk original and the real XML amendment link across sources.
    let first = load_batch(
        &mut s.client,
        &[
            bulk_form5(FORM5, "2025-03-12"),
            fixture("nvda_0001045810-25-000070"),
        ],
    )
    .unwrap();
    assert_eq!((first.links.loaded, first.links.waiting), (1, 0));
    let (source, accepted): (String, String) = {
        let r = s
            .client
            .query_one(
                "SELECT source, to_char(accepted_at AT TIME ZONE 'America/New_York', 'YYYY-MM-DD HH24:MI:SS')
                 FROM filing WHERE accession = $1",
                &[&FORM5],
            )
            .unwrap();
        (r.get(0), r.get(1))
    };
    assert_eq!(
        (source.as_str(), accepted.as_str()),
        ("bulk", "2025-03-12 23:59:59")
    );
    // Bulk rows are not visible before the end of their filing day.
    assert!(visible(&mut s.client, "2025-03-12 20:00:00+00").is_empty());
    assert_eq!(
        visible(&mut s.client, "2025-03-13 12:00:00+00"),
        rows_of(FORM5)
    );

    // The same filing offered again from its XML: kept as it is, not a change.
    let again = load_batch(&mut s.client, &[fixture("nvda_0001045810-25-000054")]).unwrap();
    assert_eq!(again.filings_new, 0);
    assert!(again.changed_source.is_empty());
    s.finish();

    // An original and its amendment filed the same day, both from bulk, share
    // one time (23:59:59): they still link.
    let mut s = Scratch::new("bulkday");
    migrate(&mut s.client).unwrap();
    let orig = bulk_form5("0001045810-25-000060", "2025-03-21");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/form4/real/nvda_0001045810-25-000070.xml");
    let mut amend_doc = oe_form4::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    amend_doc.date_of_original_submission = Some("2025-03-21".parse().unwrap());
    let amend = oe_store::prepare_bulk(
        &oe_bulk::BulkFiling {
            accession: "0001045810-25-000061".into(),
            filing_date: "2025-03-21".parse().unwrap(),
            document: amend_doc,
        },
        "https://www.sec.gov/files/test/2025q1_form345.zip",
    )
    .unwrap();
    let r = oe_store::load_batch_with(&mut s.client, &[orig, amend], false).unwrap();
    assert_eq!(r.links, LinkReport::default(), "no pass when not asked");
    let links = oe_store::link_pass(&mut s.client).unwrap();
    assert_eq!((links.loaded, links.waiting), (1, 0));
    assert_eq!(
        visible(&mut s.client, "2026-01-01 00:00:00+00"),
        rows_of("0001045810-25-000061")
    );
    let st = status(&mut s.client).unwrap();
    assert_eq!(st.bulk_filings, 2);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn daily_flow_and_trade_history_read_the_ledger() {
    let mut s = Scratch::new("flow");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();

    // Berkshire's three Sirius XM purchases (joint filing): every owner counts
    // as having traded, so two owners times three days.
    let h = oe_store::trade_history(&mut s.client, &[908_937], "2020-01-01").unwrap();
    let owners: std::collections::BTreeSet<u64> = h.iter().map(|t| t.owner_cik).collect();
    assert_eq!(owners.into_iter().collect::<Vec<_>>(), [315_090, 1_067_983]);
    assert!(h.iter().all(|t| t.code == "P" && t.issuer_cik == 908_937));
    assert!(
        oe_store::trade_history(&mut s.client, &[908_937], "2030-01-01")
            .unwrap()
            .is_empty()
    );

    let (days, left_out) = oe_store::flow_by_day(&mut s.client).unwrap();
    assert_eq!(left_out, 0, "no implausible amounts in the fixtures");
    let buys: i64 = days.iter().map(|d| d.buys).sum();
    let sells: i64 = days.iter().map(|d| d.sells).sum();
    // Counted from the manifest's P and S rows (amendment rows count once).
    let direct: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM insider_transaction_as_of(now())
             WHERE NOT is_derivative AND code IN ('P', 'S') AND acquired_disposed IN ('A', 'D')",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(buys + sells, direct);
    assert!(buys > 0 && sells > 0);
    assert!(
        days.windows(2).all(|w| w[0].day < w[1].day),
        "sorted by day"
    );
    s.finish();
}

/// Every real fixture of the four other kinds, prepared as `oe db-load` does.
fn other_fixtures() -> Vec<oe_store::OtherFiling> {
    use oe_store::OtherDoc;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let list = |kind: &str, ext: &str| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(root.join(kind).join("real"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with(ext))
            .collect();
        v.sort();
        v
    };
    let side = |p: &PathBuf| {
        let meta = p
            .to_string_lossy()
            .replace(".xml", ".meta.txt")
            .replace(".htm", ".meta.txt");
        Sidecar::parse(&std::fs::read_to_string(meta).unwrap())
    };
    let mut out = Vec::new();
    let mut add = |doc: OtherDoc, s: &Sidecar, raw: &[u8]| {
        out.push(
            oe_store::prepare_other(
                doc,
                s.accession.as_deref().unwrap(),
                s.accepted_at().unwrap(),
                s.url.clone().unwrap_or_default(),
                raw,
            )
            .unwrap(),
        );
    };
    for p in list("form144", ".xml") {
        let raw = std::fs::read(&p).unwrap();
        let f = oe_form144::parse(&String::from_utf8_lossy(&raw)).unwrap();
        add(OtherDoc::Form144(f), &side(&p), &raw);
    }
    for p in list("sched13", ".xml") {
        let raw = std::fs::read(&p).unwrap();
        let s = oe_sched13::parse(&String::from_utf8_lossy(&raw)).unwrap();
        add(OtherDoc::Schedule13(s), &side(&p), &raw);
    }
    for p in list("item408", ".htm") {
        let raw = std::fs::read(&p).unwrap();
        let s = side(&p);
        let doc = OtherDoc::Item408 {
            doc: oe_item408::extract(&String::from_utf8_lossy(&raw)),
            report_type: s.form.clone(),
        };
        add(doc, &s, &raw);
    }
    for p in list("proxy", ".hdr.sgml") {
        let raw = std::fs::read(&p).unwrap();
        let h = oe_edgar::parse_header_sgml(&String::from_utf8_lossy(&raw)).unwrap();
        let s = Sidecar {
            accession: Some(h.accession.clone()),
            accepted_eastern: Some(h.accepted_eastern.clone()),
            ..Sidecar::default()
        };
        let doc = OtherDoc::Contest(oe_store::ContestHeader {
            form: h.form,
            subject: h.subject.unwrap(),
            filed_by: h.filed_by,
        });
        add(doc, &s, &raw);
    }
    out
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn other_forms_load_once_and_keep_no_addresses() {
    let mut s = Scratch::new("other");
    migrate(&mut s.client).unwrap();
    let batch = other_fixtures();
    assert_eq!(batch.len(), 17 + 14 + 10 + 12, "fixtures of the four kinds");

    let first = oe_store::load_other(&mut s.client, &batch).unwrap();
    assert_eq!((first.filings_new, first.filings_existing), (53, 0));
    assert!(first.rows_new > 53);
    assert!(first.changed_source.is_empty());

    let count = |c: &mut Client, sql: &str| -> i64 { c.query_one(sql, &[]).unwrap().get(0) };
    assert_eq!(
        count(&mut s.client, "SELECT count(*) FROM form144_notice"),
        17
    );
    assert_eq!(
        count(&mut s.client, "SELECT count(*) FROM schedule13_filing"),
        14
    );
    assert_eq!(
        count(&mut s.client, "SELECT count(*) FROM contest_filing"),
        12
    );
    assert!(count(&mut s.client, "SELECT count(*) FROM trading_arrangement") >= 10);
    // Every 13D/G holder and every security block came along.
    assert!(count(&mut s.client, "SELECT count(*) FROM schedule13_person") >= 14);
    assert!(count(&mut s.client, "SELECT count(*) FROM form144_security") >= 17);
    // Receipts carry the exact acceptance time from the sidecar.
    assert_eq!(
        count(
            &mut s.client,
            "SELECT count(*) FROM filing f JOIN form144_notice n USING (accession)
             WHERE f.source = 'xml' AND f.accepted_at IS NOT NULL AND length(f.raw_sha256) = 64"
        ),
        17
    );

    // The 13G history passive_to_active@2 reads: only 13Gs, for the issuers
    // asked about, each with its holders and its Eastern acceptance date.
    let g_issuers: Vec<u64> = batch
        .iter()
        .filter_map(|f| match &f.doc {
            oe_store::OtherDoc::Schedule13(s) if s.schedule == oe_sched13::Schedule::G => {
                Some(s.issuer_cik.0)
            }
            _ => None,
        })
        .collect();
    assert!(!g_issuers.is_empty());
    let history = oe_store::schedule13g_history(&mut s.client, &g_issuers).unwrap();
    let stored_g = count(
        &mut s.client,
        "SELECT count(*) FROM schedule13_filing WHERE schedule = 'G'",
    );
    assert_eq!(history.len() as i64, stored_g);
    for g in &history {
        assert!(g_issuers.contains(&g.issuer_cik));
        assert!(!g.holders.is_empty(), "{}", g.accession);
        assert!(
            g.known_on.parse::<oe_core::Date>().is_ok(),
            "{}",
            g.known_on
        );
    }
    assert!(oe_store::schedule13g_history(&mut s.client, &[1])
        .unwrap()
        .is_empty());

    // The Form 144 history planned_sale@2 reads: originals only, from `since`.
    let issuers144: Vec<u64> = batch
        .iter()
        .filter_map(|f| match &f.doc {
            oe_store::OtherDoc::Form144(n) => Some(n.issuer_cik.0),
            _ => None,
        })
        .collect();
    let all = oe_store::form144_history(&mut s.client, &issuers144, "2000-01-01").unwrap();
    let originals = count(
        &mut s.client,
        "SELECT count(*) FROM form144_notice JOIN filing USING (accession) WHERE form_type = '144'",
    );
    assert_eq!(all.len() as i64, originals);
    assert!(originals < 17, "the fixtures include amendments, left out");
    let latest = all.iter().map(|n| n.known_on.clone()).max().unwrap();
    let from_latest = oe_store::form144_history(&mut s.client, &issuers144, &latest).unwrap();
    assert!(!from_latest.is_empty() && from_latest.iter().all(|n| n.known_on >= latest));
    assert!(from_latest.len() < all.len());

    // The adoptions plan_terminated@2 reads: adopted arrangements with a person.
    let registrants: Vec<u64> = batch
        .iter()
        .filter_map(|f| match &f.doc {
            oe_store::OtherDoc::Item408 { doc, .. } => doc.cik.map(|c| c.0),
            _ => None,
        })
        .collect();
    let adoptions = oe_store::adoption_history(&mut s.client, &registrants).unwrap();
    assert_eq!(
        adoptions.len() as i64,
        count(
            &mut s.client,
            "SELECT count(*) FROM trading_arrangement WHERE rule_10b5_1_adopted AND person IS NOT NULL"
        )
    );
    assert!(!adoptions.is_empty(), "the fixtures include adoptions");
    for a in &adoptions {
        assert!(registrants.contains(&a.registrant_cik));
        assert!(a.known_on.parse::<oe_core::Date>().is_ok());
        if let Some(d) = &a.adoption_date {
            assert!(d.parse::<oe_core::Date>().is_ok(), "{d}");
        }
    }

    // The contest history proxy_contest@2 reads, with every filer in order.
    let subjects: Vec<u64> = batch
        .iter()
        .filter_map(|f| match &f.doc {
            oe_store::OtherDoc::Contest(c) => Some(c.subject.cik.0),
            _ => None,
        })
        .collect();
    let contests = oe_store::contest_history(&mut s.client, &subjects).unwrap();
    assert_eq!(contests.len(), 12);
    for c in &contests {
        let original = batch
            .iter()
            .find(|f| f.filing.accession == c.accession)
            .unwrap();
        let oe_store::OtherDoc::Contest(h) = &original.doc else {
            panic!("{} is not a contest filing", c.accession)
        };
        assert_eq!(
            (&c.form, &c.subject, &c.filed_by),
            (&h.form, &h.subject, &h.filed_by)
        );
        assert!(c.known_on.parse::<oe_core::Date>().is_ok());
    }

    // A repeat writes nothing.
    let again = oe_store::load_other(&mut s.client, &batch).unwrap();
    assert_eq!(
        (again.filings_new, again.filings_existing, again.rows_new),
        (0, 53, 0)
    );

    // A changed source is reported and not overwritten.
    let mut changed = batch[0].clone();
    changed.filing.raw_sha256 = "0".repeat(64);
    let r = oe_store::load_other(&mut s.client, std::slice::from_ref(&changed)).unwrap();
    assert_eq!(r.changed_source, [changed.filing.accession.clone()]);

    // Append-only, like the rest of the ledger.
    assert!(s
        .client
        .batch_execute("UPDATE schedule13_person SET name = 'x'")
        .is_err());

    // No column for street addresses or CUSIPs in any new table.
    let bad = count(
        &mut s.client,
        "SELECT count(*) FROM information_schema.columns
         WHERE table_schema = current_schema()
           AND table_name IN ('form144_notice', 'form144_security', 'schedule13_filing',
                              'schedule13_person', 'contest_filing', 'contest_filer',
                              'trading_arrangement')
           AND (column_name ILIKE '%street%' OR column_name ILIKE '%address%'
                OR column_name ILIKE '%zip%' OR column_name ILIKE '%cusip%')",
    );
    assert_eq!(bad, 0);
    let st = status(&mut s.client).unwrap();
    assert_eq!(
        (
            st.form144_notices,
            st.schedule13_filings,
            st.contest_filings
        ),
        (17, 14, 12)
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn officials_and_house_reports_load_once_link_and_are_found_by_name() {
    let mut s = Scratch::new("officials");
    migrate(&mut s.client).unwrap();
    // Invented people (no real members or reports in the repository).
    let (people, skipped) = oe_officials::parse_legislators(
        r#"[{"id": {"bioguide": "Z000001", "fec": ["H0ZZ"]},
             "name": {"first": "Alex", "last": "Gutiérrez", "official_full": "Alex Gutiérrez"},
             "bio": {"birthday": "1960-01-01"},
             "terms": [{"type": "rep", "start": "2019-01-03", "end": "2025-01-03", "state": "ZZ", "district": 4, "party": "Independent",
                        "phone": "000"}]},
            {"id": {"bioguide": "Z000002"}, "name": {"first": "Sam", "last": "Tester"},
             "terms": [{"type": "sen", "start": "2021-01-03", "end": "2027-01-03", "state": "ZZ"}]}]"#,
    )
    .unwrap();
    assert_eq!(skipped, 0);
    let committees = oe_officials::parse_committees(
        r#"[{"type": "house", "name": "Committee on Examples", "thomas_id": "HSZZ", "subcommittees": []}]"#,
    )
    .unwrap();
    let memberships = oe_officials::parse_memberships(
        r#"{"HSZZ": [{"bioguide": "Z000001", "rank": 1, "title": "Chair", "party": "majority"},
                      {"bioguide": "Z999999", "rank": 2, "party": "minority"}]}"#,
    )
    .unwrap();
    let m = oe_store::load_members(
        &mut s.client,
        &people,
        &committees,
        &memberships,
        "2026-11-24",
    )
    .unwrap();
    assert_eq!((m.officials_new, m.terms_new, m.committees_new), (2, 2, 1));
    assert_eq!((m.memberships_new, m.memberships_unknown), (1, 1));
    let again = oe_store::load_members(
        &mut s.client,
        &people,
        &committees,
        &memberships,
        "2026-11-24",
    )
    .unwrap();
    assert_eq!(
        (again.officials_new, again.terms_new, again.memberships_new),
        (0, 0, 0)
    );

    let report =
        |doc: &str, filed: &str, link: Result<(String, String), String>| oe_store::HouseReportRow {
            doc_id: doc.into(),
            year: 2024,
            filing_type: "P".into(),
            prefix: "Hon.".into(),
            last: "Gutierrez".into(),
            first: "Alex".into(),
            suffix: String::new(),
            state_district: "ZZ04".into(),
            filed_on: Some(filed.into()),
            scanned: doc.len() < 8,
            source_url: format!("https://example.invalid/{doc}.pdf"),
            first_seen_at: Some("2026-11-24T10:30:00Z".into()),
            pdf_sha256: Some("ab".repeat(32)),
            link,
        };
    let rows = [
        report(
            "20000001",
            "2024-03-01",
            Ok(("Z000001".into(), "seat and surname".into())),
        ),
        report(
            "8000002",
            "2024-06-01",
            Ok(("Z000001".into(), "seat and surname".into())),
        ),
        report(
            "20000003",
            "2024-07-01",
            Err("no House member named Nobody served ZZ09".into()),
        ),
    ];
    let w = oe_store::load_house_reports(&mut s.client, &rows).unwrap();
    assert_eq!((w.reports_new, w.links_new, w.held_back_new), (3, 2, 1));
    let w = oe_store::load_house_reports(&mut s.client, &rows).unwrap();
    assert_eq!((w.reports_new, w.links_new, w.held_back_new), (0, 0, 0));

    // Found without the accent, newest report first, with the committee.
    let found = oe_store::find_officials(&mut s.client, "gutierrez", 10).unwrap();
    assert_eq!(found.len(), 1);
    let o = &found[0];
    assert_eq!(
        (o.bioguide.as_str(), o.reports, o.scanned_reports),
        ("Z000001", 2, 1)
    );
    assert_eq!(
        (o.first_filed.as_deref(), o.last_filed.as_deref()),
        (Some("2024-03-01"), Some("2024-06-01"))
    );
    assert_eq!(o.recent[0].1, "8000002");
    assert_eq!(o.terms, ["rep ZZ-04 2019-01-03..2025-01-03 Independent"]);
    assert_eq!(
        o.committees,
        [(
            "Committee on Examples".to_string(),
            Some("Chair".to_string()),
            "2026-11-24".to_string()
        )]
    );
    assert!(oe_store::find_officials(&mut s.client, "nobody", 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        oe_store::find_officials(&mut s.client, "sam", 10).unwrap()[0].reports,
        0
    );

    // Append-only, and nothing personal beyond names and terms.
    assert!(s
        .client
        .batch_execute("UPDATE official SET last_name = 'x'")
        .is_err());
    assert!(s
        .client
        .batch_execute("DELETE FROM house_report_link")
        .is_err());
    let bad: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = current_schema()
               AND table_name IN ('official', 'official_term', 'committee', 'committee_membership', 'house_report', 'house_report_link')
               AND (column_name ~ '(birth|gender|address|phone|fec|opensecrets|cusip)')",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(bad, 0);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn names_and_roles_are_stored_and_the_name_index_finds_them() {
    let mut s = Scratch::new("people");
    migrate(&mut s.client).unwrap();
    let batch = real_fixtures();
    load_batch(&mut s.client, &batch).unwrap();
    let count = |c: &mut Client, sql: &str| -> i64 { c.query_one(sql, &[]).unwrap().get(0) };
    let owners = count(&mut s.client, "SELECT count(*) FROM filing_owner");
    assert_eq!(
        count(&mut s.client, "SELECT count(*) FROM filing_owner_role"),
        owners,
        "one role row per owner row"
    );
    assert_eq!(
        count(&mut s.client, "SELECT count(*) FROM ownership_issuer"),
        25
    );
    assert_eq!(
        count(
            &mut s.client,
            "SELECT count(*) FROM filing_owner_role r JOIN filing_owner o USING (accession, position)
             WHERE r.owner_cik <> o.owner_cik"
        ),
        0
    );
    // The joint filing keeps both owners' names and relationships.
    let joint = s
        .client
        .query(
            "SELECT owner_cik, owner_name, is_ten_percent_owner FROM filing_owner_role
             WHERE accession = '0001193125-26-445930' ORDER BY position",
            &[],
        )
        .unwrap();
    assert_eq!(joint.len(), 2);
    assert!(joint.iter().all(|r| !r.get::<_, &str>(1).is_empty()));

    // A repeat load writes nothing; the tables are append-only.
    load_batch(&mut s.client, &batch).unwrap();
    assert_eq!(
        count(&mut s.client, "SELECT count(*) FROM filing_owner_role"),
        owners
    );
    assert!(s
        .client
        .batch_execute("UPDATE filing_owner_role SET owner_name = 'x'")
        .is_err());
    assert!(s
        .client
        .batch_execute("DELETE FROM ownership_issuer")
        .is_err());
    // No address in the new tables (ADR 0009, 0010).
    assert_eq!(
        count(
            &mut s.client,
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = current_schema()
               AND table_name IN ('filing_owner_role', 'ownership_issuer', 'people_candidate', 'people_name', 'people_token')
               AND column_name ~ '(street|city|zip|address|state)'"
        ),
        0
    );

    // An invented member of Congress, to be found next to the insiders.
    let (people, _) = oe_officials::parse_legislators(
        r#"[{"id": {"bioguide": "Z000001"},
             "name": {"first": "Alex", "last": "Gutiérrez", "official_full": "Alex Gutiérrez"},
             "terms": [{"type": "rep", "start": "2019-01-03", "end": "2025-01-03", "state": "ZZ", "district": 4}]}]"#,
    )
    .unwrap();
    oe_store::load_members(&mut s.client, &people, &[], &[], "2026-11-24").unwrap();

    let first = oe_store::build_people_index(&mut s.client, &Default::default()).unwrap();
    let again = oe_store::build_people_index(&mut s.client, &Default::default()).unwrap();
    assert_eq!(first, again, "a rebuild gives the same index");
    assert_eq!(first.officials, 1);
    let distinct_owners = count(
        &mut s.client,
        "SELECT count(DISTINCT owner_cik) FROM filing_owner_role",
    );
    assert!(first.candidates as i64 > distinct_owners);

    // Each joint owner is found by the name it filed under, in page order.
    for row in &joint {
        let cik: i64 = row.get(0);
        let name: &str = row.get(1);
        let mut words = oe_core::text::name_tokens(name);
        words.reverse();
        let query = words.join(" ");
        let oe_store::Lookup::Found(cards) = oe_store::lookup(&mut s.client, &query, 10).unwrap()
        else {
            panic!("{query:?} should find candidates");
        };
        let card = cards
            .iter()
            .find(|c| c.key == format!("cik:{cik}"))
            .unwrap_or_else(|| panic!("{query:?} should find cik:{cik}"));
        assert!(card.exact);
        assert!(card.kinds.contains(&"insider".to_string()));
        assert!(!card.roles.is_empty());
        assert!(card.roles.iter().all(|r| !r.issuer_name.is_empty()));
        for t in &card.trades {
            assert!(t.code == "P" || t.code == "S");
            assert!(t
                .receipt
                .url
                .starts_with("https://www.sec.gov/Archives/edgar/data/"));
        }
    }

    // The member, without the accent; initials alone are not a name.
    let oe_store::Lookup::Found(cards) =
        oe_store::lookup(&mut s.client, "alex gutierrez", 10).unwrap()
    else {
        panic!("the member should be found");
    };
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].key, "bioguide:Z000001");
    assert_eq!(
        cards[0].official.as_ref().map(|o| o.name.as_str()),
        Some("Alex Gutiérrez")
    );
    assert_eq!(
        oe_store::lookup(&mut s.client, "A. G.", 10).unwrap(),
        oe_store::Lookup::NeedsAName
    );
    assert_eq!(
        oe_store::lookup(&mut s.client, "nobody zzzz", 10).unwrap(),
        oe_store::Lookup::Found(Vec::new())
    );

    // A long form of the first name finds the member filed as "Alex".
    let oe_store::Lookup::Found(cards) =
        oe_store::lookup(&mut s.client, "Alexander Gutierrez", 10).unwrap()
    else {
        panic!("a nickname's long form should find the member");
    };
    assert_eq!(cards[0].key, "bioguide:Z000001");
    assert!(!cards[0].exact, "the name typed is not the one filed");

    // A first name nobody filed under: people with the surname are offered.
    match oe_store::lookup(&mut s.client, "Zzzz Gutierrez", 10).unwrap() {
        oe_store::Lookup::Related { word, cards } => {
            assert_eq!(word, "GUTIERREZ");
            assert!(cards.iter().any(|c| c.key == "bioguide:Z000001"));
            assert!(cards.iter().all(|c| !c.exact));
        }
        other => panic!("expected related names, got {other:?}"),
    }
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn the_event_feed_is_replaced_whole_and_filtered() {
    let mut s = Scratch::new("events");
    migrate(&mut s.client).unwrap();
    // Invented events.
    let ev = |key: &str,
              rule: &str,
              day: &str,
              ticker: Option<&str>,
              amount: Option<f64>,
              headline: &str| {
        oe_store::EventRow {
            key: key.into(),
            rule_id: rule.into(),
            known_on: Some(day.into()),
            issuer_cik: Some(9_999_901),
            issuer_name: Some("Example 100% Holdings".into()),
            ticker: ticker.map(str::to_string),
            headline: headline.into(),
            amount_usd: amount,
            percent: None,
            body: format!("{{\"key\":\"{key}\"}}"),
            investor_ids: Vec::new(),
        }
    };
    let rows = vec![
        ev(
            "a",
            "insider.cluster_buy@1",
            "2026-11-02",
            Some("EXMP"),
            Some(2e6),
            "3 insiders bought EXMP",
        ),
        ev(
            "b",
            "insider.planned_sale@2",
            "2026-11-03",
            Some("exmp"),
            Some(5e5),
            "planned sale of EXMP",
        ),
        ev(
            "c",
            "activist.new_13d@1",
            "2026-10-30",
            None,
            None,
            "New 13D by Zeta_Fund",
        ),
        ev(
            "a",
            "insider.cluster_buy@1",
            "2026-11-02",
            None,
            None,
            "duplicate key, dropped",
        ),
    ];
    assert_eq!(
        oe_store::replace_event_feed(&mut s.client, &rows).unwrap(),
        3
    );
    assert_eq!(
        oe_store::replace_event_feed(&mut s.client, &rows[..2]).unwrap(),
        2,
        "a rebuild replaces the feed"
    );
    oe_store::replace_event_feed(&mut s.client, &rows).unwrap();

    let keys = |c: &mut Client, f: oe_store::EventFilter| -> (i64, Vec<String>) {
        let page = oe_store::query_events(c, &f).unwrap();
        assert!(page.built_at.is_some());
        (page.total, page.events)
    };
    let all = oe_store::EventFilter {
        limit: 50,
        ..Default::default()
    };
    assert_eq!(
        keys(&mut s.client, all.clone()),
        (
            3,
            vec![
                r#"{"key":"b"}"#.to_string(),
                r#"{"key":"a"}"#.into(),
                r#"{"key":"c"}"#.into()
            ]
        ),
        "newest first"
    );
    assert_eq!(
        keys(
            &mut s.client,
            oe_store::EventFilter {
                largest_first: true,
                ..all.clone()
            }
        )
        .1,
        vec![
            r#"{"key":"a"}"#.to_string(),
            r#"{"key":"b"}"#.into(),
            r#"{"key":"c"}"#.into()
        ],
        "largest first, events without an amount last"
    );
    // An event stored without a company name takes it from the company
    // directory; a name of its own is kept.
    s.client
        .batch_execute(
            "INSERT INTO issuer_directory (cik, name, source)
             VALUES (9999901, 'Example \"Directory\" Name', 'sec_list');
             UPDATE event_feed SET issuer_name = NULL,
                    body = '{\"key\":\"b\",\"issuer_name\":null}' WHERE alert_key = 'b'",
        )
        .unwrap();
    let named = keys(&mut s.client, all.clone()).1;
    assert_eq!(
        named[0],
        r#"{"key":"b","issuer_name":"Example \"Directory\" Name"}"#
    );
    assert_eq!(named[1], r#"{"key":"a"}"#);
    oe_store::replace_event_feed(&mut s.client, &rows).unwrap();
    let f = |g: fn(&mut oe_store::EventFilter)| {
        let mut x = all.clone();
        g(&mut x);
        x
    };
    assert_eq!(
        keys(
            &mut s.client,
            f(|x| x.rule = Some("insider.cluster_buy".into()))
        )
        .0,
        1
    );
    assert_eq!(
        keys(
            &mut s.client,
            f(|x| x.rule = Some("insider.cluster_buy@2".into()))
        )
        .0,
        0
    );
    assert_eq!(
        keys(&mut s.client, f(|x| x.ticker = Some("Exmp".into()))).0,
        2
    );
    assert_eq!(keys(&mut s.client, f(|x| x.min_amount = Some(1e6))).0, 1);
    assert_eq!(
        keys(&mut s.client, f(|x| x.since = Some("2026-11-01".into()))).0,
        2
    );
    assert_eq!(
        keys(&mut s.client, f(|x| x.until = Some("2026-10-31".into()))).0,
        1
    );
    assert_eq!(keys(&mut s.client, f(|x| x.issuer_cik = Some(1))).0, 0);
    // Words in the headline or the company name; % and _ are plain letters.
    assert_eq!(
        keys(&mut s.client, f(|x| x.text = Some("zeta_fund 13d".into()))).0,
        1
    );
    assert_eq!(
        keys(&mut s.client, f(|x| x.text = Some("zeta%fund".into()))).0,
        0
    );
    assert_eq!(
        keys(&mut s.client, f(|x| x.text = Some("100% planned".into()))).0,
        1
    );
    let page = f(|x| {
        x.limit = 1;
        x.offset = 1
    });
    assert_eq!(
        keys(&mut s.client, page),
        (3, vec![r#"{"key":"a"}"#.to_string()])
    );

    let counts = oe_store::event_counts(&mut s.client).unwrap();
    assert_eq!(counts.len(), 3);
    assert_eq!(
        counts[0],
        (
            "2026-10-30".to_string(),
            "activist.new_13d@1".to_string(),
            1
        )
    );

    // Tickers for events whose filings name none: the issuer's latest Form 3/4/5.
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    let tickers = oe_store::latest_tickers(&mut s.client).unwrap();
    assert!(!tickers.is_empty());
    assert!(tickers
        .values()
        .all(|t| !t.is_empty() && t.to_uppercase() == *t));
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn ledger_purchases_come_with_names_and_leave_out_impossible_dates() {
    let mut s = Scratch::new("purchases");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    let all_p: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM insider_transaction_as_of(now())
             WHERE NOT is_derivative AND code = 'P' AND acquired_disposed IS DISTINCT FROM 'D'",
            &[],
        )
        .unwrap()
        .get(0);
    let (items, left_out) = oe_store::ledger_purchases(&mut s.client).unwrap();
    assert_eq!(items.len() as i64 + left_out.implausible_dates, all_p);
    assert!(
        !items.is_empty(),
        "the real fixtures hold open-market purchases"
    );
    for p in &items {
        assert!(
            p.date.as_str() >= "2015-01-01" && p.date <= p.known_on,
            "{p:?}"
        );
        assert!(!p.accession.is_empty());
        assert!(!p.owner_name.is_empty(), "names are stored on load: {p:?}");
    }
    // A purchase dated years after its filing is a typo as filed: left out.
    s.client
        .batch_execute(
            "ALTER TABLE insider_transaction DISABLE TRIGGER USER;
             UPDATE insider_transaction SET transaction_date = '2033-01-01'
              WHERE id = (SELECT id FROM insider_transaction
                          WHERE NOT is_derivative AND code = 'P' LIMIT 1);
             ALTER TABLE insider_transaction ENABLE TRIGGER USER;",
        )
        .unwrap();
    let (after, left_after) = oe_store::ledger_purchases(&mut s.client).unwrap();
    assert_eq!(after.len(), items.len() - 1);
    assert_eq!(left_after.implausible_dates, left_out.implausible_dates + 1);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn a_company_shows_its_insiders_trades_and_flow() {
    let mut s = Scratch::new("company");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    // The company with the most fixture filings.
    let cik: i64 = s
        .client
        .query_one(
            "SELECT issuer_cik FROM ownership_issuer GROUP BY 1 ORDER BY count(*) DESC, 1 LIMIT 1",
            &[],
        )
        .unwrap()
        .get(0);
    let c = oe_store::company(&mut s.client, cik)
        .unwrap()
        .expect("in the fixtures");
    assert_eq!(c.cik, cik);
    assert!(!c.name.is_empty());
    assert!(c.filings >= 1 && c.first_on <= c.last_on);
    assert!(!c.insiders.is_empty());
    assert!(c
        .insiders
        .iter()
        .all(|i| !i.name.is_empty() && i.first_on <= i.last_on));
    for t in &c.trades {
        assert!(t.code == "P" || t.code == "S");
        assert!(t
            .receipt
            .url
            .starts_with("https://www.sec.gov/Archives/edgar/data/"));
    }
    assert!(
        c.flow.windows(2).all(|w| w[0].0 < w[1].0),
        "one row per day, in order"
    );
    assert!(c.flow.iter().all(|d| d.1 >= 0.0 && d.3 >= 0.0));
    assert_eq!(oe_store::company(&mut s.client, 1).unwrap(), None);

    // The search box reads the event feed.
    oe_store::replace_event_feed(
        &mut s.client,
        &[oe_store::EventRow {
            key: "k".into(),
            rule_id: "activist.new_13d@1".into(),
            known_on: Some("2026-11-02".into()),
            issuer_cik: Some(9_999_901),
            issuer_name: Some("Example_Widgets Corp".into()),
            ticker: Some("EXW".into()),
            headline: "New 13D".into(),
            amount_usd: None,
            percent: None,
            body: "{}".into(),
            investor_ids: Vec::new(),
        }],
    )
    .unwrap();
    let found = oe_store::find_companies(&mut s.client, "example_w", 10).unwrap();
    assert_eq!(
        found,
        vec![(
            9_999_901,
            "Example_Widgets Corp".to_string(),
            Some("EXW".to_string())
        )]
    );
    assert_eq!(
        oe_store::find_companies(&mut s.client, "exw", 10)
            .unwrap()
            .len(),
        1,
        "by ticker"
    );
    assert!(
        oe_store::find_companies(&mut s.client, "example%", 10)
            .unwrap()
            .is_empty(),
        "% is a letter"
    );
    assert!(oe_store::find_companies(&mut s.client, " ", 10)
        .unwrap()
        .is_empty());
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn trade_marks_group_by_day_owner_and_code_for_a_company_or_a_person() {
    let mut s = Scratch::new("marks");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    let (issuer, owner): (i64, i64) = {
        let r = s
            .client
            .query_one(
                "SELECT t.issuer_cik, t.owner_cik FROM insider_transaction t
                 WHERE NOT t.is_derivative AND t.code IN ('P', 'S')
                 GROUP BY 1, 2 ORDER BY count(*) DESC, 1, 2 LIMIT 1",
                &[],
            )
            .unwrap();
        (r.get(0), r.get(1))
    };
    let by_company =
        oe_store::trade_marks(&mut s.client, oe_store::TradesOf::Issuer(issuer)).unwrap();
    let by_person = oe_store::trade_marks(&mut s.client, oe_store::TradesOf::Owner(owner)).unwrap();
    assert!(!by_company.is_empty() && !by_person.is_empty());
    for m in by_company.iter().chain(&by_person) {
        assert!(m.code == "P" || m.code == "S");
        assert!(m.trades >= 1 && m.shares > 0.0);
        assert!(m.value >= 0.0 && m.priced_shares <= m.shares + 1e-6);
        assert!(m.plan_trades <= m.plan_known && m.plan_known <= m.trades);
        assert!(m.day <= m.receipt.known_on, "never dated after its filing");
        assert!(m
            .receipt
            .url
            .starts_with("https://www.sec.gov/Archives/edgar/data/"));
    }
    assert!(by_company.iter().all(|m| m.issuer_cik == issuer));
    assert!(by_person.iter().all(|m| m.owner_cik == owner));
    assert!(
        by_company.windows(2).all(|w| w[0].day <= w[1].day),
        "oldest first"
    );
    // One mark per day, owner and code.
    let mut keys: Vec<_> = by_company
        .iter()
        .map(|m| (&m.day, m.owner_cik, &m.code))
        .collect();
    let n = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), n);
    // The person's marks at this company are the company's marks for them.
    let theirs: i64 = by_company
        .iter()
        .filter(|m| m.owner_cik == owner)
        .map(|m| m.trades)
        .sum();
    let here: i64 = by_person
        .iter()
        .filter(|m| m.issuer_cik == issuer)
        .map(|m| m.trades)
        .sum();
    assert_eq!(theirs, here);
    assert!(
        oe_store::trade_marks(&mut s.client, oe_store::TradesOf::Issuer(1))
            .unwrap()
            .is_empty()
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn prices_are_checked_against_insider_prices_and_outcomes_measured_from_the_public_day() {
    let mut s = Scratch::new("prices");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    let wanted = oe_store::wanted_symbols(&mut s.client).unwrap();
    // Two companies whose insiders reported prices: one gets a series that
    // agrees with them, the other one ten times too high.
    let mut priced: Vec<(i64, String)> = wanted
        .iter()
        .filter(|(cik, _)| {
            s.client
                .query_one(
                    "SELECT count(*) FROM insider_transaction WHERE issuer_cik = $1 AND NOT is_derivative
                     AND code IN ('P','S') AND price_per_share > 0",
                    &[cik],
                )
                .unwrap()
                .get::<_, i64>(0)
                >= 1
        })
        .cloned()
        .collect();
    priced.sort_by_key(|(cik, _)| *cik);
    assert!(
        priced.len() >= 2,
        "the fixtures have two companies with priced trades"
    );
    let (good, bad) = (priced[0].clone(), priced[1].clone());
    let reported = |c: &mut Client, cik: i64| -> std::collections::BTreeMap<String, f64> {
        c.query(
            "SELECT transaction_date::text, avg(price_per_share)::float8 FROM insider_transaction
             WHERE issuer_cik = $1 AND NOT is_derivative AND code IN ('P','S') AND price_per_share > 0
             GROUP BY 1",
            &[&cik],
        )
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect()
    };
    let good_prices = reported(&mut s.client, good.0);
    // Every weekday 2014-2027: the reported price on its days, otherwise the
    // last one; after the last trade, up 0.1% a day. The market stays flat.
    let mut days = Vec::new();
    let mut d: oe_core::Date = "2014-01-01".parse().unwrap();
    let end: oe_core::Date = "2027-12-31".parse().unwrap();
    let monday: oe_core::Date = "2014-01-06".parse().unwrap();
    while d <= end {
        if monday.days_until(d).rem_euclid(7) < 5 {
            days.push(d);
        }
        d = d.add_days(1);
    }
    let series = |reported: &std::collections::BTreeMap<String, f64>,
                  scale: f64|
     -> Vec<(oe_core::Date, f64)> {
        let last_trade = reported.keys().last().unwrap().clone();
        let mut price = *reported.values().next().unwrap();
        days.iter()
            .map(|d| {
                let k = d.to_string();
                if let Some(p) = reported.get(&k) {
                    price = *p;
                } else if k > last_trade {
                    price *= 1.001;
                }
                (*d, price * scale)
            })
            .collect()
    };
    let good_series = series(&good_prices, 1.0);
    // An unrelated / reused ticker whose price is far from reported prices and
    // varies unpredictably day-to-day (never a constant split ratio).
    let bad_prices = reported(&mut s.client, bad.0);
    let bad_series: Vec<_> = series(&bad_prices, 1.0)
        .into_iter()
        .enumerate()
        .map(|(i, (d, p))| (d, p * (2.37 + ((i * 13) % 17) as f64 * 0.43)))
        .collect();
    let flat: Vec<_> = days.iter().map(|d| (*d, 400.0)).collect();
    let r = oe_store::import_prices(&mut s.client, "invented", |sink| {
        sink(&good.1, &good_series)?;
        sink(&bad.1, &bad_series)?;
        sink(oe_store::BENCHMARK, &flat)?;
        sink("nobody.us", &[])?;
        Ok(())
    })
    .unwrap()
    .unwrap();
    assert_eq!(r.symbols, 3, "an empty series is not stored");
    assert_eq!(r.days as usize, days.len() * 3);
    // A failed import keeps nothing.
    let failed = oe_store::import_prices(&mut s.client, "broken", |sink| {
        sink("x.us", &flat)?;
        Err("the file stopped".into())
    })
    .unwrap();
    assert!(failed.is_err());
    let kept: i64 = s
        .client
        .query_one("SELECT count(DISTINCT symbol) FROM price_daily", &[])
        .unwrap()
        .get(0);
    assert_eq!(kept, 3, "the earlier import is still there");

    let check = oe_store::check_series(&mut s.client).unwrap();
    assert_eq!((check.ok, check.mismatch), (1, 1));
    let status = |c: &mut Client, cik: i64| -> String {
        c.query_one(
            "SELECT status FROM issuer_price_series WHERE issuer_cik = $1",
            &[&cik],
        )
        .unwrap()
        .get(0)
    };
    assert_eq!(status(&mut s.client, good.0), "ok");
    assert_eq!(status(&mut s.client, bad.0), "mismatch");

    // An event at the good company, public on its last trade day.
    let last_trade = good_prices.keys().last().unwrap().clone();
    oe_store::replace_event_feed(
        &mut s.client,
        &[oe_store::EventRow {
            key: "evt".into(),
            rule_id: "insider.cluster_buy@1".into(),
            known_on: Some(last_trade.clone()),
            issuer_cik: Some(good.0 as u64),
            issuer_name: None,
            ticker: None,
            headline: "invented".into(),
            amount_usd: None,
            percent: None,
            body: "{}".into(),
            investor_ids: Vec::new(),
        }],
    )
    .unwrap();
    let built = oe_store::build_outcomes(&mut s.client).unwrap();
    assert_eq!(built.events, 1);
    assert!(
        built.buys + built.sales >= 1,
        "the good company's trades are measured"
    );
    // The build records its inputs: unchanged inputs mean "up to date"; a
    // changed price, series or event does not.
    assert!(
        oe_store::outcomes_up_to_date(&mut s.client)
            .unwrap()
            .is_some(),
        "right after a build nothing has changed"
    );
    let probe_symbol = good.1.clone();
    s.client
        .execute(
            "UPDATE price_daily SET close = close * 1.01 WHERE symbol = $1 AND n = 1",
            &[&probe_symbol],
        )
        .unwrap();
    assert!(
        oe_store::outcomes_up_to_date(&mut s.client)
            .unwrap()
            .is_none(),
        "a price edited in place invalidates the stored build"
    );
    let rebuilt = oe_store::build_outcomes(&mut s.client).unwrap();
    assert_eq!(rebuilt.events, built.events);
    assert!(oe_store::outcomes_up_to_date(&mut s.client)
        .unwrap()
        .is_some());
    let ev = oe_store::outcomes(&mut s.client, &oe_store::OutcomesOf::Issuer(good.0)).unwrap();
    assert_eq!(
        ev.len(),
        1,
        "the company's events, not the yardstick's months"
    );
    let months: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM outcome WHERE family = 'baseline.any_month'",
            &[],
        )
        .unwrap()
        .get(0);
    assert!(
        months > 100,
        "the yardstick: one start a month since 2015 ({months})"
    );
    let e = &ev[0];
    assert!(
        e.entry_day > e.known_on,
        "entered after the public day, never on it"
    );
    // 0.1% a day for 21 trading days, and a flat market: return = excess.
    let r21 = e.returns[0].unwrap();
    assert!((r21 - (1.001f64.powi(21) - 1.0)).abs() < 1e-9, "{r21}");
    assert!((e.returns[4].unwrap() - r21).abs() < 1e-12);
    assert!(e.returns[3].unwrap() > e.returns[2].unwrap());
    // Nothing at the company whose prices did not agree.
    let none: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM outcome WHERE issuer_cik = $1",
            &[&bad.0],
        )
        .unwrap()
        .get(0);
    assert_eq!(none, 0);

    let summary = oe_store::outcome_summary(&mut s.client).unwrap();
    let cluster = summary
        .iter()
        .find(|g| g.family == "insider.cluster_buy")
        .unwrap();
    assert_eq!((cluster.kind.as_str(), cluster.count), ("event", 1));
    assert_eq!(cluster.horizons.len(), 4);
    assert_eq!(cluster.horizons[0].share_beat, Some(1.0));
    let best = oe_store::outcomes(
        &mut s.client,
        &oe_store::OutcomesOf::Extremes {
            family: "insider.cluster_buy".into(),
            best: true,
            limit: 5,
        },
    )
    .unwrap();
    assert_eq!(best.len(), 1);
    assert_eq!(
        best[0].ticker.as_deref(),
        Some(good.1.trim_end_matches(".us").to_ascii_uppercase().as_str())
    );
    let _ = oe_store::insider_records(&mut s.client, 1, 10, true).unwrap();

    let (sym, closes) = oe_store::prices_for(&mut s.client, good.0)
        .unwrap()
        .unwrap();
    assert_eq!((sym, closes.len()), (good.1.clone(), days.len()));
    assert!(
        oe_store::prices_for(&mut s.client, bad.0)
            .unwrap()
            .is_none(),
        "never a mismatched series"
    );
    let st = oe_store::price_status(&mut s.client).unwrap();
    assert_eq!(
        (st.series_ok, st.series_mismatch, st.benchmark),
        (1, 1, true)
    );
    assert_eq!(st.source.as_deref(), Some("invented"));
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn house_transactions_are_replaced_whole_filtered_and_ranked() {
    let mut s = Scratch::new("housetx");
    migrate(&mut s.client).unwrap();
    // An invented member and two invented reports.
    let (people, _) = oe_officials::parse_legislators(
        r#"[{"id": {"bioguide": "Z000001"}, "name": {"first": "Alex", "last": "Example", "official_full": "Alex Example"},
             "terms": [{"type": "rep", "start": "2019-01-03", "end": "2027-01-03", "state": "ZZ", "district": 4}]}]"#,
    )
    .unwrap();
    oe_store::load_members(&mut s.client, &people, &[], &[], "2026-11-24").unwrap();
    let report = |doc: &str, filed: &str| oe_store::HouseReportRow {
        doc_id: doc.into(),
        year: 2026,
        filing_type: "P".into(),
        prefix: "Hon.".into(),
        last: "Example".into(),
        first: "Alex".into(),
        suffix: String::new(),
        state_district: "ZZ04".into(),
        filed_on: Some(filed.into()),
        scanned: false,
        source_url: format!(
            "https://disclosures-clerk.house.gov/public_disc/ptr-pdfs/2026/{doc}.pdf"
        ),
        first_seen_at: None,
        pdf_sha256: None,
        link: Ok(("Z000001".into(), "seat and surname".into())),
    };
    oe_store::load_house_reports(
        &mut s.client,
        &[
            report("20090001", "2026-06-23"),
            report("20090002", "2026-08-21"),
        ],
    )
    .unwrap();
    let tx = |n: i32, t: &str, ticker: &str, day: &str, owner: Option<&str>| oe_store::HouseTxRow {
        line_no: n,
        owner: owner.map(str::to_string),
        asset: format!("Example {ticker} Common Stock ({ticker}) [ST]"),
        ticker: Some(ticker.into()),
        asset_type: Some("ST".into()),
        tx_type: t.into(),
        tx_date: Some(day.into()),
        notified_on: Some(day.into()),
        amount: "$1,001 - $15,000".into(),
        amount_min: Some(1001),
        amount_max: Some(15000),
        issuer_cik: Some(9_999_901),
        ..Default::default()
    };
    let reads = vec![
        oe_store::HouseRead {
            doc_id: "20090001".into(),
            rows: vec![
                tx(1, "P", "EXA", "2026-05-29", Some("SP")),
                tx(2, "S (partial)", "EXB", "2026-06-01", None),
            ],
            problems: vec![],
        },
        oe_store::HouseRead {
            doc_id: "20090002".into(),
            rows: vec![tx(1, "P", "EXA", "2026-07-24", Some("SP"))],
            problems: vec!["one".into()],
        },
        oe_store::HouseRead {
            doc_id: "99999999".into(),
            rows: vec![tx(1, "P", "EXZ", "2026-07-24", None)],
            problems: vec![],
        },
    ];
    let r = oe_store::replace_house_transactions(&mut s.client, &reads, "test").unwrap();
    assert_eq!(
        (r.reports, r.transactions, r.with_issuer),
        (2, 3, 3),
        "an unknown report is skipped"
    );
    let again = oe_store::replace_house_transactions(&mut s.client, &reads[..1], "test").unwrap();
    assert_eq!(again.transactions, 2, "a load replaces the earlier one");
    oe_store::replace_house_transactions(&mut s.client, &reads, "test").unwrap();

    let all = oe_store::OfficialTradeFilter {
        limit: 50,
        ..Default::default()
    };
    let (total, rows) = oe_store::official_trades(&mut s.client, &all).unwrap();
    assert_eq!(total, 3);
    assert_eq!(
        rows[0].tx_date.as_deref(),
        Some("2026-07-24"),
        "newest first"
    );
    assert_eq!(
        (rows[0].member.as_str(), rows[0].bioguide.as_deref()),
        ("Alex Example", Some("Z000001"))
    );
    assert!(rows[0].report_url.ends_with("20090002.pdf"));
    let f = |g: fn(&mut oe_store::OfficialTradeFilter)| {
        let mut x = all.clone();
        g(&mut x);
        x
    };
    assert_eq!(
        oe_store::official_trades(&mut s.client, &f(|x| x.ticker = Some("exa".into())))
            .unwrap()
            .0,
        2
    );
    assert_eq!(
        oe_store::official_trades(&mut s.client, &f(|x| x.side = Some("sale".into())))
            .unwrap()
            .0,
        1
    );
    assert_eq!(
        oe_store::official_trades(&mut s.client, &f(|x| x.since = Some("2026-07-01".into())))
            .unwrap()
            .0,
        1
    );
    assert_eq!(
        oe_store::official_trades(&mut s.client, &f(|x| x.bioguide = Some("Z000002".into())))
            .unwrap()
            .0,
        0
    );
    assert_eq!(
        oe_store::official_trades(&mut s.client, &f(|x| x.issuer_cik = Some(9_999_901)))
            .unwrap()
            .0,
        3
    );

    let active = oe_store::member_activity(&mut s.client, None, 10).unwrap();
    assert_eq!(active.len(), 1);
    let a = &active[0];
    assert_eq!(
        (a.trades, a.buys, a.sales, a.low_total, a.high_total),
        (3, 2, 1, 3003, 45000)
    );
    assert_eq!(a.top_tickers, vec!["EXA".to_string(), "EXB".to_string()]);
    assert_eq!(
        oe_store::member_activity(&mut s.client, Some("2026-07-01"), 10).unwrap()[0].trades,
        1
    );
    // No address or name of a family member is ever stored.
    let cols: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM information_schema.columns WHERE table_schema = current_schema()
             AND table_name = 'house_transaction' AND column_name ~ '(location|address|spouse_name|child_name)'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(cols, 0);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn holdings_13f_link_amend_and_answer_both_ways() {
    let mut s = Scratch::new("f13");
    let count = |c: &mut Client, sql: &str| -> i64 { c.query_one(sql, &[]).unwrap().get(0) };
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    // A company from the fixtures, named as a 13F filer would write it.
    let row = s
        .client
        .query_one(
            "SELECT issuer_cik, issuer_name FROM ownership_issuer ORDER BY issuer_cik LIMIT 1",
            &[],
        )
        .unwrap();
    let cik: i64 = row.get(0);
    let name: String = row.get::<_, String>(1).to_uppercase();

    let sub = "ACCESSION_NUMBER\tFILING_DATE\tSUBMISSIONTYPE\tCIK\tPERIODOFREPORT\n\
        0000001001-26-000001\t14-MAY-2026\t13F-HR\t1001\t31-MAR-2026\n\
        0000001001-26-000002\t14-AUG-2026\t13F-HR\t1001\t30-JUN-2026\n\
        0000001001-26-000003\t20-AUG-2026\t13F-HR/A\t1001\t30-JUN-2026\n\
        0000001002-26-000001\t10-AUG-2026\t13F-HR\t1002\t30-JUN-2026\n\
        0000001002-26-000002\t25-AUG-2026\t13F-HR/A\t1002\t30-JUN-2026\n";
    let cover = "ACCESSION_NUMBER\tISAMENDMENT\tAMENDMENTNO\tAMENDMENTTYPE\tFILINGMANAGER_NAME\tREPORTTYPE\n\
        0000001001-26-000001\tN\t\t\tInvented Capital LLC\t13F HOLDINGS REPORT\n\
        0000001001-26-000002\tN\t\t\tInvented Capital LLC\t13F HOLDINGS REPORT\n\
        0000001001-26-000003\tY\t1\tNEW HOLDINGS\tInvented Capital LLC\t13F HOLDINGS REPORT\n\
        0000001002-26-000001\tN\t\t\tMade Up Partners LP\t13F HOLDINGS REPORT\n\
        0000001002-26-000002\tY\t1\tRESTATEMENT\tMade Up Partners LP\t13F HOLDINGS REPORT\n";
    let summary = "ACCESSION_NUMBER\tTABLEENTRYTOTAL\tTABLEVALUETOTAL\n";
    let row = |acc: &str, issuer: &str, cusip: &str, value: u64, shares: u64| {
        format!("{acc}\t{issuer}\tCOM\t{cusip}\t\t{value}\t{shares}\tSH\t\t0\t0\t0\n")
    };
    let mut info = String::from(
        "ACCESSION_NUMBER\tNAMEOFISSUER\tTITLEOFCLASS\tCUSIP\tPUTCALL\tVALUE\tSSHPRNAMT\tSSHPRNAMTTYPE\tFIGI\tVOTING_AUTH_SOLE\tVOTING_AUTH_SHARED\tVOTING_AUTH_NONE\n",
    );
    info += &row("0000001001-26-000001", &name, "AAAAAA101", 1000, 100);
    info += &row("0000001001-26-000002", &name, "AAAAAA101", 1500, 150);
    info += &row(
        "0000001001-26-000002",
        "INVENTED ETF TRUST",
        "ZZZZZZ109",
        500,
        5,
    );
    // The amendment repeats a holding already reported (as many real ones
    // do: it must not count twice) and adds one it had left out.
    info += &row("0000001001-26-000003", &name, "AAAAAA101", 1500, 150);
    info += &row(
        "0000001001-26-000003",
        "SECOND THING CORP",
        "BBBBBB102",
        70,
        7,
    );
    // The restatement replaces the first report entirely.
    info += &row("0000001002-26-000001", &name, "AAAAAA101", 9_999, 999);
    info += &row("0000001002-26-000002", &name, "AAAAAA101", 500, 50);
    let read = oe_bulk::f13::read_tables(sub, cover, summary, &info).unwrap();
    let ds = oe_bulk::f13::DataSet::parse("01jun2026-31aug2026").unwrap();
    let index = oe_store::issuer_name_index(&mut s.client).unwrap();
    let links = oe_store::link_holdings(&read.holdings, &index.names);
    assert_eq!(links[0], Some(cik), "linked by name: {name}");
    let r = oe_store::load_data_set(
        &mut s.client,
        &ds,
        "https://example.invalid/x.zip",
        &read,
        &links,
        &index.sec_only,
    )
    .unwrap();
    assert_eq!((r.filings, r.holdings, r.linked), (5, 7, 5));
    assert!(
        oe_store::load_data_set(&mut s.client, &ds, "x", &read, &links, &index.sec_only)
            .unwrap()
            .already_loaded
    );
    let b = oe_store::rebuild_positions(&mut s.client).unwrap();
    assert_eq!((b.managers, b.periods), (2, 2));

    // What the fund holds, against its previous quarter.
    let m = oe_store::manager_holdings(&mut s.client, 1001, None, 10)
        .unwrap()
        .unwrap();
    assert_eq!(
        (m.name.as_str(), m.period.as_str()),
        ("Invented Capital LLC", "2026-06-30")
    );
    assert_eq!(m.prev_period.as_deref(), Some("2026-03-31"));
    assert_eq!(
        m.positions, 3,
        "the original's two holdings and the amendment's one"
    );
    let company = m.rows.iter().find(|p| p.issuer_cik == Some(cik)).unwrap();
    assert_eq!((company.shares, company.prev_shares), (150.0, Some(100.0)));

    // Who holds the company: the restatement counts, not the report it replaced.
    let h = oe_store::company_holders(&mut s.client, cik, None, 10)
        .unwrap()
        .unwrap();
    assert_eq!(
        (h.period.as_str(), h.holders, h.shares),
        ("2026-06-30", 2, 200.0)
    );
    assert_eq!((h.new_holders, h.sold_out), (1, 0));
    assert_eq!(h.rows[0].filer_cik, 1001);
    assert_eq!(h.rows[1].prev_shares, None);
    assert_eq!(h.history.len(), 2);

    // Quarter by quarter: fund 1001 added 50 shares, fund 1002 opened a position.
    let ch = oe_store::company_changes(&mut s.client, cik, 1, 5).unwrap();
    assert_eq!(ch.len(), 2);
    let q2 = &ch[1];
    assert_eq!(q2.prev_period.as_deref(), Some("2026-03-31"));
    assert_eq!(
        (q2.holders, q2.new_holders, q2.increased, q2.closed_holders),
        (2, 1, 1, 0)
    );
    assert_eq!((q2.bought_shares, q2.sold_shares), (50.0 + 50.0, 0.0));
    assert!(!q2.top_buyers[0].name.is_empty());
    assert!(oe_store::company_changes(&mut s.client, 9_999_999, 1, 5)
        .unwrap()
        .is_empty());
    assert!(
        oe_store::company_changes(&mut s.client, cik, 5000, 5)
            .unwrap()
            .is_empty(),
        "quarters with too few managers are left out"
    );
    // Fund families: 1002's 13F is reported by 1001, so they count as one holder.
    s.client
        .batch_execute(
            "INSERT INTO identity (identity_key, investor_id, kinds) VALUES
                ('cik:1001', 'inv:t1001', 'fund'), ('cik:1002', 'inv:t1002', 'fund');
             INSERT INTO investor_relationship (from_investor, to_investor, kind, rule_id, tier, evidence_accession, filings, parent)
                VALUES ('inv:t1001', 'inv:t1002', 'reports_for', 'registry.f13_notice@1', 'B', 'x', 1, 'inv:t1001');",
        )
        .unwrap();
    let fam = oe_store::company_changes_with(&mut s.client, cik, 1, 5, true).unwrap();
    let f2 = &fam[1];
    assert_eq!((f2.holders, f2.shares), (1, 200.0));
    assert_eq!(f2.top_buyers[0].filer_cik, 1001);
    assert_eq!(f2.top_buyers[0].family_size, 2);
    assert_eq!(ch[1].top_buyers[0].family_size, 1);
    s.client
        .batch_execute(
            "DELETE FROM investor_relationship WHERE from_investor = 'inv:t1001';
             DELETE FROM identity WHERE investor_id IN ('inv:t1001', 'inv:t1002');",
        )
        .unwrap();
    // A quarter still being filed (far fewer managers than the best one)
    // would make every manager that has not reported look like a seller.
    s.client
        .batch_execute(&format!(
            "INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, filed_on, accession)
             VALUES (1001, '2026-09-30', 'partial', {cik}, 'X', 'COM', 'SH', 1, 1, '2026-10-01', 'partial-1');
             INSERT INTO f13_period (period, managers, positions, value_usd) VALUES ('2026-09-30', 0, 1, 1);"
        ))
        .unwrap();
    assert_eq!(
        oe_store::company_changes(&mut s.client, cik, 0, 5)
            .unwrap()
            .len(),
        2,
        "the unfinished quarter is not shown"
    );
    s.client
        .batch_execute(
            "DELETE FROM f13_position WHERE accession = 'partial-1';
             DELETE FROM f13_period WHERE period = '2026-09-30';",
        )
        .unwrap();

    // The SEC's ticker list names companies with no Forms 3/4/5; a company
    // with several tickers (preferred shares) counts, a trust of many funds
    // (more than three tickers and a fund name) is left out.
    let mut listed = vec![(
        9_000_001_i64,
        "IETF".to_string(),
        "Invented ETF Trust".to_string(),
    )];
    for t in ["AA", "BB", "CC", "DD"] {
        listed.push((9_000_002, t.to_string(), "Second Thing Corp".to_string()));
    }
    for t in ["EE", "FF", "GG", "HH"] {
        listed.push((9_000_003, t.to_string(), "Invented Index Funds".to_string()));
    }
    assert_eq!(
        oe_store::replace_sec_companies(&mut s.client, &listed, "test", "x").unwrap(),
        9
    );
    let index = oe_store::issuer_name_index(&mut s.client).unwrap();
    assert!(index.sec_only.contains(&9_000_001) && index.sec_only.contains(&9_000_002));
    assert!(
        !index.sec_only.contains(&9_000_003),
        "a trust of many funds is left out"
    );
    // So is one the SEC's fund list shows with two or more funds.
    oe_store::replace_fund_trusts(&mut s.client, &[(9_000_002, 2)]).unwrap();
    let as_trust = oe_store::issuer_name_index(&mut s.client).unwrap();
    assert!(!as_trust.sec_only.contains(&9_000_002));
    oe_store::replace_fund_trusts(&mut s.client, &[]).unwrap();
    let links = oe_store::link_holdings(&read.holdings, &index.names);
    let rl = oe_store::relink_data_set(&mut s.client, &ds, &read, &links, &index.sec_only).unwrap();
    assert_eq!((rl.holdings, rl.linked, rl.by_sec_list), (7, 7, 2));
    // Only lines whose link differs from the holding's own get a row; the
    // view still has one row per holding.
    let counts = s
        .client
        .query_one(
            "SELECT (SELECT count(*) FROM f13_holding),
                    (SELECT count(*) FROM f13_holding_link),
                    (SELECT count(*) FROM f13_link_override),
                    (SELECT count(*) FROM f13_link_override o
                     JOIN f13_holding h USING (accession, line)
                     WHERE o.issuer_cik IS NOT DISTINCT FROM h.issuer_cik
                       AND o.security_key = h.security_key
                       AND o.linked_by IS NOT DISTINCT FROM
                           (CASE WHEN h.issuer_cik IS NULL THEN NULL ELSE 'forms345' END))",
            &[],
        )
        .unwrap();
    let (holdings, in_view, overrides, redundant): (i64, i64, i64, i64) =
        (counts.get(0), counts.get(1), counts.get(2), counts.get(3));
    assert_eq!(holdings, in_view);
    assert!(
        overrides >= 2 && overrides <= holdings,
        "{overrides} of {holdings}"
    );
    assert_eq!(
        redundant, 0,
        "an override that repeats the holding is not stored"
    );
    oe_store::rebuild_positions(&mut s.client).unwrap();
    let m = oe_store::manager_holdings(&mut s.client, 1001, None, 10)
        .unwrap()
        .unwrap();
    assert!(
        m.rows.iter().any(|p| p.issuer_cik == Some(9_000_001)),
        "the ETF is linked now"
    );
    assert!(m
        .rows
        .iter()
        .any(|p| p.issuer_name == "SECOND THING CORP" && p.issuer_cik == Some(9_000_002)));
    assert_eq!(
        m.rows
            .iter()
            .find(|p| p.issuer_cik == Some(cik))
            .unwrap()
            .prev_shares,
        Some(100.0)
    );
    // It has a company page and is found by company search.
    let c = oe_store::company(&mut s.client, 9_000_001)
        .unwrap()
        .unwrap();
    assert_eq!(
        (c.name.as_str(), c.ticker.as_deref(), c.filings),
        ("Invented ETF Trust", Some("IETF"), 0)
    );
    assert!(oe_store::company(&mut s.client, 9_000_999)
        .unwrap()
        .is_none());
    // A former name finds the company and shows on its page.
    assert_eq!(
        oe_store::replace_issuer_aliases(
            &mut s.client,
            &[
                (
                    9_000_001,
                    "Old Invented Trust".into(),
                    Some("2015-01-01".into()),
                    Some("2020-05-05".into())
                ),
                (9_000_001, "Old Invented Trust".into(), None, None),
                (9_000_001, "  ".into(), None, None),
            ],
        )
        .unwrap(),
        1,
        "one stored: the duplicate and the empty name are skipped"
    );
    assert_eq!(
        oe_store::find_companies_by_former_name(&mut s.client, "old inv", 10).unwrap(),
        vec![(
            9_000_001,
            "Invented ETF Trust".to_string(),
            Some("IETF".to_string()),
            "Old Invented Trust".to_string()
        )]
    );
    assert!(
        oe_store::find_companies_by_former_name(&mut s.client, "ol", 10)
            .unwrap()
            .is_empty()
    );
    let c = oe_store::company(&mut s.client, 9_000_001)
        .unwrap()
        .unwrap();
    assert_eq!(c.former_names.len(), 1);
    assert_eq!(c.former_names[0].to_on.as_deref(), Some("2020-05-05"));
    assert!(oe_store::issuers_for_aliases(&mut s.client)
        .unwrap()
        .contains(&9_000_001));
    let found = oe_store::find_companies(&mut s.client, "ietf", 10).unwrap();
    assert_eq!(found.first().map(|f| f.0), Some(9_000_001));
    // The directory names every company the ledger or the funds know, so
    // search and pages do not depend on the ticker list staying the same.
    let d = oe_store::replace_issuer_directory(&mut s.client).unwrap();
    assert!(d.forms345 >= 1, "the company with Forms 3/4/5");
    assert_eq!(d.sec_list, 3, "the three listed companies");
    s.client
        .batch_execute("DELETE FROM sec_company WHERE cik = 9000002")
        .unwrap();
    let again = oe_store::find_companies(&mut s.client, "second thing", 10).unwrap();
    assert_eq!(again.first().map(|f| f.0), Some(9_000_002));
    let c2 = oe_store::company(&mut s.client, 9_000_002)
        .unwrap()
        .unwrap();
    assert_eq!((c2.name.as_str(), c2.filings), ("Second Thing Corp", 0));
    assert_eq!(
        oe_store::replace_issuer_directory(&mut s.client)
            .unwrap()
            .sec_list,
        2,
        "rebuilt whole from what is there now"
    );
    // The holdings themselves were not touched.
    assert_eq!(
        count(
            &mut s.client,
            "SELECT count(*) FROM f13_holding WHERE issuer_cik IS NOT NULL"
        ),
        5
    );

    // Shares outstanding from frames: the quarter's own frame first; a
    // company only in an older frame (an annual filer) gets that count.
    let fact = |cik: u64, end: &str, value: f64| oe_edgar::FrameFact {
        cik,
        entity_name: "x".into(),
        accession: "0000000009-26-000001".into(),
        end: end.into(),
        value,
    };
    let q2 = [
        fact(cik as u64, "2026-07-20", 1000.0),
        fact(9_000_001, "2026-07-20", 0.0),
    ];
    let n = oe_store::replace_shares_frame(
        &mut s.client,
        "dei:EntityCommonStockSharesOutstanding",
        "CY2026Q2I",
        "2026-06-30",
        &q2,
        "x",
    )
    .unwrap();
    assert_eq!(n, 1, "a count of zero is left out");
    let q4 = [
        fact(9_000_001, "2025-12-31", 400.0),
        fact(cik as u64, "2025-12-31", 900.0),
    ];
    oe_store::replace_shares_frame(
        &mut s.client,
        "us-gaap:CommonStockSharesOutstanding",
        "CY2025Q4I",
        "2025-12-31",
        &q4,
        "x",
    )
    .unwrap();
    let (rows, earlier) = oe_store::build_issuer_shares(&mut s.client).unwrap();
    assert_eq!(
        (rows, earlier),
        (4, 1),
        "both companies at both quarters; one count from six months before"
    );
    let h = oe_store::company_holders(&mut s.client, cik, None, 10)
        .unwrap()
        .unwrap();
    let o = h.outstanding.unwrap();
    assert_eq!((o.shares, o.as_of.as_str()), (1000.0, "2026-07-20"));
    assert_eq!(h.history.last().unwrap().outstanding, Some(1000.0));
    let m = oe_store::manager_holdings(&mut s.client, 1001, None, 10)
        .unwrap()
        .unwrap();
    let p = m.rows.iter().find(|p| p.issuer_cik == Some(cik)).unwrap();
    assert_eq!(p.pct_of_company, Some(15.0), "150 of 1,000 shares");
    let etf = m
        .rows
        .iter()
        .find(|p| p.issuer_cik == Some(9_000_001))
        .unwrap();
    assert_eq!(etf.pct_of_company, Some(5.0 / 400.0 * 100.0));

    // A company the frames leave out (classes reported apart) gets its count
    // from a cover page; it is listed as missing until then.
    s.client
        .batch_execute("DELETE FROM shares_outstanding_fact WHERE cik = 9000001; DELETE FROM issuer_shares WHERE issuer_cik = 9000001")
        .unwrap();
    let missing = oe_store::missing_share_counts(&mut s.client, 1, 1).unwrap();
    assert!(missing
        .iter()
        .any(|(c, p)| *c == 9_000_001 && p == "2026-06-30"));
    let cover = oe_store::CoverCount {
        cik: 9_000_001,
        accession: "0000000009-26-000099".into(),
        report_date: "2026-06-30".into(),
        as_of: "2026-07-25".into(),
        shares: 250.0,
    };
    assert_eq!(
        oe_store::store_cover_counts(&mut s.client, &[cover.clone(), cover]).unwrap(),
        2
    );
    oe_store::build_issuer_shares(&mut s.client).unwrap();
    let m = oe_store::manager_holdings(&mut s.client, 1001, None, 10)
        .unwrap()
        .unwrap();
    let etf = m
        .rows
        .iter()
        .find(|p| p.issuer_cik == Some(9_000_001))
        .unwrap();
    assert_eq!(etf.pct_of_company, Some(2.0), "5 of 250 shares");
    assert!(!oe_store::missing_share_counts(&mut s.client, 1, 1)
        .unwrap()
        .iter()
        .any(|(c, p)| *c == 9_000_001 && p == "2026-06-30"));

    // The manager's profile: two quarters, industry codes, no error for a
    // manager with codes for only some companies.
    assert!(
        oe_store::issuers_needing_sic(&mut s.client, 2, 1)
            .unwrap()
            .len()
            >= 2
    );
    oe_store::store_issuer_sic(
        &mut s.client,
        &[
            (cik, "3571".into(), "Electronic Computers".into()),
            (9_000_001, String::new(), String::new()),
        ],
    )
    .unwrap();
    assert!(!oe_store::issuers_needing_sic(&mut s.client, 2, 1)
        .unwrap()
        .contains(&cik));
    let prof = oe_store::manager_profile(&mut s.client, 1001, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        (prof.period.as_str(), prof.loaded_quarters),
        ("2026-06-30", 2)
    );
    let last = prof.quarters.last().unwrap();
    assert!(last.change.is_some() && last.positions >= 2);
    assert_eq!(
        prof.sectors
            .iter()
            .find(|x| x.division == "D")
            .map(|x| x.name.as_str()),
        Some("Manufacturing")
    );
    assert!(prof.sic_coverage_pct > 0.0 && prof.sic_coverage_pct < 100.0);
    assert!(oe_store::manager_profile(&mut s.client, 424242, None)
        .unwrap()
        .is_none());

    // An incremental rebuild of this data set gives the same positions as the
    // full rebuild, and leaves other managers' quarters alone.
    let snapshot = |c: &mut Client| -> Vec<String> {
        c.query(
            "SELECT filer_cik || '|' || period || '|' || security_key || '|' || shares || '|' || round(value_usd::numeric, 2) || '|' || shares_suspect
             FROM f13_position ORDER BY 1",
            &[],
        )
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect()
    };
    let full = snapshot(&mut s.client);
    let inc = oe_store::rebuild_positions_for(&mut s.client, &["01jun2026-31aug2026".to_string()])
        .unwrap();
    assert_eq!((inc.managers, inc.periods), (2, 2));
    assert_eq!(
        snapshot(&mut s.client),
        full,
        "same positions as the full rebuild"
    );
    let none =
        oe_store::rebuild_positions_for(&mut s.client, &["no-such-set".to_string()]).unwrap();
    assert_eq!((none.positions, none.managers), (0, 0));
    assert_eq!(
        snapshot(&mut s.client),
        full,
        "nothing touched, nothing changed"
    );
    assert_eq!(oe_store::f13_periods(&mut s.client).unwrap().len(), 2);
    let mgr = count(&mut s.client, "SELECT count(*) FROM f13_manager");
    assert_eq!(mgr, 2);

    // As filed: append-only, and no address or CUSIP kept anywhere.
    assert!(s
        .client
        .batch_execute("UPDATE f13_holding SET shares = 0")
        .is_err());
    let bad = count(
        &mut s.client,
        "SELECT count(*) FROM information_schema.columns
         WHERE table_schema = current_schema() AND (table_name LIKE 'f13%' OR table_name LIKE 'sec_company%' OR table_name LIKE 'shares_outstanding%' OR table_name = 'issuer_shares')
           AND column_name ~ '(cusip|street|city|zip|address|phone|signature)'",
    );
    assert_eq!(bad, 0);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn the_holder_view_joins_stakes_filings_and_insider_holdings() {
    let mut s = Scratch::new("holders");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    oe_store::load_other(&mut s.client, &other_fixtures()).unwrap();
    let count = |c: &mut Client, sql: &str| -> i64 { c.query_one(sql, &[]).unwrap().get(0) };

    // A company with a 13D/G stake of 5% or more in the fixtures.
    let issuer: i64 = s
        .client
        .query_one(
            "SELECT s.issuer_cik FROM schedule13_filing s JOIN schedule13_person p USING (accession)
             WHERE p.percent_of_class >= 5
             ORDER BY (p.cik IS NULL), s.issuer_cik LIMIT 1",
            &[],
        )
        .unwrap()
        .get(0);
    let v = oe_store::holder_view(&mut s.client, issuer, 30)
        .unwrap()
        .unwrap();
    assert!(v.stakes_listed >= 1);
    assert!(v
        .rows
        .iter()
        .flat_map(|l| &l.sources)
        .any(|x| x.kind == "13d" || x.kind == "13g"));
    assert!(v.rows.iter().all(|l| l.sources.iter().all(|x| x
        .receipt
        .starts_with("https://www.sec.gov/Archives/edgar/data/"))));
    assert!(oe_store::holder_view(&mut s.client, 9_999_999, 30)
        .unwrap()
        .is_none());

    // A 13F manager with the stake holder's own SEC number joins its line.
    let person: Option<i64> = s
        .client
        .query_one(
            "SELECT p.cik FROM schedule13_filing s JOIN schedule13_person p USING (accession)
             WHERE s.issuer_cik = $1 AND p.cik IS NOT NULL AND p.percent_of_class >= 5 LIMIT 1",
            &[&issuer],
        )
        .unwrap()
        .get(0);
    if let Some(cik) = person {
        s.client
            .batch_execute(&format!(
                "INSERT INTO f13_period VALUES ('2026-06-30', 1000, 1, 1);
                 INSERT INTO f13_manager VALUES ({cik}, 'Joined Manager LP', '2026-06-30', '2026-06-30', '2026-08-01', 1, 10);
                 INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, filed_on, accession)
                 VALUES ({cik}, '2026-06-30', 'k', {issuer}, 'X', 'COM', 'SH', 1000, 10, '2026-08-01', '0000000001-26-000001')"
            ))
            .unwrap();
        let v = oe_store::holder_view(&mut s.client, issuer, 30)
            .unwrap()
            .unwrap();
        let line = v
            .rows
            .iter()
            .find(|l| l.ciks.contains(&cik))
            .expect("the joined line");
        let kinds: std::collections::BTreeSet<&str> =
            line.sources.iter().map(|x| x.kind.as_str()).collect();
        assert!(
            kinds.contains("13f") && (kinds.contains("13d") || kinds.contains("13g")),
            "{kinds:?}"
        );
        assert_eq!(v.period.as_deref(), Some("2026-06-30"));
        // One quarter only: no earlier quarter to compare with, and no error.
        let m = oe_store::manager_holdings(&mut s.client, cik, None, 10)
            .unwrap()
            .unwrap();
        assert_eq!((m.prev_period.as_deref(), m.rows.len()), (None, 1));
    }
    assert!(count(&mut s.client, "SELECT count(*) FROM schedule13_filing") >= 14);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn insider_holdings_classes_trusts_amendments_and_reload() {
    let mut s = Scratch::new("insider_holdings");
    migrate(&mut s.client).unwrap();

    let prep = |acc: &str, accepted: &str, xml: &str| {
        let side = Sidecar::parse(&format!(
            "accession={acc}\naccepted={accepted}Z\nurl=https://www.sec.gov/Archives/edgar/data/9999901/{acc}.txt\n"
        ));
        prepare(xml, &side).unwrap()
    };
    let doc_xml = |form: &str,
                   period: &str,
                   orig: Option<&str>,
                   owners: &[(u64, &str)],
                   body: &str| {
        let orig_tag = orig
            .map(|d| format!("<dateOfOriginalSubmission>{d}</dateOfOriginalSubmission>"))
            .unwrap_or_default();
        let owner_tags: String = owners
            .iter()
            .map(|(cik, name)| {
                format!(
                    "<reportingOwner><reportingOwnerId><rptOwnerCik>{cik}</rptOwnerCik><rptOwnerName>{name}</rptOwnerName></reportingOwnerId><reportingOwnerRelationship><isDirector>1</isDirector></reportingOwnerRelationship></reportingOwner>"
                )
            })
            .collect();
        format!(
            "<ownershipDocument><documentType>{form}</documentType><periodOfReport>{period}</periodOfReport>{orig_tag}<issuer><issuerCik>9999901</issuerCik><issuerName>Synthetic Widgets Inc</issuerName><issuerTradingSymbol>SYNW</issuerTradingSymbol></issuer>{owner_tags}{body}</ownershipDocument>"
        )
    };

    // 1. Holding-only Form 3 with direct, indirect trust, derivative (stored, not shown).
    let f3 = prep(
        "0009999901-26-000001",
        "2026-03-01T16:00:00",
        &doc_xml(
            "3",
            "2026-02-28",
            None,
            &[(9999911, "Owner Alpha")],
            "<nonDerivativeTable>
                <nonDerivativeHolding><securityTitle><value>Common Stock</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>1000</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></nonDerivativeHolding>
                <nonDerivativeHolding><securityTitle><value>Common Stock</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>500</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>I</value></directOrIndirectOwnership><natureOfOwnership><value>By Trust A</value></natureOfOwnership></ownershipNature></nonDerivativeHolding>
            </nonDerivativeTable>
            <derivativeTable>
                <derivativeHolding><securityTitle><value>Stock Option</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>9999</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></derivativeHolding>
            </derivativeTable>",
        ),
    );
    // 2. 3/A with holdings only replaces the original 3 (never counts both).
    let f3a = prep(
        "0009999901-26-000002",
        "2026-03-05T16:00:00",
        &doc_xml(
            "3/A",
            "2026-02-28",
            Some("2026-03-01"),
            &[(9999911, "Owner Alpha")],
            "<nonDerivativeTable>
                <nonDerivativeHolding><securityTitle><value>Common Stock</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>1200</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></nonDerivativeHolding>
                <nonDerivativeHolding><securityTitle><value>Common Stock</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>500</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>I</value></directOrIndirectOwnership><natureOfOwnership><value>By Trust A</value></natureOfOwnership></ownershipNature></nonDerivativeHolding>
            </nonDerivativeTable>",
        ),
    );
    // 3. Joint filing Form 4 with trade + second trust + value-only holding + Class B.
    let f4 = prep(
        "0009999901-26-000003",
        "2026-04-02T16:00:00",
        &doc_xml(
            "4",
            "2026-04-01",
            None,
            &[(9999911, "Owner Alpha"), (9999912, "Alpha Co-Owner")],
            "<nonDerivativeTable>
                <nonDerivativeTransaction><securityTitle><value>Common Stock</value></securityTitle><transactionDate><value>2026-04-01</value></transactionDate><transactionCoding><transactionCode>P</transactionCode></transactionCoding><transactionAmounts><transactionShares><value>100</value></transactionShares><transactionPricePerShare><value>10</value></transactionPricePerShare><transactionAcquiredDisposedCode><value>A</value></transactionAcquiredDisposedCode></transactionAmounts><postTransactionAmounts><sharesOwnedFollowingTransaction><value>1300</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></nonDerivativeTransaction>
                <nonDerivativeHolding><securityTitle><value>Common Stock</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>250</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>I</value></directOrIndirectOwnership><natureOfOwnership><value>By Trust B</value></natureOfOwnership></ownershipNature></nonDerivativeHolding>
                <nonDerivativeHolding><securityTitle><value>Class B Common</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>75</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></nonDerivativeHolding>
                <nonDerivativeHolding><securityTitle><value>Common Stock</value></securityTitle><postTransactionAmounts><valueOwnedFollowingTransaction><value>50000</value></valueOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>I</value></directOrIndirectOwnership><natureOfOwnership><value>By 401(k)</value></natureOfOwnership></ownershipNature></nonDerivativeHolding>
            </nonDerivativeTable>",
        ),
    );
    // 4. Late older filing (should not overwrite newer balance).
    let f4_late = prep(
        "0009999901-26-000004",
        "2026-05-01T16:00:00",
        &doc_xml(
            "4",
            "2026-01-15",
            None,
            &[(9999911, "Owner Alpha")],
            "<nonDerivativeTable>
                <nonDerivativeTransaction><securityTitle><value>Common Stock</value></securityTitle><transactionDate><value>2026-01-15</value></transactionDate><transactionCoding><transactionCode>P</transactionCode></transactionCoding><transactionAmounts><transactionShares><value>10</value></transactionShares><transactionPricePerShare><value>9</value></transactionPricePerShare><transactionAcquiredDisposedCode><value>A</value></transactionAcquiredDisposedCode></transactionAmounts><postTransactionAmounts><sharesOwnedFollowingTransaction><value>10</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></nonDerivativeTransaction>
            </nonDerivativeTable>",
        ),
    );
    // 5. Load twice: second load changes nothing.
    load_batch(
        &mut s.client,
        &[f3.clone(), f3a.clone(), f4.clone(), f4_late.clone()],
    )
    .unwrap();
    let counts = |c: &mut Client| -> (i64, i64, i64) {
        (
            c.query_one("SELECT count(*) FROM ownership_filing_detail", &[])
                .unwrap()
                .get(0),
            c.query_one("SELECT count(*) FROM ownership_holding", &[])
                .unwrap()
                .get(0),
            c.query_one("SELECT count(*) FROM insider_transaction_detail", &[])
                .unwrap()
                .get(0),
        )
    };
    let c1 = counts(&mut s.client);
    assert_eq!(c1, (4, 8, 2)); // 3+2+3 holdings (incl. 1 derivative), 2 tx details
    let r2 = load_batch(&mut s.client, &[f3, f3a, f4, f4_late]).unwrap();
    assert_eq!(r2.filings_new, 0);
    assert_eq!(counts(&mut s.client), c1);

    // Neither an old filing nor a newer filing for another issuer counts as missing.
    s.client
        .batch_execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256, source)
             VALUES ('0009999901-10-000001', '5', 9999913, '2010-03-01 16:00:00+00', 'https://example.org/old', 'old', 'xml'),
                    ('0009999902-26-000001', '5', 9999913, '2026-06-01 16:00:00+00', 'https://example.org/other', 'other', 'xml');
             INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name)
             VALUES ('0009999901-10-000001', 9999901, 'Synthetic Widgets Inc'),
                    ('0009999902-26-000001', 9999902, 'Other Widgets Inc');",
        )
        .unwrap();

    let hv = oe_store::holder_view(&mut s.client, 9999901, 20)
        .unwrap()
        .unwrap();
    assert_eq!(hv.insider_filings, 4); // includes the 3/A and the late Form 4
    assert_eq!(hv.insider_latest_filed_on.as_deref(), Some("2026-05-01"));
    assert_eq!(hv.insider_details_missing, 0);
    assert_eq!(hv.insiders_listed, 1); // joint filing kept on first owner
    assert_eq!(hv.rows.len(), 1);
    let alpha = &hv.rows[0];
    assert_eq!(alpha.shares, 1300.0); // never summed
                                      // Expected: direct 1300 (04-01), Trust B 250 (04-01), Class B 75 (04-01),
                                      // Trust A 500 (02-28, from 3/A, NOT repeated in 04-02 filing).
                                      // Derivative (9999) and value-only 401(k) are excluded; original 3 (1000) replaced by 3/A (1200) -> 04-01 (1300).
    let mut got: Vec<(f64, String, Option<String>)> = alpha
        .sources
        .iter()
        .map(|src| {
            (
                src.shares.unwrap(),
                src.as_of.clone(),
                src.not_repeated_in.clone(),
            )
        })
        .collect();
    got.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    assert_eq!(
        got,
        [
            (75.0, "2026-04-01".into(), None),
            (250.0, "2026-04-01".into(), None),
            (500.0, "2026-02-28".into(), Some("2026-04-02".into())),
            (1300.0, "2026-04-01".into(), None),
        ]
    );

    // 6. Simulate a filing loaded the old way (before 0049), then reloaded with details.
    let legacy = prep(
        "0009999901-26-000005",
        "2026-04-10T16:00:00",
        &doc_xml(
            "4",
            "2026-04-09",
            None,
            &[(9999913, "Owner Beta")],
            "<nonDerivativeTable>
                <nonDerivativeTransaction><securityTitle><value>Class A Common</value></securityTitle><transactionDate><value>2026-04-09</value></transactionDate><transactionCoding><transactionCode>P</transactionCode></transactionCoding><transactionAmounts><transactionShares><value>40</value></transactionShares><transactionPricePerShare><value>5</value></transactionPricePerShare><transactionAcquiredDisposedCode><value>A</value></transactionAcquiredDisposedCode></transactionAmounts><postTransactionAmounts><sharesOwnedFollowingTransaction><value>40</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></nonDerivativeTransaction>
                <nonDerivativeHolding><securityTitle><value>Class A Common</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>88</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>I</value></directOrIndirectOwnership><natureOfOwnership><value>By IRA</value></natureOfOwnership></ownershipNature></nonDerivativeHolding>
            </nonDerivativeTable>",
        ),
    );
    let mut old_way = legacy.clone();
    old_way.transaction_details.clear();
    old_way.holdings.clear();
    // Insert directly without ownership_filing_detail to simulate pre-0049 state.
    s.client
        .execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256, source)
             VALUES ($1, '4', 9999913, '2026-04-10 16:00:00+00', 'https://www.sec.gov/x', $2, 'xml')",
            &[&old_way.filing.accession, &old_way.filing.raw_sha256],
        )
        .unwrap();
    s.client
        .execute(
            "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative, transaction_date, known_at, code, shares, price_per_share, acquired_disposed, shares_after, direct_indirect, plan_10b5_1)
             VALUES ($1, 0, 9999901, 9999913, false, '2026-04-09', '2026-04-10 16:00:00+00', 'P', 40, 5, 'A', 40, 'D', NULL)",
            &[&old_way.filing.accession],
        )
        .unwrap();
    s.client
        .execute(
            "INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker) VALUES ($1, 9999901, 'Synthetic Widgets Inc', 'SYNW')",
            &[&old_way.filing.accession],
        )
        .unwrap();
    s.client
        .execute(
            "INSERT INTO filing_owner_role (accession, position, owner_cik, owner_name, is_director, is_officer, is_ten_percent_owner, is_other, officer_title)
             VALUES ($1, 0, 9999913, 'Owner Beta', true, false, false, false, NULL)",
            &[&old_way.filing.accession],
        )
        .unwrap();
    let hv_before = oe_store::holder_view(&mut s.client, 9999901, 20)
        .unwrap()
        .unwrap();
    assert_eq!(hv_before.insider_filings, 5);
    assert_eq!(
        hv_before.insider_latest_filed_on.as_deref(),
        Some("2026-05-01")
    );
    assert_eq!(hv_before.insider_details_missing, 1);
    let beta_before = hv_before.rows.iter().find(|r| r.ciks == [9999913]).unwrap();
    assert_eq!(beta_before.sources.len(), 1);
    assert_eq!(beta_before.sources[0].detail, "owned directly");

    // Reload the exact same filing with the new loader: fills details and holding row.
    load_batch(&mut s.client, &[legacy]).unwrap();
    let hv_after = oe_store::holder_view(&mut s.client, 9999901, 20)
        .unwrap()
        .unwrap();
    assert_eq!(hv_after.insider_filings, 5);
    assert_eq!(
        hv_after.insider_latest_filed_on.as_deref(),
        Some("2026-05-01")
    );
    assert_eq!(hv_after.insider_details_missing, 0);
    let beta_after = hv_after.rows.iter().find(|r| r.ciks == [9999913]).unwrap();
    assert_eq!(beta_after.sources.len(), 2);
    assert!(beta_after
        .sources
        .iter()
        .any(|src| src.shares == Some(88.0) && src.from_holding));

    // 7. Partial 3/A correcting only Class A direct keeps untouched holdings from original 3.
    let p3 = prep(
        "0009999901-26-000006",
        "2026-06-01T14:00:00",
        &doc_xml(
            "3",
            "2026-06-01",
            None,
            &[(9999914, "Owner Gamma")],
            "<nonDerivativeTable>
                <nonDerivativeHolding><securityTitle><value>Class A Common</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>100</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></nonDerivativeHolding>
                <nonDerivativeHolding><securityTitle><value>Class A Common</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>200</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>I</value></directOrIndirectOwnership><natureOfOwnership><value>By Trust 1</value></natureOfOwnership></ownershipNature></nonDerivativeHolding>
                <nonDerivativeHolding><securityTitle><value>Class B Common</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>300</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>I</value></directOrIndirectOwnership><natureOfOwnership><value>By Trust 2</value></natureOfOwnership></ownershipNature></nonDerivativeHolding>
            </nonDerivativeTable>",
        ),
    );
    let p3a = prep(
        "0009999901-26-000007",
        "2026-06-05T14:00:00",
        &doc_xml(
            "3/A",
            "2026-06-01",
            Some("2026-06-01"),
            &[(9999914, "Owner Gamma")],
            "<nonDerivativeTable>
                <nonDerivativeHolding><securityTitle><value>Class A Common</value></securityTitle><postTransactionAmounts><sharesOwnedFollowingTransaction><value>150</value></sharesOwnedFollowingTransaction></postTransactionAmounts><ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature></nonDerivativeHolding>
            </nonDerivativeTable>",
        ),
    );
    load_batch(&mut s.client, &[p3, p3a]).unwrap();
    let hv_g = oe_store::holder_view(&mut s.client, 9999901, 20)
        .unwrap()
        .unwrap();
    let gamma = hv_g.rows.iter().find(|r| r.ciks == [9999914]).unwrap();
    assert_eq!(gamma.sources.len(), 3);
    assert_eq!(gamma.shares, 300.0);
    let g_d = gamma
        .sources
        .iter()
        .find(|x| x.detail.contains("owned directly"))
        .unwrap();
    let g_t1 = gamma
        .sources
        .iter()
        .find(|x| x.detail.contains("By Trust 1"))
        .unwrap();
    let g_t2 = gamma
        .sources
        .iter()
        .find(|x| x.detail.contains("By Trust 2"))
        .unwrap();
    assert_eq!(
        (g_d.shares, g_d.not_repeated_in.as_deref()),
        (Some(150.0), None)
    );
    assert_eq!(
        (g_t1.shares, g_t1.not_repeated_in.as_deref()),
        (Some(200.0), Some("2026-06-05"))
    );
    assert_eq!(
        (g_t2.shares, g_t2.not_repeated_in.as_deref()),
        (Some(300.0), None)
    );

    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn holder_view_counts_excluded_amendments_and_class_stakes() {
    let mut s = Scratch::new("holders_excluded_and_classes");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    c.batch_execute(
        "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256) VALUES
           ('0008880001-26-000001', '4',   888, '2026-10-01 20:00:00+00', 'https://www.sec.gov/1', 'a1'),
           ('0008880001-26-000002', '4/A', 888, '2026-10-02 20:00:00+00', 'https://www.sec.gov/2', 'a2'),
           ('0008880001-26-000003', '4/A', 888, '2026-10-03 20:00:00+00', 'https://www.sec.gov/3', 'a3'),
           ('0008880001-26-000004', '4/A', 888, '2026-10-04 20:00:00+00', 'https://www.sec.gov/4', 'a4'),
           ('0008880002-26-000001', 'SCHEDULE 13D', 777, '2026-10-05 20:00:00+00', 'https://www.sec.gov/5', 'a5'),
           ('0008880002-26-000002', 'SCHEDULE 13D', 777, '2026-10-06 20:00:00+00', 'https://www.sec.gov/6', 'a6'),
           ('0008880003-26-000001', 'SCHEDULE 13D/A', 666, '2026-10-07 20:00:00+00', 'https://www.sec.gov/7', 'a7');
         INSERT INTO ownership_filing (accession, issuer_cik, date_of_original_submission) VALUES
           ('0008880001-26-000001', 99901, NULL),
           ('0008880001-26-000002', 99901, '2026-10-01'),
           ('0008880001-26-000003', 99901, '2026-10-01'),
           ('0008880001-26-000004', 99901, '2026-10-01');
         INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker) VALUES
           ('0008880001-26-000001', 99901, 'Test Co', 'TST'),
           ('0008880001-26-000002', 99901, 'Test Co', 'TST'),
           ('0008880001-26-000003', 99901, 'Test Co', 'TST'),
           ('0008880001-26-000004', 99901, 'Test Co', 'TST');
         INSERT INTO ownership_filing_detail (accession, period_of_report) VALUES
           ('0008880001-26-000001', '2026-10-01'),
           ('0008880001-26-000002', '2026-10-01'),
           ('0008880001-26-000003', '2026-10-01'),
           ('0008880001-26-000004', '2026-10-01');
         INSERT INTO filing_owner_role (accession, position, owner_cik, owner_name, is_director,
             is_officer, is_ten_percent_owner, is_other, officer_title) VALUES
           ('0008880001-26-000001', 0, 888, 'Owner One', true, false, false, false, NULL);
         INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, known_at, code, shares, price_per_share, acquired_disposed, shares_after,
             direct_indirect) VALUES
           ('0008880001-26-000001', 0, 99901, 888, false, '2026-10-01', '2026-10-01 20:00:00+00', 'P', 100, 10, 'A', 500, 'D');
         INSERT INTO amendment_link (amendment_accession, original_accession, replaces_accession, outcome, reason) VALUES
           ('0008880001-26-000002', '0008880001-26-000001', NULL, 'held_back', 'does not restate'),
           ('0008880001-26-000003', NULL, NULL, 'ambiguous', 'multiple matches');
         INSERT INTO schedule13_filing (accession, issuer_cik, issuer_name, submission_type, schedule, class_title, event_date, rules) VALUES
           ('0008880002-26-000001', 99901, 'Test Co', 'SCHEDULE 13D', 'D', 'Class A Common Stock', '2026-10-01', '{}'),
           ('0008880002-26-000002', 99901, 'Test Co', 'SCHEDULE 13D', 'D', 'Class B Common Stock', '2026-10-02', '{}'),
           ('0008880003-26-000001', 99901, 'Test Co', 'SCHEDULE 13D/A', 'D', 'Common Stock', '2026-10-03', '{}');
         INSERT INTO schedule13_person (accession, position, name, cik, aggregate_shares, percent_of_class) VALUES
           ('0008880002-26-000001', 0, 'Dual Class Fund', 777, 1000, 6.0),
           ('0008880002-26-000002', 0, 'Dual Class Fund', 777, 2000, 7.0),
           ('0008880003-26-000001', 0, 'Zero Share Fund', 666, 0, NULL);",
    )
    .unwrap();
    let hv = oe_store::holder_view(c, 99901, 20).unwrap().unwrap();
    assert_eq!(hv.insider_filings, 4);
    assert_eq!(hv.insider_details_missing, 0);
    assert_eq!(hv.insider_amendments_held_back, 1);
    assert_eq!(hv.insider_amendments_ambiguous, 1);
    assert_eq!(hv.insider_amendments_unlinked, 1);
    assert_eq!(hv.stakes_listed, 2, "Class A and Class B stay separate");
    assert_eq!(hv.stakes_exited, 1, "zero shares with no percent exits");
    let dual = hv.rows.iter().find(|r| r.ciks == [777]).unwrap();
    assert_eq!(dual.sources.len(), 2);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn the_registry_is_stable_explained_and_corrected_by_review() {
    let mut s = Scratch::new("registry");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    oe_store::load_other(&mut s.client, &other_fixtures()).unwrap();
    oe_store::build_people_index(&mut s.client, &Default::default()).unwrap();

    let first = oe_store::build_registry(&mut s.client, &[]).unwrap();
    assert!(first.investors > 0 && first.links >= first.investors);
    let ids = |c: &mut Client| -> Vec<String> {
        c.query("SELECT investor_id FROM investor ORDER BY 1", &[])
            .unwrap()
            .iter()
            .map(|r| r.get(0))
            .collect()
    };
    let before = ids(&mut s.client);
    let again = oe_store::build_registry(&mut s.client, &[]).unwrap();
    assert_eq!(again.investors, first.investors);
    assert_eq!(ids(&mut s.client), before, "a rebuild keeps every id");

    // Every identity belongs to a listed investor and every link says why.
    let orphans: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM identity i LEFT JOIN investor v USING (investor_id) WHERE v.investor_id IS NULL",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(orphans, 0);
    let unexplained: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM investor_link WHERE rule_id = '' OR note = ''",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(unexplained, 0);

    // The review queue reads what the build left, with candidates named.
    let q = oe_store::review_queue(&mut s.client, None, 20, 0).unwrap();
    assert_eq!(
        q.total as usize,
        q.by_rule.iter().map(|r| r.1 as usize).sum()
    );
    assert!(q.built_at.is_some());
    for item in &q.items {
        assert!(!item.subject.is_empty() && !item.candidates.is_empty());
        assert!(item.candidates.iter().all(|c| !c.anchor.is_empty()));
    }
    assert!(
        oe_store::review_queue(&mut s.client, Some("registry.none@1"), 20, 0)
            .unwrap()
            .items
            .is_empty()
    );

    // Relationships: pairs of different investors, each pointing at a filing.
    let rel = oe_store::build_relationships(&mut s.client).unwrap();
    let broken: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM investor_relationship r
             LEFT JOIN investor a ON a.investor_id = r.from_investor
             LEFT JOIN investor b ON b.investor_id = r.to_investor
             WHERE a.investor_id IS NULL OR b.investor_id IS NULL OR r.evidence_accession = ''",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(broken, 0);
    let stored: i64 = s
        .client
        .query_one("SELECT count(*) FROM investor_relationship", &[])
        .unwrap()
        .get(0);
    assert_eq!(stored as usize, rel.relationships);
    if let Some(r) = s
        .client
        .query_opt(
            "SELECT from_investor FROM investor_relationship LIMIT 1",
            &[],
        )
        .unwrap()
    {
        let id: String = r.get(0);
        let v = oe_store::investor_view(&mut s.client, &id)
            .unwrap()
            .unwrap();
        assert!(!v.relationships.is_empty());
    }

    // Form 144 / Item 408 identities lead to the filings behind them.
    for src in ["f144", "i408"] {
        if let Some(r) = s
            .client
            .query_opt(
                "SELECT i.identity_key, i.investor_id FROM identity i WHERE i.identity_key LIKE $1 LIMIT 1",
                &[&format!("{src}:%")],
            )
            .unwrap()
        {
            let investor: String = r.get(1);
            let n = oe_store::investor_notices(&mut s.client, &investor).unwrap();
            if src == "f144" {
                assert!(n.form144_total > 0, "an f144 identity points at notices");
                // Every class a notice names is listed; the first is the old single one.
                for item in &n.form144 {
                    assert!(!item.classes.is_empty(), "{}", item.accession);
                    assert_eq!(
                        item.classes[0].class_title.as_str(),
                        item.class_title.as_deref().unwrap_or("")
                    );
                }
            } else {
                assert!(n.plans_total > 0, "an i408 identity points at plans");
            }
        }
    }

    // A reviewed link joins two investors: the older keeps its id, and the
    // decision appears in review history alongside any unmatched correction.
    if before.len() >= 2 {
        let a = before[0].strip_prefix("inv:").unwrap().to_string();
        let b = before[1].strip_prefix("inv:").unwrap().to_string();
        let fix = vec![
            oe_store::CorrectionLine {
                line: 1,
                correction: oe_store::Correction::Link {
                    a: a.clone(),
                    b: b.clone(),
                    proof: "0001193125-24-012345".into(),
                },
                reviewer: "test".into(),
                decided_on: "2026-12-03".into(),
                note: "same investor".into(),
            },
            oe_store::CorrectionLine {
                line: 2,
                correction: oe_store::Correction::Split {
                    a: "f144:9999999:GHOST".into(),
                    b: "cik:9999999".into(),
                    proof: "0001193125-24-012345".into(),
                },
                reviewer: "test".into(),
                decided_on: "2026-12-02".into(),
                note: "missing identity".into(),
            },
        ];
        let r = oe_store::build_registry(&mut s.client, &fix).unwrap();
        assert_eq!(r.corrections, 1);
        assert_eq!(r.corrections_unmatched.len(), 1);
        assert_eq!(r.investors, first.investors - 1);
        let gone: Vec<String> = s
            .client
            .query("SELECT old_id FROM investor_redirect", &[])
            .unwrap()
            .iter()
            .map(|r| r.get(0))
            .collect();
        assert_eq!(gone.len(), 1);
        let v = oe_store::investor_view(&mut s.client, &gone[0])
            .unwrap()
            .unwrap();
        assert_eq!(v.redirected_from.as_deref(), Some(gone[0].as_str()));
        assert!(v.links.iter().any(|l| l.tier == "R"));

        let q = oe_store::review_queue(&mut s.client, None, 20, 0).unwrap();
        assert_eq!(q.history.len(), 2);
        assert_eq!(q.history[0].decided_on, "2026-12-03");
        assert!(q.history[0].applied && q.history[0].proof_url.is_some());
        assert_eq!(q.history[1].decided_on, "2026-12-02");
        assert!(!q.history[1].applied);
    }

    // House member sharing an exact name with a Form 3/4/5 insider within the
    // overlap window enters the review queue (tier C) with roles and a filing;
    // a reviewed link merges them and closes the question.
    if let Some(r) = s
        .client
        .query_opt(
            "SELECT owner_cik, owner_name FROM filing_owner_role
             WHERE owner_name LIKE '% %' AND owner_name !~* '(inc|llc|lp|corp|trust|fund|capital|partners|holdings)'
             ORDER BY owner_cik LIMIT 1",
            &[],
        )
        .unwrap()
    {
        let cik: i64 = r.get(0);
        let raw_name: String = r.get(1);
        let parts: Vec<&str> = raw_name.split_whitespace().collect();
        if parts.len() >= 2 {
            let (first_n, last_n) = (parts[1], parts[0]);
            s.client
                .execute(
                    "INSERT INTO official (bioguide_id, first_name, last_name, official_full)
                     VALUES ('T000001', $1, $2, $3)",
                    &[&first_n, &last_n, &raw_name],
                )
                .unwrap();
            s.client
                .execute(
                    "INSERT INTO official_term (bioguide_id, chamber, start_on, end_on, state, district, party)
                     VALUES ('T000001', 'rep', '2021-01-03', '2027-01-03', 'CA', 1, 'Independent')",
                    &[],
                )
                .unwrap();
            oe_store::build_people_index(&mut s.client, &Default::default()).unwrap();
            let rep = oe_store::build_registry(&mut s.client, &[]).unwrap();
            assert!(
                rep.official_suggestions >= 1,
                "expected an official_insider@1 suggestion for {raw_name:?}"
            );
            let q = oe_store::review_queue(
                &mut s.client,
                Some("registry.official_insider@1"),
                20,
                0,
            )
            .unwrap();
            let item = q
                .items
                .iter()
                .find(|i| i.identity_key == "bioguide:T000001")
                .expect("official review item");
            assert!(item.context.contains("Congress"));
            assert!(item.evidence_accession.is_some());
            assert!(
                item.candidates
                    .iter()
                    .any(|c| c.anchor == format!("cik:{cik}") && c.detail.is_some()),
                "candidate carries Form 3/4/5 role detail"
            );
            let link = vec![oe_store::CorrectionLine {
                line: 1,
                correction: oe_store::Correction::Link {
                    a: "bioguide:T000001".into(),
                    b: format!("cik:{cik}"),
                    proof: "https://bioguide.congress.gov/search/bio/T000001".into(),
                },
                reviewer: "test".into(),
                decided_on: "2026-12-03".into(),
                note: "confirmed same person".into(),
            }];
            let rep2 = oe_store::build_registry(&mut s.client, &link).unwrap();
            assert_eq!(rep2.corrections, 1);
            let q2 = oe_store::review_queue(
                &mut s.client,
                Some("registry.official_insider@1"),
                20,
                0,
            )
            .unwrap();
            assert!(
                q2.items.iter().all(|i| i.identity_key != "bioguide:T000001"),
                "linked official leaves the queue"
            );
            assert_eq!(q2.history.len(), 1);
            assert!(q2.history[0].applied);
            assert_eq!(
                q2.history[0].proof_url.as_deref(),
                Some("https://bioguide.congress.gov/search/bio/T000001")
            );
            // Lookup groups the merged bioguide + CIK into one card with both
            // congressional data and SEC roles, and lookup_by_id follows redirects.
            let found = oe_store::lookup(&mut s.client, &raw_name, 10).unwrap();
            let cards = match found {
                oe_store::Lookup::Found(c) | oe_store::Lookup::Many { cards: c, .. } => c,
                other => panic!("expected merged investor card, got {other:?}"),
            };
            let merged = cards
                .iter()
                .find(|c| c.linked_keys.contains(&"bioguide:T000001".to_string()))
                .expect("merged bioguide + cik card");
            assert!(merged.linked_keys.contains(&format!("cik:{cik}")));
            assert!(merged.official.is_some(), "keeps congressional summary");
            assert!(!merged.roles.is_empty(), "keeps SEC insider roles");
            let old_id: String = s
                .client
                .query_one("SELECT old_id FROM investor_redirect LIMIT 1", &[])
                .unwrap()
                .get(0);
            let direct = oe_store::lookup_by_id(&mut s.client, &old_id)
                .unwrap()
                .expect("lookup_by_id follows redirect");
            assert_eq!(direct.redirected_from.as_deref(), Some(old_id.as_str()));
            assert_eq!(direct.investor_id, merged.investor_id);
            assert!(direct.official.is_some() && !direct.roles.is_empty());

            // P8: gold-sample draw and scoring on the current registry.
            let sample = oe_store::draw_gold_sample(
                &mut s.client,
                10,
                "test-seed",
                &Default::default(),
            )
            .unwrap();
            let sample_again = oe_store::draw_gold_sample(
                &mut s.client,
                10,
                "test-seed",
                &Default::default(),
            )
            .unwrap();
            assert!(!sample.is_empty(), "fixtures produce at least one sample pair");
            assert_eq!(sample, sample_again, "sampling is deterministic");
            assert!(
                sample
                    .iter()
                    .filter(|p| !p.evidence_url.is_empty())
                    .all(|p| p.evidence_url.starts_with("https://www.sec.gov/")),
                "accessions resolve to SEC URLs"
            );
            let exclude_first: std::collections::HashSet<(String, String)> = sample
                .iter()
                .map(|p| oe_store::pair_key(&p.identity_a, &p.identity_b))
                .collect();
            let second_draw = oe_store::draw_gold_sample(
                &mut s.client,
                10,
                "test-seed",
                &exclude_first,
            )
            .unwrap();
            assert!(
                second_draw
                    .iter()
                    .all(|p| !exclude_first.contains(&oe_store::pair_key(&p.identity_a, &p.identity_b))),
                "excluded pairs never reappear in a later draw"
            );

            let gold = oe_store::parse_gold(&format!(
                "bioguide:T000001\tcik:{cik}\tsame\tregistry.official_insider@1\thttps://bioguide.congress.gov/search/bio/T000001\tmerged\n\
                 cik:999999991\tcik:999999992\tsame\t\t\tnot in db\n"
            ))
            .unwrap();
            let scored = oe_store::score_gold_db(
                &mut s.client,
                &gold,
                &link.iter().map(|l| l.correction.clone()).collect::<Vec<_>>(),
            )
            .unwrap();
            assert_eq!((scored.total, scored.missing, scored.in_corrections), (2, 1, 1));
            assert_eq!(scored.same_linked, 1);
            assert!(scored.wrong_auto_links.is_empty());

            // P8: drift guard aborts before TRUNCATE when a previous build's
            // tier-A/B rule jumps > 3x, and succeeds with allow_jump = true.
            s.client
                .execute(
                    "UPDATE registry_build SET summary = 'registry.same_cik@1 (tier A): 500000'
                     WHERE build_id = (SELECT max(build_id) FROM registry_build)",
                    &[],
                )
                .unwrap();
            let err = oe_store::build_registry(&mut s.client, &link).unwrap_err();
            assert!(
                matches!(err, oe_store::StoreError::Drift(ref lines) if !lines.is_empty()),
                "expected Drift error, got {err:?}"
            );
            let forced = oe_store::build_registry_checked(&mut s.client, &link, true).unwrap();
            assert!(!forced.drift.is_empty());
        }
    }

    let bad: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = current_schema()
               AND (table_name LIKE 'investor%' OR table_name IN ('identity', 'review_item', 'registry_build', 'registry_correction'))
               AND column_name ~ '(cusip|street|city|zip|address|phone|birth|signature)'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(bad, 0);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn fund_families_come_from_the_other_managers_a_13f_names() {
    use oe_bulk::f13::{OtherKind, OtherManager};
    let mut s = Scratch::new("families");
    migrate(&mut s.client).unwrap();
    s.client
        .batch_execute(
            "INSERT INTO f13_data_set (name, url, starts_on, ends_on, filings, holdings, linked_holdings)
               VALUES ('2026q1', 'x', '2026-01-01', '2026-03-31', 2, 0, 0);
             INSERT INTO f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type,
                    report_type, is_amendment, data_set)
               VALUES ('0000000001-26-000001', 1001, 'Invented Parent Inc', '2025-12-31', '2026-02-10', '13F-HR',
                       '13F HOLDINGS REPORT', false, '2026q1'),
                      ('0000000002-26-000002', 1002, 'Invented Notice LLC', '2025-12-31', '2026-02-11', '13F-NT',
                       '13F NOTICE', false, '2026q1');
             INSERT INTO people_candidate (candidate_key, display_name, kinds, tokens, display_tokens, filings, first_on, last_on)
               VALUES ('cik:1001', 'Invented Parent Inc', 'fund', 'INVENTED PARENT', 'INVENTED PARENT', 1, '2026-02-10', '2026-02-10'),
                      ('cik:1002', 'Invented Notice LLC', 'fund', 'INVENTED NOTICE', 'INVENTED NOTICE', 1, '2026-02-11', '2026-02-11');",
        )
        .unwrap();
    let rows = vec![
        OtherManager {
            accession: "0000000001-26-000001".into(),
            kind: OtherKind::Included,
            sequence: 1,
            cik: Some(2001),
            name: "Invented Adviser Ltd".into(),
        },
        OtherManager {
            accession: "0000000002-26-000002".into(),
            kind: OtherKind::ReportedBy,
            sequence: 1,
            cik: Some(1001),
            name: "Invented Parent Inc".into(),
        },
        OtherManager {
            accession: "0000000003-26-000003".into(),
            kind: OtherKind::Included,
            sequence: 1,
            cik: Some(3001),
            name: "Unknown Filing".into(),
        },
    ];
    assert_eq!(
        oe_store::load_other_managers(&mut s.client, &rows).unwrap(),
        (3, 2)
    );
    assert_eq!(
        oe_store::load_other_managers(&mut s.client, &rows).unwrap(),
        (3, 0),
        "a repeat adds nothing"
    );

    oe_store::build_registry(&mut s.client, &[]).unwrap();
    let rel = oe_store::build_relationships(&mut s.client).unwrap();
    assert_eq!(rel.reports_for, 2);
    // The adviser the filing names is an investor now, with its parent.
    let v = oe_store::investor_view(&mut s.client, "cik:2001")
        .unwrap()
        .unwrap();
    assert_eq!(v.kind, "organisation");
    assert_eq!(v.kind_by, "13f_named_manager");
    assert_eq!(v.relationships.len(), 1);
    assert_eq!(v.relationships[0].other_id, "inv:cik:1001");
    assert_eq!(v.relationships[0].other_is_parent, Some(true));
    assert_eq!(v.relationships[0].kind, "reports_for");
    assert!(
        v.relationships[0]
            .evidence_url
            .as_deref()
            .is_some_and(|u| u.contains("/data/1001/")),
        "13F relationship evidence_url uses f13_filing.filer_cik"
    );
    let named_card = oe_store::lookup_by_id(&mut s.client, "cik:2001")
        .unwrap()
        .expect("13f_named_manager resolves by id");
    let rel_sum = named_card.relationships.expect("relationship summary");
    assert_eq!((rel_sum.reported_by, rel_sum.total), (1, 1));
    assert_eq!(rel_sum.parent_name.as_deref(), Some("Invented Parent Inc"));
    // A notice filer is reported by the manager its cover names.
    let n = oe_store::investor_view(&mut s.client, "cik:1002")
        .unwrap()
        .unwrap();
    assert_eq!(n.relationships[0].other_is_parent, Some(true));
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn fund_position_events_and_investor_feed_filter() {
    let mut s = Scratch::new("f13events");
    migrate(&mut s.client).unwrap();

    // Seed two consecutive quarters (2026-03-31 and 2026-06-30) with invented
    // managers and companies covering:
    // - Manager 1001: opens issuer 5001 ($50M, new), exits issuer 5002 ($40M),
    //   doubles issuer 5003 ($60M -> $120M, big add), and also holds issuer 5004
    //   which is acquired/delisted (0 holders in Q2) so its exit is suppressed.
    // - Manager 1002..1006: steady holders of 5001, 5002, 5003 so company-level
    //   churn stays under 30% and market_price_ratio / split_factor have >=5 holders.
    // - Manager 1007: files a 13F NOTICE in Q2 (excluded from events).
    // - Manager 1001 adds issuer 5005 via a NEW HOLDINGS amendment filed later.
    s.client
        .batch_execute(
            "INSERT INTO f13_data_set (name, url, starts_on, ends_on, filings, holdings, linked_holdings)
             VALUES ('2026q1', 'https://www.sec.gov/1', '2026-03-01', '2026-05-31', 7, 20, 20),
                    ('2026q2', 'https://www.sec.gov/2', '2026-06-01', '2026-08-31', 8, 22, 22);
             INSERT INTO f13_period (period, managers, positions, value_usd)
             VALUES ('2026-03-31', 7, 20, 1e10), ('2026-06-30', 6, 22, 1e10);
             INSERT INTO sec_company (cik, ticker, name)
             VALUES (5001, 'ALPH', 'Invented Alpha Corp'),
                    (5002, 'BETA', 'Invented Beta Corp'),
                    (5003, 'GAMM', 'Invented Gamma Corp'),
                    (5004, 'DELT', 'Invented Delta Acquired'),
                    (5005, 'EPSL', 'Invented Epsilon Corp');
             INSERT INTO f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type, report_type, is_amendment, amendment_type, data_set)
             VALUES
               ('0000001001-26-000001', 1001, 'Invented Fund One', '2026-03-31', '2026-05-10', '13F-HR', '13F HOLDINGS REPORT', false, NULL, '2026q1'),
               ('0000001001-26-000002', 1001, 'Invented Fund One', '2026-06-30', '2026-08-10', '13F-HR', '13F HOLDINGS REPORT', false, NULL, '2026q2'),
               ('0000001001-26-000003', 1001, 'Invented Fund One', '2026-06-30', '2026-08-20', '13F-HR/A', '13F HOLDINGS REPORT', true, 'NEW HOLDINGS', '2026q2'),
               ('0000001007-26-000001', 1007, 'Invented Notice Filer', '2026-03-31', '2026-05-10', '13F-HR', '13F HOLDINGS REPORT', false, NULL, '2026q1'),
               ('0000001007-26-000002', 1007, 'Invented Notice Filer', '2026-06-30', '2026-08-10', '13F-NT', '13F NOTICE', false, NULL, '2026q2');
             INSERT INTO f13_holding (accession, line, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, security_key)
             VALUES ('0000001001-26-000003', 1, 5005, 'Invented Epsilon Corp', 'COM', 'SH', 500000, 50000000, 'c5005|COM||SH');
             INSERT INTO f13_link_override (accession, line, issuer_cik, security_key, linked_by)
             VALUES ('0000001001-26-000003', 1, 5005, 'c5005|COM||SH', 'sec_list');",
        )
        .unwrap();

    // Seed steady background managers 1002..1006 holding 5001, 5002, 5003, 5005 in both quarters.
    for m in 1002..=1006_i64 {
        let a1 = format!("{m:010}-26-000001");
        let a2 = format!("{m:010}-26-000002");
        s.client
            .execute(
                "INSERT INTO f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type, report_type, is_amendment, data_set)
                 VALUES ($1, $3, $4, '2026-03-31', '2026-05-10', '13F-HR', '13F HOLDINGS REPORT', false, '2026q1'),
                        ($2, $3, $4, '2026-06-30', '2026-08-10', '13F-HR', '13F HOLDINGS REPORT', false, '2026q2')",
                &[&a1, &a2, &m, &format!("Background Fund {m}")],
            )
            .unwrap();
        for (ic, name) in [
            (5001_i64, "Invented Alpha Corp"),
            (5002, "Invented Beta Corp"),
            (5003, "Invented Gamma Corp"),
            (5005, "Invented Epsilon Corp"),
        ] {
            let sk = format!("c{ic}|COM||SH");
            s.client
                .execute(
                    "INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, filed_on, accession)
                     VALUES ($1, '2026-03-31', $2, $3, $4, 'COM', 'SH', 1000000, 100000000, '2026-05-10', $5),
                            ($1, '2026-06-30', $2, $3, $4, 'COM', 'SH', 1000000, 100000000, '2026-08-10', $6)",
                    &[&m, &sk, &ic, &name, &a1, &a2],
                )
                .unwrap();
        }
    }

    // Seed manager 1001's positions and manager 1007's Q1 position.
    s.client
        .batch_execute(
            "INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, filed_on, accession)
             VALUES
               (1001, '2026-03-31', 'c5002|COM||SH', 5002, 'Invented Beta Corp', 'COM', 'SH', 400000, 40000000, '2026-05-10', '0000001001-26-000001'),
               (1001, '2026-03-31', 'c5003|COM||SH', 5003, 'Invented Gamma Corp', 'COM', 'SH', 600000, 60000000, '2026-05-10', '0000001001-26-000001'),
               (1001, '2026-03-31', 'c5004|COM||SH', 5004, 'Invented Delta Acquired', 'COM', 'SH', 500000, 50000000, '2026-05-10', '0000001001-26-000001'),
               (1001, '2026-03-31', 'c5099|COM||SH', 5099, 'Core Anchor Corp', 'COM', 'SH', 8000000, 800000000, '2026-05-10', '0000001001-26-000001'),
               (1001, '2026-06-30', 'c5001|COM||SH', 5001, 'Invented Alpha Corp', 'COM', 'SH', 500000, 50000000, '2026-08-10', '0000001001-26-000002'),
               (1001, '2026-06-30', 'c5003|COM||SH', 5003, 'Invented Gamma Corp', 'COM', 'SH', 1200000, 120000000, '2026-08-10', '0000001001-26-000002'),
               (1001, '2026-06-30', 'c5005|COM||SH', 5005, 'Invented Epsilon Corp', 'COM', 'SH', 500000, 50000000, '2026-08-20', '0000001001-26-000002'),
               (1001, '2026-06-30', 'c5099|COM||SH', 5099, 'Core Anchor Corp', 'COM', 'SH', 8000000, 800000000, '2026-08-10', '0000001001-26-000002'),
               (1007, '2026-03-31', 'c5002|COM||SH', 5002, 'Invented Beta Corp', 'COM', 'SH', 400000, 40000000, '2026-05-10', '0000001007-26-000001');
             INSERT INTO f13_manager (filer_cik, name, first_period, latest_period, latest_filed_on, positions, value_usd)
             VALUES (1001, 'Invented Fund One', '2026-03-31', '2026-06-30', '2026-08-20', 4, 1.02e9);
             INSERT INTO investor (investor_id, anchor, kind, kind_by, display_name, filings, built_by)
             VALUES ('inv:cik:1001', 'cik:1001', 'organisation', 'test', 'Invented Fund One', 3, 'registry@1');
             INSERT INTO identity (identity_key, investor_id, kinds)
             VALUES ('cik:1001', 'inv:cik:1001', ARRAY['fund']);",
        )
        .unwrap();

    let scope = oe_store::F13EventScope {
        periods: Some(vec!["2026-06-30".into()]),
        filers: None,
        filed_since: None,
        loaded_since: None,
        min_value_usd: 25_000_000.0,
    };
    let rows = oe_store::f13_position_changes(&mut s.client, &scope).unwrap();
    // Manager 1007 (13F NOTICE in Q2) must produce zero rows.
    assert!(rows.iter().all(|r| r.filer_cik != 1007));

    let by_issuer = |ic: i64| {
        rows.iter()
            .find(|r| r.filer_cik == 1001 && r.issuer_cik == ic)
    };
    let r5001 = by_issuer(5001).expect("new position 5001");
    assert_eq!(r5001.investor_id.as_deref(), Some("inv:cik:1001"));
    assert_eq!(r5001.ticker.as_deref(), Some("ALPH"));
    assert_eq!(r5001.known_on, "2026-08-10");
    assert!(r5001.amendment_accessions.is_empty());

    let r5002 = by_issuer(5002).expect("exit 5002");
    assert_eq!(r5002.shares_after, 0.0);
    assert_eq!(r5002.known_on, "2026-08-10");
    assert_eq!(r5002.company_holders_after, 5);

    let r5003 = by_issuer(5003).expect("big change 5003");
    assert_eq!(
        (r5003.shares_before, r5003.shares_after),
        (600_000.0, 1_200_000.0)
    );
    assert!(r5003.market_price_ratio.is_some());

    // Delisted issuer 5004 has 0 holders in Q2 (so detect_fund_position suppresses it).
    let r5004 = by_issuer(5004).expect("delisted candidate 5004 present for rule guard");
    assert_eq!(r5004.company_holders_after, 0);

    // NEW HOLDINGS amendment issuer 5005 cites the amendment accession and its later known_on.
    let r5005 = by_issuer(5005).expect("amendment new position 5005");
    assert_eq!(r5005.known_on, "2026-08-20");
    assert_eq!(r5005.amendment_accessions, vec!["0000001001-26-000003"]);

    // Bulk sequential-scan path produces identical candidates & company stats.
    let bulk_rows =
        oe_store::f13_events::f13_position_changes_bulk_for_test(&mut s.client, &scope).unwrap();
    let mut keys_t: Vec<(i64, i64, u32, u32)> = rows
        .iter()
        .map(|r| {
            (
                r.filer_cik,
                r.issuer_cik,
                r.company_holders_before,
                r.company_holders_after,
            )
        })
        .collect();
    let mut keys_b: Vec<(i64, i64, u32, u32)> = bulk_rows
        .iter()
        .map(|r| {
            (
                r.filer_cik,
                r.issuer_cik,
                r.company_holders_before,
                r.company_holders_after,
            )
        })
        .collect();
    keys_t.sort();
    keys_b.sort();
    assert_eq!(keys_t, keys_b, "targeted and bulk scan paths must match");

    // A value per share that no other manager reported is caught, a second share
    // class with its own price is not, and names come from the directory.
    s.client
        .batch_execute(
            "INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, filed_on, accession)
             SELECT m, date '2026-06-30', 'c5001|CLASS B||SH', 5001, 'Invented Alpha Corp', 'CLASS B', 'SH', 10, 1000000, date '2026-08-10', 'b' || m
             FROM generate_series(2001, 2006) m
             UNION ALL
             SELECT 2010, date '2026-06-30', 'c5001|COM||SH', 5001, 'Invented Alpha Corp', 'COM', 'SH', 1000000, 1000000000, date '2026-08-10', 'c2010'
             UNION ALL
             SELECT 2011, date '2026-06-30', 'c5001|NOTE 3 875 11 3||SH', 5001, 'Invented Alpha Corp', 'NOTE', 'SH', 1000000, 100000000, date '2026-08-10', 'c2011'
             UNION ALL
             SELECT m, date '2026-06-30', 'c' || i || '|COM||SH', i, 'Co', 'COM', 'SH', 1000000, 100000000, date '2026-08-10', 'd' || m
             FROM (VALUES (2012), (2013)) f(m), (VALUES (5001), (5002), (5003)) g(i)
             UNION ALL
             SELECT 2014, date '2026-06-30', 'c5001|' || k || '||SH', 5001, 'Co', k, 'SH', n, 100000000, date '2026-08-10', 'e2014'
             FROM (VALUES ('COM', 1000000), ('CL A', 0)) f(k, n)
             UNION ALL
             SELECT 2015, date '2026-06-30', 'c5001|' || k || '||SH', 5001, 'Co', k, 'SH', 1000000, 100000000, date '2026-08-10', 'f2015'
             FROM unnest(ARRAY['US VALUE FD', 'INTL EQUITY FD', 'CORE ETF']) k;
             UPDATE f13_position SET value_scaled = 3
             WHERE filer_cik = 2013 OR (filer_cik = 2012 AND issuer_cik = 5001);
             DELETE FROM f13_implied_price;
             INSERT INTO f13_implied_price (issuer_cik, period, median_price, managers)
             VALUES (5001, '2026-06-30', 100, 12);
             DELETE FROM issuer_directory;
             INSERT INTO issuer_directory (cik, name, source) VALUES (5001, 'Invented Alpha Corporation', 'sec_list');",
        )
        .unwrap();
    let side = |filer: i64, issuer: i64| (filer, issuer, "2026-06-30".to_string());
    let off = oe_store::f13_unusable(
        &mut s.client,
        &[
            side(1001, 5001), // $100 a share, as everyone else
            side(2001, 5001), // $100,000 a share, as every other class B holder
            side(2010, 5001), // $1,000 a share: ten times the others
            side(2011, 5001), // notes entered as shares
            side(2012, 5001), // the only value of its report that was put right
            side(2013, 5001), // the whole report was put right: trusted
            side(2014, 5001), // a line with a value and no shares
            side(2015, 5001), // the sponsor's funds, not the company
            side(1001, 5003), // no median: not judged
        ],
        |a, b| a / b <= 1.25 && b / a <= 1.25,
    )
    .unwrap();
    let mut off: Vec<i64> = off.into_iter().map(|h| h.0).collect();
    off.sort_unstable();
    assert_eq!(off, [2010, 2011, 2012, 2014, 2015]);
    let names = oe_store::directory_names(&mut s.client).unwrap();
    assert_eq!(names[&5001], "Invented Alpha Corporation");

    // Verify investor_ciks and event_feed investor_id GIN filtering.
    let (cid, ciks) = oe_store::investor_ciks(&mut s.client, "cik:1001")
        .unwrap()
        .unwrap();
    assert_eq!(cid, "inv:cik:1001");
    assert_eq!(ciks, vec![1001]);

    let ev_rows = vec![
        oe_store::EventRow {
            key: "fund.new_position@1|1001|5001|2026-06-30".into(),
            rule_id: "fund.new_position@1".into(),
            known_on: Some("2026-08-10".into()),
            issuer_cik: Some(5001),
            issuer_name: Some("Invented Alpha Corp".into()),
            ticker: Some("ALPH".into()),
            headline: "New 13F position at Invented Alpha Corp".into(),
            amount_usd: Some(50_000_000.0),
            percent: None,
            body: "{\"key\":\"fund.new_position@1|1001|5001|2026-06-30\"}".into(),
            investor_ids: vec!["inv:cik:1001".into()],
        },
        oe_store::EventRow {
            key: "insider.cluster_buy@1|5002|2026-08-01".into(),
            rule_id: "insider.cluster_buy@1".into(),
            known_on: Some("2026-08-03".into()),
            issuer_cik: Some(5002),
            issuer_name: Some("Invented Beta Corp".into()),
            ticker: Some("BETA".into()),
            headline: "Cluster buy".into(),
            amount_usd: Some(1_000_000.0),
            percent: None,
            body: "{\"key\":\"insider.cluster_buy@1|5002|2026-08-01\"}".into(),
            investor_ids: Vec::new(),
        },
    ];
    oe_store::replace_event_feed(&mut s.client, &ev_rows).unwrap();
    let filtered = oe_store::query_events(
        &mut s.client,
        &oe_store::EventFilter {
            investor_id: Some("inv:cik:1001".into()),
            limit: 10,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(filtered.total, 1);
    assert!(filtered.events[0].contains("fund.new_position@1"));
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn ledger_other_forms_match_disk_alerts_byte_for_byte() {
    let mut s = Scratch::new("ledger_other_parity");
    migrate(&mut s.client).unwrap();

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let mut batch = Vec::new();
    let mut disk_144 = Vec::new();
    let mut disk_13 = Vec::new();
    let mut disk_proxy = Vec::new();

    // Form 144 real fixtures
    let mut f144_paths: Vec<PathBuf> = std::fs::read_dir(root.join("form144/real"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "xml"))
        .collect();
    f144_paths.sort();
    for p in &f144_paths {
        let raw = std::fs::read(p).unwrap();
        let xml = String::from_utf8(raw.clone()).unwrap();
        let side = Sidecar::parse(&std::fs::read_to_string(p.with_extension("meta.txt")).unwrap());
        let doc = oe_form144::parse(&xml).unwrap();
        let meta = oe_core::FilingMeta {
            accession: side.accession.as_deref().and_then(|a| a.parse().ok()),
            known_on: side
                .accepted_eastern
                .as_deref()
                .and_then(|t| t.get(..10))
                .and_then(|d| d.parse().ok()),
            source: None,
        };
        batch.push(
            oe_store::prepare_other(
                oe_store::OtherDoc::Form144(doc.clone()),
                side.accession.as_deref().unwrap(),
                side.accepted_at().unwrap(),
                side.url.clone().unwrap_or_default(),
                &raw,
            )
            .unwrap(),
        );
        disk_144.push((doc, meta));
    }

    // Schedule 13D/G real fixtures
    let mut s13_paths: Vec<PathBuf> = std::fs::read_dir(root.join("sched13/real"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "xml"))
        .collect();
    s13_paths.sort();
    for p in &s13_paths {
        let raw = std::fs::read(p).unwrap();
        let xml = String::from_utf8(raw.clone()).unwrap();
        let side = Sidecar::parse(&std::fs::read_to_string(p.with_extension("meta.txt")).unwrap());
        let doc = oe_sched13::parse(&xml).unwrap();
        let meta = oe_core::FilingMeta {
            accession: side.accession.as_deref().and_then(|a| a.parse().ok()),
            known_on: side
                .accepted_eastern
                .as_deref()
                .and_then(|t| t.get(..10))
                .and_then(|d| d.parse().ok()),
            source: None,
        };
        batch.push(
            oe_store::prepare_other(
                oe_store::OtherDoc::Schedule13(doc.clone()),
                side.accession.as_deref().unwrap(),
                side.accepted_at().unwrap(),
                side.url.clone().unwrap_or_default(),
                &raw,
            )
            .unwrap(),
        );
        disk_13.push((doc, meta));
    }

    // Proxy contest real fixtures
    let mut proxy_paths: Vec<PathBuf> = std::fs::read_dir(root.join("proxy/real"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sgml"))
        .collect();
    proxy_paths.sort();
    for p in &proxy_paths {
        let raw = std::fs::read(p).unwrap();
        let text = String::from_utf8(raw.clone()).unwrap();
        let h = oe_edgar::parse_header_sgml(&text).unwrap();
        let Some(subject) = h.subject.clone() else {
            continue;
        };
        let side = Sidecar {
            accession: Some(h.accession.clone()),
            accepted_eastern: Some(h.accepted_eastern.clone()),
            ..Sidecar::default()
        };
        batch.push(
            oe_store::prepare_other(
                oe_store::OtherDoc::Contest(oe_store::ContestHeader {
                    form: h.form.clone(),
                    subject: subject.clone(),
                    filed_by: h.filed_by.clone(),
                }),
                &h.accession,
                side.accepted_at().unwrap(),
                String::new(),
                &raw,
            )
            .unwrap(),
        );
        let known_on = h.known_on();
        disk_proxy.push(oe_events::ContestFiling {
            form: h.form,
            accession: h.accession,
            known_on,
            subject,
            filed_by: h.filed_by,
        });
    }

    oe_store::load_other(&mut s.client, &batch).unwrap();

    let norm = |alerts: Vec<oe_alerts::Alert>| -> Vec<(String, String, String)> {
        let mut v: Vec<(String, String, String)> = alerts
            .iter()
            .map(|a| {
                (
                    a.key.clone(),
                    a.headline.clone(),
                    oe_alerts::render::json(a),
                )
            })
            .collect();
        v.sort();
        v
    };

    // 1. Form 144 parity
    let f144_params = oe_events::PlannedSaleParams::default();
    let f144_issuers: Vec<u64> = disk_144.iter().map(|(f, _)| f.issuer_cik.0).collect();
    let earlier_144: Vec<oe_events::EarlierNotice> =
        oe_store::form144_history(&mut s.client, &f144_issuers, "2000-01-01")
            .unwrap()
            .into_iter()
            .filter_map(|r| {
                Some(oe_events::EarlierNotice {
                    issuer: oe_core::Cik(r.issuer_cik),
                    seller: r.seller_name,
                    accession: r.accession,
                    known_on: r.known_on.parse().ok()?,
                })
            })
            .collect();
    let disk_144_alerts: Vec<_> =
        oe_events::detect_planned_sales_with_ledger(&disk_144, &f144_params, &earlier_144)
            .iter()
            .map(oe_alerts::convert::planned_sale)
            .collect();
    let db_144 = oe_store::ledger_form144(&mut s.client).unwrap();
    let db_144_alerts: Vec<_> =
        oe_events::detect_planned_sales_with_ledger(&db_144, &f144_params, &[])
            .iter()
            .map(oe_alerts::convert::planned_sale)
            .collect();
    assert!(!disk_144_alerts.is_empty());
    assert_eq!(
        norm(disk_144_alerts),
        norm(db_144_alerts),
        "Form 144 parity"
    );

    // 2. Schedule 13D/G parity
    let s13_params = oe_events::ActivistParams::default();
    let s13_issuers: Vec<u64> = disk_13.iter().map(|(x, _)| x.issuer_cik.0).collect();
    let earlier_13g: Vec<oe_events::Earlier13G> =
        oe_store::schedule13g_history(&mut s.client, &s13_issuers)
            .unwrap()
            .into_iter()
            .filter_map(|r| {
                Some(oe_events::Earlier13G {
                    issuer: oe_core::Cik(r.issuer_cik),
                    accession: r.accession,
                    known_on: r.known_on.parse().ok()?,
                    filer: oe_core::Cik(r.filer_cik),
                    holders: r.holders,
                    largest_percent: r.largest_percent,
                })
            })
            .collect();
    let disk_13_alerts: Vec<_> =
        oe_events::detect_activist_events_with_ledger(&disk_13, &s13_params, &earlier_13g)
            .iter()
            .map(oe_alerts::convert::activist)
            .collect();
    let db_13 = oe_store::ledger_original_13ds(&mut s.client).unwrap();
    let db_13_alerts: Vec<_> =
        oe_events::detect_activist_events_with_ledger(&db_13, &s13_params, &earlier_13g)
            .iter()
            .map(oe_alerts::convert::activist)
            .collect();
    assert!(!disk_13_alerts.is_empty());
    assert_eq!(
        norm(disk_13_alerts),
        norm(db_13_alerts),
        "Schedule 13D parity"
    );

    // 3. Proxy contest parity
    let proxy_subjects: Vec<u64> = disk_proxy.iter().map(|f| f.subject.cik.0).collect();
    let earlier_proxy: Vec<oe_events::ContestFiling> =
        oe_store::contest_history(&mut s.client, &proxy_subjects)
            .unwrap()
            .into_iter()
            .map(|r| oe_events::ContestFiling {
                form: r.form,
                accession: r.accession,
                known_on: r.known_on.parse().ok(),
                subject: r.subject,
                filed_by: r.filed_by,
            })
            .collect();
    let disk_proxy_alerts: Vec<_> =
        oe_events::detect_proxy_contests_with_ledger(&disk_proxy, &earlier_proxy)
            .iter()
            .map(oe_alerts::convert::proxy_contest)
            .collect();
    let db_proxy: Vec<oe_events::ContestFiling> = oe_store::ledger_contests(&mut s.client)
        .unwrap()
        .into_iter()
        .map(|r| oe_events::ContestFiling {
            form: r.form,
            accession: r.accession,
            known_on: r.known_on.parse().ok(),
            subject: r.subject,
            filed_by: r.filed_by,
        })
        .collect();
    let db_proxy_alerts: Vec<_> = oe_events::detect_proxy_contests_with_ledger(&db_proxy, &[])
        .iter()
        .map(oe_alerts::convert::proxy_contest)
        .collect();
    assert!(!disk_proxy_alerts.is_empty());
    assert_eq!(
        norm(disk_proxy_alerts),
        norm(db_proxy_alerts),
        "Proxy contest parity"
    );

    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn f13_event_cache_roundtrip_invalidation_and_race_guard() {
    let mut s = Scratch::new("f13_event_cache");
    migrate(&mut s.client).unwrap();

    s.client
        .batch_execute(
            "INSERT INTO f13_data_set (name, url, starts_on, ends_on, filings, holdings, linked_holdings)
             VALUES ('2026q1', 'u1', '2026-03-01', '2026-05-31', 1, 1, 1),
                    ('2026q2', 'u2', '2026-06-01', '2026-08-31', 1, 1, 1);
             INSERT INTO f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type, report_type, is_amendment, data_set)
             VALUES ('0000001001-26-000001', 1001, 'FIRM ONE', '2026-03-31', '2026-05-10', '13F-HR', '13F HOLDINGS REPORT', false, '2026q1'),
                    ('0000001001-26-000002', 1001, 'FIRM ONE', '2026-06-30', '2026-08-10', '13F-HR', '13F HOLDINGS REPORT', false, '2026q2');
             INSERT INTO f13_period (period, managers, positions, value_usd)
             VALUES ('2026-03-31', 1, 1, 100000000),
                    ('2026-06-30', 1, 2, 150000000);
             INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession)
             VALUES (5001, '2026-06-30', 10000000, '2026-08-01', 'EntityCommonStockSharesOutstanding', '0000005001-26-000001');",
        )
        .unwrap();

    let v1 = "fund@1|mv=test1";
    let fps1 = oe_store::f13_period_fingerprints(&mut s.client, v1).unwrap();
    assert_eq!(fps1.len(), 1);
    assert_eq!(fps1[0].prev_period, "2026-03-31");
    assert_eq!(fps1[0].period, "2026-06-30");

    // Different rule params / version produces a different fingerprint.
    let fps_v2 = oe_store::f13_period_fingerprints(&mut s.client, "fund@1|mv=test2").unwrap();
    assert_ne!(fps1[0].fingerprint, fps_v2[0].fingerprint);

    let sample = oe_store::F13CachedEvent {
        period: "2026-06-30".into(),
        prev_period: "2026-03-31".into(),
        rule_id: "fund.new_position@1".into(),
        action: "new".into(),
        filer_cik: 1001,
        filer_name: "FIRM ONE".into(),
        issuer_cik: 5001,
        issuer_name: "ALPHA CORP".into(),
        known_on: "2026-08-10".into(),
        loaded_on: Some("2026-08-15".into()),
        accession: "0000001001-26-000002".into(),
        extra_receipt_accessions: vec!["0000001001-26-000003".into()],
        extra_receipt_labels: vec!["13F-HR/A (NEW HOLDINGS)".into()],
        shares_before: 0.0,
        shares_after: 500_000.0,
        value_before: 0.0,
        value_after: 50_000_000.0,
        amount_usd: 50_000_000.0,
        portfolio_pct: Some(33.33),
        pct_of_company: Some(5.0),
        share_change_pct: None,
        split_adjusted: false,
    };

    let valid = vec!["2026-06-30".to_string()];
    let written = oe_store::f13_store_cached_events(
        &mut s.client,
        v1,
        &fps1,
        std::slice::from_ref(&sample),
        &valid,
    )
    .unwrap();
    assert_eq!(written, 1);

    let cached_periods = oe_store::f13_cached_periods(&mut s.client).unwrap();
    assert_eq!(
        cached_periods.get("2026-06-30"),
        Some(&(v1.to_string(), fps1[0].fingerprint.clone()))
    );
    let loaded = oe_store::f13_load_cached_events(&mut s.client, None).unwrap();
    assert_eq!(loaded, vec![sample.clone()]);

    // Updating issuer_shares changes the fingerprint AND prevents stale writes (race guard).
    s.client
        .execute(
            "UPDATE issuer_shares SET shares = 20000000 WHERE issuer_cik = 5001",
            &[],
        )
        .unwrap();
    let fps_after_shares = oe_store::f13_period_fingerprints(&mut s.client, v1).unwrap();
    assert_ne!(fps1[0].fingerprint, fps_after_shares[0].fingerprint);
    let stale_write =
        oe_store::f13_store_cached_events(&mut s.client, v1, &fps1, &[sample], &valid).unwrap();
    assert_eq!(stale_write, 0, "stale fingerprint must not overwrite cache");

    // rebuild_positions_for touching prev_period ('2026-03-31') invalidates '2026-06-30' too.
    oe_store::rebuild_positions_for(&mut s.client, &["2026q1".to_string()]).unwrap();
    assert!(oe_store::f13_cached_periods(&mut s.client)
        .unwrap()
        .is_empty());
    assert!(oe_store::f13_load_cached_events(&mut s.client, None)
        .unwrap()
        .is_empty());

    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn a_value_in_the_wrong_unit_is_put_right_by_the_company_not_a_mistaken_class() {
    let mut s = Scratch::new("f13unit");
    migrate(&mut s.client).unwrap();
    // Twenty managers write class COM at $100 a share. Of the six that write
    // EQUITY, five filed 1,000 times too much and one (3006) filed it right.
    // CL A really costs 1,500 times as much. Manager 3001 also holds a company
    // nobody else has, in the same wrong unit; 3006 holds another, right.
    s.client
        .batch_execute(
            "INSERT INTO f13_data_set (name, url, starts_on, ends_on, filings, holdings, linked_holdings)
             VALUES ('2026q2', 'u', '2026-06-01', '2026-08-31', 1, 1, 1);
             CREATE TEMP TABLE t (m bigint, k text, issuer bigint, shares float8, value float8);
             INSERT INTO t SELECT 2000 + g, 'c5001|COM||SH', 5001, 10, 1000 FROM generate_series(1, 20) g;
             INSERT INTO t SELECT 3000 + g, 'c5001|EQUITY||SH', 5001, 10, 1000000 FROM generate_series(1, 5) g;
             INSERT INTO t VALUES (3006, 'c5001|EQUITY||SH', 5001, 10, 1000);
             INSERT INTO t SELECT 2000 + g, 'c5001|CL A||SH', 5001, 10, 1500000 FROM generate_series(1, 5) g;
             INSERT INTO t SELECT 2000 + g, k || '|COM||SH', substr(k, 2)::bigint, 10, 1000
               FROM generate_series(1, 5) g, unnest(ARRAY['c5002', 'c5003']) k;
             INSERT INTO t SELECT 3001, k || '|COM||SH', substr(k, 2)::bigint, 10, 1000000
               FROM unnest(ARRAY['c5002', 'c5003', 'c5009']) k;
             INSERT INTO t VALUES (3006, 'c5008|COM||SH', 5008, 10, 1000);
             INSERT INTO f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type, report_type, is_amendment, data_set)
             SELECT DISTINCT 'a' || m, m, 'Fund ' || m, '2026-06-30'::date, '2026-08-10'::date, '13F-HR', '13F HOLDINGS REPORT', false, '2026q2' FROM t;
             INSERT INTO f13_holding (accession, line, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, security_key)
             SELECT 'a' || m, row_number() OVER (PARTITION BY m ORDER BY k), issuer, 'Co', split_part(k, '|', 2), 'SH', shares, value, k FROM t;",
        )
        .unwrap();
    let check = |c: &mut oe_store::Client, how: &str| {
        let mut value = |m: i64, k: &str| -> f64 {
            c.query_one(
                "SELECT value_usd FROM f13_position WHERE filer_cik = $1 AND security_key = $2",
                &[&m, &k],
            )
            .unwrap()
            .get(0)
        };
        assert_eq!(value(3001, "c5001|EQUITY||SH"), 1000.0, "{how}: put right");
        assert_eq!(value(3006, "c5001|EQUITY||SH"), 1000.0, "{how}: was right");
        assert_eq!(
            value(2001, "c5001|CL A||SH"),
            1_500_000.0,
            "{how}: dear class"
        );
        assert_eq!(
            value(3001, "c5009|COM||SH"),
            1000.0,
            "{how}: follows its report"
        );
        assert_eq!(value(3006, "c5008|COM||SH"), 1000.0, "{how}: left alone");
    };
    oe_store::rebuild_positions(&mut s.client).unwrap();
    check(&mut s.client, "full");
    oe_store::rebuild_positions_for(&mut s.client, &["2026q2".to_string()]).unwrap();
    check(&mut s.client, "incremental");
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn a_combination_report_is_split_by_whose_accounts_each_line_is() {
    let mut s = Scratch::new("f13fam");
    migrate(&mut s.client).unwrap();
    let sub = "ACCESSION_NUMBER\tFILING_DATE\tSUBMISSIONTYPE\tCIK\tPERIODOFREPORT\n\
        0000002001-26-000001\t14-AUG-2026\t13F-HR\t2001\t30-JUN-2026\n";
    let cover = "ACCESSION_NUMBER\tISAMENDMENT\tAMENDMENTNO\tAMENDMENTTYPE\tFILINGMANAGER_NAME\tREPORTTYPE\n\
        0000002001-26-000001\tN\t\t\tInvented Group Inc\t13F COMBINATION REPORT\n";
    let summary = "ACCESSION_NUMBER\tTABLEENTRYTOTAL\tTABLEVALUETOTAL\n";
    // One holding (AAA) has lines for manager 2 and for the filer itself;
    // BBB is shared by managers 2 and 3 (written "3, 2"); CCC is the filer's.
    let info = "ACCESSION_NUMBER\tNAMEOFISSUER\tTITLEOFCLASS\tCUSIP\tPUTCALL\tVALUE\tSSHPRNAMT\tSSHPRNAMTTYPE\tFIGI\tOTHERMANAGER\tVOTING_AUTH_SOLE\tVOTING_AUTH_SHARED\tVOTING_AUTH_NONE\n\
        0000002001-26-000001\tAAA CORP\tCOM\tAAAAAA101\t\t600\t60\tSH\t\t2\t0\t0\t0\n\
        0000002001-26-000001\tAAA CORP\tCOM\tAAAAAA101\t\t100\t10\tSH\t\t\t0\t0\t0\n\
        0000002001-26-000001\tBBB CORP\tCOM\tBBBBBB102\t\t300\t30\tSH\t\t3, 2\t0\t0\t0\n\
        0000002001-26-000001\tCCC CORP\tCOM\tCCCCCC103\t\t100\t10\tSH\t\t\t0\t0\t0\n";
    let read = oe_bulk::f13::read_tables(sub, cover, summary, info).unwrap();
    assert_eq!(read.holdings.len(), 3);
    assert_eq!(read.members.len(), 2);
    let ds = oe_bulk::f13::DataSet::parse("01jun2026-31aug2026").unwrap();
    let index = oe_store::issuer_name_index(&mut s.client).unwrap();
    let links = oe_store::link_holdings(&read.holdings, &index.names);
    oe_store::load_data_set(&mut s.client, &ds, "x", &read, &links, &index.sec_only).unwrap();
    oe_store::load_other_managers(
        &mut s.client,
        &[
            oe_bulk::f13::OtherManager {
                accession: "0000002001-26-000001".into(),
                kind: oe_bulk::f13::OtherKind::Included,
                sequence: 2,
                cik: Some(2002),
                name: "Invented Fund Advisors".into(),
            },
            oe_bulk::f13::OtherManager {
                accession: "0000002001-26-000001".into(),
                kind: oe_bulk::f13::OtherKind::Included,
                sequence: 3,
                cik: Some(2003),
                name: "Invented Trust Co".into(),
            },
        ],
    )
    .unwrap();
    oe_store::rebuild_positions(&mut s.client).unwrap();
    assert!(oe_store::family_view(&mut s.client, 2001, None, None)
        .unwrap()
        .is_none());
    assert_eq!(
        oe_store::load_member_parts(&mut s.client, &ds, &read).unwrap(),
        2
    );
    assert_eq!(
        oe_store::load_member_parts(&mut s.client, &ds, &read).unwrap(),
        2,
        "a repeat replaces, it does not add"
    );
    assert!(oe_store::member_sets(&mut s.client)
        .unwrap()
        .contains(&ds.name));
    let v = oe_store::family_view(&mut s.client, 2001, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(v.period, "2026-06-30");
    assert_eq!(v.total_value_usd, 1100.0);
    assert_eq!(v.own_value_usd, 200.0, "100 of AAA and all of CCC");
    assert_eq!(v.parts.len(), 2);
    assert_eq!(
        (v.parts[0].managers.as_str(), v.parts[0].value_usd),
        ("2", 600.0)
    );
    assert_eq!(v.parts[0].who[0].name, "Invented Fund Advisors");
    assert_eq!(
        (v.parts[1].managers.as_str(), v.parts[1].value_usd),
        ("2,3", 300.0)
    );
    assert_eq!(v.parts[1].who.len(), 2, "a shared list names both managers");
    let parts: f64 = v.parts.iter().map(|p| p.value_usd).sum();
    assert_eq!(parts + v.own_value_usd, v.total_value_usd, "nothing twice");
    assert_eq!(v.listed.len(), 2);
    assert!(oe_store::family_view(&mut s.client, 9999, None, None)
        .unwrap()
        .is_none());
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn fund_reports_are_linked_and_only_the_latest_per_fund_counts() {
    let mut s = Scratch::new("nport");
    migrate(&mut s.client).unwrap();
    s.client
        .batch_execute(
            "INSERT INTO sec_company (cik, ticker, name) VALUES (3001, 'EXM', 'Example Corp');
             INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession)
             VALUES (3001, '2026-06-30', 10000, '2026-07-31', 'dei', 'x');",
        )
        .unwrap();
    // Fund S1 reports May and June (June counts); fund S2 is short in June.
    let sub = "ACCESSION_NUMBER\tFILING_DATE\tFILE_NUM\tSUB_TYPE\tREPORT_ENDING_PERIOD\tREPORT_DATE\tIS_LAST_FILING\n\
        0000000001-26-000001\t24-JUN-2026\t\tNPORT-P\t31-DEC-2026\t31-MAY-2026\tN\n\
        0000000001-26-000002\t24-JUL-2026\t\tNPORT-P\t31-DEC-2026\t30-JUN-2026\tN\n\
        0000000002-26-000003\t25-JUL-2026\t\tNPORT-P\t31-DEC-2026\t30-JUN-2026\tN\n";
    let reg = "ACCESSION_NUMBER\tCIK\tREGISTRANT_NAME\n\
        0000000001-26-000001\t1100\tInvented Index Trust\n\
        0000000001-26-000002\t1100\tInvented Index Trust\n\
        0000000002-26-000003\t1200\tMade Up Funds\n";
    let info = "ACCESSION_NUMBER\tSERIES_NAME\tSERIES_ID\tNET_ASSETS\n\
        0000000001-26-000001\tInvented 500 ETF\tS000000001\t900000\n\
        0000000001-26-000002\tInvented 500 ETF\tS000000001\t1000000\n\
        0000000002-26-000003\tMade Up Bear Fund\tS000000002\t5000\n";
    let hold = "ACCESSION_NUMBER\tHOLDING_ID\tISSUER_NAME\tISSUER_TITLE\tISSUER_CUSIP\tBALANCE\tUNIT\tCURRENCY_VALUE\tPERCENTAGE\tPAYOFF_PROFILE\tASSET_CAT\tINVESTMENT_COUNTRY\n\
        0000000001-26-000001\t1\tExample Corp.\tCommon\t000000AA1\t100\tNS\t5000\t.5\tLong\tEC\tUS\n\
        0000000001-26-000002\t2\tExample Corp.\tCommon\t000000AA1\t150\tNS\t7500\t.75\tLong\tEC\tUS\n\
        0000000001-26-000002\t3\tUnknown Co\tCommon\t999999ZZ9\t10\tNS\t100\t.01\tLong\tEC\tUS\n\
        0000000002-26-000003\t4\tExample Corp.\tCommon\t000000AA1\t20\tNS\t1000\t20\tShort\tEC\tUS\n";
    let ids = "HOLDING_ID\tIDENTIFIERS_ID\tIDENTIFIER_ISIN\tIDENTIFIER_TICKER\n\
        2\t10\tUS000000AA16\tEXM\n";
    let read = oe_bulk::nport::read_nport_tables(sub, reg, info, hold, ids).unwrap();
    assert_eq!((read.filings.len(), read.holdings.len()), (3, 4));
    let index = oe_store::issuer_name_index(&mut s.client).unwrap();
    let tickers = oe_store::ticker_index(&mut s.client).unwrap();
    let links = oe_store::link_fund_holdings(&read.holdings, &index, &tickers);
    let linked: Vec<Option<i64>> = links.iter().map(|l| l.0).collect();
    assert_eq!(linked, [Some(3001), Some(3001), None, Some(3001)]);
    let r = oe_store::load_nport_set(&mut s.client, "2026q3", "x", &read, &links, false).unwrap();
    assert_eq!((r.filings, r.holdings, r.linked), (3, 4, 3));
    let again =
        oe_store::load_nport_set(&mut s.client, "2026q3", "x", &read, &links, false).unwrap();
    assert!(again.already_loaded);
    assert_eq!(oe_store::rebuild_nport_current(&mut s.client).unwrap(), 3);

    let c = oe_store::company_funds(&mut s.client, 3001, 10)
        .unwrap()
        .unwrap();
    assert_eq!((c.funds, c.shares, c.value_usd), (1, 150.0, 7500.0));
    assert_eq!((c.short_funds, c.short_shares), (1, 20.0));
    assert_eq!(c.latest_report, "2026-06-30");
    assert_eq!(c.outstanding, Some((10000.0, "2026-07-31".to_string())));
    assert_eq!(c.rows.len(), 1);
    assert_eq!(c.rows[0].series_key, "S000000001");
    assert!(oe_store::company_funds(&mut s.client, 9999, 10)
        .unwrap()
        .is_none());

    let f = oe_store::fund_series(&mut s.client, "S000000001", 10)
        .unwrap()
        .unwrap();
    assert_eq!((f.report_date.as_str(), f.holdings), ("2026-06-30", 2));
    assert_eq!(f.reports.len(), 2, "May and June");
    assert_eq!(f.rows[0].issuer_cik, Some(3001));
    let found = oe_store::find_funds(&mut s.client, "invented", 5).unwrap();
    assert_eq!(found.len(), 1);
    assert!(oe_store::find_funds(&mut s.client, "in", 5)
        .unwrap()
        .is_empty());
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn gate3_coverage_and_sample_use_the_latest_complete_quarter() {
    let mut s = Scratch::new("gate3");
    migrate(&mut s.client).unwrap();
    assert!(oe_store::gate3_coverage(&mut s.client).unwrap().is_none());
    s.client
        .batch_execute(
            "INSERT INTO f13_data_set (name, url, starts_on, ends_on, filings, holdings, linked_holdings)
             VALUES ('2026q1', 'https://www.sec.gov/1', '2026-03-01', '2026-05-31', 2, 3, 3);
             INSERT INTO f13_period (period, managers, positions, value_usd)
             VALUES ('2026-03-31', 2, 3, 1e9), ('2026-06-30', 2, 3, 1e9);
             INSERT INTO f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type, report_type, is_amendment, amendment_type, data_set)
             VALUES ('0000001001-26-000001', 1001, 'Invented One', '2026-06-30', '2026-08-10', '13F-HR', '13F HOLDINGS REPORT', false, NULL, '2026q1'),
                    ('0000001002-26-000001', 1002, 'Invented Two', '2026-06-30', '2026-08-11', '13F-HR', '13F HOLDINGS REPORT', false, NULL, '2026q1');
             INSERT INTO f13_manager (filer_cik, name, first_period, latest_period, latest_filed_on, positions, value_usd)
             VALUES (1001, 'Invented One', '2026-03-31', '2026-06-30', '2026-08-10', 1, 1000),
                    (1002, 'Invented Two', '2026-06-30', '2026-06-30', '2026-08-11', 1, 500);
             INSERT INTO issuer_directory (cik, name, ticker, source, filings) VALUES (7001, 'Invented Co', 'INVC', 'sec_list', 0);
             INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession)
             VALUES (7001, '2026-06-30', 1000, '2026-07-20', 'dei', 'x');
             INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title, put_call, share_type, shares, value_usd, filed_on, accession)
             VALUES (1001, '2026-06-30', 'k1', 7001, 'INVENTED CO', 'COM', NULL, 'SH', 100, 1000, '2026-08-10', '0000001001-26-000001'),
                    (1002, '2026-06-30', 'k1', 7001, 'INVENTED CO', 'COM', NULL, 'SH', 50, 500, '2026-08-11', '0000001002-26-000001'),
                    (1001, '2026-03-31', 'k1', 7001, 'INVENTED CO', 'COM', NULL, 'SH', 90, 900, '2026-05-10', '0000001001-26-000000');",
        )
        .unwrap();
    let c = oe_store::gate3_coverage(&mut s.client).unwrap().unwrap();
    assert_eq!(c.period, "2026-06-30");
    assert_eq!((c.companies, c.with_outstanding, c.with_name), (1, 1, 1));
    assert_eq!(c.value_with_outstanding_pct, 100.0);
    assert_eq!(c.changes_possible, 1, "held the quarter before too");
    assert_eq!(c.lines_without_receipt, 0);
    assert!(c.missing_quarters.contains(&"2020-03-31".to_string()));
    let lines = oe_store::gate3_sample(&mut s.client, 3, 5, 2, "x").unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].manager_cik, 1001);
    assert_eq!(lines[0].pct_of_company, Some(10.0));
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn studies_use_only_roles_and_share_counts_known_when_the_case_became_public() {
    let mut s = Scratch::new("study");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    // One open-market buy of the fixtures.
    let row = s
        .client
        .query_one(
            "SELECT t.issuer_cik, t.owner_cik, t.accession,
                    (f.accepted_at AT TIME ZONE 'America/New_York')::date::text
             FROM insider_transaction t JOIN filing f USING (accession)
             WHERE t.code = 'P' AND NOT t.is_derivative AND t.acquired_disposed = 'A'
             ORDER BY t.accession LIMIT 1",
            &[],
        )
        .unwrap();
    let (issuer, owner, acc, known_on): (i64, i64, String, String) =
        (row.get(0), row.get(1), row.get(2), row.get(3));
    // As filed first: a director. A later filing (20 days on, after the
    // entry day) reports the same buy and calls the owner the CEO.
    s.client
        .batch_execute(&format!(
            "ALTER TABLE filing_owner_role DISABLE TRIGGER USER;
             UPDATE filing_owner_role SET is_director = true, is_officer = false,
                    is_ten_percent_owner = false, officer_title = NULL
             WHERE accession = '{acc}' AND owner_cik = {owner};
             ALTER TABLE filing_owner_role ENABLE TRIGGER USER;"
        ))
        .unwrap();
    s.client
        .batch_execute(&format!(
            "INSERT INTO filing SELECT (jsonb_populate_record(NULL::filing, to_jsonb(f)
                 || jsonb_build_object('accession', 'later-{acc}', 'accepted_at', f.accepted_at + interval '20 days'))).*
             FROM filing f WHERE accession = '{acc}';
             INSERT INTO insider_transaction SELECT (jsonb_populate_record(NULL::insider_transaction, to_jsonb(t)
                 || jsonb_build_object('accession', 'later-{acc}', 'id', t.id + 1000000))).*
             FROM insider_transaction t WHERE accession = '{acc}';
             INSERT INTO filing_owner_role SELECT (jsonb_populate_record(NULL::filing_owner_role, to_jsonb(r)
                 || jsonb_build_object('accession', 'later-{acc}', 'is_officer', true, 'is_director', false,
                                       'officer_title', 'Chief Executive Officer'))).*
             FROM filing_owner_role r WHERE accession = '{acc}';"
        ))
        .unwrap();
    // Prices: a flat company series and a flat market, every weekday.
    let mut days = Vec::new();
    let mut d: oe_core::Date = "2014-01-01".parse().unwrap();
    let end: oe_core::Date = "2028-12-31".parse().unwrap();
    let monday: oe_core::Date = "2014-01-06".parse().unwrap();
    while d <= end {
        if monday.days_until(d).rem_euclid(7) < 5 {
            days.push(d);
        }
        d = d.add_days(1);
    }
    let ten: Vec<_> = days.iter().map(|d| (*d, 10.0)).collect();
    let flat: Vec<_> = days.iter().map(|d| (*d, 400.0)).collect();
    oe_store::import_prices(&mut s.client, "invented", |sink| {
        sink("x.us", &ten)?;
        sink(oe_store::BENCHMARK, &flat)?;
        Ok(())
    })
    .unwrap()
    .unwrap();
    s.client
        .execute(
            "INSERT INTO issuer_price_series (issuer_cik, symbol, compared, median_gap, status)
             VALUES ($1, 'x.us', 1, 0, 'ok')",
            &[&issuer],
        )
        .unwrap();
    // A share count dated 10 days before the case was public: too late to
    // have been known (method@1 wants 30 days).
    s.client
        .execute(
            "INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession)
             VALUES ($1, DATE '2000-01-01', 1e9, $2::text::date - 10, 'invented', 'x')",
            &[&issuer, &known_on],
        )
        .unwrap();
    oe_store::build_outcomes(&mut s.client).unwrap();

    // The same buy again at a company that was delisted 100 days later and has no price series:
    // counted by every method@3 and method@4 study, given a return only by method@4's scenarios.
    s.client
        .batch_execute(&format!(
            "INSERT INTO filing SELECT (jsonb_populate_record(NULL::filing, to_jsonb(f)
                 || jsonb_build_object('accession', 'gone-{acc}'))).*
             FROM filing f WHERE accession = '{acc}';
             INSERT INTO insider_transaction SELECT (jsonb_populate_record(NULL::insider_transaction, to_jsonb(t)
                 || jsonb_build_object('accession', 'gone-{acc}', 'id', t.id + 2000000, 'issuer_cik', 9999999))).*
             FROM insider_transaction t WHERE accession = '{acc}';
             INSERT INTO filing_owner_role SELECT (jsonb_populate_record(NULL::filing_owner_role, to_jsonb(r)
                 || jsonb_build_object('accession', 'gone-{acc}'))).*
             FROM filing_owner_role r WHERE accession = '{acc}';
             INSERT INTO delisting (issuer_cik, known_on, form, accession)
             VALUES (9999999, DATE '{known_on}' + 100, '25', 'delist-1');"
        ))
        .unwrap();

    let def = oe_store::find_study("insider.buy_by_role").unwrap();
    let run = oe_store::run_study_with(&mut s.client, def, 200).unwrap();
    let ours: Vec<_> = run
        .cases
        .iter()
        .filter(|c| c.reference.starts_with(&format!("{issuer}|{owner}|")))
        .collect();
    assert!(!ours.is_empty());
    for c in &ours {
        assert_eq!(
            c.grp, "director",
            "the role as first filed, not the later CEO title"
        );
        assert_eq!(c.known_on, known_on);
        assert_eq!(c.receipt.as_deref(), Some(acc.as_str()));
        let entry = c.entry_day.as_deref().expect("entry");
        assert!(
            entry > known_on.as_str(),
            "entry strictly after the public day"
        );
        assert_eq!(
            c.size_band.as_deref(),
            Some("unknown"),
            "a count dated 10 days before is not used"
        );
        assert_eq!(c.status, oe_store::CaseStatus::Measured);
    }
    // A count dated 40 days before: used (1e6 shares x $10 = micro).
    s.client
        .execute(
            "INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession)
             VALUES ($1, DATE '2000-03-31', 1e6, $2::text::date - 40, 'invented', 'y')",
            &[&issuer, &known_on],
        )
        .unwrap();
    let again = oe_store::run_study_with(&mut s.client, def, 200).unwrap();
    let c = again
        .cases
        .iter()
        .find(|c| c.reference.starts_with(&format!("{issuer}|{owner}|")))
        .unwrap();
    assert_eq!(c.size_band.as_deref(), Some("micro"));
    // Same ledger and prices: the same figures; only the latest run's cases kept.
    let third = oe_store::run_study_with(&mut s.client, def, 200).unwrap();
    assert_eq!(again.figures, third.figures);
    let kept: i64 = s
        .client
        .query_one("SELECT count(*) FROM study_case", &[])
        .unwrap()
        .get(0);
    assert_eq!(kept as usize, third.cases.len());
    let runs: i64 = s
        .client
        .query_one("SELECT count(*) FROM study_run", &[])
        .unwrap()
        .get(0);
    assert_eq!(runs, 3);
    // Every study's population query runs on this schema; method@2 studies
    // store their cluster unit.
    for d in oe_store::STUDIES {
        let run = match oe_store::run_study_with(&mut s.client, d, 50) {
            Ok(run) => run,
            // No case of this kind here: the query ran, and nothing is stored.
            Err(e) if e.to_string().contains("has no cases") => {
                assert!(oe_store::latest_run(&mut s.client, &d.id())
                    .unwrap()
                    .is_none());
                continue;
            }
            Err(e) => panic!("{}: {e}", d.id()),
        };
        let unit: Option<String> = s
            .client
            .query_one(
                "SELECT cluster FROM study_run WHERE run_id = $1",
                &[&run.run_id],
            )
            .unwrap()
            .get(0);
        assert_eq!(unit.as_deref(), d.cluster, "{}", d.id());
    }
    // What the app reads back is what was stored.
    let def = oe_store::find_study("insider.buy_by_role@2").unwrap();
    let run = oe_store::run_study_with(&mut s.client, def, 50).unwrap();
    let back = oe_store::latest_run(&mut s.client, &def.id())
        .unwrap()
        .unwrap();
    assert_eq!(back.run_id, run.run_id);
    assert_eq!(back.spec_sha256, def.spec_sha256());
    assert_eq!(back.figures.len(), run.figures.len());
    for f in &run.figures {
        let g = back
            .figures
            .iter()
            .find(|g| g.kind == f.kind && g.grp == f.grp && g.horizon == f.horizon)
            .unwrap();
        assert_eq!(g, f);
    }
    // method@4: the delisted company's case is not measured in the base figures and is measured,
    // with the assumed return, in each of the three scenarios; everything is stored and read back.
    let d4 = oe_store::find_study("insider.buy_by_role@4").unwrap();
    let run4 = oe_store::run_study_with(&mut s.client, d4, 50).unwrap();
    let base_of = |f: &oe_store::Figure| {
        run4.figures
            .iter()
            .find(|b| {
                b.scenario.is_none() && b.horizon == 252 && b.kind == f.kind && b.grp == f.grp
            })
            .unwrap()
            .clone()
    };
    let sens: Vec<_> = run4
        .figures
        .iter()
        .filter(|f| f.scenario.is_some())
        .collect();
    assert_eq!(
        sens.len(),
        oe_store::SCENARIOS.len() * (d4.groups.len() + d4.contrasts.len())
    );
    for (label, _) in oe_store::SCENARIOS {
        let f = sens
            .iter()
            .find(|f| f.scenario.as_deref() == Some(*label) && f.grp == "director")
            .unwrap();
        assert_eq!(
            f.counts.measured,
            base_of(f).counts.measured + 1,
            "the delisted case is added under {label}"
        );
        assert_eq!(f.counts.delisted, base_of(f).counts.delisted);
    }
    let back4 = oe_store::latest_run(&mut s.client, &d4.id())
        .unwrap()
        .unwrap();
    assert_eq!(back4.figures.len(), run4.figures.len());
    assert_eq!(
        back4
            .figures
            .iter()
            .filter(|f| f.scenario.is_some())
            .count(),
        sens.len()
    );
    let yard = oe_store::load_yardstick(&mut s.client).unwrap();
    assert!(matches!(
        oe_store::verify_study(&mut s.client, d4, &yard).unwrap(),
        oe_store::Verification::Same { .. }
    ));
    // Gate 4: the same ledger, prices and spec reproduce the stored run exactly; a stored figure
    // that was altered, a moved price file and a study never run are each told apart.
    use oe_store::Verification as V;
    assert_eq!(
        oe_store::verify_study(&mut s.client, def, &yard).unwrap(),
        V::Same {
            figures: run.figures.len(),
            cases: run.cases.len()
        }
    );
    s.client
        .execute(
            "UPDATE study_figure SET measured = measured + 1
             WHERE run_id = $1 AND horizon = 252 AND kind = 'group'
               AND grp = (SELECT min(grp) FROM study_figure WHERE run_id = $1)",
            &[&run.run_id],
        )
        .unwrap();
    match oe_store::verify_study(&mut s.client, def, &yard).unwrap() {
        V::Differs(lines) => assert_eq!(lines.len(), 1, "{lines:?}"),
        other => panic!("an altered figure must be caught, got {other:?}"),
    }
    s.client
        .execute(
            "UPDATE study_run SET price_end = price_end - 1 WHERE run_id = $1",
            &[&run.run_id],
        )
        .unwrap();
    assert!(matches!(
        oe_store::verify_study(&mut s.client, def, &yard).unwrap(),
        V::Stale { .. }
    ));
    let never = oe_store::find_study("official.trade_by_committee@2").unwrap();
    s.client
        .execute(
            "DELETE FROM study_case WHERE run_id IN (SELECT run_id FROM study_run WHERE study_id = $1)",
            &[&never.id()],
        )
        .unwrap();
    s.client
        .execute(
            "DELETE FROM study_figure WHERE run_id IN (SELECT run_id FROM study_run WHERE study_id = $1)",
            &[&never.id()],
        )
        .unwrap();
    s.client
        .execute("DELETE FROM study_run WHERE study_id = $1", &[&never.id()])
        .unwrap();
    assert_eq!(
        oe_store::verify_study(&mut s.client, never, &yard).unwrap(),
        V::NoStoredRun
    );
    assert!(
        V::NoStoredRun.is_failure()
            && !V::Stale {
                stored_ledger: None,
                stored_price_end: String::new(),
                ledger: None,
                price_end: String::new()
            }
            .is_failure()
    );
    let page = oe_store::study_cases(&mut s.client, &def.id(), None, None, 10, 0).unwrap();
    assert_eq!(page.total as usize, run.cases.len());
    assert!(page.rows.len() <= 10 && page.rows.len() == run.cases.len().min(10));
    assert!(
        oe_store::study_cases(&mut s.client, "no.such@1", None, None, 10, 0)
            .unwrap()
            .rows
            .is_empty()
    );
    s.finish();
}

/// Finding #8 (gate for Part B / ADR 0016): inserting future data after date T
/// — a forward split rewriting `price_daily` backwards (with `price_adjustment`),
/// a Form 4/A superseding an earlier row, a day-6 cluster buyer, a late `us-gaap`
/// share count, and a later registry link — must leave every `known_on <= T`
/// study group and size band identical.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn future_mutation_invariance_gate() {
    let mut s = Scratch::new("invariance");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();

    let row = s
        .client
        .query_one(
            "SELECT t.issuer_cik, t.owner_cik, t.accession, t.id, t.transaction_date::text,
                    (f.accepted_at AT TIME ZONE 'America/New_York')::date::text
             FROM insider_transaction t JOIN filing f USING (accession)
             WHERE t.code = 'P' AND NOT t.is_derivative AND t.acquired_disposed = 'A'
             ORDER BY t.accession LIMIT 1",
            &[],
        )
        .unwrap();
    let (issuer, owner, acc, orig_id, tx_date, known_on): (i64, i64, String, i64, String, String) = (
        row.get(0),
        row.get(1),
        row.get(2),
        row.get(3),
        row.get(4),
        row.get(5),
    );
    let t_cutoff: oe_core::Date = known_on.parse::<oe_core::Date>().unwrap().add_days(5);

    let mut days = Vec::new();
    let mut d: oe_core::Date = "2014-01-01".parse().unwrap();
    let end: oe_core::Date = "2028-12-31".parse().unwrap();
    let monday: oe_core::Date = "2014-01-06".parse().unwrap();
    while d <= end {
        if monday.days_until(d).rem_euclid(7) < 5 {
            days.push(d);
        }
        d = d.add_days(1);
    }
    let pre_split: Vec<_> = days.iter().map(|d| (*d, 100.0)).collect();
    let spy: Vec<_> = days.iter().map(|d| (*d, 400.0)).collect();
    oe_store::import_prices(&mut s.client, "inv-pre", |sink| {
        sink("inv.us", &pre_split)?;
        sink(oe_store::BENCHMARK, &spy)?;
        Ok(())
    })
    .unwrap()
    .unwrap();
    s.client
        .execute(
            "INSERT INTO issuer_price_series (issuer_cik, symbol, compared, median_gap, status)
             VALUES ($1, 'inv.us', 5, 0.0, 'ok')",
            &[&issuer],
        )
        .unwrap();
    let fact = oe_edgar::CompanySharesFact {
        concept: "dei:EntityCommonStockSharesOutstanding".into(),
        end: t_cutoff.add_days(-45).to_string(),
        filed: t_cutoff.add_days(-30).to_string(),
        shares: 10_000_000.0,
        accession: "cf-before-t".into(),
    };
    oe_store::store_companyfacts_shares(&mut s.client, issuer, &[fact]).unwrap();

    let body_before = format!(
        "{{\"key\":\"insider.cluster_buy@1|{issuer}|{tx_date}\",\"rule_id\":\"insider.cluster_buy@1\",\
          \"known_on\":\"{known_on}\",\"issuer_cik\":{issuer},\"headline\":\"Cluster\",\
          \"details\":[],\"people\":[{{\"cik\":1,\"name\":\"A\"}},{{\"cik\":2,\"name\":\"B\"}},{{\"cik\":3,\"name\":\"C\"}}],\
          \"receipts\":[{{\"accession\":\"{acc}\",\"form\":\"4\",\"url\":\"https://www.sec.gov/\"}}],\
          \"buyers_by_day\":[[\"{known_on}\",3]]}}"
    );
    s.client
        .execute(
            "INSERT INTO event_feed (alert_key, rule_id, known_on, issuer_cik, headline, body)
             VALUES ($1, 'insider.cluster_buy@1', $2::text::date, $3, 'Cluster', $4)",
            &[
                &format!("insider.cluster_buy@1|{issuer}|{tx_date}"),
                &known_on,
                &issuer,
                &body_before,
            ],
        )
        .unwrap();
    oe_store::build_outcomes(&mut s.client).unwrap();

    let role_def = oe_store::find_study("insider.buy_by_role@3").unwrap();
    let size_def = oe_store::find_study("insider.buy_by_size@3").unwrap();
    let clus_def = oe_store::find_study("insider.cluster_buy_by_buyers@3").unwrap();

    let snap = |c: &mut oe_store::Client, def: &oe_store::StudyDef| {
        oe_store::run_study_with(c, def, 50)
            .unwrap()
            .cases
            .into_iter()
            .filter(|r| r.known_on.as_str() <= t_cutoff.to_string().as_str())
            .map(|r| (r.reference, r.grp, r.known_on, r.size_band))
            .collect::<Vec<_>>()
    };
    let role_before = snap(&mut s.client, role_def);
    let size_before = snap(&mut s.client, size_def);
    let clus_before = snap(&mut s.client, clus_def);
    let t_str = t_cutoff.to_string();
    let t1_before: Vec<_> = oe_store::extract_track1_dataset(&mut s.client, Some(&t_str), true)
        .unwrap()
        .samples
        .into_iter()
        .map(|sm| (sm.case_ref, sm.known_on, sm.base_features, sm.full_features))
        .collect();
    // Also snapshot with `up_to = None` (the real `run_model` / `model-export` code path),
    // filtered to `known_on <= t_cutoff`, so any query that only filtered by `$1` would be caught.
    let t1_full_before: Vec<_> = oe_store::extract_track1_dataset(&mut s.client, None, true)
        .unwrap()
        .samples
        .into_iter()
        .filter(|sm| sm.known_on.as_str() <= t_str.as_str())
        .map(|sm| (sm.case_ref, sm.known_on, sm.base_features, sm.full_features))
        .collect();

    // 1. 10:1 forward split rewrites `price_daily` backwards (/10) with price_adjustment factor = 10.
    let post_split: Vec<_> = days.iter().map(|d| (*d, 10.0)).collect();
    oe_store::import_prices(&mut s.client, "inv-post", |sink| {
        sink("inv.us", &post_split)?;
        sink(oe_store::BENCHMARK, &spy)?;
        Ok(())
    })
    .unwrap()
    .unwrap();
    s.client
        .execute(
            "INSERT INTO price_adjustment (issuer_cik, symbol, from_day, to_day, factor, source)
             VALUES ($1, 'inv.us', DATE '2014-01-01', DATE '2028-12-31', 10.0, 'form4')",
            &[&issuer],
        )
        .unwrap();
    // 2. Form 4/A accepted after T supersedes the original buy row.
    s.client
        .batch_execute(&format!(
            "INSERT INTO filing SELECT (jsonb_populate_record(NULL::filing, to_jsonb(f)
                 || jsonb_build_object('accession', 'amend-{acc}', 'form_type', '4/A',
                                       'accepted_at', f.accepted_at + interval '15 days'))).*
             FROM filing f WHERE accession = '{acc}';
             INSERT INTO insider_transaction SELECT (jsonb_populate_record(NULL::insider_transaction, to_jsonb(t)
                 || jsonb_build_object('accession', 'amend-{acc}', 'id', t.id + 2000000,
                                       'supersedes_id', {orig_id}, 'shares', 9999999))).*
             FROM insider_transaction t WHERE id = {orig_id};"
        ))
        .unwrap();
    // 3. Day-6 cluster buyer arrives after T.
    let after_t = t_cutoff.add_days(3).to_string();
    let body_after = format!(
        "{{\"key\":\"insider.cluster_buy@1|{issuer}|{tx_date}\",\"rule_id\":\"insider.cluster_buy@1\",\
          \"known_on\":\"{known_on}\",\"issuer_cik\":{issuer},\"headline\":\"Cluster\",\
          \"details\":[],\"people\":[{{\"cik\":1,\"name\":\"A\"}},{{\"cik\":2,\"name\":\"B\"}},{{\"cik\":3,\"name\":\"C\"}},{{\"cik\":4,\"name\":\"D\"}}],\
          \"receipts\":[{{\"accession\":\"{acc}\",\"form\":\"4\",\"url\":\"https://www.sec.gov/\"}}],\
          \"buyers_by_day\":[[\"{known_on}\",3],[\"{after_t}\",4]]}}"
    );
    s.client
        .execute(
            "UPDATE event_feed SET body = $1 WHERE alert_key = $2",
            &[
                &body_after,
                &format!("insider.cluster_buy@1|{issuer}|{tx_date}"),
            ],
        )
        .unwrap();
    // 4. Late comparative us-gaap share count filed after T.
    s.client
        .execute(
            "INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession)
             VALUES ($1, DATE '2026-06-30', 1e12, $2::text::date - 50, 'us-gaap:CommonStockSharesOutstanding', 'late-gaap')",
            &[&issuer, &known_on],
        )
        .unwrap();
    // 5. Registry link arriving after T.
    s.client
        .execute(
            "INSERT INTO investor (investor_id, anchor, kind, kind_by, display_name, first_on, last_on, filings, built_by)
             VALUES ('inv:future', 'cik:999', 'person', 'test', 'Future', $1::text::date, $1::text::date, 1, 'test')
             ON CONFLICT DO NOTHING",
            &[&after_t],
        )
        .unwrap();
    s.client
        .execute(
            "INSERT INTO investor_link (investor_id, identity_key, rule_id, tier, known_on, note)
             VALUES ('inv:future', $1, 'registry.test@1', 'B', $2::text::date, 'test')
             ON CONFLICT DO NOTHING",
            &[&format!("cik:{owner}"), &after_t],
        )
        .unwrap();
    // 6. Tier-R correction links (both NULL known_on and future known_on) must NOT retroactively
    //    rewrite earlier historical features even under `up_to = None`.
    s.client
        .execute(
            "INSERT INTO investor_link (investor_id, identity_key, rule_id, tier, known_on, note)
             VALUES ('inv:future', $1, 'registry.correction@1', 'R', NULL, 'legacy null test')
             ON CONFLICT DO NOTHING",
            &[&format!("cik:{owner}")],
        )
        .unwrap();
    // 7. A second Form 4 purchase by another insider arriving after T must NOT leak into
    //    `<= T` features under the full-ledger `up_to = None` path.
    let future_buy_day = t_cutoff.add_days(4).to_string();
    s.client
        .execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
             VALUES ('future-buy-acc', '4', 999888, ($1::text::timestamp AT TIME ZONE 'America/New_York'), 'https://www.sec.gov/test', 'future-buy-acc')
             ON CONFLICT DO NOTHING",
            &[&format!("{future_buy_day} 15:00:00")],
        )
        .unwrap();
    s.client
        .execute(
            "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
                                              transaction_date, known_at, code, shares, price_per_share,
                                              acquired_disposed)
             VALUES ('future-buy-acc', 0, $1, 999888, false, $2::text::date,
                     ($3::text::timestamp AT TIME ZONE 'America/New_York'), 'P', 5000, 100.0, 'A')
             ON CONFLICT DO NOTHING",
            &[&issuer, &future_buy_day, &format!("{future_buy_day} 15:00:00")],
        )
        .unwrap();

    oe_store::build_outcomes(&mut s.client).unwrap();
    let role_after = snap(&mut s.client, role_def);
    let size_after = snap(&mut s.client, size_def);
    let clus_after = snap(&mut s.client, clus_def);
    let t1_after: Vec<_> = oe_store::extract_track1_dataset(&mut s.client, Some(&t_str), true)
        .unwrap()
        .samples
        .into_iter()
        .map(|sm| (sm.case_ref, sm.known_on, sm.base_features, sm.full_features))
        .collect();
    let t1_full_after: Vec<_> = oe_store::extract_track1_dataset(&mut s.client, None, true)
        .unwrap()
        .samples
        .into_iter()
        .filter(|sm| sm.known_on.as_str() <= t_str.as_str())
        .map(|sm| (sm.case_ref, sm.known_on, sm.base_features, sm.full_features))
        .collect();

    assert_eq!(
        role_before, role_after,
        "buy_by_role@3 must be invariant to future mutations"
    );
    assert_eq!(
        size_before, size_after,
        "buy_by_size@3 must be invariant to future mutations"
    );
    assert_eq!(
        clus_before, clus_after,
        "cluster_buy_by_buyers@3 <= T must be invariant to day-6 buyer"
    );
    assert_eq!(
        t1_before, t1_after,
        "Track 1 features <= T (up_to=Some) must be invariant to all 7 future mutations"
    );
    assert_eq!(
        t1_full_before, t1_full_after,
        "Track 1 features <= T (up_to=None, real run_model path) must be invariant to all 7 future mutations"
    );
    s.finish();
}

/// Round 2 (`research.feature_headroom@1`): full-ledger `up_to = None` invariance across every
/// cross-filing table (raw 13F originals vs later 13F-HR/A, XBRL financials, 8-K/NT items,
/// proxy contests, Form 144, Item 408, Form 4/A, and Tier-R `known_on = NULL` links).
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn round2_cross_filing_features_are_invariant_under_up_to_none() {
    let mut s = Scratch::new("r2invariance");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;

    let add_filing = |c: &mut Client, acc: &str, form: &str, filer: i64, at: &str| {
        c.execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
             VALUES ($1, $2, $3, $4::text::timestamptz, 'https://www.sec.gov/test', $1)
             ON CONFLICT DO NOTHING",
            &[&acc, &form, &filer, &at],
        )
        .unwrap();
    };

    // Baseline filings strictly before T = 2023-06-30.
    add_filing(c, "f4-early", "4", 10, "2023-06-15T15:00:00-04:00");
    c.execute(
        "INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker)
         VALUES ('f4-early', 500, 'Alpha Corp', 'ALPH')",
        &[],
    )
    .unwrap();
    c.execute(
        "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
                                          transaction_date, known_at, code, shares, price_per_share,
                                          acquired_disposed)
         VALUES ('f4-early', 0, 500, 10, false, DATE '2023-06-14', '2023-06-15T15:00:00-04:00'::timestamptz,
                 'P', 1000, 20.0, 'A')",
        &[],
    )
    .unwrap();
    // Form 144 before T.
    add_filing(c, "n144-early", "144", 10, "2023-06-20T15:00:00-04:00");
    c.execute(
        "INSERT INTO form144_notice (accession, issuer_cik, issuer_name, seller_name, relationships, plan_adoption_dates)
         VALUES ('n144-early', 500, 'Alpha Corp', 'Seller Ten', ARRAY['Officer']::text[], ARRAY[DATE '2023-01-01'])",
        &[],
    )
    .unwrap();
    c.execute(
        "INSERT INTO form144_security (accession, position, class_title, units, aggregate_market_value, units_outstanding, approx_sale_date)
         VALUES ('n144-early', 0, 'Common', 500, 10000, 1000000, DATE '2023-06-21')",
        &[],
    )
    .unwrap();
    // Financial fact known before T.
    c.execute(
        "INSERT INTO financial_fact (cik, concept, period_start, period_end, filed, value, accession)
         VALUES (500, 'Assets', '', DATE '2023-03-31', DATE '2023-05-05', 500000000, 'x-early-a'),
                (500, 'Liabilities', '', DATE '2023-03-31', DATE '2023-05-05', 250000000, 'x-early-l')",
        &[],
    )
    .unwrap();
    // Raw 13F original known before T (Q1 2023 filed 2023-05-12).
    c.execute(
        "INSERT INTO f13_data_set (name, url, starts_on, ends_on, filings, holdings, linked_holdings)
         VALUES ('2023q2', 'https://www.sec.gov/13f', DATE '2023-03-01', DATE '2023-05-31', 1, 1, 1)",
        &[],
    )
    .unwrap();
    c.execute(
        "INSERT INTO f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type, report_type, is_amendment, data_set)
         VALUES ('f13-orig', 9001, 'Fund A', DATE '2023-03-31', DATE '2023-05-12', '13F-HR', '13F HOLDINGS REPORT', false, '2023q2')",
        &[],
    )
    .unwrap();
    c.execute(
        "INSERT INTO f13_holding (accession, line, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, security_key)
         VALUES ('f13-orig', 1, 500, 'ALPHA CORP', 'COM', 'SH', 100000, 2000000, 'cik:500:COM:SH')",
        &[],
    )
    .unwrap();
    // Ledger horizon marker so cases before T are labelled if needed.
    add_filing(c, "end-marker", "4", 999, "2024-07-15T15:00:00-04:00");

    let snap = |c: &mut Client, tgt: oe_store::Round2Target| {
        oe_store::extract_round2_dataset(c, tgt, None, true)
            .unwrap()
            .rows
            .into_iter()
            .filter(|r| r.known_on.as_str() <= "2023-06-30")
            .map(|r| (r.case_ref, r.known_on, r.features))
            .collect::<Vec<_>>()
    };

    let nb_before = snap(c, oe_store::Round2Target::NextBuyer);
    let sfn_before = snap(c, oe_store::Round2Target::SaleFollowsNotice);
    let dis_before = snap(c, oe_store::Round2Target::Distress);
    assert!(!nb_before.is_empty() && !sfn_before.is_empty() && !dis_before.is_empty());

    // Mutate EVERY cross-filing table strictly AFTER T = 2023-06-30:
    // 1. Future 13F-HR/A restating Q1 2023 holdings + future original 13F filed after T.
    c.execute(
        "INSERT INTO f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type, report_type, is_amendment, data_set)
         VALUES ('f13-amend', 9001, 'Fund A', DATE '2023-03-31', DATE '2023-07-10', '13F-HR/A', '13F HOLDINGS REPORT', true, '2023q2'),
                ('f13-late-orig', 9002, 'Fund B', DATE '2023-03-31', DATE '2023-07-11', '13F-HR', '13F HOLDINGS REPORT', false, '2023q2')",
        &[],
    )
    .unwrap();
    c.execute(
        "INSERT INTO f13_holding (accession, line, issuer_cik, issuer_name, class_title, share_type, shares, value_usd, security_key)
         VALUES ('f13-amend', 1, 500, 'ALPHA CORP', 'COM', 'SH', 9999999, 999999999, 'cik:500:COM:SH'),
                ('f13-late-orig', 1, 500, 'ALPHA CORP', 'COM', 'SH', 888888, 88888888, 'cik:500:COM:SH')",
        &[],
    )
    .unwrap();
    // 2. Future XBRL financial fact filed after T for an earlier balance-sheet date.
    c.execute(
        "INSERT INTO financial_fact (cik, concept, period_start, period_end, filed, value, accession)
         VALUES (500, 'CashAndCashEquivalentsAtCarryingValue', '', DATE '2023-03-31', DATE '2023-07-20', 400000000, 'x-late-c'),
                (500, 'Assets', '', DATE '2023-06-30', DATE '2023-08-05', 900000000, 'x-late-q2')",
        &[],
    )
    .unwrap();
    // 3. Future 8-K items (2.02, 5.02, 2.03) and NT 10-Q after T.
    c.execute(
        "INSERT INTO issuer_filing_item (issuer_cik, known_on, form, accession, item)
         VALUES (500, DATE '2023-07-05', '8-K', '8k-late', '2.02'),
                (500, DATE '2023-07-05', '8-K', '8k-late', '5.02'),
                (500, DATE '2023-07-05', '8-K', '8k-late', '2.03'),
                (500, DATE '2023-07-06', 'NT 10-Q', 'nt-late', '')",
        &[],
    )
    .unwrap();
    // 4. Future proxy contest, Form 144, and Item 408 arrangement after T.
    add_filing(c, "proxy-late", "PREC14A", 777, "2023-07-08T15:00:00-04:00");
    c.execute(
        "INSERT INTO contest_filing (accession, form, subject_cik, subject_name)
         VALUES ('proxy-late', 'PREC14A', 500, 'Alpha Corp')",
        &[],
    )
    .unwrap();
    add_filing(c, "n144-late", "144", 11, "2023-07-09T15:00:00-04:00");
    c.execute(
        "INSERT INTO form144_notice (accession, issuer_cik, issuer_name, seller_name, relationships, plan_adoption_dates)
         VALUES ('n144-late', 500, 'Alpha Corp', 'Other Seller', ARRAY['Director']::text[], ARRAY[]::date[])",
        &[],
    )
    .unwrap();
    add_filing(c, "i408-late", "10-Q", 500, "2023-07-12T15:00:00-04:00");
    c.execute(
        "INSERT INTO trading_arrangement (accession, position, registrant_cik, rule_10b5_1_adopted,
                                          rule_10b5_1_terminated, non_rule_adopted, non_rule_terminated)
         VALUES ('i408-late', 0, 500, true, true, false, false)",
        &[],
    )
    .unwrap();
    // 5. Future Form 4/A + future Form 4 sale + Tier-R NULL link.
    add_filing(c, "f4-late-sell", "4", 12, "2023-07-04T15:00:00-04:00");
    c.execute(
        "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
                                          transaction_date, known_at, code, shares, price_per_share,
                                          acquired_disposed)
         VALUES ('f4-late-sell', 0, 500, 12, false, DATE '2023-07-03', '2023-07-04T15:00:00-04:00'::timestamptz,
                 'S', 50000, 20.0, 'D')",
        &[],
    )
    .unwrap();
    c.execute(
        "INSERT INTO investor_link (investor_id, identity_key, rule_id, tier, known_on, note)
         VALUES ('inv:future', 'cik:10', 'registry.correction@1', 'R', NULL, 'null test')",
        &[],
    )
    .unwrap();

    assert_eq!(
        nb_before,
        snap(c, oe_store::Round2Target::NextBuyer),
        "next_buyer R2 leaked future data"
    );
    assert_eq!(
        sfn_before,
        snap(c, oe_store::Round2Target::SaleFollowsNotice),
        "sale_follows_notice R2 leaked future data"
    );
    assert_eq!(
        dis_before,
        snap(c, oe_store::Round2Target::Distress),
        "distress R2 leaked future data"
    );
    s.finish();
}

/// `research.sequence_transformer@1`: a case's filing sequence holds only events known on or
/// before its day, whatever is filed later (every source of the spec's token table).
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn filing_sequences_are_invariant_under_future_rows() {
    use oe_store::model_sequences::{build_sequences, SeqCase, SeqTarget};

    let mut s = Scratch::new("seqinvariance");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;

    let add_filing = |c: &mut Client, acc: &str, form: &str, filer: i64, at: &str| {
        c.execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
             VALUES ($1, $2, $3, $4::text::timestamptz, 'https://www.sec.gov/test', $1)
             ON CONFLICT DO NOTHING",
            &[&acc, &form, &filer, &at],
        )
        .unwrap();
    };
    let add_trade = |c: &mut Client,
                     acc: &str,
                     owner: i64,
                     code: &str,
                     ad: &str,
                     shares: f64,
                     day: &str,
                     at: &str| {
        c.execute(
            "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
                                              transaction_date, known_at, code, shares, price_per_share,
                                              acquired_disposed)
             VALUES ($1, 0, 500, $2, false, $3::text::date, $4::text::timestamptz, $5, $6::float8, 20.0, $7)",
            &[&acc, &owner, &day, &at, &code, &shares, &ad],
        )
        .unwrap();
    };

    // Before T = 2023-06-30.
    add_filing(c, "f4-early", "4", 10, "2023-06-15T15:00:00-04:00");
    add_trade(
        c,
        "f4-early",
        10,
        "P",
        "A",
        1000.0,
        "2023-06-14",
        "2023-06-15T15:00:00-04:00",
    );
    c.execute(
        "INSERT INTO issuer_filing_item (issuer_cik, known_on, form, accession, item)
         VALUES (500, DATE '2023-06-20', '8-K', '8k-early', '2.02'),
                (500, DATE '2023-06-20', '8-K', '8k-early', '9.01'),
                (500, DATE '2023-06-05', 'NT 10-Q', 'nt-early', '')",
        &[],
    )
    .unwrap();
    add_filing(
        c,
        "proxy-early",
        "PREC14A",
        777,
        "2023-06-10T15:00:00-04:00",
    );
    c.execute(
        "INSERT INTO contest_filing (accession, form, subject_cik, subject_name)
         VALUES ('proxy-early', 'PREC14A', 500, 'Alpha Corp')",
        &[],
    )
    .unwrap();
    // Schedule 13D: one text row (the version-2 rules), one with another extractor (never
    // read), one structured filing.
    c.execute(
        "INSERT INTO schedule13_text_filing (accession, listed_cik, known_on, status, subject_cik, item4_group, extractor)
         VALUES ('13d-text', 600, DATE '2023-05-01', 'ok', 500, 'engagement', 'R2@research.sc13d_history.v2'),
                ('13d-text-e1', 600, DATE '2023-05-02', 'ok', 500, 'engagement', 'E1@research.sc13d_text.v1')",
        &[],
    )
    .unwrap();
    add_filing(
        c,
        "13d-xml",
        "SCHEDULE 13D",
        600,
        "2023-05-10T15:00:00-04:00",
    );
    c.execute(
        "INSERT INTO schedule13_filing (accession, submission_type, schedule, issuer_cik, issuer_name, class_title, rules, purpose_of_transaction)
         VALUES ('13d-xml', 'SCHEDULE 13D', 'D', 500, 'Alpha Corp', 'Common', ARRAY[]::text[],
                 'The reporting person intends to seek board representation and to engage with management.')",
        &[],
    )
    .unwrap();
    add_filing(c, "n144-early", "144", 10, "2023-06-20T15:00:00-04:00");
    c.execute(
        "INSERT INTO form144_notice (accession, issuer_cik, issuer_name, seller_name, relationships, plan_adoption_dates)
         VALUES ('n144-early', 500, 'Alpha Corp', 'Seller Ten', ARRAY['Officer']::text[], ARRAY[]::date[])",
        &[],
    )
    .unwrap();
    add_filing(c, "i408-early", "10-Q", 500, "2023-06-25T15:00:00-04:00");
    c.execute(
        "INSERT INTO trading_arrangement (accession, position, registrant_cik, rule_10b5_1_adopted,
                                          rule_10b5_1_terminated, non_rule_adopted, non_rule_terminated)
         VALUES ('i408-early', 0, 500, true, false, false, false)",
        &[],
    )
    .unwrap();
    add_filing(c, "end-marker", "4", 999, "2024-07-15T15:00:00-04:00");

    let case = |day: &str, issuer: i64| SeqCase {
        case_ref: format!("{issuer}|{day}"),
        issuer_cik: issuer,
        known_on: day.to_string(),
    };
    let cases = vec![case("2023-06-30", 500), case("2023-06-30", 501)];
    let before_nb = build_sequences(c, SeqTarget::NextBuyer, &cases).unwrap();
    let before_sfn = build_sequences(c, SeqTarget::SaleFollowsNotice, &cases).unwrap();
    let kinds =
        |v: &Vec<oe_store::model_sequences::SeqToken>| v.iter().map(|t| t.kind).collect::<Vec<_>>();
    // Oldest first: 13D text (05-01), 13D xml (05-10), NT (06-05), contest (06-10), buy (06-15), 8-K (06-20).
    assert_eq!(kinds(&before_nb[0]), vec![6, 6, 4, 5, 1, 3]);
    // The notice target adds the Form 144 (06-20, after the 8-K) and the Item 408 (06-25).
    assert_eq!(kinds(&before_sfn[0]), vec![6, 6, 4, 5, 1, 3, 7, 8]);
    assert_eq!(before_nb[0][5].sub, (1 << 3) | (1 << 14));
    assert_eq!(before_nb[0].last().unwrap().age, 10);
    assert!(before_nb[1].is_empty(), "another issuer has no tokens");

    // After T: every source, an amendment of the early buy, a later sale.
    add_filing(c, "f4a-late", "4/A", 10, "2023-07-02T15:00:00-04:00");
    add_trade(
        c,
        "f4a-late",
        10,
        "P",
        "A",
        7777.0,
        "2023-06-14",
        "2023-07-02T15:00:00-04:00",
    );
    add_filing(c, "f4-late-sell", "4", 12, "2023-07-04T15:00:00-04:00");
    add_trade(
        c,
        "f4-late-sell",
        12,
        "S",
        "D",
        50000.0,
        "2023-07-03",
        "2023-07-04T15:00:00-04:00",
    );
    c.execute(
        "INSERT INTO issuer_filing_item (issuer_cik, known_on, form, accession, item)
         VALUES (500, DATE '2023-07-05', '8-K', '8k-late', '5.02'),
                (500, DATE '2023-07-06', 'NT 10-K', 'nt-late', '')",
        &[],
    )
    .unwrap();
    add_filing(c, "proxy-late", "PREC14A", 777, "2023-07-08T15:00:00-04:00");
    c.execute(
        "INSERT INTO contest_filing (accession, form, subject_cik, subject_name)
         VALUES ('proxy-late', 'PREC14A', 500, 'Alpha Corp')",
        &[],
    )
    .unwrap();
    c.execute(
        "INSERT INTO schedule13_text_filing (accession, listed_cik, known_on, status, subject_cik, item4_group, extractor)
         VALUES ('13d-text-late', 600, DATE '2023-07-09', 'ok', 500, 'deal_or_placement', 'R2@research.sc13d_history.v2')",
        &[],
    )
    .unwrap();
    add_filing(
        c,
        "13d-xml-late",
        "SCHEDULE 13D",
        600,
        "2023-07-10T15:00:00-04:00",
    );
    c.execute(
        "INSERT INTO schedule13_filing (accession, submission_type, schedule, issuer_cik, issuer_name, class_title, rules)
         VALUES ('13d-xml-late', 'SCHEDULE 13D', 'D', 500, 'Alpha Corp', 'Common', ARRAY[]::text[])",
        &[],
    )
    .unwrap();
    add_filing(c, "n144-late", "144", 11, "2023-07-09T15:00:00-04:00");
    c.execute(
        "INSERT INTO form144_notice (accession, issuer_cik, issuer_name, seller_name, relationships, plan_adoption_dates)
         VALUES ('n144-late', 500, 'Alpha Corp', 'Other Seller', ARRAY['Director']::text[], ARRAY[]::date[])",
        &[],
    )
    .unwrap();
    add_filing(c, "i408-late", "10-Q", 500, "2023-07-12T15:00:00-04:00");
    c.execute(
        "INSERT INTO trading_arrangement (accession, position, registrant_cik, rule_10b5_1_adopted,
                                          rule_10b5_1_terminated, non_rule_adopted, non_rule_terminated)
         VALUES ('i408-late', 0, 500, false, true, false, false)",
        &[],
    )
    .unwrap();

    assert_eq!(
        before_nb,
        build_sequences(c, SeqTarget::NextBuyer, &cases).unwrap(),
        "next_buyer sequences leaked future rows"
    );
    assert_eq!(
        before_sfn,
        build_sequences(c, SeqTarget::SaleFollowsNotice, &cases).unwrap(),
        "sale_follows_notice sequences leaked future rows"
    );
    // The test is not vacuous: a later case does see them.
    let later = vec![case("2023-07-31", 500)];
    let seen = build_sequences(c, SeqTarget::SaleFollowsNotice, &later).unwrap();
    assert!(
        seen[0].len() > before_sfn[0].len() + 6,
        "later case sees the new rows"
    );
    s.finish();
}

/// Finding #19: verify `scan_bulk` and `scan_targeted` in `f13_position_changes`
/// produce identical events on the same periods.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn f13_scan_bulk_matches_scan_targeted() {
    let mut s = Scratch::new("f13parity");
    migrate(&mut s.client).unwrap();
    let bulk =
        oe_store::f13_position_changes(&mut s.client, &oe_store::F13EventScope::default()).unwrap();
    let targeted = oe_store::f13_position_changes(
        &mut s.client,
        &oe_store::F13EventScope {
            filers: Some(vec![1]),
            ..Default::default()
        },
    )
    .unwrap();
    let bulk_for_1: Vec<_> = bulk.into_iter().filter(|r| r.filer_cik == 1).collect();
    assert_eq!(bulk_for_1.len(), targeted.len());
    s.finish();
}

/// `insider.sale_follows_notice@1` (ADR 0016 addendum 1): the real SQL labels a notice by the
/// seller's own first-reported sale on or after the notice day, builds the seller's history only
/// from notices whose window had closed, and nothing reported later changes an earlier case.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn sale_follows_notice_reads_only_what_was_public() {
    let mut s = Scratch::new("salenotice");
    migrate(&mut s.client).unwrap();

    fn filing(c: &mut Client, acc: &str, form: &str, filer: i64, at: &str) {
        c.execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
             VALUES ($1, $2, $3, $4::text::timestamptz, 'https://www.sec.gov/test', $1)",
            &[&acc, &form, &filer, &at],
        )
        .unwrap();
    }
    fn notice(c: &mut Client, acc: &str, seller: i64, at: &str, rel: &str, plan: bool) {
        filing(c, acc, "144", seller, at);
        c.execute(
            "INSERT INTO form144_notice (accession, issuer_cik, issuer_name, seller_name, relationships,
                                         plan_adoption_dates)
             VALUES ($1, 100, 'Test Co', 'Seller', ARRAY[$2]::text[],
                     CASE WHEN $3 THEN ARRAY[DATE '2024-01-01'] ELSE ARRAY[]::date[] END)",
            &[&acc, &rel, &plan],
        )
        .unwrap();
        c.execute(
            "INSERT INTO form144_security (accession, position, class_title, units, aggregate_market_value,
                                           units_outstanding, approx_sale_date)
             VALUES ($1, 0, 'Common', 10000, 1000000, 10000000, ($2::text::timestamptz AT TIME ZONE 'America/New_York')::date)",
            &[&acc, &at],
        )
        .unwrap();
    }
    fn sale(c: &mut Client, acc: &str, owner: i64, tx_date: &str, at: &str, code: &str) {
        filing(c, acc, "4", owner, at);
        c.execute(
            "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
                                              transaction_date, known_at, code, shares, price_per_share,
                                              acquired_disposed)
             VALUES ($1, 0, 100, $2, false, $3::text::date, $4::text::timestamptz, $5, 100, 10, 'D')",
            &[&acc, &owner, &tx_date, &at, &code],
        )
        .unwrap();
    }

    // Seller 7: an old sale (before any notice), then notices A (sold in 3 days), B (sold after 50
    // days) and D (5 months later). Seller 8: a notice and no Form 4 at all.
    sale(
        &mut s.client,
        "s-old",
        7,
        "2024-02-01",
        "2024-02-02T15:00:00-05:00",
        "S",
    );
    notice(
        &mut s.client,
        "n-a",
        7,
        "2024-03-01T15:00:00-05:00",
        "Officer",
        true,
    );
    sale(
        &mut s.client,
        "s-a",
        7,
        "2024-03-02",
        "2024-03-04T15:00:00-05:00",
        "S",
    );
    notice(
        &mut s.client,
        "n-b",
        7,
        "2024-05-01T15:00:00-04:00",
        "Director",
        false,
    );
    sale(
        &mut s.client,
        "s-b",
        7,
        "2024-06-18",
        "2024-06-20T15:00:00-04:00",
        "S",
    );
    notice(
        &mut s.client,
        "n-d",
        7,
        "2024-08-15T15:00:00-04:00",
        "Officer",
        false,
    );
    notice(
        &mut s.client,
        "n-c",
        8,
        "2024-09-01T15:00:00-04:00",
        "Officer",
        false,
    );
    // A gift is not an open-market sale.
    sale(
        &mut s.client,
        "g-8",
        8,
        "2024-09-03",
        "2024-09-04T15:00:00-04:00",
        "G",
    );
    // The ledger runs to the end of the year (another company's filing).
    filing(&mut s.client, "end", "4", 99, "2024-12-31T15:00:00-05:00");

    let get = |ds: &oe_store::NoticeDataset, acc: &str| {
        ds.samples
            .iter()
            .find(|x| x.case_ref == acc)
            .map(|x| (x.y, x.base_features.clone(), x.full_features.clone()))
    };
    let all = oe_store::extract_notice_dataset(&mut s.client, None, false).unwrap();
    let (ya, base_a, full_a) = get(&all, "n-a").unwrap();
    let (yb, base_b, _) = get(&all, "n-b").unwrap();
    let (yd, base_d, full_d) = get(&all, "n-d").unwrap();
    let (yc, _, _) = get(&all, "n-c").unwrap();
    assert!(ya, "a sale reported 3 days after the notice");
    assert!(!yb, "a sale reported 50 days later is outside 30 days");
    assert!(!yd && !yc, "no sale; a gift is not a sale");
    // Seller history: A has none (the old sale is a Form 4 row, not a notice) and sees 1 row.
    assert_eq!(base_a[0], 0.0);
    assert_eq!(base_a[1], 0.0);
    assert!((base_a[2] - 1.0_f64.ln_1p()).abs() < 1e-12);
    // B is 61 days after A: A's window has closed and it was a hit: q = 3/5.
    assert!((base_b[0] - (0.6_f64 / 0.4).ln()).abs() < 1e-12);
    // D: A (hit) and B (miss) are closed: q = 3/6, logit 0; rows in the year: s-old, s-a, s-b.
    assert!((base_d[0]).abs() < 1e-12);
    assert!((base_d[1] - 3.0_f64.ln()).abs() < 1e-12);
    assert!((base_d[2] - 3.0_f64.ln_1p()).abs() < 1e-12);
    // Notice features: A names an officer and a plan; D does not.
    assert_eq!((full_a[7], full_a[8], full_a[10]), (1.0, 0.0, 1.0));
    assert_eq!((full_d[7], full_d[10]), (1.0, 0.0));
    assert!(
        (full_a[6] - 2.0_f64.ln()).abs() < 1e-12,
        "0.1% of the company"
    );
    assert_eq!(
        all.secondary_90d_cases, 4,
        "all four notices are 90 days old"
    );
    assert_eq!(
        all.secondary_90d_positives, 2,
        "A within 3 days, B within 50"
    );

    // The same ledger cut at 2024-06-30 gives the same features for the cases before it.
    let cut = oe_store::extract_notice_dataset(&mut s.client, Some("2024-06-30"), true).unwrap();
    for acc in ["n-a", "n-b"] {
        let (_, b1, f1) = get(&all, acc).unwrap();
        let (_, b2, f2) = get(&cut, acc).unwrap();
        assert_eq!((b1, f1), (b2, f2), "{acc}");
    }
    assert!(get(&cut, "n-d").is_none(), "D was not public on 2024-06-30");

    // A sale reported after D by the same seller changes D's label, never any feature of A, B or D.
    sale(
        &mut s.client,
        "s-late",
        7,
        "2024-09-05",
        "2024-09-10T15:00:00-04:00",
        "S",
    );
    let later = oe_store::extract_notice_dataset(&mut s.client, None, false).unwrap();
    for acc in ["n-a", "n-b", "n-d"] {
        let (_, b1, f1) = get(&all, acc).unwrap();
        let (_, b2, f2) = get(&later, acc).unwrap();
        assert_eq!((b1, f1), (b2, f2), "{acc}");
    }
    assert!(
        get(&later, "n-d").unwrap().0,
        "D's own sale is now in its window"
    );
    assert_eq!(get(&later, "n-a").unwrap().0, ya);
    assert_eq!(get(&later, "n-b").unwrap().0, yb);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn a_lockbox_window_looked_at_by_any_version_is_spent_for_later_versions() {
    let mut s = Scratch::new("lockbox");
    migrate(&mut s.client).unwrap();
    let v2 = oe_store::find_model("insider.sale_follows_notice").unwrap();
    assert_eq!(v2.version, 2, "a bare name runs the latest version");
    assert_eq!(v2.method, oe_store::MODEL_METHOD_V2);
    let v1 = oe_store::find_model("insider.sale_follows_notice@1").unwrap();
    assert_eq!(v1.version, 1);

    // An unopened @1 run does not spend the window: @2 may still ask for it, and an empty
    // ledger then runs (no cases) instead of being refused.
    let insert = |c: &mut Client, opened: bool, start: &str, end: &str| {
        c.execute(
            "INSERT INTO model_run (model_id, track, method, spec_sha256, lockbox_start, lockbox_end,
                 lockbox_opened, verdict, metrics_json, reliability_json, weights_json)
             VALUES ('insider.sale_follows_notice@1', 1, 'model_method@1', 'x', $2::text::date,
                     $3::text::date, $1, 'not_shown', '{}', '[]', '{}')",
            &[&opened, &start, &end],
        )
        .unwrap();
    };
    insert(&mut s.client, false, "2026-01-01", "2026-10-31");
    assert!(oe_store::run_model(&mut s.client, v2, true).is_ok());

    // A look by @1 at an overlapping window spends it for @2.
    insert(&mut s.client, true, "2026-06-01", "2026-12-31");
    let err = oe_store::run_model(&mut s.client, v2, true)
        .unwrap_err()
        .to_string();
    assert!(err.contains("insider.sale_follows_notice@1"), "{err}");
    // Without asking for the lockbox, walk-forward still runs.
    assert!(oe_store::run_model(&mut s.client, v2, false).is_ok());
    s.finish();
}

/// `company.bankruptcy@1` (ADR 0016 addendum 4): 8-K items and financials load once (the
/// earliest filing wins), and the real SQL reads only what was public by each quarter end:
/// a database cut at an earlier day leaves every earlier case's features unchanged.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn bankruptcy_inputs_load_once_and_read_only_what_was_public() {
    let mut s = Scratch::new("bankruptcy");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;

    let form4 = |c: &mut Client, acc: &str, at: &str, code: &str| {
        c.execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
             VALUES ($1, '4', 7, $2::text::timestamptz, 'https://www.sec.gov/test', $1)",
            &[&acc, &at],
        )
        .unwrap();
        c.execute(
            "INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker)
             VALUES ($1, 100, 'Test Co', 'TST')",
            &[&acc],
        )
        .unwrap();
        c.execute(
            "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
                                              transaction_date, known_at, code, shares, price_per_share,
                                              acquired_disposed)
             VALUES ($1, 0, 100, 7, false, ($2::text::timestamptz)::date, $2::text::timestamptz, $3, 100, 10, 'D')",
            &[&acc, &at, &code],
        )
        .unwrap();
    };
    form4(c, "f1", "2020-02-03T15:00:00-05:00", "S");
    form4(c, "f2", "2020-11-02T15:00:00-05:00", "S");
    form4(c, "f3", "2021-02-01T15:00:00-05:00", "P");
    // A later filing ends the ledger.
    form4(c, "end", "2023-01-03T15:00:00-05:00", "S");

    let item = |day: &str, form: &str, acc: &str, it: &str| oe_store::FilingItemRow {
        issuer_cik: 100,
        known_on: day.into(),
        form: form.into(),
        accession: acc.into(),
        item: it.into(),
        primary_document: "x8k.htm".into(),
    };
    let items = vec![
        item("2020-10-01", "NT 10-K", "nt1", ""),
        item("2021-05-10", "8-K", "bk1", "1.03"),
        item("2021-05-10", "8-K", "bk1", "9.01"),
    ];
    assert_eq!(oe_store::load_filing_items(c, &items).unwrap(), 3);
    assert_eq!(
        oe_store::load_filing_items(c, &items).unwrap(),
        0,
        "a repeat adds nothing"
    );
    let in_delisting: i64 = c
        .query_one("SELECT count(*) FROM delisting WHERE item = '1.03'", &[])
        .unwrap()
        .get(0);
    assert_eq!(
        in_delisting, 1,
        "Item 1.03 also goes to the delisting table"
    );

    let fact = |concept: &str, start: &str, end: &str, filed: &str, value: f64| {
        (
            100_i64,
            oe_edgar::CompanyFinancialFact {
                concept: concept.into(),
                start: start.into(),
                end: end.into(),
                filed: filed.into(),
                value,
                accession: format!("x-{filed}"),
            },
        )
    };
    let facts = vec![
        fact("Assets", "", "2020-09-30", "2020-11-05", 900e6),
        fact("Liabilities", "", "2020-09-30", "2020-11-05", 990e6),
        fact(
            "NetIncomeLoss",
            "2019-01-01",
            "2019-12-31",
            "2020-03-01",
            -50e6,
        ),
        // A quarterly duration is not kept.
        fact(
            "NetIncomeLoss",
            "2020-07-01",
            "2020-09-30",
            "2020-11-05",
            -20e6,
        ),
        // Restated in a later filing: the first report stays.
        fact("Assets", "", "2020-09-30", "2021-11-05", 1.0),
    ];
    assert_eq!(oe_store::load_financial_facts(c, &facts).unwrap(), 3);
    let assets: f64 = c
        .query_one(
            "SELECT value FROM financial_fact WHERE concept = 'Assets' AND period_end = '2020-09-30'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(assets, 900e6);

    let full = oe_store::extract_distress_dataset(c, None, false).unwrap();
    let case = full
        .samples
        .iter()
        .find(|x| x.known_on == "2020-12-31")
        .expect("the 2020-12-31 quarter end is a case");
    assert!(case.y, "the bankruptcy of 2021-05-10 is within 365 days");
    assert!(
        (case.base_features[1] - 1.1).abs() < 1e-9,
        "leverage 990 / 900"
    );
    assert!(
        (case.base_features[7] - 1.0_f64.ln_1p()).abs() < 1e-9,
        "one late notice"
    );

    let cut = oe_store::extract_distress_dataset(c, Some("2020-12-31"), true).unwrap();
    assert!(!cut.samples.is_empty());
    for early in &cut.samples {
        let later = full
            .samples
            .iter()
            .find(|x| x.case_ref == early.case_ref)
            .expect("every early case is still a case");
        assert_eq!(
            early.full_features, later.full_features,
            "{}",
            early.case_ref
        );
    }
    s.finish();
}

/// Then vs. now (`oe_store::company_as_of`): filings accepted after the end of
/// the day never change what was public on it; they show up only as late
/// filings, corrections and changed holdings.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn as_of_view_is_unchanged_by_filings_accepted_after_the_day() {
    let mut s = Scratch::new("as_of");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    let file = |c: &mut Client, acc: &str, form: &str, accepted_et: &str| {
        c.execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
             VALUES ($1, $2, 10, ($3::text::timestamp AT TIME ZONE 'America/New_York'), 'https://www.sec.gov/', 'x')",
            &[&acc, &form, &accepted_et],
        )
        .unwrap();
    };
    let trade = |c: &mut Client,
                 acc: &str,
                 date: &str,
                 shares: f64,
                 after: f64,
                 supersedes: Option<i64>|
     -> i64 {
        c.query_one(
            "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik,
                 is_derivative, transaction_date, known_at, code, shares, price_per_share,
                 acquired_disposed, shares_after, direct_indirect, supersedes_id)
             SELECT $1, 0, 99, 10, false, $2::text::date, f.accepted_at, 'P', $3::float8::numeric,
                    10, 'A', $4::float8::numeric, 'D', $5
             FROM filing f WHERE f.accession = $1
             RETURNING id",
            &[&acc, &date, &shares, &after, &supersedes],
        )
        .unwrap()
        .get(0)
    };
    // Public before the day ends (US Eastern), one of them at 23:30 on the day.
    file(c, "0000000010-26-000001", "4", "2026-02-02 15:00:00");
    let original = trade(c, "0000000010-26-000001", "2026-01-30", 100.0, 1000.0, None);
    file(c, "0000000010-26-000002", "4", "2026-02-10 23:30:00");
    trade(c, "0000000010-26-000002", "2026-02-09", 10.0, 1010.0, None);
    // Half an hour after the day ends: not public on it.
    file(c, "0000000010-26-000003", "4", "2026-02-11 00:30:00");
    trade(c, "0000000010-26-000003", "2026-02-10", 5.0, 1015.0, None);

    let day = "2026-02-10";
    let before = oe_store::company_as_of(c, 99, day).unwrap().unwrap();
    let ids = |v: &oe_store::CompanyAsOf| -> Vec<i64> {
        let mut x: Vec<i64> = v.then_rows.iter().map(|r| r.id).collect();
        x.sort();
        x
    };
    assert_eq!(before.then_total, 2);
    assert_eq!(before.cutoff, "2026-02-11T05:00:00Z");
    // The same rows as the ledger's own point-in-time function.
    let mut by_function: Vec<i64> = c
        .query(
            "SELECT id FROM insider_transaction_as_of('2026-02-11T05:00:00Z') WHERE issuer_cik = 99
               AND transaction_date <= '2026-02-10'",
            &[],
        )
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    by_function.sort();
    assert_eq!(ids(&before), by_function);
    assert_eq!(before.late_total, 1, "the 00:30 filing is late");

    // Later: an amendment correcting the first trade, and a trade filed weeks late.
    file(c, "0000000010-26-000004", "4/A", "2026-02-20 10:00:00");
    trade(
        c,
        "0000000010-26-000004",
        "2026-01-30",
        120.0,
        1020.0,
        Some(original),
    );
    file(c, "0000000010-26-000005", "4", "2026-03-01 10:00:00");
    trade(c, "0000000010-26-000005", "2026-02-05", 500.0, 1520.0, None);

    let after = oe_store::company_as_of(c, 99, day).unwrap().unwrap();
    assert_eq!(after.then_rows, before.then_rows, "the past did not change");
    assert_eq!(after.late_total, 2);
    assert_eq!(after.corrections_total, 1);
    let k = &after.comparison.corrections[0];
    assert_eq!(k.before.id, original);
    assert_eq!(k.changed, vec!["shares", "shares_after"]);
    assert_eq!(k.after.receipt.known_on, "2026-02-20");
    // The holding on the day: 1010 as the public saw it, 1015 today (the
    // 00:30 trade dated 2026-02-10 is the latest row dated on or before it).
    let h = &after.comparison.holdings[0];
    assert_eq!(h.then.as_ref().unwrap().shares, 1010.0);
    assert_eq!(h.now.as_ref().unwrap().shares, 1015.0);
    // Seen from a day when the first amendment already replaced the report, a
    // second one that was held back is still named.
    file(c, "0000000010-26-000006", "4/A", "2026-03-05 10:00:00");
    c.batch_execute(
        "INSERT INTO amendment_link (amendment_accession, original_accession, replaces_accession, outcome, reason)
         VALUES ('0000000010-26-000004', '0000000010-26-000001', '0000000010-26-000001', 'loaded', 'restates 1 row(s)'),
                ('0000000010-26-000006', '0000000010-26-000001', NULL, 'held_back', 'does not restate the report')",
    )
    .unwrap();
    let v = oe_store::company_as_of(c, 99, "2026-02-25")
        .unwrap()
        .unwrap();
    assert!(v.then_rows.iter().all(|r| r.id != original));
    assert_eq!(v.held_back_total, 1);
    let left_out = &v.held_back[0].amendment;
    assert_eq!(left_out.accession, "0000000010-26-000006");
    // A day after today is refused.
    assert!(oe_store::company_as_of(c, 99, "2999-01-01")
        .unwrap()
        .is_none());
    s.finish();
}

/// Then vs. now for large stakes (Schedules 13D/13G): joint filers collapse to
/// one stake, amendments accepted after the day do not alter what was public
/// then, hidden events and exits surface with days passed, and US Eastern DST
/// boundaries match Postgres `America/New_York`.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn as_of_stakes_replays_schedule13_and_dst_boundaries() {
    let mut s = Scratch::new("as_of_stakes");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    let insert_s13 = |c: &mut Client,
                      acc: &str,
                      sub: &str,
                      sched: &str,
                      filer: i64,
                      accepted_et: &str,
                      source: &str,
                      event_date: Option<&str>,
                      persons: &[(&str, Option<i64>, f64, f64)]| {
        c.execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256, source)
             VALUES ($1, $2, $3, ($4::text::timestamp AT TIME ZONE 'America/New_York'), 'https://www.sec.gov/', 'x', $5)",
            &[&acc, &sub, &filer, &accepted_et, &source],
        )
        .unwrap();
        c.execute(
            "INSERT INTO schedule13_filing (accession, submission_type, schedule, issuer_cik, issuer_name,
                 class_title, event_date, rules)
             VALUES ($1, $2, $3, 99, 'Example Co', 'Common Stock', $4::text::date, '{}')",
            &[&acc, &sub, &sched, &event_date],
        )
        .unwrap();
        for (pos, (name, pcik, shares, pct)) in persons.iter().enumerate() {
            c.execute(
                "INSERT INTO schedule13_person (accession, position, name, cik, aggregate_shares, percent_of_class)
                 VALUES ($1, $2, $3, $4, $5::float8::numeric, $6::float8::numeric)",
                &[&acc, &(pos as i32), name, pcik, shares, pct],
            )
            .unwrap();
        }
    };

    // Joint filing public in winter before 2026-02-10 ends (23:30 EST).
    insert_s13(
        c,
        "0000000010-26-000001",
        "SCHEDULE 13D",
        "D",
        10,
        "2026-02-10 23:30:00",
        "xml",
        Some("2026-02-05"),
        &[
            ("Alpha Fund LP", Some(10), 600_000.0, 6.0),
            ("Alpha Manager LLC", Some(11), 600_000.0, 6.0),
        ],
    );
    // Amendment accepted the next morning (00:30 EST): not public on 2026-02-10.
    insert_s13(
        c,
        "0000000010-26-000002",
        "SCHEDULE 13D/A",
        "D",
        10,
        "2026-02-11 00:30:00",
        "xml",
        Some("2026-02-09"),
        &[("Alpha Fund LP", Some(10), 850_000.0, 8.5)],
    );
    // New 13G event before 2026-02-10, filed 12 days after the event.
    insert_s13(
        c,
        "0000000020-26-000001",
        "SCHEDULE 13G",
        "G",
        20,
        "2026-02-17 14:00:00",
        "xml",
        Some("2026-02-05"),
        &[("Beta Passive LLC", None, 720_000.0, 7.2)],
    );
    // Hidden exit below 5% dated on 2026-02-08, accepted after 2026-02-10.
    insert_s13(
        c,
        "0000000030-26-000001",
        "SCHEDULE 13D",
        "D",
        30,
        "2026-01-15 12:00:00",
        "xml",
        Some("2026-01-10"),
        &[("Gamma Capital", Some(30), 700_000.0, 7.0)],
    );
    insert_s13(
        c,
        "0000000030-26-000002",
        "SCHEDULE 13D/A",
        "D",
        30,
        "2026-02-13 12:00:00",
        "xml",
        Some("2026-02-08"),
        &[("Gamma Capital", Some(30), 200_000.0, 2.0)],
    );
    // Date-only filing on 2026-02-10 (23:59:59 ET, source = 'bulk').
    insert_s13(
        c,
        "0000000040-26-000001",
        "SCHEDULE 13G",
        "G",
        40,
        "2026-02-10 23:59:59",
        "bulk",
        Some("2026-02-01"),
        &[("Date Only Trust", None, 550_000.0, 5.5)],
    );

    let v = oe_store::company_as_of(c, 99, "2026-02-10")
        .unwrap()
        .unwrap();
    assert_eq!(
        Some(v.cutoff.as_str()),
        oe_store::eastern_cutoff_utc("2026-02-10").as_deref()
    );
    assert_eq!(v.stakes_then_total, 3, "joint filers counted once");
    assert_eq!(v.stakes_changes_total, 3);
    assert_eq!(v.stakes.unchanged, 1);
    assert_eq!(v.stakes.changes[0].holder_name, "Beta Passive LLC");
    assert_eq!(v.stakes.changes[0].kind, "new");
    assert_eq!(v.stakes.changes[0].now.days_after_event, Some(12));
    assert!(v
        .stakes
        .then
        .iter()
        .any(|p| p.holder_name == "Date Only Trust" && p.receipt.filing_date_only));

    // Summer (EDT) cutoff parity with Postgres AT TIME ZONE 'America/New_York'.
    let summer = oe_store::company_as_of(c, 99, "2026-07-10")
        .unwrap()
        .unwrap();
    assert_eq!(summer.cutoff, "2026-07-11T04:00:00Z");
    assert_eq!(
        Some(summer.cutoff.as_str()),
        oe_store::eastern_cutoff_utc("2026-07-10").as_deref()
    );
    s.finish();
}

/// The filing page (`oe_store::filing_view`): rows with what replaced them
/// field by field, the amendment link in both directions, a held-back
/// amendment's rows as filed, and the event that cites the filing.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn filing_view_shows_rows_amendments_and_citing_events() {
    let mut s = Scratch::new("filing_view");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    c.batch_execute(
        "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256) VALUES
           ('0000000010-26-000001', '4',   10, '2026-02-02 20:00:00+00', 'https://www.sec.gov/a', 'aa'),
           ('0000000010-26-000002', '4/A', 10, '2026-02-20 15:00:00+00', 'https://www.sec.gov/b', 'bb'),
           ('0000000010-26-000003', '4/A', 10, '2026-02-25 15:00:00+00', 'https://www.sec.gov/c', 'cc');
         INSERT INTO ownership_filing (accession, issuer_cik, date_of_original_submission) VALUES
           ('0000000010-26-000001', 99, NULL),
           ('0000000010-26-000002', 99, '2026-02-02'),
           ('0000000010-26-000003', 99, '2026-02-02');
         INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker) VALUES
           ('0000000010-26-000001', 99, 'Example Inc', 'EX');
         INSERT INTO filing_owner_role (accession, position, owner_cik, owner_name, is_director,
             is_officer, is_ten_percent_owner, is_other, officer_title) VALUES
           ('0000000010-26-000001', 0, 10, 'Doe Jane', false, true, false, false, 'CFO');
         INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, known_at, code, shares, price_per_share, acquired_disposed, shares_after,
             direct_indirect) VALUES
           ('0000000010-26-000001', 0, 99, 10, false, '2026-01-30', '2026-02-02 20:00:00+00', 'P', 100, 10, 'A', 1000, 'D');
         INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, known_at, code, shares, price_per_share, acquired_disposed, shares_after,
             direct_indirect, supersedes_id)
           SELECT '0000000010-26-000002', 0, 99, 10, false, '2026-01-30', '2026-02-20 15:00:00+00', 'P', 120, 10,
                  'A', 1020, 'D', id FROM insider_transaction WHERE accession = '0000000010-26-000001';
         INSERT INTO amendment_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, code, shares, acquired_disposed) VALUES
           ('0000000010-26-000003', 0, 99, 10, false, '2026-01-31', 'G', 5, 'D');
         INSERT INTO amendment_link (amendment_accession, original_accession, replaces_accession, outcome, reason) VALUES
           ('0000000010-26-000002', '0000000010-26-000001', '0000000010-26-000001', 'loaded', 'restates 1 row(s)'),
           ('0000000010-26-000003', '0000000010-26-000001', NULL, 'held_back', 'does not restate the report');
         INSERT INTO event_feed (alert_key, rule_id, known_on, issuer_cik, headline, body) VALUES
           ('k1', 'insider.cluster_buy@1', '2026-02-02', 99, 'Cluster buy at EX',
            '{\"receipts\":[{\"accession\":\"0000000010-26-000001\"}]}'),
           ('k2', 'insider.cluster_buy@1', '2026-02-02', 99, 'Another',
            '{\"receipts\":[{\"accession\":\"0000000010-26-000009\"}]}');",
    )
    .unwrap();

    let v = oe_store::filing_view(c, "0000000010-26-000001")
        .unwrap()
        .unwrap();
    assert_eq!(v.kind, "ownership");
    assert_eq!(v.known_on, "2026-02-02");
    assert_eq!(v.accepted_time_et.as_deref(), Some("15:00:00"));
    assert_eq!(v.ticker.as_deref(), Some("EX"));
    assert_eq!(v.owners[0].roles, "CFO");
    assert_eq!(v.rows.len(), 1);
    let (new, changed) = v.rows[0].replaced_by.as_ref().unwrap();
    assert_eq!(new.accession, "0000000010-26-000002");
    assert_eq!(changed, &vec!["shares", "shares_after"]);
    assert_eq!(v.amended_by.len(), 2);
    assert_eq!(v.amended_by[1].outcome, "held_back");
    assert_eq!(v.events.len(), 1, "only the event citing this accession");
    assert_eq!(v.events[0].key, "k1");
    assert_eq!(
        v.comparisons.len(),
        1,
        "only the loaded amendment is compared"
    );
    assert_eq!(
        v.comparisons[0].earlier.receipt.accession,
        "0000000010-26-000001"
    );
    assert_eq!(
        v.comparisons[0].later.receipt.accession,
        "0000000010-26-000002"
    );
    assert_eq!(v.comparisons[0].changed.len(), 1);
    assert_eq!(
        v.comparisons[0].changed[0].changed,
        vec!["shares", "shares_after"]
    );
    assert!(v.comparisons[0].added.is_empty());
    assert!(v.comparisons[0].not_repeated.is_empty());

    let a = oe_store::filing_view(c, "0000000010-26-000002")
        .unwrap()
        .unwrap();
    let (old, changed) = a.rows[0].replaces.as_ref().unwrap();
    assert_eq!(old.accession, "0000000010-26-000001");
    assert_eq!(changed, &vec!["shares", "shares_after"]);
    assert_eq!(a.amends.as_ref().unwrap().outcome, "loaded");
    assert_eq!(a.comparisons.len(), 1);
    assert_eq!(a.comparisons[0].earlier.receipt.known_on, "2026-02-02");
    assert_eq!(a.comparisons[0].later.receipt.known_on, "2026-02-20");

    let held = oe_store::filing_view(c, "0000000010-26-000003")
        .unwrap()
        .unwrap();
    assert!(held.rows.is_empty());
    assert_eq!(held.held_rows.len(), 1);
    assert_eq!(held.held_rows[0].code, "G");
    assert_eq!(
        held.amends.as_ref().unwrap().reason,
        "does not restate the report"
    );
    assert!(
        held.comparisons.is_empty(),
        "held-back amendment must not be compared"
    );

    assert!(oe_store::filing_view(c, "0000000010-26-000099")
        .unwrap()
        .is_none());

    // Multi-row filing with two superseding rows: batched lookup keeps each
    // row's replaces/replaced_by link and picks the newest replacement.
    c.batch_execute(
        "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256) VALUES
           ('0000000020-26-000001', '4',   20, '2026-03-01 20:00:00+00', 'https://www.sec.gov/d', 'dd'),
           ('0000000020-26-000002', '4/A', 20, '2026-03-02 20:00:00+00', 'https://www.sec.gov/e', 'ee'),
           ('0000000020-26-000003', '4/A', 20, '2026-03-03 20:00:00+00', 'https://www.sec.gov/f', 'ff');
         INSERT INTO ownership_filing (accession, issuer_cik, date_of_original_submission) VALUES
           ('0000000020-26-000001', 99, NULL),
           ('0000000020-26-000002', 99, '2026-03-01'),
           ('0000000020-26-000003', 99, '2026-03-01');
         INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, known_at, code, shares, price_per_share, acquired_disposed, shares_after,
             direct_indirect) VALUES
           ('0000000020-26-000001', 0, 99, 20, false, '2026-02-27', '2026-03-01 20:00:00+00', 'P', 10, 5, 'A', 100, 'D'),
           ('0000000020-26-000001', 1, 99, 20, false, '2026-02-28', '2026-03-01 20:00:00+00', 'S', 20, 6, 'D', 80,  'D');
         INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, known_at, code, shares, price_per_share, acquired_disposed, shares_after,
             direct_indirect, supersedes_id)
           SELECT '0000000020-26-000002', row_in_filing, 99, 20, false, transaction_date,
                  '2026-03-02 20:00:00+00', code, shares + 1, price_per_share, acquired_disposed, shares_after,
                  direct_indirect, id
           FROM insider_transaction WHERE accession = '0000000020-26-000001';
         INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, known_at, code, shares, price_per_share, acquired_disposed, shares_after,
             direct_indirect, supersedes_id)
           SELECT '0000000020-26-000003', 0, 99, 20, false, transaction_date,
                  '2026-03-03 20:00:00+00', code, shares + 5, price_per_share, acquired_disposed, shares_after,
                  direct_indirect, id
           FROM insider_transaction WHERE accession = '0000000020-26-000001' AND row_in_filing = 0;",
    )
    .unwrap();
    let multi = oe_store::filing_view(c, "0000000020-26-000001")
        .unwrap()
        .unwrap();
    assert_eq!(multi.rows.len(), 2);
    assert_eq!(
        multi.rows[0].replaced_by.as_ref().unwrap().0.accession,
        "0000000020-26-000003",
        "picks the newest replacement deterministically"
    );
    assert_eq!(
        multi.rows[1].replaced_by.as_ref().unwrap().0.accession,
        "0000000020-26-000002"
    );
    let multi_amend = oe_store::filing_view(c, "0000000020-26-000002")
        .unwrap()
        .unwrap();
    assert_eq!(multi_amend.rows.len(), 2);
    assert_eq!(
        multi_amend.rows[0].replaces.as_ref().unwrap().0.accession,
        "0000000020-26-000001"
    );
    assert_eq!(
        multi_amend.rows[1].replaces.as_ref().unwrap().0.accession,
        "0000000020-26-000001"
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn forward_prediction_log_is_append_only_and_chained() {
    use oe_store::{append_forward_predictions, forward_log, NewPrediction};
    let mut s = Scratch::new("forward_log");
    migrate(&mut s.client).unwrap();
    let case = |r: &str, p: f64| NewPrediction {
        case_ref: r.to_string(),
        known_on: "2027-01-04".into(),
        issuer_cik: 7,
        month: "2027-01".into(),
        base_features: oe_model::encode_features(&[1.0, f64::NAN]),
        full_features: oe_model::encode_features(&[1.0, f64::NAN, 0.1]),
        p_base: p / 2.0,
        p_full: p,
    };
    let sha = "ab".repeat(32);
    let added = append_forward_predictions(
        &mut s.client,
        "m@1",
        &sha,
        &[case("a", 0.3), case("b", 0.4), case("a", 0.9)],
    )
    .unwrap();
    assert_eq!(added, 2, "a duplicate in one call is logged once");
    // A later call keeps the first prediction of a case and continues the chain.
    let added = append_forward_predictions(
        &mut s.client,
        "m@1",
        &sha,
        &[case("a", 0.8), case("c", 0.5)],
    )
    .unwrap();
    assert_eq!(added, 1);
    append_forward_predictions(&mut s.client, "other@1", &sha, &[case("a", 0.1)]).unwrap();

    let log = forward_log(&mut s.client, "m@1").unwrap();
    assert_eq!(log.len(), 3);
    assert_eq!(log[0].row.p_full, 0.3);
    assert!(oe_model::decode_features(&log[0].row.full_features).unwrap()[1].is_nan());
    assert_eq!(log[0].logged_on.len(), 10);
    let (n, head) = oe_model::verify_chain(
        log.iter()
            .map(|p| (&p.row, p.prev_hash.as_str(), p.row_hash.as_str())),
    )
    .unwrap();
    assert_eq!((n, head.as_str()), (3, log[2].row_hash.as_str()));

    for sql in [
        "UPDATE forward_prediction SET p_full = 0.99 WHERE case_ref = 'a'",
        "DELETE FROM forward_prediction WHERE case_ref = 'a'",
        "TRUNCATE forward_prediction",
    ] {
        assert!(
            s.client.batch_execute(sql).is_err(),
            "{sql} must be refused"
        );
    }
    assert_eq!(
        forward_log(&mut s.client, "m@1").unwrap()[0].row.p_full,
        0.3
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn step_stamps_detect_table_changes_and_noop_replaces_stay_silent() {
    use oe_store::stamp;
    let mut s = Scratch::new("stamps");
    migrate(&mut s.client).unwrap();

    // First load writes issuer_alias; a repeat with identical rows does not touch the table.
    let aliases = vec![(
        320_193_i64,
        "APPLE COMPUTER INC".to_string(),
        Some("1994-01-26".to_string()),
        Some("2007-01-09".to_string()),
    )];
    assert_eq!(
        oe_store::replace_issuer_aliases(&mut s.client, &aliases).unwrap(),
        1
    );
    stamp::remember_tables(&mut s.client, "k:alias", &["issuer_alias"], 0.1).unwrap();
    assert!(stamp::tables_unchanged(&mut s.client, "k:alias", &["issuer_alias"]).unwrap());

    // Repeating with the same rows leaves issuer_alias untouched so the stamp still matches.
    assert_eq!(
        oe_store::replace_issuer_aliases(&mut s.client, &aliases).unwrap(),
        1
    );
    stamp::settled_signatures(&mut s.client, std::time::Duration::from_secs(2)).unwrap();
    assert!(stamp::tables_unchanged(&mut s.client, "k:alias", &["issuer_alias"]).unwrap());

    // Changing the data modifies issuer_alias so tables_unchanged turns false.
    let updated = vec![
        aliases[0].clone(),
        (
            320_193_i64,
            "APPLE INC OLD".to_string(),
            None,
            Some("2008-01-01".to_string()),
        ),
    ];
    assert_eq!(
        oe_store::replace_issuer_aliases(&mut s.client, &updated).unwrap(),
        2
    );
    stamp::settled_signatures(&mut s.client, std::time::Duration::from_secs(2)).unwrap();
    assert!(!stamp::tables_unchanged(&mut s.client, "k:alias", &["issuer_alias"]).unwrap());

    // Stamp listing and clearing work.
    assert_eq!(stamp::list_stamps(&mut s.client).unwrap().len(), 1);
    assert_eq!(stamp::clear_stamps(&mut s.client).unwrap(), 1);
    assert!(stamp::list_stamps(&mut s.client).unwrap().is_empty());
    s.finish();
}

// ---------------------------------------------------------------- Strategy Lab

mod lab_tests {
    use super::Scratch;
    use oe_lab::Strategy;
    use oe_store::lab::{self, LabError, PaperPick};

    const STRATEGY: &str = r#"{
      "grammar": 1, "name": "t-cluster",
      "signal": { "family": "insider.cluster_buy" },
      "rank": { "by": "value_usd", "order": "desc" },
      "portfolio": { "max_positions": 5, "weight": "equal", "hold_trading_days": 21, "one_position_per_issuer": true }
    }"#;

    /// Weekday prices 2016-01-04 .. 2025-03-31 for SPY and five companies, and a
    /// signal for each company in 2018, 2020 and 2022 (development window) plus
    /// one in 2025-01 (holdout window).
    fn seed(s: &mut Scratch) {
        s.client
            .batch_execute(
                "INSERT INTO price_daily (symbol, day, close, n, volume)
                 SELECT sym, d::date, 100 + (row_number() OVER (PARTITION BY sym ORDER BY d)) * 0.01,
                        row_number() OVER (PARTITION BY sym ORDER BY d)::int, 5e6
                 FROM unnest(ARRAY['spy.us','a1.us','a2.us','a3.us','a4.us','a5.us']) sym,
                      generate_series('2016-01-04'::date, '2025-03-31'::date, '1 day') d
                 WHERE extract(isodow FROM d) < 6;
                 INSERT INTO issuer_price_series (issuer_cik, symbol, compared, median_gap, status)
                 SELECT i, 'a' || i || '.us', 5, 0.01, 'ok' FROM generate_series(1, 5) i;
                 INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
                 SELECT 'insider.cluster_buy', 'k' || i || '-' || y, i, (y || '-03-15')::date, 'acc-' || i || '-' || y,
                        jsonb_build_object('value_usd', 1000000 * i, 'buyers', 3, 'size_band', 'small')
                 FROM generate_series(1, 5) i, unnest(ARRAY[2018, 2020, 2022, 2025]) y
                 WHERE NOT (y = 2025 AND i > 1);",
            )
            .expect("seed lab tables");
        s.client
            .batch_execute(
                "INSERT INTO lab_signal_build (congress, rows, by_family)
                 VALUES (false, 19, '{}'::jsonb)",
            )
            .expect("build log");
    }

    fn strategy() -> Strategy {
        Strategy::from_json(STRATEGY).expect("strategy")
    }

    #[test]
    #[ignore = "needs OE_TEST_DATABASE_URL"]
    fn lab_backtest_unchanged_by_later_filings() {
        let mut s = Scratch::new("lab_later");
        oe_store::migrate(&mut s.client).unwrap();
        seed(&mut s);
        let st = strategy();
        let (a, _) = lab::run_backtest(&mut s.client, &st, STRATEGY, false).unwrap();
        let first = a.result.clone();
        // A filing that became public after the development window must not
        // change a development result.
        s.client
            .batch_execute(
                "INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
                 VALUES ('insider.cluster_buy', 'late', 2, '2025-02-10', 'acc-late',
                         '{\"value_usd\": 99000000, \"buyers\": 9, \"size_band\": \"small\"}')",
            )
            .unwrap();
        let (b, _) = lab::run_backtest(&mut s.client, &st, STRATEGY, false).unwrap();
        let second = b.result.clone();
        assert_eq!(first, second);
        s.finish();
    }

    #[test]
    #[ignore = "needs OE_TEST_DATABASE_URL"]
    fn lab_holdout_look_is_counted_once_per_strategy_and_refused_twice() {
        let mut s = Scratch::new("lab_hold");
        oe_store::migrate(&mut s.client).unwrap();
        seed(&mut s);
        let st = strategy();
        // The holdout comes after a development run, never before.
        let early = lab::run_backtest(&mut s.client, &st, STRATEGY, true);
        assert!(matches!(early, Err(LabError::Refused(_))), "{early:?}");
        lab::run_backtest(&mut s.client, &st, STRATEGY, false).unwrap();
        assert_eq!(
            lab::holdout_looks(&mut s.client, &st.hash()).unwrap(),
            (0, false)
        );
        lab::run_backtest(&mut s.client, &st, STRATEGY, true).unwrap();
        assert_eq!(
            lab::holdout_looks(&mut s.client, &st.hash()).unwrap(),
            (1, true)
        );
        let again = lab::run_backtest(&mut s.client, &st, STRATEGY, true);
        assert!(matches!(again, Err(LabError::Refused(_))), "{again:?}");
        assert_eq!(
            lab::holdout_looks(&mut s.client, &st.hash()).unwrap(),
            (1, true)
        );
        // The history rows cannot be changed afterwards.
        assert!(s.client.batch_execute("DELETE FROM lab_run").is_err());
        s.finish();
    }

    #[test]
    #[ignore = "needs OE_TEST_DATABASE_URL"]
    fn lab_paper_chain_detects_tampering() {
        let mut s = Scratch::new("lab_chain");
        oe_store::migrate(&mut s.client).unwrap();
        seed(&mut s);
        let st = strategy();
        lab::run_backtest(&mut s.client, &st, STRATEGY, false).unwrap();
        lab::freeze_strategy(&mut s.client, &st, "abc").unwrap();
        assert!(lab::freeze_strategy(&mut s.client, &st, "abc").is_err());
        let pick = |n: i64| PaperPick {
            reference: format!("r{n}"),
            issuer_cik: n,
            known_on: "2026-01-05".into(),
            receipt: Some(format!("acc-{n}")),
            rank_value: n as f64,
        };
        let hash = st.hash();
        assert_eq!(
            lab::append_paper(&mut s.client, &hash, &[pick(1), pick(2)]).unwrap(),
            2
        );
        // The same pick again adds nothing; a new one continues the chain.
        assert_eq!(
            lab::append_paper(&mut s.client, &hash, &[pick(2), pick(3)]).unwrap(),
            1
        );
        assert!(lab::verify_paper_chain(&mut s.client, &hash)
            .unwrap()
            .is_empty());
        // Edits are refused by the trigger ...
        assert!(s
            .client
            .batch_execute("UPDATE lab_paper SET issuer_cik = 9 WHERE seq = 2")
            .is_err());
        // ... and a break made behind the trigger's back is found.
        s.client
            .batch_execute(
                "ALTER TABLE lab_paper DISABLE TRIGGER lab_paper_append_only;
                 UPDATE lab_paper SET issuer_cik = 9 WHERE seq = 2;
                 ALTER TABLE lab_paper ENABLE TRIGGER lab_paper_append_only;",
            )
            .unwrap();
        let problems = lab::verify_paper_chain(&mut s.client, &hash).unwrap();
        assert!(!problems.is_empty(), "tampering went unnoticed");
        s.finish();
    }

    #[test]
    #[ignore = "needs OE_TEST_DATABASE_URL"]
    fn lab_recommendations_unchanged_by_later_filings() {
        let mut s = Scratch::new("lab_rec");
        oe_store::migrate(&mut s.client).unwrap();
        seed(&mut s);
        let st = strategy();
        lab::run_backtest(&mut s.client, &st, STRATEGY, false).unwrap();
        lab::freeze_strategy(&mut s.client, &st, "abc").unwrap();
        s.client
            .batch_execute(
                "INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
                 VALUES ('insider.cluster_buy', 'recent', 3, '2025-03-25', 'acc-recent',
                         '{\"value_usd\": 5000000, \"buyers\": 4, \"size_band\": \"small\"}')",
            )
            .unwrap();
        let as_of = oe_core::date::Date::from_ymd(2025, 3, 27).unwrap();
        let today = oe_core::date::Date::from_ymd(2025, 3, 28).unwrap();
        let a =
            oe_store::lab_recommend::recommendations(&mut s.client, Some(as_of), today).unwrap();
        s.client
            .batch_execute(
                "INSERT INTO lab_signal (family, ref, issuer_cik, known_on, receipt, attrs)
                 VALUES ('insider.cluster_buy', 'after', 4, '2025-03-31', 'acc-after',
                         '{\"value_usd\": 9000000, \"buyers\": 5, \"size_band\": \"small\"}')",
            )
            .unwrap();
        let b =
            oe_store::lab_recommend::recommendations(&mut s.client, Some(as_of), today).unwrap();
        assert!(!a.rows.is_empty(), "the test needs a pick to compare");
        assert_eq!(format!("{:?}", a.rows), format!("{:?}", b.rows));
        s.finish();
    }
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn the_market_wide_insider_list_reads_current_open_market_trades_only() {
    use oe_store::{InsiderTradeFilter, RoleGroup, TradeSide, TradeSort};
    let mut s = Scratch::new("insider_trades");
    migrate(&mut s.client).unwrap();
    // Invented filings, all accepted in January 2026 (15:00 UTC = 10:00 Eastern).
    let filings = [
        ("0000000001-26-000001", "2026-01-10"),
        ("0000000001-26-000002", "2026-01-12"),
        ("0000000001-26-000003", "2026-01-13"),
        ("0000000001-26-000004", "2026-01-14"),
        ("0000000001-26-000005", "2026-01-20"),
        ("0000000001-26-000006", "2026-01-15"),
        ("0000000001-26-000007", "2026-01-16"),
        ("0000000001-26-000008", "2026-01-17"),
    ];
    for (acc, day) in filings {
        s.client
            .batch_execute(&format!(
                "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
                 VALUES ('{acc}', '4', 1, '{day}T15:00:00Z', 'invented', 'x');
                 INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker)
                 VALUES ('{acc}', 100, 'Acme Corp', 'ACME');"
            ))
            .unwrap();
    }
    // (accession, owner, name, director, officer, ten%, title)
    let roles = [
        (1, 11, "Doe Jane", true, true, false, "President and CEO"),
        (2, 12, "Roe Rick", false, true, false, "EVP, CFO"),
        (3, 13, "Poe Pat", true, false, false, ""),
        (4, 14, "Big Fund LP", false, false, true, ""),
        (5, 14, "Big Fund LP", false, false, true, ""),
        (6, 15, "Typo Tim", true, false, false, ""),
        (7, 16, "Deriv Dee", true, false, false, ""),
        (8, 17, "Typo Ted", true, false, false, ""),
    ];
    for (n, owner, name, dir, off, ten, title) in roles {
        let title_sql = if title.is_empty() {
            "NULL".to_string()
        } else {
            format!("'{title}'")
        };
        s.client
            .batch_execute(&format!(
                "INSERT INTO filing_owner (accession, position, owner_cik) VALUES ('0000000001-26-00000{n}', 0, {owner});
                 INSERT INTO filing_owner_role (accession, position, owner_cik, owner_name, is_director,
                        is_officer, is_ten_percent_owner, is_other, officer_title)
                 VALUES ('0000000001-26-00000{n}', 0, {owner}, '{name}', {dir}, {off}, {ten}, false, {title_sql});"
            ))
            .unwrap();
    }
    // (id, accession, row, owner, derivative, date, code, shares, price, A/D, after, plan, supersedes)
    let rows = [
        (
            1,
            1,
            1,
            11,
            false,
            "2026-01-07",
            "P",
            1000,
            "10",
            "A",
            6000,
            "NULL",
            "NULL",
        ),
        (
            2,
            1,
            2,
            11,
            false,
            "2026-01-08",
            "P",
            1000,
            "20",
            "A",
            11000,
            "NULL",
            "NULL",
        ),
        (
            3,
            2,
            1,
            12,
            false,
            "2026-01-09",
            "S",
            500,
            "100",
            "D",
            4500,
            "true",
            "NULL",
        ),
        (
            4,
            3,
            1,
            13,
            false,
            "2026-01-10",
            "P",
            100,
            "3000000",
            "A",
            100,
            "false",
            "NULL",
        ),
        (
            5,
            4,
            1,
            14,
            false,
            "2026-01-12",
            "P",
            10000,
            "5",
            "A",
            90000,
            "NULL",
            "NULL",
        ),
        (
            6,
            5,
            1,
            14,
            false,
            "2026-01-12",
            "P",
            8000,
            "5",
            "A",
            88000,
            "NULL",
            "5",
        ),
        // A date after the filing: a typo, left out.
        (
            7,
            6,
            1,
            15,
            false,
            "2026-02-01",
            "P",
            1000,
            "10",
            "A",
            1000,
            "NULL",
            "NULL",
        ),
        // A derivative row and a grant: not open-market trades.
        (
            8,
            7,
            1,
            16,
            true,
            "2026-01-10",
            "P",
            1000,
            "10",
            "A",
            1000,
            "NULL",
            "NULL",
        ),
        (
            9,
            7,
            2,
            16,
            false,
            "2026-01-10",
            "A",
            1000,
            "10",
            "A",
            2000,
            "NULL",
            "NULL",
        ),
        (
            10,
            8,
            1,
            17,
            false,
            "2026-01-16",
            "P",
            5000000,
            "1",
            "A",
            5000000,
            "NULL",
            "NULL",
        ),
    ];
    // Typo Ted: 5 million shares of a company with 1 million outstanding.
    s.client
        .batch_execute(
            "INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession)
             VALUES (100, '2025-12-31', 1000000, '2025-12-31', 'dei:x', 'x')",
        )
        .unwrap();
    // Row 6 amends row 5 (ids are explicit so the amendment can point at it).
    for (id, n, row, owner, deriv, date, code, shares, price, ad, after, plan, sup) in rows {
        s.client
            .batch_execute(&format!(
                "INSERT INTO insider_transaction (id, accession, row_in_filing, issuer_cik, owner_cik,
                        is_derivative, transaction_date, known_at, code, shares, price_per_share,
                        acquired_disposed, shares_after, direct_indirect, plan_10b5_1, supersedes_id)
                 SELECT {id}, '0000000001-26-00000{n}', {row}, 100, {owner}, {deriv}, '{date}',
                        f.accepted_at, '{code}', {shares}, {price}, '{ad}', {after}, 'D', {plan}, {sup}
                 FROM filing f WHERE f.accession = '0000000001-26-00000{n}';"
            ))
            .unwrap();
    }
    s.client
        .batch_execute("INSERT INTO identity (identity_key, investor_id, kinds) VALUES ('cik:11', 'inv:cik:11', 'insider')")
        .unwrap();
    let base = InsiderTradeFilter {
        since: Some("2026-01-01".into()),
        until: Some("2026-01-31".into()),
        limit: 50,
        ..Default::default()
    };
    let all = oe_store::insider_trades(&mut s.client, &base).unwrap();
    // Jane's two buys sum; Rick's sale; Pat's buy (no plausible value); the
    // fund's amended buy once. Not: the typo date, the derivative, the grant.
    assert_eq!(all.total, 5, "{:?}", all.rows);
    let order: Vec<_> = all.rows.iter().map(|t| t.owner_cik).collect();
    // by value: 50,000 (Rick), 40,000 (Fund), 30,000 (Jane), none (Pat) last
    assert_eq!(order, vec![12, 14, 11, 17, 13]);
    let jane = &all.rows[2];
    assert_eq!(jane.shares, 2000.0);
    assert_eq!(jane.value, Some(30_000.0));
    assert_eq!(jane.avg_price, Some(15.0));
    assert_eq!(jane.first_trade, "2026-01-07");
    assert_eq!(jane.last_trade, "2026-01-08");
    assert_eq!(jane.filed, "2026-01-10");
    assert_eq!(jane.investor_id.as_deref(), Some("inv:cik:11"));
    assert!((jane.pct_change.unwrap() - 2000.0 / 9000.0 * 100.0).abs() < 1e-9);
    assert_eq!(
        jane.roles,
        vec![RoleGroup::Ceo, RoleGroup::Officer, RoleGroup::Director]
    );
    assert_eq!(jane.plan, None);
    let rick = &all.rows[0];
    assert_eq!((rick.code.as_str(), rick.plan), ("S", Some(true)));
    assert!((rick.pct_change.unwrap() - 10.0).abs() < 1e-9);
    let fund = &all.rows[1];
    assert_eq!(
        (fund.shares, fund.value, fund.amended),
        (8000.0, Some(40_000.0), true)
    );
    // The 5 M-share row of a 1 M-share company is marked, kept in the list and
    // ranked as having no value (the newest of the unranked first).
    let ted = &all.rows[3];
    assert!(ted.suspect);
    assert_eq!(ted.value, Some(5_000_000.0));
    assert!(all.rows.iter().filter(|t| t.suspect).count() == 1);
    let pat = &all.rows[4];
    assert_eq!(pat.value, None, "an implausible price is never a value");
    assert_eq!(pat.plan, Some(false));

    let mut only = |f: InsiderTradeFilter| {
        oe_store::insider_trades(&mut s.client, &f)
            .unwrap()
            .rows
            .iter()
            .map(|t| t.owner_cik)
            .collect::<Vec<_>>()
    };
    let with = |edit: &dyn Fn(&mut InsiderTradeFilter)| {
        let mut f = base.clone();
        edit(&mut f);
        f
    };
    assert_eq!(
        only(with(&|f| f.side = TradeSide::Buy)),
        vec![14, 11, 17, 13]
    );
    assert_eq!(only(with(&|f| f.side = TradeSide::Sell)), vec![12]);
    assert_eq!(only(with(&|f| f.roles = vec![RoleGroup::Ceo])), vec![11]);
    assert_eq!(only(with(&|f| f.roles = vec![RoleGroup::Cfo])), vec![12]);
    assert_eq!(
        only(with(
            &|f| f.roles = vec![RoleGroup::Ceo, RoleGroup::TenPercent]
        )),
        vec![14, 11]
    );
    assert_eq!(
        only(with(&|f| f.roles = vec![RoleGroup::Director])),
        vec![11, 17, 13]
    );
    assert_eq!(only(with(&|f| f.exclude_plan = true)), vec![14, 11, 17, 13]);
    assert_eq!(only(with(&|f| f.min_value = Some(35_000.0))), vec![12, 14]);
    assert_eq!(only(with(&|f| f.max_value = Some(35_000.0))), vec![11]);
    assert_eq!(only(with(&|f| f.ticker = Some("acme".into()))).len(), 5);
    assert!(only(with(&|f| f.ticker = Some("NOPE".into()))).is_empty());
    assert!(only(with(&|f| f.issuer_cik = Some(999))).is_empty());
    assert_eq!(
        only(with(&|f| f.sort = TradeSort::Filed)),
        vec![14, 17, 13, 12, 11]
    );
    assert_eq!(
        only(with(&|f| f.sort = TradeSort::PctChange))[..2],
        [11, 12],
        "22% before 10%; the rest follow"
    );
    // Paging keeps the total; a window outside the filings is empty.
    let page = oe_store::insider_trades(
        &mut s.client,
        &with(&|f| {
            f.limit = 2;
            f.offset = 4
        }),
    )
    .unwrap();
    assert_eq!((page.total, page.rows.len()), (5, 1));
    // A page past the end still reports the total.
    let past = oe_store::insider_trades(
        &mut s.client,
        &with(&|f| {
            f.limit = 50;
            f.offset = 500
        }),
    )
    .unwrap();
    assert_eq!((past.total, past.rows.len()), (5, 0));
    assert_eq!(
        oe_store::insider_trades(
            &mut s.client,
            &with(&|f| f.since = Some("2026-02-01".into()))
        )
        .unwrap()
        .total,
        0
    );
    // The filing day is the US Eastern date: until the day before cuts it off.
    assert_eq!(
        oe_store::insider_trades(
            &mut s.client,
            &with(&|f| f.until = Some("2026-01-11".into()))
        )
        .unwrap()
        .total,
        1
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn insider_trades_far_from_the_companys_own_prices_or_too_big_to_check_are_suspect() {
    use oe_store::InsiderTradeFilter;
    let mut s = Scratch::new("insider_price");
    migrate(&mut s.client).unwrap();
    // (n, day, issuer, owner, shares, price)
    let trades: [(u32, &str, i64, i64, i64, i64); 8] = [
        (1, "2026-01-05", 200, 21, 1000, 10),
        (2, "2026-01-06", 200, 22, 1000, 11),
        (3, "2026-01-07", 200, 23, 1000, 9),
        // $50 M at $500 a share against a median of $10: price far from the company.
        (4, "2026-01-20", 200, 24, 100_000, 500),
        // $12 M at $12: fine.
        (5, "2026-01-21", 200, 25, 1_000_000, 12),
        // $2 B, a company with no history and no share count: unverifiable.
        (6, "2026-01-22", 300, 26, 100_000_000, 20),
        // $20 M at $2: 100,000 other rows are not there, but only two prices exist.
        (7, "2026-01-23", 400, 27, 10_000_000, 2),
        (8, "2026-01-24", 400, 28, 1000, 2),
    ];
    for (n, day, issuer, owner, shares, price) in trades {
        let acc = format!("0000000002-26-00000{n}");
        s.client
            .batch_execute(&format!(
                "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
                 VALUES ('{acc}', '4', 1, '{day}T15:00:00Z', 'invented', 'x');
                 INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker)
                 VALUES ('{acc}', {issuer}, 'Co {issuer}', 'C{issuer}');
                 INSERT INTO filing_owner (accession, position, owner_cik) VALUES ('{acc}', 0, {owner});
                 INSERT INTO insider_transaction (id, accession, row_in_filing, issuer_cik, owner_cik,
                        is_derivative, transaction_date, known_at, code, shares, price_per_share,
                        acquired_disposed, shares_after, direct_indirect)
                 VALUES ({n}, '{acc}', 1, {issuer}, {owner}, false, '{day}', '{day}T15:00:00Z', 'P',
                         {shares}, {price}, 'A', {shares} * 2, 'D');"
            ))
            .unwrap();
    }
    // A joint trade: two filings (one per owner) list the same two owners and the same
    // $3 M trade; one row. Issuer 700, owner 32 is its CFO.
    for (n, owner) in [(20, 31), (21, 32)] {
        let acc = format!("0000000002-26-0000{n}");
        s.client
            .batch_execute(&format!(
                "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
                 VALUES ('{acc}', '4', 1, '2026-01-26T15:00:00Z', 'invented', 'x');
                 INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker)
                 VALUES ('{acc}', 700, 'Joint Co', 'JNT');
                 INSERT INTO filing_owner (accession, position, owner_cik) VALUES ('{acc}', 0, {owner}), ('{acc}', 1, {});
                 INSERT INTO filing_owner_role (accession, position, owner_cik, owner_name, is_director,
                        is_officer, is_ten_percent_owner, is_other, officer_title)
                 VALUES ('{acc}', 0, 31, 'Joint Director', true, false, false, false, NULL),
                        ('{acc}', 1, 32, 'Joint Cfo', false, true, false, false, 'Chief Financial Officer');
                 INSERT INTO insider_transaction (id, accession, row_in_filing, issuer_cik, owner_cik,
                        is_derivative, transaction_date, known_at, code, shares, price_per_share,
                        acquired_disposed, shares_after, direct_indirect)
                 VALUES ({n}0, '{acc}', 0, 700, {owner}, false, '2026-01-25', '2026-01-26T15:00:00Z', 'P',
                         300000, 10, 'A', 900000, 'D');",
                if owner == 31 { 32 } else { 31 }
            ))
            .unwrap();
    }
    // Market check: issuer 800's verified series closes at $10; $20 M at $100 a share is far from it,
    // $20 M at $11 (issuer 900, close $10) is not. A mismatched series (issuer 950) is used only from $100 M.
    s.client
        .batch_execute(
            "INSERT INTO price_daily (symbol, day, close, n) VALUES
                 ('m800.us', '2026-01-26', 10, 1), ('m900.us', '2026-01-26', 10, 1), ('m950.us', '2026-01-26', 10, 1);
             INSERT INTO issuer_price_series (issuer_cik, symbol, compared, median_gap, status) VALUES
                 (800, 'm800.us', 5, 0.01, 'ok'), (900, 'm900.us', 5, 0.01, 'ok'), (950, 'm950.us', 5, 0.9, 'mismatch');",
        )
        .unwrap();
    for (n, issuer, owner, shares, price) in [
        (30, 800, 51, 200_000, 100),
        (31, 900, 52, 1_818_000, 11),
        (32, 950, 53, 199_000, 100),
        (33, 950, 54, 2_000_000, 100),
    ] {
        let acc = format!("0000000002-26-0000{n}");
        s.client
            .batch_execute(&format!(
                "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256)
                 VALUES ('{acc}', '4', 1, '2026-01-27T15:00:00Z', 'invented', 'x');
                 INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker)
                 VALUES ('{acc}', {issuer}, 'Co {issuer}', 'C{issuer}');
                 INSERT INTO filing_owner (accession, position, owner_cik) VALUES ('{acc}', 0, {owner});
                 INSERT INTO insider_transaction (id, accession, row_in_filing, issuer_cik, owner_cik,
                        is_derivative, transaction_date, known_at, code, shares, price_per_share,
                        acquired_disposed, shares_after, direct_indirect)
                 VALUES ({n}0, '{acc}', 0, {issuer}, {owner}, false, '2026-01-26', '2026-01-27T15:00:00Z', 'P',
                         {shares}, {price}, 'A', {shares} * 2, 'D');"
            ))
            .unwrap();
    }
    let page = oe_store::insider_trades(
        &mut s.client,
        &InsiderTradeFilter {
            since: Some("2026-01-01".into()),
            limit: 50,
            ..Default::default()
        },
    )
    .unwrap();
    let reason = |owner: i64| {
        page.rows
            .iter()
            .find(|t| t.owner_cik == owner)
            .map(|t| t.suspect_reason.clone())
            .unwrap()
    };
    assert_eq!(reason(24).as_deref(), Some("price_far_from_company"));
    assert_eq!(reason(25), None);
    assert_eq!(reason(26).as_deref(), Some("unverifiable_size"));
    assert_eq!(
        reason(27),
        None,
        "$20 M with fewer than 3 prices is not over $1 B"
    );
    assert_eq!(reason(21), None);
    // Suspect rows keep their value but rank after every row with one.
    assert_eq!(page.rows[0].owner_cik, 27);
    assert!(page.rows[page.rows.len() - 2..].iter().all(|t| t.suspect));
    let market = |owner: i64| {
        page.rows
            .iter()
            .find(|t| t.owner_cik == owner)
            .map(|t| t.suspect_reason.clone())
            .unwrap()
    };
    assert_eq!(market(51).as_deref(), Some("price_far_from_market"));
    assert_eq!(market(52), None);
    assert_eq!(
        market(53),
        None,
        "a mismatched series is not used under $100 M"
    );
    assert_eq!(market(54).as_deref(), Some("price_far_from_market"));
    // The joint trade is one row with both owners; any owner's role matches the filter.
    let joint: Vec<_> = page.rows.iter().filter(|t| t.issuer_cik == 700).collect();
    assert_eq!(joint.len(), 1, "{joint:?}");
    assert_eq!(joint[0].accession, "0000000002-26-000020");
    assert_eq!(
        joint[0].owners.iter().map(|o| o.cik).collect::<Vec<_>>(),
        vec![31, 32]
    );
    assert_eq!(joint[0].owners[1].name, "Joint Cfo");
    assert_eq!(joint[0].shares, 300_000.0);
    let cfo = oe_store::insider_trades(
        &mut s.client,
        &InsiderTradeFilter {
            since: Some("2026-01-01".into()),
            roles: vec![oe_store::RoleGroup::Cfo],
            limit: 50,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(cfo.rows.len(), 1);
    assert_eq!(cfo.rows[0].issuer_cik, 700);
    let big = oe_store::insider_trades(
        &mut s.client,
        &InsiderTradeFilter {
            since: Some("2026-01-01".into()),
            min_value: Some(1e7),
            limit: 50,
            ..Default::default()
        },
    )
    .unwrap();
    let owners: Vec<_> = big.rows.iter().map(|t| t.owner_cik).collect();
    assert_eq!(
        owners,
        vec![27, 52, 53, 25],
        "suspect rows pass no dollar filter"
    );
    s.finish();
}

/// The company page's context reads only what is stored for that company:
/// same-SIC peers (not itself, not another code), first-filed financials,
/// the status badge, 8-K items of the last three years with plain names, and
/// the company-level lists with their totals.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn company_context_collects_industry_financials_status_and_lists() {
    let mut s = Scratch::new("company_context");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    c.batch_execute(
        "INSERT INTO issuer_sic (cik, sic, sic_description, fetched_on) VALUES
            (500, '3571', 'Electronic Computers', current_date),
            (501, '3571', 'Electronic Computers', current_date),
            (502, '3571', 'Electronic Computers', current_date),
            (503, '2834', 'Pharmaceutical Preparations', current_date);
         INSERT INTO issuer_directory (cik, name, ticker, source) VALUES
            (500, 'Main Corp', 'MAIN', 'sec_list'), (501, 'Peer One', 'PONE', 'sec_list'),
            (502, 'Peer Two', NULL, 'sec_list'), (503, 'Other Industry', 'OTHR', 'sec_list');
         INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession) VALUES
            (501, '2026-06-30', 5000, '2026-07-30', 'dei:EntityCommonStockSharesOutstanding', '0000000501-26-000001'),
            (502, '2026-06-30', 9000, '2026-07-30', 'dei:EntityCommonStockSharesOutstanding', '0000000502-26-000001'),
            (500, '2026-06-30', 100, '2026-07-30', 'dei:EntityCommonStockSharesOutstanding', '0000000500-26-000001');
         INSERT INTO financial_fact (cik, concept, period_start, period_end, filed, value, accession) VALUES
            (500, 'NetIncomeLoss', current_date - 800, current_date - 435, current_date - 400, 2000, '0000000500-25-000001'),
            (500, 'Revenues', current_date - 800, current_date - 435, current_date - 400, 9000, '0000000500-25-000001'),
            (500, 'Assets', '', current_date - 435, current_date - 400, 50000, '0000000500-25-000001'),
            (500, 'Assets', '', current_date - 70, current_date - 40, 60000, '0000000500-26-000002');
         INSERT INTO delisting (issuer_cik, known_on, form, accession, item) VALUES
            (500, current_date - 900, '25', '0000000500-23-000009', ''),
            (500, current_date - 900, '8-K', '0000000500-23-000010', '3.01');
         INSERT INTO issuer_filing_item (issuer_cik, known_on, form, accession, item) VALUES
            (500, current_date - 10, '8-K', '0000000500-26-000011', '2.02'),
            (500, current_date - 10, '8-K', '0000000500-26-000011', '9.01'),
            (500, current_date - 20, '8-K/A', '0000000500-26-000010', '5.02'),
            (500, current_date - 30, 'NT 10-Q', '0000000500-26-000009', ''),
            (500, current_date - 1500, '8-K', '0000000500-21-000001', '1.01');
         INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256) VALUES
            ('0000000900-26-000001', 'DFAN14A', 900, now() - interval '5 days', 'u', 'x'),
            ('0000000800-26-000001', '144', 800, now() - interval '4 days', 'u', 'x'),
            ('0000000500-26-000003', '10-Q', 500, now() - interval '3 days', 'u', 'x');
         INSERT INTO contest_filing (accession, form, subject_cik, subject_name)
            VALUES ('0000000900-26-000001', 'DFAN14A', 500, 'Main Corp');
         INSERT INTO contest_filer (accession, position, cik, name)
            VALUES ('0000000900-26-000001', 0, 900, 'Activist LP');
         INSERT INTO form144_notice (accession, issuer_cik, issuer_name, seller_name, relationships,
                                     notice_date, plan_adoption_dates)
            VALUES ('0000000800-26-000001', 500, 'Main Corp', 'Jane Seller', '{Officer}', current_date - 4, '{}');
         INSERT INTO form144_security (accession, position, class_title, units, aggregate_market_value) VALUES
            ('0000000800-26-000001', 0, 'Common', 100, 5000), ('0000000800-26-000001', 1, 'Preferred', 10, 700);
         INSERT INTO trading_arrangement (accession, position, registrant_cik, report_type, period_end, person,
                                          title, rule_10b5_1_adopted, rule_10b5_1_terminated, non_rule_adopted,
                                          non_rule_terminated, adoption_date)
            VALUES ('0000000500-26-000003', 0, 500, '10-Q', current_date - 40, 'Jane Seller', 'CEO',
                    true, false, false, false, current_date - 60);",
    )
    .unwrap();

    let x = oe_store::company_context(c, 500).unwrap();
    let ind = x.industry.as_ref().unwrap();
    assert_eq!((ind.sic.as_str(), ind.division.as_str()), ("3571", "D"));
    // Peers: the other two with the same code, the bigger share count first
    // (no 13F data loaded); never itself or the other code.
    assert_eq!(x.peers_basis, "shares");
    assert_eq!(x.peers_total, 2);
    let peer_ciks: Vec<i64> = x.peers.iter().map(|p| p.cik).collect();
    assert_eq!(peer_ciks, vec![502, 501]);

    let net = x
        .financials
        .metrics
        .iter()
        .find(|m| m.key == "net_income")
        .unwrap();
    assert_eq!(net.annual.as_ref().unwrap().value, 2000.0);
    let rev = x
        .financials
        .metrics
        .iter()
        .find(|m| m.key == "revenue")
        .unwrap();
    assert_eq!(rev.latest.as_ref().unwrap().concept, "Revenues");
    let assets = x
        .financials
        .metrics
        .iter()
        .find(|m| m.key == "total_assets")
        .unwrap();
    assert_eq!(assets.latest.as_ref().unwrap().value, 60000.0);
    assert_eq!(assets.annual.as_ref().unwrap().value, 50000.0);
    assert!(x
        .financials
        .metrics
        .iter()
        .find(|m| m.key == "cash")
        .unwrap()
        .latest
        .is_none());
    assert_eq!(
        x.financials.shares_outstanding.as_ref().unwrap().shares,
        100.0
    );

    // Status: both rows, but a badge only if the company went quiet. It filed
    // 8-Ks long after the Form 25, so there is none.
    assert_eq!(x.status.len(), 2);
    assert!(x.badge.is_none());

    // 8-K: two filings in three years (the 2021 one and the late-filing
    // notice are out), items named in plain words.
    assert_eq!(x.eight_k_total, 2);
    assert_eq!(x.eight_k[0].form, "8-K");
    assert_eq!(x.eight_k[0].items.len(), 2);
    assert_eq!(x.eight_k[0].items[0].name, "Reported results (earnings)");
    assert_eq!(x.eight_k[1].form, "8-K/A");

    assert_eq!(
        (x.contests_total, x.contests[0].filers.clone()),
        (1, vec!["Activist LP".to_string()])
    );
    assert_eq!((x.form144_total, x.form144[0].classes.len()), (1, 2));
    assert_eq!(x.form144[0].classes[1].class_title, "Preferred");
    assert_eq!(
        (x.plans_total, x.plans[0].rule_10b5_1, x.plans[0].adopted),
        (1, true, true)
    );

    // A company with nothing stored: empty lists, no error.
    let none = oe_store::company_context(c, 999).unwrap();
    assert!(none.industry.is_none() && none.eight_k.is_empty() && none.plans_total == 0);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn form_d_loads_once_supersedes_by_file_number_and_links_exact_names_only() {
    let mut s = Scratch::new("formd");
    migrate(&mut s.client).unwrap();
    load_batch(&mut s.client, &real_fixtures()).unwrap();
    // A real insider of a real fixture issuer: the Form D names them as officer.
    let row = s
        .client
        .query_one(
            "SELECT o.issuer_cik, r.owner_name FROM filing_owner_role r
             JOIN ownership_filing o USING (accession)
             WHERE r.owner_name ~ '^[A-Za-z]+ [A-Za-z]+$' ORDER BY r.accession LIMIT 1",
            &[],
        )
        .unwrap();
    let (cik, owner): (i64, String) = (row.get(0), row.get(1));
    let (last, first) = owner.split_once(' ').unwrap();
    let person = format!("{first} {last}");

    let sub = "ACCESSIONNUMBER\tFILE_NUM\tFILING_DATE\tSUBMISSIONTYPE\tTESTORLIVE\n\
        0000000001-26-000001\t021-900001\t01-SEP-2026\tD\tLIVE\n\
        0000000002-26-000002\t021-900001\t01-OCT-2026\tD/A\tLIVE\n\
        0000000003-26-000003\t021-900002\t05-OCT-2026\tD\tLIVE\n";
    let issuer = |acc: &str| {
        format!(
            "{acc}\tYES\t101\t{cik:010}\tPrivate Raise Co\t1 Hidden St\tTown\tNY\t10001\t555-0100\tDELAWARE\tCorporation\t\t2020\n"
        )
    };
    let issuers = format!(
        "ACCESSIONNUMBER\tIS_PRIMARYISSUER_FLAG\tISSUER_SEQ_KEY\tCIK\tENTITYNAME\tSTREET1\tCITY\tSTATEORCOUNTRY\tZIPCODE\tISSUERPHONENUMBER\tJURISDICTIONOFINC\tENTITYTYPE\tENTITYTYPEOTHERDESC\tYEAROFINC_VALUE_ENTERED\n{}{}{}",
        issuer("0000000001-26-000001"),
        issuer("0000000002-26-000002"),
        issuer("0000000003-26-000003")
    );
    let offering = "ACCESSIONNUMBER\tINDUSTRYGROUPTYPE\tFEDERALEXEMPTIONS_ITEMS_LIST\tISAMENDMENT\tPREVIOUSACCESSIONNUMBER\tSALE_DATE\tYETTOOCCUR\tMORETHANONEYEAR\tMINIMUMINVESTMENTACCEPTED\tTOTALOFFERINGAMOUNT\tTOTALAMOUNTSOLD\tTOTALREMAINING\tTOTALNUMBERALREADYINVESTED\n\
        0000000001-26-000001\tOther\t06b\tfalse\t\t2026-08-15\tfalse\ttrue\t10000\t5000000\t1000000\t4000000\t5\n\
        0000000002-26-000002\tOther\t06b\ttrue\t0000000001-26-000001\t2026-08-15\tfalse\ttrue\t10000\t5000000\t3000000\t2000000\t9\n\
        0000000003-26-000003\tOther\t06c\tfalse\t\t2026-10-01\tfalse\tfalse\t0\tIndefinite\t100\tIndefinite\t1\n";
    let persons = format!(
        "ACCESSIONNUMBER\tRELATEDPERSON_SEQ_KEY\tFIRSTNAME\tMIDDLENAME\tLASTNAME\tSTREET1\tCITY\tZIPCODE\tRELATIONSHIP_1\tRELATIONSHIP_2\tRELATIONSHIP_3\tRELATIONSHIPCLARIFICATION\n\
        0000000001-26-000001\t101\t{first}\t\t{last}\t9 Home Rd\tTown\t10001\tExecutive Officer\t\t\t\n\
        0000000001-26-000001\t102\tNobody\t\tKnown\t9 Home Rd\tTown\t10001\tPromoter\t\t\t\n\
        0000000002-26-000002\t101\t{first}\t\t{last}\t9 Home Rd\tTown\t10001\tExecutive Officer\tDirector\t\tChair\n\
        0000000003-26-000003\t101\t{first}\t\t{last}\t9 Home Rd\tTown\t10001\tDirector\t\t\t\n"
    );
    let read = oe_bulk::form_d::read_tables(sub, &issuers, offering, &persons).unwrap();
    assert_eq!(read.filings.len(), 3);
    let one = oe_store::load_form_d_data_set(&mut s.client, "2026q3", "file:x", &read).unwrap();
    assert_eq!(
        (one.filings, one.related_persons, one.already_loaded),
        (3, 4, 0)
    );
    // The same data set again writes nothing.
    let two = oe_store::load_form_d_data_set(&mut s.client, "2026q3", "file:x", &read).unwrap();
    assert_eq!(
        (two.filings, two.related_persons, two.already_loaded),
        (0, 0, 3)
    );
    let n: i64 = s
        .client
        .query_one("SELECT count(*) FROM form_d_filing", &[])
        .unwrap()
        .get(0);
    assert_eq!(n, 3);
    let logged: i32 = s
        .client
        .query_one(
            "SELECT filings FROM form_d_data_set WHERE name = '2026q3'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(logged, 3, "a repeat load does not inflate the log");

    // Append-only; and no address, phone or street column anywhere.
    assert!(s
        .client
        .batch_execute("UPDATE form_d_filing SET issuer_name = 'x'")
        .is_err());
    assert!(s
        .client
        .batch_execute("DELETE FROM form_d_related_person")
        .is_err());
    let bad: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = current_schema() AND table_name LIKE 'form_d_%'
               AND column_name ~ '(street|city|zip|address|phone|state|signature|recipient)'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(bad, 0);

    // The offering as last stated: the amendment replaces the Form D, which
    // stays in the table and in the statement count; as of before the
    // amendment the first statement stands.
    let now = oe_store::company_private_raises(&mut s.client, cik, None).unwrap();
    assert_eq!(now.offerings_total, 2);
    let amended = now
        .offerings
        .iter()
        .find(|o| o.file_number.as_deref() == Some("021-900001"))
        .unwrap();
    assert_eq!(
        (
            amended.accession.as_str(),
            amended.statements,
            amended.amount_sold,
            amended.investors
        ),
        ("0000000002-26-000002", 2, Some(3_000_000.0), Some(9))
    );
    assert_eq!(amended.first_filed_on, "2026-09-01");
    let indefinite = now
        .offerings
        .iter()
        .find(|o| o.total_offering_indefinite)
        .unwrap();
    assert_eq!(indefinite.total_offering, None);
    assert_eq!(now.years.len(), 1);
    assert_eq!(
        (
            now.years[0].year,
            now.years[0].offerings,
            now.years[0].amount_sold,
            now.years[0].amount_offered
        ),
        (2026, 2, 3_000_100.0, 5_000_000.0)
    );
    let before = oe_store::company_private_raises(&mut s.client, cik, Some("2026-09-15")).unwrap();
    assert_eq!(before.offerings_total, 1);
    assert_eq!(before.offerings[0].amount_sold, Some(1_000_000.0));
    assert_eq!(before.offerings[0].statements, 1);
    let empty = oe_store::company_private_raises(&mut s.client, cik, Some("2026-08-01")).unwrap();
    assert_eq!(empty.offerings_total, 0);

    // The registry ties the exact name at that issuer to the insider, and only
    // that name.
    oe_store::build_people_index(&mut s.client, &Default::default()).unwrap();
    oe_store::build_registry(&mut s.client, &[]).unwrap();
    let linked: Vec<(String, String, String)> = s
        .client
        .query(
            "SELECT i.identity_key, l.rule_id, l.tier::text FROM identity i
             JOIN investor_link l USING (identity_key) WHERE i.identity_key LIKE 'fd:%'",
            &[],
        )
        .unwrap()
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    assert_eq!(linked.len(), 1, "{linked:?}");
    assert_eq!(linked[0].1, "registry.form_d_related@1");
    assert_eq!(linked[0].2, "B");
    assert!(linked[0].0.starts_with(&format!("fd:{cik}:")));
    let now = oe_store::company_private_raises(&mut s.client, cik, None).unwrap();
    let who = &amended_related(&now, "021-900001");
    assert!(who
        .iter()
        .any(|r| r.investor_id.is_some() && r.name == person));
    assert!(who
        .iter()
        .all(|r| r.name == person || r.investor_id.is_none()));
    let roles = oe_store::investor_form_d(
        &mut s.client,
        &format!("cik:{}", {
            let id = who.iter().find_map(|r| r.investor_id.clone()).unwrap();
            id.strip_prefix("inv:cik:").unwrap().to_string()
        }),
    )
    .unwrap();
    assert_eq!(roles.total, 2, "one row per offering, not per amendment");
    assert!(roles
        .roles
        .iter()
        .all(|r| r.issuer_cik == cik && r.url.contains("/Archives/edgar/data/")));
    assert_eq!(roles.roles[0].accession, "0000000003-26-000003");
    assert_eq!(roles.roles[1].accession, "0000000002-26-000002");
    assert_eq!(
        roles.roles[1].relationships,
        ["Executive Officer", "Director"]
    );
    // An unknown investor: nothing, no error.
    let none = oe_store::investor_form_d(&mut s.client, "cik:1").unwrap();
    assert_eq!(none.total, 0);
    s.finish();
}

fn amended_related(
    p: &oe_store::PrivateRaises,
    file_number: &str,
) -> Vec<oe_store::RelatedPersonOut> {
    p.offerings
        .iter()
        .find(|o| o.file_number.as_deref() == Some(file_number))
        .unwrap()
        .related
        .clone()
}

/// The network page: every kind of edge from invented rows, the windows, the
/// caps, the board interlocks, and the rule that a name the registry did not
/// accept (no identity) never becomes an edge.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn network_edges_windows_caps_and_interlocks() {
    use oe_store::{Center, Limits};
    let mut s = Scratch::new("network");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    c.batch_execute(
        "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, source_url, raw_sha256) VALUES
           ('r-ann-alpha', '4', 10, '2026-06-01T12:00:00-04:00', 'u', 'a1'),
           ('r-ann-beta', '4', 10, '2026-07-01T12:00:00-04:00', 'u', 'a2'),
           ('r-ann-gamma', '4', 10, '2022-01-01T12:00:00-05:00', 'u', 'a3'),
           ('r-bob-beta', '4', 40, '2026-05-01T12:00:00-04:00', 'u', 'a4'),
           ('r-bob-alpha', '4', 40, '2026-05-02T12:00:00-04:00', 'u', 'a5'),
           ('r-carol-alpha', '4', 50, '2025-01-01T12:00:00-05:00', 'u', 'a6'),
           ('r-nobody-alpha', '4', 60, '2026-05-02T12:00:00-04:00', 'u', 'a7'),
           ('g-big', 'SCHEDULE 13D', 20, '2026-03-01T12:00:00-05:00', 'u', 'b1'),
           ('g-child', 'SCHEDULE 13G/A', 30, '2026-03-02T12:00:00-05:00', 'u', 'b2'),
           ('d-alpha', 'D', 500, '2026-01-10T12:00:00-05:00', 'u', 'b3');
         INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker) VALUES
           ('r-ann-alpha', 500, 'Alpha Corp', 'ALPH'), ('r-ann-beta', 600, 'Beta Corp', 'BETA'),
           ('r-ann-gamma', 700, 'Gamma Corp', 'GAMA'), ('r-bob-beta', 600, 'Beta Corp', 'BETA'),
           ('r-bob-alpha', 500, 'Alpha Corp', 'ALPH'), ('r-carol-alpha', 500, 'Alpha Corp', 'ALPH'),
           ('r-nobody-alpha', 500, 'Alpha Corp', 'ALPH');
         INSERT INTO filing_owner_role (accession, position, owner_cik, owner_name, is_director, is_officer,
                                        is_ten_percent_owner, is_other, officer_title) VALUES
           ('r-ann-alpha', 0, 10, 'Person Ann', true, true, false, false, 'CEO'),
           ('r-ann-beta', 0, 10, 'Person Ann', true, false, false, false, NULL),
           ('r-ann-gamma', 0, 10, 'Person Ann', true, false, false, false, NULL),
           ('r-bob-beta', 0, 40, 'Bob', true, false, false, false, NULL),
           ('r-bob-alpha', 0, 40, 'Bob', false, false, true, false, NULL),
           ('r-carol-alpha', 0, 50, 'Carol', true, false, false, false, NULL),
           ('r-nobody-alpha', 0, 60, 'Nobody Known', true, false, false, false, NULL);
         INSERT INTO issuer_directory (cik, name, ticker, source) VALUES
           (500, 'Alpha Corp', 'ALPH', 'forms345'), (600, 'Beta Corp', 'BETA', 'forms345'),
           (700, 'Gamma Corp', 'GAMA', 'forms345');
         INSERT INTO investor (investor_id, anchor, kind, kind_by, display_name, filings, built_by) VALUES
           ('inv:cik:10', 'cik:10', 'person', 'insider_default', 'Ann Person', 3, 't'),
           ('inv:cik:40', 'cik:40', 'person', 'insider_default', 'Bob Builder', 2, 't'),
           ('inv:cik:50', 'cik:50', 'person', 'insider_default', 'Carol Old', 1, 't'),
           ('inv:cik:20', 'cik:20', 'organisation', '13f_manager', 'Big Fund', 1, 't'),
           ('inv:cik:30', 'cik:30', 'organisation', '13f_manager', 'Child Fund', 1, 't'),
           ('inv:bioguide:X1', 'bioguide:X1', 'person', 'official', 'Rep Smith', 1, 't');
         INSERT INTO identity (identity_key, investor_id, kinds) VALUES
           ('cik:10', 'inv:cik:10', 'cik'), ('cik:40', 'inv:cik:40', 'cik'), ('cik:50', 'inv:cik:50', 'cik'),
           ('cik:20', 'inv:cik:20', 'cik'), ('cik:30', 'inv:cik:30', 'cik'),
           ('bioguide:X1', 'inv:bioguide:X1', 'bioguide'),
           ('fd:500:ANN PERSON', 'inv:cik:10', 'fd');
         INSERT INTO investor_relationship (from_investor, to_investor, kind, rule_id, tier, evidence_accession, filings, first_on, last_on, parent) VALUES
           ('inv:cik:20', 'inv:cik:30', 'reports_for', 'registry.f13_included_manager@1', 'B', 'g-big', 3, '2025-01-01', '2026-03-01', 'inv:cik:20'),
           ('inv:cik:20', 'inv:cik:30', 'reports_for', 'registry.f13_notice@1', 'B', 'g-child', 2, '2025-01-01', '2026-03-02', 'inv:cik:30'),
           ('inv:cik:10', 'inv:cik:40', 'joint_filer', 'registry.joint_filer@1', 'B', 'r-bob-beta', 1, '2026-05-01', '2026-05-01', NULL);
         INSERT INTO f13_period (period, managers, positions, value_usd) VALUES ('2026-09-30', 1, 2, 1e10);
         INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title, put_call,
                                   share_type, shares, value_usd, filed_on, accession) VALUES
           (20, '2026-09-30', 'k1', 500, 'ALPHA CORP', 'COM', NULL, 'SH', 100000, 5e9, '2026-11-10', 'f13-big'),
           (20, '2026-09-30', 'k2', 600, 'BETA CORP', 'COM', NULL, 'SH', 10, 1e5, '2026-11-10', 'f13-big'),
           (20, '2026-09-30', 'k3', 600, 'BETA CORP', 'COM', 'Call', 'SH', 99999999, 9e9, '2026-11-10', 'f13-big');
         INSERT INTO issuer_shares (issuer_cik, period, shares, as_of, concept, accession) VALUES
           (500, '2026-09-30', 1000000, '2026-09-30', 'dei:x', 'x');
         INSERT INTO schedule13_filing (accession, submission_type, schedule, issuer_cik, issuer_name, class_title, rules) VALUES
           ('g-big', 'SCHEDULE 13D', 'D', 500, 'Alpha Corp', 'COM', '{}'),
           ('g-child', 'SCHEDULE 13G/A', 'G', 500, 'Alpha Corp', 'COM', '{}');
         INSERT INTO schedule13_person (accession, position, name, cik, percent_of_class) VALUES
           ('g-big', 0, 'Big Fund', 20, 6.0), ('g-child', 0, 'Child Fund', 30, 3.0);
         INSERT INTO form_d_data_set (name, url, filings, related_persons, test_filings, bad_filings)
           VALUES ('t', 'u', 1, 2, 0, 0);
         INSERT INTO form_d_filing (accession, filed_on, submission_type, issuer_cik, issuer_name, data_set) VALUES
           ('d-alpha', '2026-01-10', 'D', 500, 'Alpha Corp', 't');
         INSERT INTO form_d_related_person (accession, seq, name, relationships) VALUES
           ('d-alpha', 1, 'Ann Person', ARRAY['Executive Officer']),
           ('d-alpha', 2, 'Unknown Person', ARRAY['Director']);
         INSERT INTO official (bioguide_id, first_name, last_name) VALUES ('X1', 'Rep', 'Smith');
         INSERT INTO house_report (doc_id, year, filing_type, prefix, last_name, first_name, suffix, state_district, scanned, source_url)
           VALUES ('20000001', 2026, 'P', '', 'Smith', 'Rep', '', 'TX01', false, 'https://disclosures-clerk.house.gov/x.pdf');
         INSERT INTO house_report_link (doc_id, bioguide_id, basis) VALUES ('20000001', 'X1', 'test');
         INSERT INTO house_transaction (doc_id, line_no, owner, asset, ticker, tx_type, tx_date, amount, issuer_cik) VALUES
           ('20000001', 1, NULL, 'Alpha Corp', 'ALPH', 'P', '2026-04-01', '$1,001 - $15,000', 500),
           ('20000001', 2, 'SP', 'Alpha Corp', 'ALPH', 'S', '2026-05-01', '$1,001 - $15,000', 500);",
    )
    .unwrap();
    let day = "2026-12-20";
    let lim = Limits::for_depth(1);
    let kinds = |n: &oe_store::Network| -> Vec<(String, String, String)> {
        let mut v: Vec<_> = n
            .edges
            .iter()
            .map(|e| (e.from.clone(), e.to.clone(), e.kind.clone()))
            .collect();
        v.sort();
        v
    };

    // A person: officer and Form D at Alpha, director at Beta; Gamma (2022) only all-time.
    let ann = oe_store::neighbourhood(
        c,
        &Center::Investor("inv:cik:10".into()),
        1,
        false,
        day,
        &lim,
    )
    .unwrap()
    .unwrap();
    let k = kinds(&ann);
    assert!(
        k.contains(&("inv:cik:10".into(), "co:500".into(), "officer".into())),
        "{k:?}"
    );
    assert!(k.contains(&(
        "inv:cik:10".into(),
        "co:500".into(),
        "form_d_related".into()
    )));
    assert!(k.contains(&("inv:cik:10".into(), "co:600".into(), "director".into())));
    assert!(k.contains(&(
        "inv:cik:10".into(),
        "inv:cik:40".into(),
        "relationship:joint_filer".into()
    )));
    assert!(
        !k.iter().any(|e| e.1 == "co:700"),
        "outside the 3-year window"
    );
    let officer = ann.edges.iter().find(|e| e.kind == "officer").unwrap();
    assert_eq!(officer.label, "CEO, Director");
    assert_eq!(officer.accession.as_deref(), Some("r-ann-alpha"));
    assert!(officer
        .url
        .as_deref()
        .unwrap()
        .contains("/Archives/edgar/data/10/"));
    assert!(officer.why.contains("Form 4"));
    let all = oe_store::neighbourhood(
        c,
        &Center::Investor("inv:cik:10".into()),
        1,
        true,
        day,
        &lim,
    )
    .unwrap()
    .unwrap();
    assert!(
        kinds(&all).iter().any(|e| e.1 == "co:700"),
        "all_time lifts the window"
    );
    // Depth 1 does not expand neighbours; the centre is expanded.
    assert_eq!(ann.nodes[0].id, "inv:cik:10");
    assert_eq!(ann.nodes[0].more, Some(0));
    assert!(ann
        .nodes
        .iter()
        .filter(|n| n.depth == 1)
        .all(|n| n.more.is_none()));

    // A company: every kind of edge, exits left out, unmatched names left out.
    let alpha = oe_store::neighbourhood(c, &Center::Company(500), 1, false, day, &lim)
        .unwrap()
        .unwrap();
    let k = kinds(&alpha);
    for want in [
        ("inv:cik:10", "co:500", "officer"),
        ("inv:cik:40", "co:500", "ten_percent"),
        ("inv:cik:20", "co:500", "holds_13f"),
        ("inv:cik:20", "co:500", "holds_13dg"),
        ("inv:bioguide:X1", "co:500", "congress_trade"),
        ("inv:cik:10", "co:500", "form_d_related"),
        ("inv:cik:50", "co:500", "director"),
    ] {
        assert!(
            k.contains(&(want.0.into(), want.1.into(), want.2.into())),
            "missing {want:?} in {k:?}"
        );
    }
    assert!(
        !k.iter().any(|e| e.0 == "inv:cik:30"),
        "a 3% filing is an exit"
    );
    assert_eq!(
        alpha.nodes.iter().filter(|n| n.kind == "company").count(),
        1
    );
    assert!(
        alpha
            .nodes
            .iter()
            .all(|n| !n.label.contains("Nobody") && !n.label.contains("Unknown")),
        "people without a registry identity are never nodes"
    );
    let f13 = alpha.edges.iter().find(|e| e.kind == "holds_13f").unwrap();
    assert!(
        f13.label.contains("$5.0B") && f13.label.contains("10% of shares"),
        "{}",
        f13.label
    );
    assert!(f13.label.contains("2026-09"));
    let cong = alpha
        .edges
        .iter()
        .find(|e| e.kind == "congress_trade")
        .unwrap();
    assert!(
        cong.label.starts_with("2 trades (1 buy, 1 sale)"),
        "{}",
        cong.label
    );
    assert!(cong.why.contains("1 of them by a spouse"));
    assert_eq!(
        cong.url.as_deref(),
        Some("https://disclosures-clerk.house.gov/x.pdf")
    );
    // Roles older than 18 months stay but weigh half.
    let carol = alpha.edges.iter().find(|e| e.from == "inv:cik:50").unwrap();
    let ann_e = alpha.edges.iter().find(|e| e.kind == "officer").unwrap();
    assert!(carol.weight < ann_e.weight / 1.5 && carol.why.contains("may have ended"));
    let all = oe_store::neighbourhood(c, &Center::Company(500), 1, true, day, &lim)
        .unwrap()
        .unwrap();
    let exit = all
        .edges
        .iter()
        .find(|e| e.from == "inv:cik:30")
        .expect("exit kept all-time");
    assert!(exit.label.starts_with("exited"), "{}", exit.label);

    // Relationships: contradicting parents are drawn as a family, not directed.
    let big = oe_store::neighbourhood(
        c,
        &Center::Investor("inv:cik:20".into()),
        1,
        false,
        day,
        &lim,
    )
    .unwrap()
    .unwrap();
    let fam = big
        .edges
        .iter()
        .find(|e| e.kind == "relationship:reports_for")
        .unwrap();
    assert_eq!(fam.label, "13F family");
    assert!(fam.why.contains("do not agree"));
    assert!(fam.url.is_some(), "evidence url from the filing table");

    // Caps: two neighbours kept, the rest counted.
    let tiny = Limits {
        center: 2,
        hop: 1,
        max_nodes: 120,
    };
    let capped = oe_store::neighbourhood(c, &Center::Company(500), 1, false, day, &tiny)
        .unwrap()
        .unwrap();
    assert_eq!(capped.edges.len(), 2);
    assert!(capped.nodes[0].more.unwrap() >= alpha.edges.len() - 2);
    assert_eq!(capped.truncated, capped.nodes[0].more.unwrap());

    // Depth 2: from Ann through Beta to Bob; the node limit stops the second hop.
    let two = oe_store::neighbourhood(
        c,
        &Center::Investor("inv:cik:10".into()),
        2,
        false,
        day,
        &Limits::for_depth(2),
    )
    .unwrap()
    .unwrap();
    assert!(two
        .nodes
        .iter()
        .any(|n| n.id == "inv:cik:40" && n.depth == 1));
    assert!(
        two.nodes
            .iter()
            .any(|n| n.id == "inv:cik:20" && n.depth == 2),
        "Big Fund holds Alpha"
    );
    let few = Limits {
        center: 25,
        hop: 15,
        max_nodes: 4,
    };
    let limited = oe_store::neighbourhood(
        c,
        &Center::Investor("inv:cik:10".into()),
        2,
        false,
        day,
        &few,
    )
    .unwrap()
    .unwrap();
    assert!(limited.node_limit_hit);
    assert_eq!(
        limited.nodes.len(),
        4.max(limited.nodes.iter().filter(|n| n.depth < 2).count())
    );

    // Unknown centres.
    assert!(
        oe_store::neighbourhood(c, &Center::Company(9), 1, false, day, &lim)
            .unwrap()
            .is_none()
    );
    assert!(oe_store::neighbourhood(
        c,
        &Center::Investor("inv:cik:999".into()),
        1,
        false,
        day,
        &lim
    )
    .unwrap()
    .is_none());
    assert!(
        oe_store::neighbourhood(c, &Center::Company(500), 1, false, "2026-12-2'", &lim).is_err()
    );

    // Board interlocks: Ann sits at Alpha and Beta; Bob is a 10% owner at Alpha only;
    // Carol's last role report is over 18 months old.
    let il = oe_store::board_interlocks(c, 500, day).unwrap().unwrap();
    assert_eq!(
        il.board_people, 1,
        "only Ann is a current director or officer of Alpha"
    );
    assert_eq!(il.interlocks.len(), 1);
    assert_eq!(il.interlocks[0].cik, 600);
    assert_eq!(il.interlocks[0].people[0].name, "Ann Person");
    assert_eq!(il.interlocks[0].people[0].role_here, "CEO, Director");
    assert_eq!(il.interlocks[0].people[0].role_there, "Director");
    let beta = oe_store::board_interlocks(c, 600, day).unwrap().unwrap();
    assert_eq!(beta.board_people, 2);
    assert_eq!(beta.interlocks.len(), 1, "Bob is no director of Alpha");
    assert!(oe_store::board_interlocks(c, 9, day).unwrap().is_none());
    let leaders = oe_store::interlock_leaders(c, 10, day).unwrap();
    assert_eq!(leaders.multi_board_people, 1);
    assert_eq!(leaders.people[0].name, "Ann Person");
    assert_eq!(leaders.people[0].companies_total, 2);
    assert_eq!(leaders.companies.len(), 2);
    assert!(leaders
        .companies
        .iter()
        .all(|c| c.connected == 1 && c.shared_people == 1));
    s.finish();
}

/// The House rankings: a repeat in another report counts once (lines within
/// one report stay), whose account, committees of the latest snapshot only,
/// rows with no company left out and counted, open top bands, the ticker
/// list's company accepted or rejected by name, sectors that add up to the
/// companies, and a trade dated after its report left out.
#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn house_rankings_count_repeats_once_and_use_the_latest_committee_snapshot() {
    use oe_store::{RankOrder, RankSide, RankingFilter};
    let mut s = Scratch::new("houserank");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    c.batch_execute(
        "INSERT INTO official (bioguide_id, first_name, last_name, official_full) VALUES
           ('Z1', 'Zed', 'One', 'Zed One'), ('Z2', 'Zoe', 'Two', 'Zoe Two');
         INSERT INTO committee (committee_id, parent_id, chamber, name) VALUES
           ('HSAG', NULL, 'house', 'House Committee on Agriculture'),
           ('HSAG03', 'HSAG', 'house', 'Nutrition'),
           ('HSFA', NULL, 'house', 'House Committee on Foreign Affairs'),
           ('SSAG', NULL, 'senate', 'Senate Committee on Agriculture');
         INSERT INTO committee_membership (taken_on, committee_id, bioguide_id, rank, title, side) VALUES
           ('2026-01-01', 'HSFA', 'Z1', 1, NULL, 'majority'),
           ('2026-11-24', 'HSAG', 'Z1', 1, 'Chair', 'majority'),
           ('2026-11-24', 'HSAG03', 'Z1', 2, NULL, 'majority'),
           ('2026-11-24', 'HSFA', 'Z2', 3, NULL, 'minority');
         INSERT INTO house_report (doc_id, year, filing_type, prefix, last_name, first_name, suffix, state_district, filed_on, scanned, source_url) VALUES
           ('20000001', 2026, 'P', '', 'One', 'Zed', '', 'ZZ01', '2026-06-30', false, 'https://disclosures-clerk.house.gov/1.pdf'),
           ('20000002', 2026, 'P', '', 'One', 'Zed', '', 'ZZ01', '2026-07-30', false, 'https://disclosures-clerk.house.gov/2.pdf'),
           ('20000003', 2026, 'P', '', 'Two', 'Zoe', '', 'ZZ02', '2026-06-30', false, 'https://disclosures-clerk.house.gov/3.pdf');
         INSERT INTO house_report_link (doc_id, bioguide_id, basis) VALUES
           ('20000001', 'Z1', 't'), ('20000002', 'Z1', 't'), ('20000003', 'Z2', 't');
         INSERT INTO sec_company (cik, ticker, name) VALUES
           (900, 'XOM', 'ExxonMobil Holdings Corp'), (901, 'MDT', 'Medtronic plc'),
           (902, 'DUP', 'Dup One Inc'), (903, 'DUP', 'Dup Two Inc');
         INSERT INTO issuer_sic (cik, sic, sic_description, fetched_on) VALUES
           (100, '3571', 'Electronic computers', '2026-12-01'),
           (200, '6021', 'National commercial banks', '2026-12-01');
         INSERT INTO house_transaction (doc_id, line_no, owner, asset, ticker, tx_type, tx_date, amount, amount_min, amount_max, issuer_cik) VALUES
           -- the same spouse purchase twice in report 1 and once more in report 2
           ('20000001', 1, 'SP', 'Alpha Corp (ALPH) [ST]', 'ALPH', 'P', '2026-05-01', '$1,001 - $15,000', 1001, 15000, 100),
           ('20000001', 2, 'SP', 'Alpha Corp (ALPH) [ST]', 'ALPH', 'P', '2026-05-01', '$1,001 - $15,000', 1001, 15000, 100),
           ('20000002', 1, 'SP', 'Alpha Corp (ALPH) [ST]', 'ALPH', 'P', '2026-05-01', '$1,001 - $15,000', 1001, 15000, 100),
           -- the list's company, name fits; a reused ticker, name does not; an ambiguous ticker
           ('20000001', 3, NULL, 'Exxon Mobil Corporation (XOM) [ST]', 'XOM', 'P', '2026-05-02', '$1,001 - $15,000', 1001, 15000, NULL),
           ('20000001', 4, NULL, 'Mid Day Mining Ltd (MDT) [ST]', 'MDT', 'P', '2026-05-02', '$1,001 - $15,000', 1001, 15000, NULL),
           ('20000001', 5, NULL, 'Dup One Inc (DUP) [ST]', 'DUP', 'P', '2026-05-02', '$1,001 - $15,000', 1001, 15000, NULL),
           -- no company, after its report, an exchange
           ('20000001', 6, NULL, 'US Treasury Bond', NULL, 'P', '2026-05-02', '$1,001 - $15,000', 1001, 15000, NULL),
           ('20000001', 7, NULL, 'Alpha Corp (ALPH) [ST]', 'ALPH', 'S', '2026-07-15', '$1,001 - $15,000', 1001, 15000, 100),
           ('20000001', 8, NULL, 'Alpha Corp (ALPH) [ST]', 'ALPH', 'E', '2026-05-03', '$1,001 - $15,000', 1001, 15000, 100),
           -- the other member: own account, a sale, and an open top band
           ('20000003', 1, NULL, 'Alpha Corp (ALPH) [ST]', 'ALPH', 'P', '2026-05-04', '$15,001 - $50,000', 15001, 50000, 100),
           ('20000003', 2, NULL, 'Alpha Corp (ALPH) [ST]', 'ALPH', 'S', '2026-05-05', '$1,001 - $15,000', 1001, 15000, 100),
           ('20000003', 3, NULL, 'Beta Bank (BETA) [ST]', 'BETA', 'P', '2026-05-06', 'Over $50,000,000', 50000001, NULL, 200);",
    )
    .unwrap();
    let base = RankingFilter {
        limit: 25,
        ..Default::default()
    };
    let by_key = |r: &oe_store::Ranking, k: &str| r.companies.iter().find(|c| c.key == k).cloned();

    let all = oe_store::house_ranking(c, &base).unwrap();
    assert_eq!(all.committee_as_of.as_deref(), Some("2026-11-24"));
    assert_eq!(all.repeats_merged, 1, "report 2 repeats a line of report 1");
    assert_eq!(
        (
            all.left_out.no_company,
            all.left_out.after_report,
            all.left_out.exchanges,
            all.left_out.not_linked
        ),
        (1, 1, 1, 0)
    );
    let alpha = by_key(&all, "cik:100").unwrap();
    assert_eq!(
        (alpha.buy.trades, alpha.buy.members),
        (3, 2),
        "two lines in one report stay; the repeat in report 2 adds none; plus Zoe's purchase"
    );
    assert_eq!(
        (alpha.buy.low, alpha.buy.high, alpha.buy.open),
        (2 * 1001 + 15001, 2 * 15000 + 50000, false)
    );
    assert_eq!(
        (alpha.sale.trades, alpha.sale.members),
        (1, 1),
        "the sale dated after its report is out"
    );
    assert_eq!(alpha.sector, "D");
    assert_eq!(alpha.name, "Alpha Corp");
    assert_eq!(
        alpha.sic_description.as_deref(),
        Some("Electronic computers")
    );
    assert_eq!(alpha.top_buyers[0].bioguide, "Z1");

    // The list's company is accepted when the name fits and rejected when it does not.
    let xom = by_key(&all, "cik:900").expect("Exxon is found through the ticker list");
    assert_eq!(xom.name, "ExxonMobil Holdings Corp");
    assert!(
        by_key(&all, "cik:901").is_none(),
        "Medtronic's name is not in the asset text"
    );
    assert!(by_key(&all, "ticker:MDT").is_some_and(|m| m.cik.is_none()));
    assert!(
        by_key(&all, "ticker:DUP").is_some(),
        "a ticker on two companies is not resolved"
    );

    // An open top band makes the total "at least".
    let beta = by_key(&all, "cik:200").unwrap();
    assert_eq!(
        (beta.buy.low, beta.buy.high, beta.buy.open),
        (50_000_001, 50_000_001, true)
    );
    assert_eq!(beta.sector, "H");

    // Sector totals reconcile with the companies, including "no industry code".
    let (sb, ss) = all
        .sectors
        .iter()
        .fold((0, 0), |a, s| (a.0 + s.buy.trades, a.1 + s.sale.trades));
    assert_eq!((sb, ss), (all.total_buys, all.total_sales));
    assert!(all.sectors.iter().any(|s| s.letter == "?"));
    let d_only = oe_store::house_ranking(
        c,
        &RankingFilter {
            sector: Some("D".into()),
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(d_only.companies.len(), 1);
    assert_eq!(
        d_only.sectors.len(),
        all.sectors.len(),
        "sectors stay comparable"
    );

    // Whose account.
    let spouse = oe_store::house_ranking(
        c,
        &RankingFilter {
            owner: Some("spouse".into()),
            ..base.clone()
        },
    )
    .unwrap();
    let a = by_key(&spouse, "cik:100").unwrap();
    assert_eq!((a.buy.trades, a.buy.members), (2, 1));
    assert!(spouse.companies.iter().all(|c| c.key == "cik:100"));
    let own = oe_store::house_ranking(
        c,
        &RankingFilter {
            owner: Some("self".into()),
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(by_key(&own, "cik:100").unwrap().buy.trades, 1);

    // Committees: the latest snapshot only. Zed sat on Foreign Affairs in January.
    let ag = oe_store::house_ranking(
        c,
        &RankingFilter {
            committee: Some("HSAG".into()),
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(by_key(&ag, "cik:100").unwrap().buy.members, 1);
    assert!(
        by_key(&ag, "cik:200").is_none(),
        "Zoe is not on Agriculture"
    );
    let sub = oe_store::house_ranking(
        c,
        &RankingFilter {
            committee: Some("HSAG03".into()),
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(
        sub.counted, ag.counted,
        "a subcommittee seats the same member"
    );
    let fa = oe_store::house_ranking(
        c,
        &RankingFilter {
            committee: Some("HSFA".into()),
            ..base.clone()
        },
    )
    .unwrap();
    let fa_alpha = by_key(&fa, "cik:100").unwrap();
    assert_eq!(
        (fa_alpha.buy.trades, fa_alpha.buy.members),
        (1, 1),
        "only Zoe: Zed's January seat is not used"
    );

    // Dates, side and order.
    let late = oe_store::house_ranking(
        c,
        &RankingFilter {
            since: Some("2026-05-04".into()),
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(
        late.counted, 3,
        "Zoe's three rows; Zed's later sale is dated after its report"
    );
    let sales = oe_store::house_ranking(
        c,
        &RankingFilter {
            side: RankSide::Sale,
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(sales.companies_total, 1);
    let value = oe_store::house_ranking(
        c,
        &RankingFilter {
            order: RankOrder::Value,
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(
        value.companies[0].key, "cik:200",
        "the largest lower end first"
    );

    // Trade list and member list take the same filters.
    let mut trades = |g: fn(&mut oe_store::OfficialTradeFilter)| {
        let mut f = oe_store::OfficialTradeFilter {
            limit: 100,
            ..Default::default()
        };
        g(&mut f);
        oe_store::official_trades(c, &f).unwrap().0
    };
    assert_eq!(trades(|f| f.owner = Some("spouse".into())), 3);
    assert_eq!(trades(|f| f.committee = Some("HSFA".into())), 3);
    assert_eq!(trades(|f| f.committee = Some("HSAG".into())), 9);
    let active = oe_store::member_activity_for(c, None, None, Some("HSFA"), 10).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].bioguide, "Z2");
    let spouse_active = oe_store::member_activity_for(c, None, Some("spouse"), None, 10).unwrap();
    assert_eq!(spouse_active[0].trades, 3);

    // Committees to choose from and one member's seats.
    let choices = oe_store::house_committee_choices(c).unwrap();
    assert_eq!(choices.as_of.as_deref(), Some("2026-11-24"));
    let ids: Vec<&str> = choices.committees.iter().map(|x| x.id.as_str()).collect();
    assert_eq!(
        ids,
        ["HSAG", "HSFA"],
        "House committees, no subcommittee or Senate"
    );
    assert_eq!(
        (choices.committees[0].members, choices.committees[0].traded),
        (1, 1)
    );
    let mine = oe_store::member_committees(c, "Z1").unwrap();
    assert_eq!(mine.committees.len(), 1, "January's seat is not shown");
    assert_eq!(mine.committees[0].seat.title.as_deref(), Some("Chair"));
    assert_eq!(mine.committees[0].subcommittees[0].id, "HSAG03");
    s.finish();
}

// ---------------------------------------------------------------------------
// Lobbying reports and federal contracts (ADR 0020). All names are invented.

fn lda(
    uuid: &str,
    filing_type: &str,
    posted: &str,
    registrant: (i64, &str),
    client: (i64, &str),
    income: Option<f64>,
    expenses: Option<f64>,
) -> oe_edgar::lda::Report {
    oe_edgar::lda::Report {
        uuid: uuid.into(),
        filing_type: filing_type.into(),
        year: 2026,
        period: "first_quarter".into(),
        posted_at: posted.into(),
        client_id: client.0,
        client_name: client.1.into(),
        registrant_id: registrant.0,
        registrant_name: registrant.1.into(),
        income,
        expenses,
        lobbyists: 2,
        covered_positions: 1,
        document_url: format!("https://lda.gov/filings/public/filing/{uuid}/print/"),
        activities: vec![oe_edgar::lda::Activity {
            issue_code: "TAX".into(),
            issue_name: "Taxation".into(),
            description: "An invented matter".into(),
            government_entities: vec!["SENATE".into()],
        }],
    }
}

fn sweep(client: &mut Client, kept: u64) {
    oe_store::log_sweep(
        client,
        &oe_store::Sweep {
            period: Some((2026, "first_quarter".into())),
            since: None,
            started_at: 1_780_000_000,
            expected: kept,
            kept,
        },
    )
    .unwrap();
}

fn invented_companies(client: &mut Client) {
    client
        .batch_execute(
            "INSERT INTO sec_company (cik, ticker, name) VALUES
                 (101, 'EXM', 'Example Widgets Inc'),
                 (201, 'TWA', 'Twin Industries Inc'),
                 (202, 'TWB', 'Twin Industries Corp')",
        )
        .unwrap();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn lobbying_amendments_supersede_by_posting_time_and_outside_firms_are_not_added() {
    let mut s = Scratch::new("washington_lda");
    migrate(&mut s.client).unwrap();
    invented_companies(&mut s.client);
    let own = (1, "Example Widgets Inc");
    let us = (10, "EXAMPLE WIDGETS, INC.");
    let reports = [
        lda(
            "own-1",
            "Q1",
            "2026-04-10T10:00:00-04:00",
            own,
            us,
            None,
            Some(100_000.0),
        ),
        lda(
            "firm-1",
            "Q1",
            "2026-04-15T10:00:00-04:00",
            (2, "Firm A"),
            (11, "Example Widgets Inc"),
            Some(20_000.0),
            None,
        ),
        // Under $5,000 or none reported: no amount, not zero.
        lda(
            "firm-2",
            "Q1",
            "2026-04-16T10:00:00-04:00",
            (3, "Firm B"),
            (12, "Example Widgets Inc"),
            None,
            None,
        ),
        // A later amendment of the company's own report: the current one.
        lda(
            "own-2",
            "1A",
            "2026-05-20T23:30:00-04:00",
            own,
            us,
            None,
            Some(150_000.0),
        ),
        // A registration never supersedes a report.
        lda(
            "reg-1",
            "RR",
            "2026-06-01T10:00:00-04:00",
            (2, "Firm A"),
            (11, "Example Widgets Inc"),
            None,
            None,
        ),
        // Two companies have this name: not linked.
        lda(
            "twin",
            "Q1",
            "2026-04-10T10:00:00-04:00",
            (4, "Firm C"),
            (13, "Twin Industries"),
            Some(9_999.0),
            None,
        ),
    ];
    let first = oe_store::load_reports(&mut s.client, &reports).unwrap();
    assert_eq!((first.new, first.known), (6, 0));
    let again = oe_store::load_reports(&mut s.client, &reports).unwrap();
    assert_eq!(
        (again.new, again.known),
        (0, 6),
        "a repeat load writes nothing"
    );
    sweep(&mut s.client, 6);
    let links = oe_store::link_clients(&mut s.client).unwrap();
    assert_eq!((links.names, links.linked, links.ambiguous), (3, 2, 1));
    assert!(links.changed);
    assert!(!oe_store::link_clients(&mut s.client).unwrap().changed);

    let now = oe_store::company_washington(&mut s.client, 101, None).unwrap();
    let q = &now.lobbying.quarters[0];
    assert_eq!(
        (q.own, q.firms, q.total, q.basis),
        (
            Some(150_000.0),
            Some(20_000.0),
            Some(150_000.0),
            oe_store::Basis::Own
        )
    );
    assert_eq!(
        (q.own_reports, q.firm_reports, q.reports_without_amount),
        (1, 2, 1)
    );
    assert_eq!(now.lobbying.reports_total, 3);
    assert_eq!(now.lobbying.firms.len(), 2);
    assert!(now
        .lobbying
        .firms
        .iter()
        .any(|f| f.name == "Firm B" && f.income.is_none()));
    assert_eq!(now.lobbying.latest[0].uuid, "own-2");
    assert_eq!(now.lobbying.issues[0].reports, 3);
    // Contracts were never loaded.
    assert!(!now.contracts.unwrap().loaded);

    // As known on 20 April: the amendment (posted 20 May) does not exist yet.
    let then = oe_store::company_washington(&mut s.client, 101, Some("2026-04-20")).unwrap();
    assert_eq!(then.lobbying.quarters[0].own, Some(100_000.0));
    assert!(then.contracts.is_none());
    // The Eastern posting date is known_on.
    let day: String = s
        .client
        .query_one(
            "SELECT known_on::text FROM lda_report WHERE uuid = 'own-2'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(day, "2026-05-20");

    // The ledger is append-only.
    assert!(s
        .client
        .execute("UPDATE lda_report SET income = 0", &[])
        .is_err());
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn contract_recipients_skip_children_and_a_repeat_writes_nothing() {
    let mut s = Scratch::new("washington_contracts");
    migrate(&mut s.client).unwrap();
    invented_companies(&mut s.client);
    let recipient = |id: &str, name: &str, level: &str| oe_edgar::usaspending::Recipient {
        id: id.into(),
        uei: "EXAMPLEUEI01".into(),
        name: name.into(),
        level: level.into(),
        amount: 5.0,
    };
    let review = oe_store::parse_recipient_review(
        "recipient_id\tissuer_cik\tlink\tbasis\trecipient_name\tstate\n\
         a-P\t101\tyes\tinvented\tEXAMPLE WIDGETS INC\t\n\
         d-P\t101\tno\tinvented\tEXAMPLE WIDGETS INC\t\n",
    )
    .unwrap();
    let links = oe_store::link_recipients(
        &mut s.client,
        &[
            recipient("a-P", "EXAMPLE WIDGETS INC", "P"),
            recipient("b-C", "EXAMPLE WIDGETS INC", "C"),
            recipient("c-R", "TWIN INDUSTRIES", "R"),
            recipient("d-P", "EXAMPLE WIDGETS INC", "P"),
            recipient("e-P", "EXAMPLE WIDGETS INC", "P"),
        ],
        &review,
    )
    .unwrap();
    assert_eq!((links.refused, links.to_review.len()), (1, 1));
    assert_eq!(
        (links.considered, links.linked.len(), links.ambiguous),
        (4, 1, 1)
    );
    let figures = oe_store::RecipientFigures {
        recipient: links.linked[0].clone(),
        fetched_on: "2026-12-21".into(),
        years: vec![(2026, 1000.0), (2027, 10.0)],
        agencies: vec![("Department of Invented Things".into(), 1010.0)],
    };
    assert!(oe_store::replace_recipient(&mut s.client, &figures).unwrap());
    assert!(!oe_store::replace_recipient(&mut s.client, &figures).unwrap());
    let revised = oe_store::RecipientFigures {
        years: vec![(2026, 900.0)],
        ..figures.clone()
    };
    assert!(oe_store::replace_recipient(&mut s.client, &revised).unwrap());
    oe_store::log_contract_run(
        &mut s.client,
        &oe_store::ContractRun {
            started_at: 1_790_000_000,
            listed: 2,
            linked: 1,
            fetched: 1,
            failed: 0,
            complete: true,
        },
    )
    .unwrap();
    let c = oe_store::company_washington(&mut s.client, 101, None)
        .unwrap()
        .contracts
        .unwrap();
    assert!(c.loaded);
    assert_eq!(c.years.len(), 1);
    assert_eq!((c.years[0].amount, c.years[0].unfinished), (900.0, false));
    assert_eq!(c.agencies[0].0, "Department of Invented Things");
    assert_eq!(
        oe_store::drop_unlinked_recipients(&mut s.client, &[]).unwrap(),
        1
    );
    let none = oe_store::company_washington(&mut s.client, 101, None).unwrap();
    assert!(none.contracts.unwrap().recipients.is_empty());

    // No address, phone, lobbyist name or DUNS column anywhere.
    let bad: i64 = s
        .client
        .query_one(
            "SELECT count(*) FROM information_schema.columns
             WHERE table_schema = current_schema()
               AND (table_name LIKE 'lda\\_%' OR table_name LIKE 'contract\\_%')
               AND column_name ~ 'address|street|city|zip|phone|telephone|contact|duns|lobbyist_name|first_name|last_name|posted_by|conviction'",
            &[],
        )
        .unwrap()
        .get(0);
    assert_eq!(bad, 0);
    s.finish();
}

/// (manager CIK, filing date, quarter end, lines of (issuer, class, shares, price)).
type Invented13f<'a> = (i64, &'a str, &'a str, Vec<(&'a str, &'a str, u64, u64)>);

/// Loads invented 13F filings for `fund_moves_...`: one original holdings report
/// per (manager, quarter), each line `(issuer, class, shares, price)`, linked to
/// the issuer CIK given by name.
fn load_13f_quarters(
    client: &mut Client,
    set: &str,
    reports: &[Invented13f],
    ciks: &[(&str, i64)],
    // (issuer, quarter end) pairs the load leaves unlinked.
    lost: &[(&str, &str)],
    restatement: bool,
) {
    let mut sub =
        String::from("ACCESSION_NUMBER\tFILING_DATE\tSUBMISSIONTYPE\tCIK\tPERIODOFREPORT\n");
    let mut cover = String::from(
        "ACCESSION_NUMBER\tISAMENDMENT\tAMENDMENTNO\tAMENDMENTTYPE\tFILINGMANAGER_NAME\tREPORTTYPE\n",
    );
    let summary = "ACCESSION_NUMBER\tTABLEENTRYTOTAL\tTABLEVALUETOTAL\n";
    let mut info = String::from(
        "ACCESSION_NUMBER\tNAMEOFISSUER\tTITLEOFCLASS\tCUSIP\tPUTCALL\tVALUE\tSSHPRNAMT\tSSHPRNAMTTYPE\tFIGI\tVOTING_AUTH_SOLE\tVOTING_AUTH_SHARED\tVOTING_AUTH_NONE\n",
    );
    for (n, (cik, filed, period, lines)) in reports.iter().enumerate() {
        let acc = format!("{:010}-{}-{n:06}", cik, if restatement { 27 } else { 26 });
        let (form, amend) = if restatement {
            ("13F-HR/A", "Y\t1\tRESTATEMENT")
        } else {
            ("13F-HR", "N\t\t")
        };
        sub += &format!("{acc}\t{filed}\t{form}\t{cik}\t{period}\n");
        cover += &format!("{acc}\t{amend}\tInvented Manager {cik}\t13F HOLDINGS REPORT\n");
        for (issuer, class, shares, price) in lines {
            info += &format!(
                "{acc}\t{issuer}\t{class}\t{}{:06}\t\t{}\t{shares}\tSH\t\t0\t0\t0\n",
                &issuer[..3],
                issuer.len(),
                shares * price
            );
        }
    }
    let read = oe_bulk::f13::read_tables(&sub, &cover, summary, &info).unwrap();
    let links: Vec<Option<i64>> = read
        .holdings
        .iter()
        .map(|h| {
            // The accession ends with the report's place in the list.
            let n: usize = h.accession[h.accession.len() - 6..].parse().unwrap();
            let gone = lost.contains(&(h.issuer_name.as_str(), reports[n].2));
            ciks.iter()
                .filter(|_| !gone)
                .find(|(name, _)| *name == h.issuer_name)
                .map(|(_, cik)| *cik)
        })
        .collect();
    let index = oe_store::issuer_name_index(client).unwrap();
    let ds = oe_bulk::f13::DataSet::parse(set).unwrap();
    oe_store::load_data_set(client, &ds, "x", &read, &links, &index.sec_only).unwrap();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn fund_moves_compare_quarters_and_count_across_managers() {
    let mut s = Scratch::new("f13moves");
    migrate(&mut s.client).unwrap();
    let ciks = [
        ("ALPHA CORP", 101),
        ("BETA CORP", 102),
        ("GAMMA CORP", 103),
        ("DELTA CORP", 104),
        ("EPSILON CORP", 105),
        ("EPSILON CORP INC", 999),
    ];
    let (q4, q1, q2) = ("31-DEC-2025", "31-MAR-2026", "30-JUN-2026");
    let (f4, f1, f2) = ("13-FEB-2026", "14-MAY-2026", "14-AUG-2026");
    let mut reports = Vec::new();
    // 3001..3006 report both quarters. BETA splits 2-for-1 for all of them
    // (and 3006 buys half as much again on top).
    for m in 3001..=3006i64 {
        let mut before = vec![
            ("ALPHA CORP", "COM", 100, 10),
            ("BETA CORP", "COM", 100, 20),
        ];
        let mut after = vec![("BETA CORP", "COM", if m == 3006 { 300 } else { 200 }, 10)];
        match m {
            // Only the class is written another way: not a new position.
            3001 => {
                after.push(("ALPHA CORP", "COM SHS", 100, 10));
                before.push(("MYSTERY FUND", "COM", 10, 10));
                after.push(("MYSTERY FUND", "COM", 10, 10));
            }
            3004 => {}
            3005 => after.push(("ALPHA CORP", "COM", 50, 10)),
            _ => after.push(("ALPHA CORP", "COM", 100, 10)),
        }
        if m == 3002 || m == 3003 {
            after.push(("GAMMA CORP", "COM", 40, 5));
        }
        if m <= 3005 {
            after.push(("DELTA CORP", "COM", 1000 + (m - 3000) as u64, 7));
        }
        reports.push((m, f1, q1, before));
        reports.push((m, f2, q2, after));
    }
    // EPSILON loses its company link in the later quarter (a data set linked
    // differently): the same name is taken as the same company.
    for r in &mut reports {
        if (3001..=3006).contains(&r.0) {
            r.3.push(("EPSILON CORP", "COM", 10, 10));
        }
    }
    // One filer's line linked to the wrong company does not stop that.
    for r in &mut reports {
        if r.0 == 3006 && r.2 == q1 {
            r.3.push(("EPSILON CORP INC", "COM", 1, 10));
        }
    }
    // Only the later quarter, only the earlier one, and a quarter missed.
    reports.push((3007, f2, q2, vec![("GAMMA CORP", "COM", 40, 5)]));
    reports.push((3008, f1, q1, vec![("ALPHA CORP", "COM", 100, 10)]));
    reports.push((3009, f4, q4, vec![("ALPHA CORP", "COM", 100, 10)]));
    reports.push((3009, f2, q2, vec![("ALPHA CORP", "COM", 100, 10)]));
    reports.push((3001, f4, q4, vec![("ALPHA CORP", "COM", 100, 10)]));
    load_13f_quarters(
        &mut s.client,
        "01jan2026-28feb2026",
        &reports,
        &ciks,
        &[("EPSILON CORP", q2)],
        false,
    );
    let built = oe_store::rebuild_positions(&mut s.client).unwrap();
    assert_eq!(
        built.compared_quarters, 1,
        "the quarter most managers did not file is not compared"
    );

    // One manager, side by side.
    use oe_store::{CompareProblem, MoveKind};
    let c = oe_store::manager_compare(&mut s.client, 3001, None, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        (c.from.as_deref(), c.to.as_deref(), c.problem),
        (Some("2026-03-31"), Some("2026-06-30"), None)
    );
    assert!(c.splits_unchecked.is_empty());
    let row = |cik: Option<i64>| c.rows.iter().find(|r| r.issuer_cik == cik).unwrap();
    assert_eq!(c.rows.len(), 5);
    let epsilon = row(Some(105));
    assert_eq!(
        (epsilon.kind, epsilon.matched_by_name),
        (MoveKind::Unchanged, true),
        "a lost link is not a close and a new position"
    );
    assert_eq!(row(Some(101)).kind, MoveKind::Unchanged);
    assert_eq!(row(Some(101)).class_before.as_deref(), Some("COM"));
    assert_eq!(row(Some(102)).kind, MoveKind::Unchanged);
    assert_eq!(row(Some(102)).split_factor, Some(2.0));
    assert_eq!(row(Some(104)).kind, MoveKind::New);
    assert_eq!(row(None).kind, MoveKind::Unchanged, "unlinked rows stay");

    let problem = |c: &mut Client, m: i64| {
        oe_store::manager_compare(c, m, None, None)
            .unwrap()
            .unwrap()
    };
    assert_eq!(
        problem(&mut s.client, 3007).problem,
        Some(CompareProblem::OneQuarter)
    );
    let skipped = problem(&mut s.client, 3009);
    assert_eq!(
        (skipped.from.as_deref(), skipped.problem),
        (Some("2026-03-31"), Some(CompareProblem::NoEarlierReport)),
        "the quarter before is missing, so nothing is called new"
    );
    let gap = oe_store::manager_compare(&mut s.client, 3009, Some("2025-12-31"), None)
        .unwrap()
        .unwrap();
    assert_eq!(gap.problem, Some(CompareProblem::Gap));
    assert_eq!(gap.missing, ["2026-03-31"]);
    assert!(gap.rows.is_empty(), "nothing is compared across a gap");
    let none =
        oe_store::manager_compare(&mut s.client, 3007, Some("2026-03-31"), Some("2026-06-30"))
            .unwrap()
            .unwrap();
    assert_eq!(none.problem, Some(CompareProblem::NoEarlierReport));
    assert!(none.rows.is_empty());
    assert!(oe_store::manager_compare(&mut s.client, 424242, None, None)
        .unwrap()
        .is_none());

    // Across managers: only the six that filed both quarters.
    let moves = |c: &mut Client, kind: MoveKind| {
        oe_store::company_moves(
            c,
            &oe_store::MoveFilter {
                kind,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let new = moves(&mut s.client, MoveKind::New);
    let q = new.quarter.clone().unwrap();
    assert_eq!(
        (q.period.as_str(), q.prev_period.as_str()),
        ("2026-06-30", "2026-03-31")
    );
    assert_eq!(
        (q.managers_both, q.managers_only_now, q.managers_only_prev),
        (6, 2, 1)
    );
    assert_eq!((q.companies, q.unlinked_positions, q.splits), (6, 1, 1));
    assert_eq!(q.matched_by_name, 6);
    let counts: Vec<(i64, i32)> = new.rows.iter().map(|r| (r.issuer_cik, r.new_n)).collect();
    assert_eq!(counts, [(104, 5), (103, 2)], "3007 is not counted for 103");
    let closed = moves(&mut s.client, MoveKind::Closed);
    assert_eq!(
        closed.rows.len(),
        2,
        "ALPHA, and the company of the wrongly linked line"
    );
    assert_eq!(
        (
            closed.rows[0].issuer_cik,
            closed.rows[0].closed_n,
            closed.rows[0].closed_value
        ),
        (101, 1, 1000.0),
        "3008 sold nothing that is counted; a renamed class is not a close"
    );
    let trimmed = moves(&mut s.client, MoveKind::Trimmed);
    assert_eq!(
        (trimmed.rows[0].issuer_cik, trimmed.rows[0].trimmed_n),
        (101, 1)
    );
    let added = moves(&mut s.client, MoveKind::Added);
    assert_eq!(added.rows.len(), 1, "a split alone is not an addition");
    let beta = &added.rows[0];
    assert_eq!(
        (beta.issuer_cik, beta.added_n, beta.split_adjusted),
        (102, 1, true)
    );
    assert_eq!(beta.added_value, 1000.0);
    assert_eq!(beta.largest.as_ref().map(|l| l.0), Some(3006));

    // Single positions: only companies five managers reported (not GAMMA).
    let top = oe_store::position_moves(&mut s.client, &oe_store::MoveFilter::default()).unwrap();
    assert_eq!(top.rows.len(), 5);
    assert!(top.rows.iter().all(|r| r.issuer_cik == 104));
    assert_eq!(top.rows[0].filer_cik, 3005);

    // The list of managers: the latest complete quarter, or a name search.
    let list =
        oe_store::manager_list(&mut s.client, None, oe_store::ManagerSort::Value, 50, 0).unwrap();
    assert_eq!(
        (list.period.as_deref(), list.total),
        (Some("2026-06-30"), 8)
    );
    assert!(list
        .rows
        .windows(2)
        .all(|w| w[0].value_usd >= w[1].value_usd));
    let found = oe_store::manager_list(
        &mut s.client,
        Some("manager 3008"),
        oe_store::ManagerSort::Name,
        50,
        0,
    )
    .unwrap();
    assert_eq!(found.total, 1);
    assert_eq!(found.rows[0].period, "2026-03-31");

    // A later data set restates one report: the incremental rebuild gives what
    // a full one does.
    let restated = vec![(
        3002,
        "20-NOV-2026",
        q2,
        vec![
            ("ALPHA CORP", "COM", 100, 10),
            ("BETA CORP", "COM", 200, 10),
        ],
    )];
    load_13f_quarters(
        &mut s.client,
        "01nov2026-31jan2027",
        &restated,
        &ciks,
        &[],
        true,
    );
    oe_store::rebuild_positions_for(&mut s.client, &["01nov2026-31jan2027".to_string()]).unwrap();
    let snapshot = |c: &mut Client| -> Vec<String> {
        c.query(
            "SELECT 'c' || (to_jsonb(x) - 'built_at')::text FROM f13_company_move x
             UNION ALL SELECT 't' || to_jsonb(x)::text FROM f13_top_move x
             UNION ALL SELECT 's' || to_jsonb(x)::text FROM f13_split x
             UNION ALL SELECT 'p' || (to_jsonb(x) - 'built_at')::text FROM f13_move_period x
             UNION ALL SELECT 'm' || to_jsonb(x)::text FROM f13_manager_quarter x
             ORDER BY 1",
            &[],
        )
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect()
    };
    let incremental = snapshot(&mut s.client);
    let new = moves(&mut s.client, MoveKind::New);
    assert_eq!(
        new.rows
            .iter()
            .map(|r| (r.issuer_cik, r.new_n))
            .collect::<Vec<_>>(),
        [(104, 4), (103, 1)]
    );
    oe_store::build_moves(&mut s.client).unwrap();
    assert_eq!(snapshot(&mut s.client), incremental);
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn proxy_votes_are_summed_and_a_restatement_replaces_its_series() {
    use oe_bulk::npx::{FilerKind, NpxFiling, Shares, VoteRow, CAT_DIRECTORS, CAT_SAY_ON_PAY};
    let mut s = Scratch::new("npx");
    migrate(&mut s.client).unwrap();
    s.client
        .batch_execute(
            "INSERT INTO sec_company (cik, ticker, name)
             VALUES (3001, 'INVR', 'Invented Robotics Corp');",
        )
        .unwrap();
    let meeting: oe_core::Date = "2026-05-14".parse().unwrap();
    let row =
        |name: &str, key: &str, cat: u16, by_holder: bool, series: Option<&str>, x: Shares| {
            VoteRow {
                cusip: "000000AA1".into(),
                issuer_name: name.into(),
                meeting,
                wording: key.to_uppercase(),
                key: key.into(),
                categories: cat,
                by_holder: Some(by_holder),
                series: series.map(str::to_string),
                shares: x,
            }
        };
    let for_with = |n: f64| Shares {
        for_: n,
        with_mgmt: n,
        ..Shares::default()
    };
    let against_against = |n: f64| Shares {
        against: n,
        against_mgmt: n,
        ..Shares::default()
    };
    let filing = |acc: &str, form: &str, kind: FilerKind, accepted: &str, rows: Vec<VoteRow>| {
        let fund = kind == FilerKind::Fund;
        NpxFiling {
            accession: acc.into(),
            form: form.into(),
            cik: if fund { 1100 } else { 2200 },
            filer_name: if fund {
                "Invented Index Trust".into()
            } else {
                "Made Up Capital".into()
            },
            kind,
            report_type: None,
            period: "2026-06-30".parse().unwrap(),
            filed_on: accepted[..10].parse().unwrap(),
            accepted: accepted.into(),
            amendment_type: (form == "N-PX/A").then(|| "RESTATEMENT".to_string()),
            amendment_no: (form == "N-PX/A").then_some(1),
            series: if fund {
                vec![("S000000001".into(), "Invented 500 ETF".into())]
            } else {
                Vec::new()
            },
            table_rows: rows.len() as u64,
            rows,
            bad_rows: 0,
            mgmt_suspect: false,
        }
    };
    let s1 = Some("S000000001");
    let mut stranger = row("Unknown Holding", "other", 0, false, s1, for_with(5.0));
    stranger.cusip = "999999ZZ9".into();
    let original = filing(
        "0000000001-26-000001",
        "N-PX",
        FilerKind::Fund,
        "2026-08-20T10:00:00",
        vec![
            row(
                "Invented Robotics Corp",
                "director",
                CAT_DIRECTORS,
                false,
                s1,
                for_with(100.0),
            ),
            row(
                "Invented Robotics Corp",
                "pay",
                CAT_SAY_ON_PAY,
                false,
                s1,
                against_against(50.0),
            ),
            row(
                "Invented Robotics Corp",
                "report",
                0,
                true,
                s1,
                for_with(10.0),
            ),
            stranger,
        ],
    );
    let manager = filing(
        "0000000002-26-000002",
        "N-PX",
        FilerKind::Manager,
        "2026-08-21T10:00:00",
        vec![
            row(
                "Invented Robotics Corp",
                "pay",
                CAT_SAY_ON_PAY,
                false,
                None,
                for_with(200.0),
            ),
            VoteRow {
                meeting: "2047-05-14".parse().unwrap(),
                ..row(
                    "Invented Robotics Corp",
                    "mistyped date",
                    CAT_SAY_ON_PAY,
                    false,
                    None,
                    for_with(1.0),
                )
            },
        ],
    );
    let book = oe_store::name_book(&mut s.client).unwrap();
    let mut names = oe_store::SecurityNames::default();
    for f in [&original, &manager] {
        oe_store::count_securities(&mut names, f);
    }
    let links = oe_store::link_securities(&names, &book);
    let first = [original.clone(), manager.clone()];
    let r = oe_store::load_npx_filings(&mut s.client, &first, &links).unwrap();
    assert_eq!((r.filings, r.votes, r.unlinked), (2, 5, 1));
    oe_store::rebuild_npx(&mut s.client).unwrap();

    let v = oe_store::company_votes(&mut s.client, 3001, None, None, 25).unwrap();
    // The meeting typed as 2047 is kept but is not offered as a season.
    assert_eq!((v.season, v.seasons.clone()), (Some(2026), vec![2026]));
    let m = &v.meetings[0];
    assert_eq!(
        (m.fund_reports, m.manager_reports, m.matters_total),
        (1, 1, 3)
    );
    let pay = m.matters.iter().find(|x| x.group == "say_on_pay").unwrap();
    let funds = pay.funds.as_ref().unwrap();
    assert_eq!(
        (
            funds.reports_against_mgmt,
            funds.against,
            funds.against_mgmt
        ),
        (1, 50.0, 50.0)
    );
    // Funds and managers are kept apart.
    assert_eq!(pay.managers.as_ref().unwrap().for_, 200.0);
    assert!(m.matters.iter().any(|x| x.group == "shareholder"));
    let who = oe_store::matter_votes(&mut s.client, pay.matter_no, false, 10)
        .unwrap()
        .unwrap();
    assert_eq!(who.voters_total, 2);
    assert_eq!(who.voters[0].filer_cik, 2200, "most shares first");
    let against = oe_store::matter_votes(&mut s.client, pay.matter_no, true, 10)
        .unwrap()
        .unwrap();
    assert_eq!(against.voters_total, 1);
    assert_eq!(
        against.voters[0].series_name.as_deref(),
        Some("Invented 500 ETF")
    );
    let pay_no = pay.matter_no;

    // A restatement of the series replaces the original's votes.
    let restated = filing(
        "0000000001-26-000003",
        "N-PX/A",
        FilerKind::Fund,
        "2026-09-01T10:00:00",
        vec![row(
            "Invented Robotics Corp",
            "pay",
            CAT_SAY_ON_PAY,
            false,
            s1,
            // A small part against: not a vote against management.
            Shares {
                against: 1.0,
                against_mgmt: 1.0,
                ..for_with(50.0)
            },
        )],
    );
    let all = [original, manager, restated];
    let r = oe_store::load_npx_filings(&mut s.client, &all, &links).unwrap();
    assert_eq!((r.filings, r.votes), (1, 1), "loaded filings are skipped");
    let built = oe_store::rebuild_npx(&mut s.client).unwrap();
    assert_eq!(built.superseded, 1);
    let v = oe_store::company_votes(&mut s.client, 3001, Some(2026), None, 25).unwrap();
    let m = &v.meetings[0];
    assert_eq!((m.fund_reports, m.matters_total), (1, 1));
    let pay = &m.matters[0];
    assert_eq!(pay.matter_no, pay_no);
    let funds = pay.funds.as_ref().unwrap();
    assert_eq!(
        (funds.for_, funds.against, funds.reports_against_mgmt),
        (50.0, 1.0, 0)
    );
    let split = oe_store::matter_votes(&mut s.client, pay_no, true, 10)
        .unwrap()
        .unwrap();
    assert_eq!(split.voters_total, 0);

    let series = oe_store::filer_votes(
        &mut s.client,
        &oe_store::VotesOf::Series("S000000001".into()),
        None,
        Some(3001),
        0,
        25,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (
            series.season,
            series.meetings_total,
            series.matters_total,
            series.against_mgmt_total
        ),
        (2026, 1, 1, 0)
    );
    assert_eq!(series.meetings[0].ticker.as_deref(), None);
    assert_eq!(series.company.len(), 1);
    assert_eq!(series.filings.len(), 1, "the replaced report is not listed");
    let by_cik = oe_store::filer_votes(
        &mut s.client,
        &oe_store::VotesOf::Filer(2200),
        Some(2026),
        None,
        0,
        25,
    )
    .unwrap()
    .unwrap();
    assert_eq!((by_cik.kind.as_str(), by_cik.matters_total), ("manager", 1));
    assert!(oe_store::filer_votes(
        &mut s.client,
        &oe_store::VotesOf::Filer(9),
        None,
        None,
        0,
        25
    )
    .unwrap()
    .is_none());
    let c = oe_store::npx_coverage(&mut s.client).unwrap();
    assert_eq!(
        (c[0].season, c[0].fund_reports, c[0].manager_reports),
        (2026, 2, 1)
    );
    assert_eq!(oe_store::npx_loaded(&mut s.client).unwrap().len(), 3);
    oe_store::clear_npx(&mut s.client).unwrap();
    assert!(oe_store::npx_loaded(&mut s.client).unwrap().is_empty());
    // A series id of all zeros must not collide with the filer's own line.
    let row = VoteRow {
        cusip: "000000AA1".into(),
        issuer_name: "Invented Robotics Corp".into(),
        meeting,
        wording: "DIRECTOR".into(),
        key: "director".into(),
        categories: CAT_DIRECTORS,
        by_holder: None,
        series: Some("S000000000".into()),
        shares: Shares {
            for_: 1.0,
            ..Shares::default()
        },
    };
    let mut zero = all[0].clone();
    zero.rows = vec![row];
    oe_store::load_npx_filings(&mut s.client, &[zero], &links).unwrap();
    assert_eq!(
        oe_store::rebuild_npx(&mut s.client).unwrap().matters_summed,
        1
    );
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn watch_news_lists_every_new_filing_once_and_never_skips_a_late_commit() {
    use oe_store::{watch_news, Pin, PinId};
    let mut s = Scratch::new("watch_new");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    // (accession, form, hours since it was public, hours since it was loaded)
    let filing = |c: &mut Client, acc: &str, form: &str, public: i32, loaded: i32| {
        c.execute(
            "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, fetched_at, source_url, raw_sha256)
             VALUES ($1, $2, 10, now() - make_interval(hours => $3), now() - make_interval(hours => $4),
                     'https://www.sec.gov/', 'x')",
            &[&acc, &form, &public, &loaded],
        )
        .unwrap();
    };
    let ownership = |c: &mut Client, acc: &str, owners: &[(i64, &str)]| {
        c.execute(
            "INSERT INTO ownership_filing (accession, issuer_cik) VALUES ($1, 99)",
            &[&acc],
        )
        .unwrap();
        c.execute(
            "INSERT INTO ownership_issuer (accession, issuer_cik, issuer_name, ticker)
             VALUES ($1, 99, 'Example Co', 'EXCO')",
            &[&acc],
        )
        .unwrap();
        for (i, (cik, name)) in owners.iter().enumerate() {
            c.execute(
                "INSERT INTO filing_owner (accession, position, owner_cik) VALUES ($1, $2, $3)",
                &[&acc, &(i as i32), cik],
            )
            .unwrap();
            c.execute(
                "INSERT INTO filing_owner_role (accession, position, owner_cik, owner_name,
                     is_director, is_officer, is_ten_percent_owner, is_other)
                 VALUES ($1, $2, $3, $4, true, false, false, false)",
                &[&acc, &(i as i32), cik, name],
            )
            .unwrap();
        }
    };
    let stake = |c: &mut Client, acc: &str, schedule: &str, cik: Option<i64>| {
        c.execute(
            "INSERT INTO schedule13_filing (accession, submission_type, schedule, issuer_cik, issuer_name, class_title, rules)
             VALUES ($1, 'x', $2::text::char(1), 99, 'Example Co', 'Common', '{}')",
            &[&acc, &schedule],
        )
        .unwrap();
        c.execute(
            "INSERT INTO schedule13_person (accession, position, name, cik, percent_of_class, aggregate_shares)
             VALUES ($1, 0, 'Alpha Fund LP', $2, 6.5, 650)",
            &[&acc, &cik],
        )
        .unwrap();
    };

    // One lone purchase, filed jointly: no event rule would list it.
    filing(c, "0000000010-26-000001", "4", 48, 47);
    ownership(
        c,
        "0000000010-26-000001",
        &[(10, "Doe Jane"), (11, "Doe Joint Trust")],
    );
    c.batch_execute(
        "INSERT INTO insider_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, known_at, code, shares, price_per_share, acquired_disposed)
         VALUES ('0000000010-26-000001', 0, 99, 10, false, '2026-01-02', now(), 'P', 100, 2.5, 'A'),
                ('0000000010-26-000001', 1, 99, 10, false, '2026-01-03', now(), 'P', 50, 3, 'A')",
    )
    .unwrap();
    // Its amendment, waiting for its link: labelled, and its rows shown as filed.
    filing(c, "0000000010-26-000002", "4/A", 40, 39);
    ownership(c, "0000000010-26-000002", &[(10, "Doe Jane")]);
    c.batch_execute(
        "INSERT INTO amendment_transaction (accession, row_in_filing, issuer_cik, owner_cik, is_derivative,
             transaction_date, code, shares, acquired_disposed)
         VALUES ('0000000010-26-000002', 0, 99, 10, false, '2026-01-02', 'P', 90, 'A')",
    )
    .unwrap();
    filing(c, "0000000010-26-000003", "SCHEDULE 13G", 36, 35);
    stake(c, "0000000010-26-000003", "G", None);
    filing(c, "0000000010-26-000004", "SCHEDULE 13D", 30, 29);
    stake(c, "0000000010-26-000004", "D", Some(10));
    // Public 60 days ago and loaded then; and years-old history loaded an hour ago.
    filing(c, "0000000010-26-000005", "4", 24 * 60, 24 * 60);
    ownership(c, "0000000010-26-000005", &[(10, "Doe Jane")]);
    filing(c, "0000000010-20-000001", "4", 24 * 2000, 1);
    ownership(c, "0000000010-20-000001", &[(10, "Doe Jane")]);

    let company = |since: Option<String>, seen: Vec<String>| Pin {
        key: "company:99".into(),
        id: PinId::Company(99),
        since,
        seen,
    };
    let ids = |p: &oe_store::PinNews| p.rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();

    // First look: the last 30 days, newest first, each filing once.
    let first = watch_news(
        c,
        &[
            company(None, vec![]),
            Pin {
                key: "person".into(),
                id: PinId::Investor("cik:10".into()),
                since: None,
                seen: vec![],
            },
            Pin {
                key: "name only".into(),
                id: PinId::Investor("holder:alpha fund".into()),
                since: None,
                seen: vec![],
            },
            Pin {
                key: "gone".into(),
                id: PinId::Investor("inv:nobody".into()),
                since: None,
                seen: vec![],
            },
        ],
    )
    .unwrap();
    let news = &first.items[0];
    assert_eq!(
        ids(news),
        [
            "0000000010-26-000004",
            "0000000010-26-000003",
            "0000000010-26-000002",
            "0000000010-26-000001"
        ]
    );
    assert!(news.first_look && news.markable && news.any_loaded);
    assert!(news.recent.is_empty(), "all were loaded over 24 hours ago");
    let buy = &news.rows[3];
    assert_eq!(buy.who, ["Doe Jane", "Doe Joint Trust"]);
    assert_eq!((buy.trades.len(), buy.trades[0].rows), (1, 2));
    assert_eq!(buy.trades[0].shares, Some(150.0));
    assert_eq!(
        (buy.trades[0].price_min, buy.trades[0].price_max),
        (Some(2.5), Some(3.0))
    );
    let fixed = &news.rows[2];
    assert!(fixed.amendment && !buy.amendment);
    assert_eq!(fixed.trades[0].shares, Some(90.0));
    assert_eq!(news.rows[1].percent, Some(6.5));
    assert!(news.rows.iter().all(|r| r.url.contains("/edgar/data/10/")));
    // The person: by number only, so the 13G (which gives none) is not theirs.
    assert_eq!(
        ids(&first.items[1]),
        [
            "0000000010-26-000004",
            "0000000010-26-000002",
            "0000000010-26-000001"
        ]
    );
    assert_eq!(first.items[2].problem, Some("no_number"));
    assert_eq!(first.items[3].problem, Some("unknown_id"));
    assert!(first.items[2].checked.is_empty() && !first.items[2].markable);
    assert_eq!(first.newest.form144, None);
    assert!(first.newest.ownership.is_some());

    // Marked as seen: nothing new.
    let since = Some(first.read_at.clone());
    let again = watch_news(c, &[company(since.clone(), news.recent.clone())]).unwrap();
    assert_eq!(again.items[0].total, 0);
    assert!(again.items[0].checked.len() == 4 && !again.items[0].first_look);

    // A batch that started two hours before the look and committed after it.
    filing(c, "0000000010-26-000006", "4", 3, 2);
    ownership(c, "0000000010-26-000006", &[(10, "Doe Jane")]);
    let late = watch_news(c, &[company(since, news.recent.clone())]).unwrap();
    assert_eq!(ids(&late.items[0]), ["0000000010-26-000006"]);
    assert_eq!(late.items[0].recent, ["0000000010-26-000006"]);

    // Marked again. Then one more filing with exactly the same load time appears.
    c.batch_execute(
        "INSERT INTO filing (accession, form_type, filer_cik, accepted_at, fetched_at, source_url, raw_sha256)
         SELECT '0000000010-26-000007', '144', 10, accepted_at, fetched_at, source_url, 'y'
         FROM filing WHERE accession = '0000000010-26-000006';
         INSERT INTO form144_notice (accession, issuer_cik, issuer_name, seller_name, relationships, plan_adoption_dates)
           VALUES ('0000000010-26-000007', 99, 'Example Co', 'Doe Jane', '{}', '{}');
         INSERT INTO form144_security (accession, position, class_title, units)
           VALUES ('0000000010-26-000007', 0, 'Common', 40)",
    )
    .unwrap();
    let same = watch_news(
        c,
        &[company(
            Some(late.read_at.clone()),
            late.items[0].recent.clone(),
        )],
    )
    .unwrap();
    assert_eq!(ids(&same.items[0]), ["0000000010-26-000007"]);
    assert_eq!(same.items[0].rows[0].notices[0].units, Some(40.0));
    assert_eq!(same.items[0].recent.len(), 2, "both are remembered");
    s.finish();
}

#[test]
#[ignore = "needs OE_TEST_DATABASE_URL"]
fn watch_news_reads_house_reports_by_bioguide_id_only() {
    use oe_store::{watch_news, Pin, PinId};
    let mut s = Scratch::new("watch_house");
    migrate(&mut s.client).unwrap();
    let c = &mut s.client;
    c.batch_execute(
        "INSERT INTO official (bioguide_id, first_name, last_name) VALUES
           ('X000001', 'Example', 'Member'), ('X000002', 'Example', 'Senator');
         INSERT INTO house_report (doc_id, year, filing_type, prefix, last_name, first_name, suffix,
             state_district, filed_on, scanned, source_url)
         SELECT d, 2026, 'P', '', 'Member', 'Example', '', 'TX01', (now() - ago)::date, scanned,
                'https://disclosures-clerk.house.gov/x.pdf'
         FROM (VALUES ('20000001', interval '5 days', false), ('9000001', interval '6 days', true),
                      ('20000002', interval '50 days', false)) v(d, ago, scanned);
         INSERT INTO house_report_link (doc_id, bioguide_id, basis)
           SELECT doc_id, 'X000001', 'test' FROM house_report;
         INSERT INTO house_report_read (doc_id, transactions, reader) VALUES ('20000001', 1, 'test');
         INSERT INTO house_transaction (doc_id, line_no, asset, tx_type, amount) VALUES
           ('20000001', 1, 'Example Co', 'P', '$1,001 - $15,000')",
    )
    .unwrap();
    let pin = |b: &str, since: Option<String>, seen: Vec<String>| Pin {
        key: b.into(),
        id: PinId::Investor(format!("bioguide:{b}")),
        since,
        seen,
    };
    let v = watch_news(
        c,
        &[pin("X000001", None, vec![]), pin("X000002", None, vec![])],
    )
    .unwrap();
    let m = &v.items[0];
    assert_eq!(m.checked, ["house"]);
    assert_eq!(m.rows.len(), 2);
    assert!(m.rows[0].read && m.rows[0].house.len() == 1);
    assert!(!m.rows[1].read, "a scanned report is listed as not read");
    assert_eq!(m.recent.len(), 3, "the 50-day-old one is remembered too");
    assert_eq!(v.items[1].problem, Some("no_house_reports"));
    assert!(v.items[1].checked.is_empty());
    let again = watch_news(
        c,
        &[pin("X000001", Some(v.read_at.clone()), m.recent.clone())],
    )
    .unwrap();
    assert_eq!(again.items[0].total, 0);
    s.finish();
}
