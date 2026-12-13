//! `oe aliases`: the former names of companies, from the SEC's filing list
//! of each company (the same files `oe shares-outstanding` and `oe
//! sic-codes` keep in `data/sec/submissions/`).

use super::sharescmd::{Fetcher, SUBMISSIONS_DIR};
use std::path::PathBuf;

/// Names change rarely: a list this old is still right.
const MAX_AGE_DAYS: u64 = 365;

/// `2021-10-27T00:00:00.000Z` -> `2021-10-27`; nothing if it is not a date.
fn day(s: &str) -> Option<String> {
    let d = s.get(..10)?;
    (d.len() == 10 && d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-').then(|| d.to_string())
}

pub fn aliases(argv: &[String]) -> Result<(), String> {
    let mut offline = false;
    for arg in argv {
        match arg.as_str() {
            "--offline" => offline = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let ciks = oe_store::issuers_for_aliases(&mut client).map_err(|e| e.to_string())?;
    println!("{} companies", ciks.len());
    let fetcher = Fetcher::new(offline)?;
    let started = std::time::Instant::now();
    let mut rows: Vec<(i64, String, Option<String>, Option<String>)> = Vec::new();
    let (mut with_names, mut missing, mut failed) = (0usize, 0usize, 0usize);
    for (n, cik) in ciks.iter().enumerate() {
        if n > 0 && n % 1000 == 0 {
            println!(
                "  {n} of {} ({:.0} s)",
                ciks.len(),
                started.elapsed().as_secs_f64()
            );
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
        let Ok(former_names) = oe_edgar::parse_former_names(&text) else {
            failed += 1;
            continue;
        };
        if !former_names.is_empty() {
            with_names += 1;
        }
        for f in &former_names {
            rows.push((*cik, f.name.clone(), day(&f.from), day(&f.to)));
        }
    }
    let stored = oe_store::replace_issuer_aliases(&mut client, &rows).map_err(|e| e.to_string())?;
    println!(
        "{stored} former names of {with_names} companies stored; {missing} companies not downloaded (offline), {failed} failed ({:.0} s)",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// `oe company-directory`: one name per known company (migration 0025).
pub fn company_directory(argv: &[String]) -> Result<(), String> {
    if let Some(arg) = argv.first() {
        return Err(format!("unexpected argument {arg:?}"));
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    let c = oe_store::replace_issuer_directory(&mut client).map_err(|e| e.to_string())?;
    println!(
        "{} companies: {} from their own Forms 3/4/5, {} from the SEC's ticker list, {} named only by funds ({:.0} s)",
        c.forms345 + c.sec_list + c.f13,
        c.forms345,
        c.sec_list,
        c.f13,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates_are_cut_to_the_day() {
        assert_eq!(
            super::day("2021-10-27T00:00:00.000Z").as_deref(),
            Some("2021-10-27")
        );
        assert_eq!(super::day(""), None);
        assert_eq!(super::day("not a date at all"), None);
    }
}
