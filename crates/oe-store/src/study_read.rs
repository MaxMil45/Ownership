//! Reading stored study runs back (`study_run`, `study_figure`, `study_case`)
//! for the API and the web app. Nothing here computes: the figures are the
//! ones `oe study` stored, receipts and statuses only, no prices.

use postgres::Client;

use crate::db::{check_schema, StoreError};
use crate::study::{CaseRecord, CaseStatus, Counts, Figure, FigureKind, Range, StudyRun};

/// The latest stored run of a study, with its figures and no cases.
pub fn latest_run(client: &mut Client, study_id: &str) -> Result<Option<StudyRun>, StoreError> {
    check_schema(client)?;
    let Some(r) = client.query_opt(
        "SELECT run_id, method, spec_sha256, ledger_date::text, price_end::text, draws, seed,
                comparisons, seconds, cluster, run_at::text, survivors_only
         FROM study_run WHERE study_id = $1 ORDER BY run_id DESC LIMIT 1",
        &[&study_id],
    )?
    else {
        return Ok(None);
    };
    let run_id: i64 = r.get(0);
    let figures = client
        .query(
            "SELECT kind, grp, horizon, population, no_series, not_in_file, series_mismatch,
                    series_unchecked, no_ticker, no_entry, too_recent, ended, delisted, measured,
                    no_cell, median_m, m_lo, m_hi, m_adj_lo, m_adj_hi, share_beat, share_lo, share_hi,
                    share_adj_lo, share_adj_hi, median_x, median_r, median_sector_m, sector_n,
                    ended_median_r63, ended_r63_n, clusters, top_cluster_share, scenario
             FROM study_figure WHERE run_id = $1
             ORDER BY scenario NULLS FIRST, horizon DESC, kind, grp",
            &[&run_id],
        )?
        .iter()
        .map(|f| {
            let range = |lo: usize, hi: usize, alo: usize, ahi: usize| -> Option<Range> {
                Some(Range {
                    lo: f.get::<_, Option<f64>>(lo)?,
                    hi: f.get::<_, Option<f64>>(hi)?,
                    adj_lo: f.get::<_, Option<f64>>(alo)?,
                    adj_hi: f.get::<_, Option<f64>>(ahi)?,
                })
            };
            let n = |i: usize| f.get::<_, i64>(i) as u64;
            let kind: String = f.get(0);
            Figure {
                scenario: f.get(33),
                kind: if kind == "contrast" {
                    FigureKind::Contrast
                } else {
                    FigureKind::Group
                },
                grp: f.get(1),
                horizon: f.get::<_, i32>(2) as u32,
                counts: Counts {
                    population: n(3),
                    no_series: n(4),
                    not_in_file: n(5),
                    series_mismatch: n(6),
                    series_unchecked: n(7),
                    no_ticker: n(8),
                    no_entry: n(9),
                    too_recent: n(10),
                    ended: n(11),
                    delisted: n(12),
                    measured: n(13),
                    no_cell: n(14),
                },
                median_m: f.get(15),
                m_range: range(16, 17, 18, 19),
                share_beat: f.get(20),
                share_range: range(21, 22, 23, 24),
                median_x: f.get(25),
                median_r: f.get(26),
                median_sector_m: f.get(27),
                sector_n: f.get::<_, Option<i64>>(28).unwrap_or(0) as u64,
                ended_median_r63: f.get(29),
                ended_r63_n: f.get::<_, Option<i64>>(30).unwrap_or(0) as u64,
                clusters: f.get::<_, Option<i64>>(31).unwrap_or(0) as u64,
                top_cluster_share: f.get(32),
            }
        })
        .collect();
    Ok(Some(StudyRun {
        run_id,
        study_id: study_id.to_string(),
        method: r.get(1),
        spec_sha256: r.get(2),
        ledger_date: r.get(3),
        price_end: r.get::<_, Option<String>>(4).unwrap_or_default(),
        draws: r.get::<_, i32>(5) as usize,
        seed: r.get::<_, i64>(6) as u64,
        comparisons: r.get::<_, i32>(7) as usize,
        cluster: r.get(9),
        seconds: r.get(8),
        figures,
        cases: Vec::new(),
        run_at: r.get(10),
        survivors_only: r.get(11),
    }))
}

/// One stored case with the link to its receipt.
#[derive(Debug, Clone)]
pub struct CaseRow {
    pub record: CaseRecord,
    pub issuer_name: Option<String>,
    pub url: Option<String>,
}

pub struct CasePage {
    pub total: i64,
    pub rows: Vec<CaseRow>,
}

