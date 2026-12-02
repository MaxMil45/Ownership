//! `oe sic-codes`: the SIC code of every company held in the latest 13F
//! quarters, from the SEC's filing list of the company (the same files
//! `oe shares-outstanding` keeps in `data/sec/submissions/`).

use super::sharescmd::{Fetcher, SUBMISSIONS_DIR};
use std::path::PathBuf;

/// A filing list this old still has the right industry code.
const MAX_AGE_DAYS: u64 = 365;

pub fn sic_codes(argv: &[String]) -> Result<(), String> {
    let mut offline = false;
    let mut quarters = 2i64;
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--offline" => offline = true,
            "--quarters" => {
                quarters = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("--quarters needs a number")?;
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let todo =
        oe_store::issuers_needing_sic(&mut client, quarters, 500).map_err(|e| e.to_string())?;
    println!("{} companies without an industry code", todo.len());
    let fetcher = Fetcher::new(offline)?;
    let started = std::time::Instant::now();
    let mut batch: Vec<(i64, String, String)> = Vec::new();
    let (mut stored, mut empty, mut failed, mut missing) = (0u64, 0usize, 0usize, 0usize);
    for (n, cik) in todo.iter().enumerate() {
        if n > 0 && n % 500 == 0 {
            println!(
                "  {n} of {} ({:.0} s)",
                todo.len(),
                started.elapsed().as_secs_f64()
            );
            stored += oe_store::store_issuer_sic(&mut client, &batch).map_err(|e| e.to_string())?;
            batch.clear();
        }
        let file = PathBuf::from(SUBMISSIONS_DIR).join(format!("CIK{cik:010}.json"));
        let text = match fetcher.cached(
            &oe_edgar::submissions_url(*cik as u64),
            &file,
            Some(MAX_AGE_DAYS),
        ) {
            Ok(Some(t)) => t,
            Ok(None) => {
                missing += 1;
                continue;
            }
            Err(e) => {
                failed += 1;
                eprintln!("  CIK {cik}: {e}");
                continue;
            }
        };
        match oe_edgar::parse_submissions(&text) {
            Ok(s) => {
                if s.sic.is_empty() {
                    empty += 1;
                }
                batch.push((*cik, s.sic, s.sic_description));
            }
            Err(_) => failed += 1,
        }
    }
    stored += oe_store::store_issuer_sic(&mut client, &batch).map_err(|e| e.to_string())?;
    println!(
        "{stored} stored ({empty} of them the SEC gives no code), {missing} not downloaded (offline), {failed} failed ({:.0} s)",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
