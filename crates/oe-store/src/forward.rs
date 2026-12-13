//! The `model_method@4` forward prediction log (`models/method.v4.md` §3.2):
//! append-only, hash-chained per model (table `forward_prediction`), and the
//! ledger days that hold a given form (§3.3 coverage check).

use crate::db::{check_schema, StoreError};
use oe_model::{LogRow, CHAIN_GENESIS};
use postgres::Client;
use std::collections::HashSet;

/// One stored log row with its chain hashes.
#[derive(Debug, Clone)]
pub struct StoredPrediction {
    pub row: LogRow,
    pub prev_hash: String,
    pub row_hash: String,
    /// US Eastern date of `logged_at`.
    pub logged_on: String,
}

/// A prediction to log (features already encoded with `oe_model::encode_features`).
#[derive(Debug, Clone)]
pub struct NewPrediction {
    pub case_ref: String,
    pub known_on: String,
    pub issuer_cik: i64,
    pub month: String,
    pub base_features: String,
    pub full_features: String,
    pub p_base: f64,
    pub p_full: f64,
}

/// Every logged row of a model, in `seq` order.
pub fn forward_log(
    client: &mut Client,
    model_id: &str,
) -> Result<Vec<StoredPrediction>, StoreError> {
    check_schema(client)?;
    let rows = client.query(
        "SELECT seq, case_ref, known_on::text, issuer_cik, month, base_features, full_features,
                p_base, p_full, artifact_sha256, logged_at, prev_hash, row_hash,
                ((logged_at::timestamptz) AT TIME ZONE 'America/New_York')::date::text
         FROM forward_prediction WHERE model_id = $1 ORDER BY seq",
        &[&model_id],
    )?;
    Ok(rows
        .iter()
        .map(|r| StoredPrediction {
            row: LogRow {
                model_id: model_id.to_string(),
                seq: r.get(0),
                case_ref: r.get(1),
                known_on: r.get(2),
                issuer_cik: r.get(3),
                month: r.get(4),
                base_features: r.get(5),
                full_features: r.get(6),
                p_base: r.get(7),
                p_full: r.get(8),
                artifact_sha256: r.get(9),
                logged_at: r.get(10),
            },
            prev_hash: r.get(11),
            row_hash: r.get(12),
            logged_on: r.get(13),
        })
        .collect())
}

/// Append the predictions whose `case_ref` is not logged yet, continuing the
/// model's chain, in one transaction under a per-model advisory lock. All rows
/// of one call share one log time. Returns how many were added.
pub fn append_forward_predictions(
    client: &mut Client,
    model_id: &str,
    artifact_sha256: &str,
    cases: &[NewPrediction],
) -> Result<usize, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.execute(
        "SELECT pg_advisory_xact_lock(hashtext('forward_prediction:' || $1))",
        &[&model_id],
    )?;
    let logged: HashSet<String> = tx
        .query(
            "SELECT case_ref FROM forward_prediction WHERE model_id = $1",
            &[&model_id],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let head = tx.query_opt(
        "SELECT seq, row_hash FROM forward_prediction WHERE model_id = $1 ORDER BY seq DESC LIMIT 1",
        &[&model_id],
    )?;
    let (mut seq, mut prev): (i64, String) = match head {
        Some(r) => (r.get(0), r.get(1)),
        None => (0, CHAIN_GENESIS.to_string()),
    };
    let logged_at: String = tx
        .query_one(
            "SELECT to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
            &[],
        )?
        .get(0);
    let insert = tx.prepare(
        "INSERT INTO forward_prediction (model_id, seq, case_ref, known_on, issuer_cik, month,
             base_features, full_features, p_base, p_full, artifact_sha256, logged_at,
             prev_hash, row_hash)
         VALUES ($1, $2, $3, $4::text::date, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )?;
    let mut seen = HashSet::new();
    let mut added = 0usize;
    for c in cases {
        if logged.contains(&c.case_ref) || !seen.insert(c.case_ref.as_str()) {
            continue;
        }
        seq += 1;
        let row = LogRow {
            model_id: model_id.to_string(),
            seq,
            case_ref: c.case_ref.clone(),
            known_on: c.known_on.clone(),
            issuer_cik: c.issuer_cik,
            month: c.month.clone(),
            base_features: c.base_features.clone(),
            full_features: c.full_features.clone(),
            p_base: c.p_base,
            p_full: c.p_full,
            artifact_sha256: artifact_sha256.to_string(),
            logged_at: logged_at.clone(),
        };
        let hash = row.hash(&prev);
        tx.execute(
            &insert,
            &[
                &row.model_id,
                &row.seq,
                &row.case_ref,
                &row.known_on,
                &row.issuer_cik,
                &row.month,
                &row.base_features,
                &row.full_features,
                &row.p_base,
                &row.p_full,
                &row.artifact_sha256,
                &row.logged_at,
                &prev,
                &hash,
            ],
        )?;
        prev = hash;
        added += 1;
    }
    tx.commit()?;
    Ok(added)
}

/// US Eastern dates in `[from, to]` with at least one filing of one of `forms`.
pub fn filing_days(
    client: &mut Client,
    from: &str,
    to: &str,
    forms: &[&str],
) -> Result<HashSet<String>, StoreError> {
    check_schema(client)?;
    let forms: Vec<String> = forms.iter().map(|s| s.to_string()).collect();
    Ok(client
        .query(
            "SELECT DISTINCT ((accepted_at AT TIME ZONE 'America/New_York')::date)::text
             FROM filing
             WHERE form_type = ANY($1)
               AND (accepted_at AT TIME ZONE 'America/New_York')::date
                   BETWEEN $2::text::date AND $3::text::date",
            &[&forms, &from, &to],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

/// The latest 8-K day in `issuer_filing_item` (refreshed weekly from the SEC's
/// bulk submissions file): a forward case is logged only once this reaches the
/// day before its `known_on` (`model_method@4` §3.2 input freshness).
pub fn filing_items_through(client: &mut Client) -> Result<Option<String>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query_one(
            "SELECT max(known_on)::text FROM issuer_filing_item WHERE form IN ('8-K', '8-K/A')",
            &[],
        )?
        .get(0))
}