fn status_of(s: &str) -> CaseStatus {
    match s {
        "no_series" => CaseStatus::NoSeries,
        "no_entry" => CaseStatus::NoEntry,
        "too_recent" => CaseStatus::TooRecent,
        "ended" => CaseStatus::Ended,
        _ => CaseStatus::Measured,
    }
}

/// The stored cases of a study's latest run, filtered by group and status,
/// oldest first. `limit` is the caller's to bound.
pub fn study_cases(
    client: &mut Client,
    study_id: &str,
    group: Option<&str>,
    status: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<CasePage, StoreError> {
    check_schema(client)?;
    let Some(run_id) = client
        .query_opt(
            "SELECT run_id FROM study_run WHERE study_id = $1 ORDER BY run_id DESC LIMIT 1",
            &[&study_id],
        )?
        .map(|r| r.get::<_, i64>(0))
    else {
        return Ok(CasePage {
            total: 0,
            rows: Vec::new(),
        });
    };
    let total: i64 = client
        .query_one(
            "SELECT count(*) FROM study_case
             WHERE run_id = $1 AND ($2::text IS NULL OR grp = $2) AND ($3::text IS NULL OR status = $3)",
            &[&run_id, &group, &status],
        )?
        .get(0);
    let rows = client
        .query(
            "SELECT c.grp, c.kind, c.ref, c.issuer_cik, c.known_on::text, c.entry_day::text, c.status,
                    c.size_band, c.receipt, c.cluster, d.name,
                    CASE WHEN c.kind LIKE 'official\\_%' THEN
                           (SELECT 'https://disclosures-clerk.house.gov/public_disc/ptr-pdfs/' || r.year
                                   || '/' || r.doc_id || '.pdf'
                            FROM house_report r WHERE r.doc_id = c.receipt)
                         ELSE coalesce(
                           (SELECT 'https://www.sec.gov/Archives/edgar/data/' || f.filer_cik || '/'
                                   || replace(f.accession, '-', '') || '/'
                            FROM filing f WHERE f.accession = c.receipt),
                           (SELECT 'https://www.sec.gov/Archives/edgar/data/' || f.filer_cik || '/'
                                   || replace(f.accession, '-', '') || '/'
                            FROM f13_filing f WHERE f.accession = c.receipt)) END
             FROM study_case c
             LEFT JOIN issuer_directory d ON d.cik = c.issuer_cik
             WHERE c.run_id = $1 AND ($2::text IS NULL OR c.grp = $2) AND ($3::text IS NULL OR c.status = $3)
             ORDER BY c.known_on, c.ref
             LIMIT $4 OFFSET $5",
            &[&run_id, &group, &status, &limit, &offset],
        )?
        .iter()
        .map(|r| CaseRow {
            record: CaseRecord {
                grp: r.get(0),
                kind: r.get(1),
                reference: r.get(2),
                issuer_cik: r.get(3),
                known_on: r.get(4),
                entry_day: r.get(5),
                status: status_of(&r.get::<_, String>(6)),
                size_band: r.get(7),
                receipt: r.get(8),
                cluster: r.get(9),
            },
            issuer_name: r.get(10),
            url: r.get(11),
        })
        .collect();
    Ok(CasePage { total, rows })
}

/// Every stored case of the latest run (for the CSV download).
/// Queries `study_case` directly without the issuer-name join or receipt URL
/// subqueries that the CSV discards.
pub fn all_cases(client: &mut Client, study_id: &str) -> Result<Vec<CaseRecord>, StoreError> {
    check_schema(client)?;
    let Some(run_id) = client
        .query_opt(
            "SELECT run_id FROM study_run WHERE study_id = $1 ORDER BY run_id DESC LIMIT 1",
            &[&study_id],
        )?
        .map(|r| r.get::<_, i64>(0))
    else {
        return Ok(Vec::new());
    };
    Ok(client
        .query(
            "SELECT grp, kind, ref, issuer_cik, known_on::text, entry_day::text, status,
                    size_band, receipt, cluster
             FROM study_case
             WHERE run_id = $1
             ORDER BY known_on, ref",
            &[&run_id],
        )?
        .iter()
        .map(|r| CaseRecord {
            grp: r.get(0),
            kind: r.get(1),
            reference: r.get(2),
            issuer_cik: r.get(3),
            known_on: r.get(4),
            entry_day: r.get(5),
            status: status_of(&r.get::<_, String>(6)),
            size_band: r.get(7),
            receipt: r.get(8),
            cluster: r.get(9),
        })
        .collect())
}
