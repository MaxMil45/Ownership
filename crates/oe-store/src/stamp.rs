//! Change detection for the rebuild steps (`oe <step> --if-changed`).
//!
//! A rebuild step (events, registry, name index, ...) is a function of the
//! tables it reads, the files it reads and the program. When none of them
//! changed since its last successful run, running it again rewrites the same
//! rows. [`table_signatures`] reads, for every table, a signature that changes
//! whenever a row is inserted, updated or deleted or the table is emptied
//! (`TRUNCATE` gives it a new file): PostgreSQL's own row counters plus the
//! table's file number. The counters are kept by the server for every
//! statement, so no writer has to remember to report a change.
//!
//! What can go wrong is only ever a step that runs when it need not: after a
//! statistics reset (crash, `pg_stat_reset`) every signature differs, and the
//! reset time is part of [`database_signature`].

use crate::db::StoreError;
use postgres::Client;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Per table (schema `public`): `file number:inserted:updated:deleted`.
pub fn table_signatures(client: &mut Client) -> Result<BTreeMap<String, String>, StoreError> {
    let rows = client.query(
        "SELECT s.relname,
                concat(c.relfilenode, ':', s.n_tup_ins, ':', s.n_tup_upd, ':', s.n_tup_del)
           FROM pg_stat_user_tables s
           JOIN pg_class c ON c.oid = s.relid
          WHERE s.schemaname = current_schema()",
        &[],
    )?;
    Ok(rows.iter().map(|r| (r.get(0), r.get(1))).collect())
}

/// When this database's statistics were last reset (empty if never).
pub fn database_signature(client: &mut Client) -> Result<String, StoreError> {
    let row = client.query_one(
        "SELECT coalesce(stats_reset::text, '') FROM pg_stat_database WHERE datname = current_database()",
        &[],
    )?;
    Ok(row.get(0))
}

/// Reads [`table_signatures`] until two reads half a second apart agree (at
/// most `wait`): a connection that just closed reports its counts as its
/// server process exits, a moment after the client is gone.
pub fn settled_signatures(
    client: &mut Client,
    wait: Duration,
) -> Result<BTreeMap<String, String>, StoreError> {
    let started = Instant::now();
    // This connection's own counts reach the shared numbers once it is idle.
    client.batch_execute("SELECT pg_stat_force_next_flush()")?;
    let mut last = table_signatures(client)?;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let now = table_signatures(client)?;
        if now == last || started.elapsed() >= wait {
            return Ok(now);
        }
        last = now;
    }
}

/// The fingerprint stored by the last successful run of `step`.
pub fn get_stamp(client: &mut Client, step: &str) -> Result<Option<(String, String)>, StoreError> {
    let row = client.query_opt(
        "SELECT fingerprint, to_char(finished_at, 'YYYY-MM-DD HH24:MI') FROM step_stamp WHERE step = $1",
        &[&step],
    )?;
    Ok(row.map(|r| (r.get(0), r.get(1))))
}

pub fn put_stamp(
    client: &mut Client,
    step: &str,
    fingerprint: &str,
    seconds: f64,
) -> Result<(), StoreError> {
    client.execute(
        "INSERT INTO step_stamp (step, fingerprint, seconds, finished_at) VALUES ($1, $2, $3, now())
         ON CONFLICT (step) DO UPDATE SET fingerprint = EXCLUDED.fingerprint,
             seconds = EXCLUDED.seconds, finished_at = EXCLUDED.finished_at",
        &[&step, &fingerprint, &seconds],
    )?;
    Ok(())
}

/// Forgets every stamp, so every gated step runs again (`oe step-stamps --clear`).
pub fn clear_stamps(client: &mut Client) -> Result<u64, StoreError> {
    Ok(client.execute("DELETE FROM step_stamp", &[])?)
}

/// Every stored stamp: step, finished at, seconds the run took.
pub fn list_stamps(client: &mut Client) -> Result<Vec<(String, String, f64)>, StoreError> {
    let rows = client.query(
        "SELECT step, to_char(finished_at, 'YYYY-MM-DD HH24:MI'), seconds FROM step_stamp ORDER BY finished_at",
        &[],
    )?;
    Ok(rows
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect())
}

fn tables_fingerprint(client: &mut Client, tables: &[&str]) -> Result<String, StoreError> {
    let all = table_signatures(client)?;
    let mut out = format!("stats_reset={};", database_signature(client)?);
    for t in tables {
        let sig = all.get(*t).map_or("missing", String::as_str);
        out.push_str(&format!("{t}={sig};"));
    }
    Ok(out)
}

/// True when none of `tables` changed since [`remember_tables`] stored them
/// under `key` (used inside a command, for one rebuild among several).
pub fn tables_unchanged(
    client: &mut Client,
    key: &str,
    tables: &[&str],
) -> Result<bool, StoreError> {
    let now = tables_fingerprint(client, tables)?;
    Ok(get_stamp(client, key)?.is_some_and(|(old, _)| old == now))
}

/// Stores the current signatures of `tables` under `key`, after a rebuild
/// made with this connection.
pub fn remember_tables(
    client: &mut Client,
    key: &str,
    tables: &[&str],
    seconds: f64,
) -> Result<(), StoreError> {
    settled_signatures(client, Duration::from_secs(10))?;
    let now = tables_fingerprint(client, tables)?;
    put_stamp(client, key, &now, seconds)
}
