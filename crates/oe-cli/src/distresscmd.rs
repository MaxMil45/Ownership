//! Inputs of `company.bankruptcy@1` (ADR 0016 addendum 4): `oe sec-filing-items` reads
//! the SEC's bulk `submissions.zip` for 8-K items and late-filing notices, and
//! `oe companyfacts-financials` reads `companyfacts.zip` for financials as first reported.

use std::path::{Path, PathBuf};

const SUBMISSIONS_ZIP: &str = "data/sec/submissions.zip";
const COMPANYFACTS_ZIP: &str = "data/sec/companyfacts.zip";

/// `--zip <file>`, `--offline` and `--refresh`; anything else is an error.
fn zip_args(argv: &[String], default: &str) -> Result<(PathBuf, bool, bool), String> {
    let mut path = PathBuf::from(default);
    let mut offline = false;
    let mut refresh = false;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--zip" => path = PathBuf::from(it.next().ok_or("--zip needs a file")?),
            "--offline" => offline = true,
            "--refresh" => refresh = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if offline && refresh {
        return Err("--offline and --refresh do not go together".into());
    }
    Ok((path, offline, refresh))
}

/// Downloads `url` to `path` (through a `.part` file) unless it is already
/// there; `refresh` downloads it again (the old file stays until the new one
/// is complete).
fn ensure_zip(path: &Path, url: &str, offline: bool, refresh: bool) -> Result<(), String> {
    if path.exists() && !refresh {
        return Ok(());
    }
    if offline {
        return Err(format!("{} does not exist (--offline)", path.display()));
    }
    #[cfg(feature = "net")]
    {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        let part = path.with_extension("zip.part");
        let edgar = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
        println!("downloading {url} -> {} ...", path.display());
        let n = edgar.save_to_file(url, &part).map_err(|e| e.to_string())?;
        std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("downloaded {:.1} MB", n as f64 / 1e6);
        Ok(())
    }
    #[cfg(not(feature = "net"))]
    {
        let _ = url;
        Err("this build has no `net` feature; pass an existing --zip".into())
    }
}

fn connect() -> Result<oe_store::Client, String> {
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    oe_store::connect(&url).map_err(|e| e.to_string())
}

/// `CIK0000320193.json` or `CIK0000320193-submissions-001.json` -> 320193.
fn cik_of(name: &str) -> Option<i64> {
    let file = name.rsplit('/').next()?;
    let digits = file.strip_prefix("CIK")?.get(..10)?;
    digits.parse().ok()
}

/// `oe sec-filing-items [--zip data/sec/submissions.zip] [--offline]`.
pub fn sec_filing_items(argv: &[String]) -> Result<(), String> {
    let (path, offline, refresh) = zip_args(argv, SUBMISSIONS_ZIP)?;
    ensure_zip(&path, oe_edgar::SUBMISSIONS_ZIP_URL, offline, refresh)?;
    let mut client = connect()?;
    let started = std::time::Instant::now();
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let archive =
        oe_bulk::zip::Archive::open(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut files, mut failed, mut added) = (0usize, 0usize, 0u64);
    let mut companies = std::collections::HashSet::new();
    let mut batch = Vec::new();
    for entry in &archive.entries {
        let Some(cik) = cik_of(&entry.name) else {
            continue;
        };
        let data = archive
            .read(entry)
            .map_err(|e| format!("{}: {e}", entry.name))?;
        let text = String::from_utf8_lossy(&data);
        let filings = if entry.name.contains("-submissions-") {
            oe_edgar::parse_history_page(&text).map_err(|e| e.to_string())
        } else {
            oe_edgar::parse_submissions(&text)
                .map(|s| s.recent)
                .map_err(|e| e.to_string())
        };
        match filings {
            Ok(list) => {
                files += 1;
                let rows = oe_store::filing_item_rows(cik, &list);
                if !rows.is_empty() {
                    companies.insert(cik);
                }
                batch.extend(rows);
            }
            Err(e) => {
                failed += 1;
                if failed <= 5 {
                    eprintln!("  {}: {e}", entry.name);
                }
            }
        }
        if batch.len() >= 50_000 {
            added += oe_store::load_filing_items(&mut client, &batch).map_err(|e| e.to_string())?;
            batch.clear();
        }
    }
    added += oe_store::load_filing_items(&mut client, &batch).map_err(|e| e.to_string())?;
    oe_store::log_bulk_load(
        &mut client,
        "submissions.zip",
        companies.len() as i64,
        added as i64,
    )
    .map_err(|e| e.to_string())?;
    println!(
        "submissions.zip: {files} files read ({failed} unreadable), {} companies with 8-Ks or late notices, {added} new rows, {:.0} s",
        companies.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// `oe companyfacts-financials [--zip data/sec/companyfacts.zip] [--offline]`.
pub fn companyfacts_financials(argv: &[String]) -> Result<(), String> {
    let (path, offline, refresh) = zip_args(argv, COMPANYFACTS_ZIP)?;
    ensure_zip(&path, oe_edgar::COMPANYFACTS_ZIP_URL, offline, refresh)?;
    let mut client = connect()?;
    let started = std::time::Instant::now();
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let archive =
        oe_bulk::zip::Archive::open(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut companies, mut failed, mut stored) = (0usize, 0usize, 0u64);
    let mut batch = Vec::new();
    for entry in &archive.entries {
        let Some(cik) = cik_of(&entry.name) else {
            continue;
        };
        let data = archive
            .read(entry)
            .map_err(|e| format!("{}: {e}", entry.name))?;
        // The SEC ships some companies as an empty `{}`: nothing to read, not an error.
        if data.trim_ascii() == b"{}" {
            continue;
        }
        match oe_edgar::parse_companyfacts_financials(&String::from_utf8_lossy(&data)) {
            Ok((_, facts)) => {
                if !facts.is_empty() {
                    companies += 1;
                }
                batch.extend(facts.into_iter().map(|f| (cik, f)));
            }
            Err(e) => {
                failed += 1;
                if failed <= 5 {
                    eprintln!("  {}: {e}", entry.name);
                }
            }
        }
        if batch.len() >= 100_000 {
            stored +=
                oe_store::load_financial_facts(&mut client, &batch).map_err(|e| e.to_string())?;
            batch.clear();
        }
    }
    stored += oe_store::load_financial_facts(&mut client, &batch).map_err(|e| e.to_string())?;
    oe_store::log_bulk_load(
        &mut client,
        "companyfacts.zip",
        companies as i64,
        stored as i64,
    )
    .map_err(|e| e.to_string())?;
    println!(
        "companyfacts.zip: {companies} companies with US-GAAP facts ({failed} unreadable), {stored} facts stored or moved earlier, {:.0} s",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cik_from_bulk_file_names() {
        assert_eq!(cik_of("CIK0000320193.json"), Some(320_193));
        assert_eq!(cik_of("CIK0000320193-submissions-001.json"), Some(320_193));
        assert_eq!(cik_of("folder/CIK0001318605.json"), Some(1_318_605));
        assert_eq!(cik_of("README.txt"), None);
    }

    #[test]
    fn zip_arguments() {
        let (p, off, refresh) = zip_args(&["--offline".into()], SUBMISSIONS_ZIP).unwrap();
        assert_eq!(
            (p, off, refresh),
            (PathBuf::from(SUBMISSIONS_ZIP), true, false)
        );
        let (_, off, refresh) = zip_args(&["--refresh".into()], SUBMISSIONS_ZIP).unwrap();
        assert_eq!((off, refresh), (false, true));
        assert!(zip_args(&["--offline".into(), "--refresh".into()], SUBMISSIONS_ZIP).is_err());
        assert!(zip_args(&["--bogus".into()], SUBMISSIONS_ZIP).is_err());
    }
}
