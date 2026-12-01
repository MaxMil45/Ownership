//! `oe bulk-13f`: institutional managers' quarterly holdings from the SEC's
//! Form 13F Data Sets (ADR 0012). Downloads each zip once into `data/13f/`,
//! links holdings to companies, loads them, and rebuilds each manager's
//! positions.

use oe_bulk::f13::DataSet;
use std::path::PathBuf;

pub const DEFAULT_DIR: &str = "data/13f";
/// Data sets loaded when no range is given: a year and a quarter, so every
/// quarter of the last year can be compared with the one before.
pub const DEFAULT_LAST: usize = 5;

#[derive(Debug, PartialEq)]
pub struct Args13f {
    /// The newest this many data sets; `None` with `all`.
    pub last: Option<usize>,
    pub dir: PathBuf,
    pub no_load: bool,
    pub dry_run: bool,
    pub offline: bool,
    /// Rebuild the positions even if nothing new was loaded.
    pub rebuild: bool,
    /// Link the holdings of data sets already loaded again (after
    /// `oe sec-companies`, or a better name matcher), from the kept zips.
    pub relink: bool,
}

pub fn parse_args(args: &[String]) -> Result<Args13f, String> {
    let mut a = Args13f {
        last: Some(DEFAULT_LAST),
        dir: PathBuf::from(DEFAULT_DIR),
        no_load: false,
        dry_run: false,
        offline: false,
        rebuild: false,
        relink: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--last" => {
                let n: usize = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("--last needs a number of data sets, for example --last 5")?;
                a.last = Some(n);
            }
            "--all" => a.last = None,
            "--dir" => a.dir = super::args::folder(&mut it, "--dir")?,
            "--no-load" => a.no_load = true,
            "--dry-run" => a.dry_run = true,
            "--offline" => a.offline = true,
            "--rebuild" => a.rebuild = true,
            "--relink" => {
                a.relink = true;
                // The zips on disk are what was loaded.
                a.offline = true;
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    Ok(a)
}

fn plan(a: &Args13f) -> Result<Vec<(DataSet, String)>, String> {
    let mut listed: Vec<(DataSet, String)> = if a.offline {
        let mut found = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&a.dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(ds) = name.strip_suffix("_form13f.zip").and_then(DataSet::parse) {
                    found.push((ds, format!("file:{name}")));
                }
            }
        }
        found.sort();
        found
    } else {
        list_online()?
    };
    if let Some(n) = a.last {
        let skip = listed.len().saturating_sub(n);
        listed.drain(..skip);
    }
    Ok(listed)
}

#[cfg(feature = "net")]
fn list_online() -> Result<Vec<(DataSet, String)>, String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let html = client
        .get_text(oe_bulk::f13::DATA_SETS_PAGE)
        .map_err(|e| e.to_string())?;
    let links = oe_bulk::f13::parse_data_set_links(&html);
    if links.is_empty() {
        return Err(format!(
            "no 13F data set links found on {}; the page may have changed",
            oe_bulk::f13::DATA_SETS_PAGE
        ));
    }
    Ok(links)
}

#[cfg(not(feature = "net"))]
fn list_online() -> Result<Vec<(DataSet, String)>, String> {
    Err("this build has no network support; use --offline with zips already downloaded".into())
}

#[cfg(feature = "net")]
fn download(url: &str, path: &std::path::Path) -> Result<u64, String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    // Written under another name first, so a broken download is never
    // taken for a complete zip.
    let part = path.with_extension("zip.part");
    let n = client.save_to_file(url, &part).map_err(|e| e.to_string())?;
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(n)
}

#[cfg(not(feature = "net"))]
fn download(_url: &str, _path: &std::path::Path) -> Result<u64, String> {
    Err("this build has no network support".into())
}

pub fn bulk_13f(argv: &[String]) -> Result<(), String> {
    let a = parse_args(argv)?;
    let sets = plan(&a)?;
    if sets.is_empty() {
        return Err(format!(
            "no data sets to handle{}",
            if a.offline {
                format!(" (no *_form13f.zip in {})", a.dir.display())
            } else {
                String::new()
            }
        ));
    }
    std::fs::create_dir_all(&a.dir).map_err(|e| format!("{}: {e}", a.dir.display()))?;
    println!(
        "{} data set(s): {} to {}",
        sets.len(),
        sets[0].0,
        sets[sets.len() - 1].0
    );
    let mut client = if a.no_load || a.dry_run {
        None
    } else {
        let url = std::env::var("DATABASE_URL").map_err(|_| {
            "set DATABASE_URL to load into PostgreSQL (or use --no-load)".to_string()
        })?;
        let mut c = oe_store::connect(&url).map_err(|e| e.to_string())?;
        oe_store::check_schema(&mut c).map_err(|e| e.to_string())?;
        Some(c)
    };
    let mut index = None;
    let mut loaded_any = false;
    for (ds, url) in &sets {
        let path = a.dir.join(ds.file_name());
        if !path.exists() {
            let t = std::time::Instant::now();
            let n = download(url, &path)?;
            println!(
                "{ds}: downloaded {:.1} MB in {:.0} s",
                n as f64 / 1e6,
                t.elapsed().as_secs_f64()
            );
        }
        if a.no_load {
            continue;
        }
        let t = std::time::Instant::now();
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let read =
            oe_bulk::f13::read_data_set(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        drop(bytes);
        let source = if url.starts_with("file:") {
            format!("{}/{}", oe_bulk::f13::DATA_SETS_PAGE, ds.file_name())
        } else {
            url.clone()
        };
        let mut line = format!(
            "{ds}: {} filing(s), {} information-table row(s) summed to {} holding(s); {} row(s) and {} filing(s) unreadable",
            read.filings.len(),
            read.table_rows,
            read.holdings.len(),
            read.bad_rows,
            read.bad_filings
        );
        if let Some(c) = client.as_mut() {
            if index.is_none() {
                index = Some(oe_store::issuer_name_index(c).map_err(|e| e.to_string())?);
            }
            let idx: &oe_store::IssuerIndex = index.as_ref().expect("built above");
            let links =
                oe_store::link_holdings_checked(&read.holdings, &idx.names, &idx.outstanding);
            let linked_value: f64 = read
                .holdings
                .iter()
                .zip(&links)
                .filter(|(_, l)| l.is_some())
                .map(|(h, _)| h.value)
                .sum();
            let value: f64 = read.holdings.iter().map(|h| h.value).sum();
            let r = oe_store::load_data_set(c, ds, &source, &read, &links, &idx.sec_only)
                .map_err(|e| e.to_string())?;
            if r.already_loaded && a.relink {
                let rl = oe_store::relink_data_set(c, ds, &read, &links, &idx.sec_only)
                    .map_err(|e| e.to_string())?;
                loaded_any = true;
                line.push_str(&format!(
                    "; relinked: {} of {} holding(s) linked to a company, {} through the SEC's company list ({:.1}% of the value)",
                    rl.linked,
                    rl.holdings,
                    rl.by_sec_list,
                    if value > 0.0 { linked_value / value * 100.0 } else { 0.0 }
                ));
            } else if r.already_loaded {
                line.push_str("; already loaded, skipped");
            } else {
                loaded_any = true;
                line.push_str(&format!(
                    "; loaded {} new filing(s), {} holding(s), {} linked to a company ({:.0}% of the value)",
                    r.filings,
                    r.holdings,
                    r.linked,
                    if value > 0.0 { linked_value / value * 100.0 } else { 0.0 }
                ));
            }
        }
        println!("{line} ({:.0} s)", t.elapsed().as_secs_f64());
    }
    if let Some(c) = client.as_mut() {
        let empty = oe_store::f13_periods(c)
            .map_err(|e| e.to_string())?
            .is_empty();
        if loaded_any || a.rebuild || empty {
            let t = std::time::Instant::now();
            let b = oe_store::rebuild_positions(c).map_err(|e| e.to_string())?;
            println!(
                "positions rebuilt in {:.0} s: {} position(s) of {} manager(s) over {} quarter(s); {} value(s) filed in the wrong unit put right, {} share count(s) that cannot be right left out of company totals",
                t.elapsed().as_secs_f64(),
                b.positions,
                b.managers,
                b.periods,
                b.rescaled,
                b.suspect
            );
            println!("run `oe people-index` so the managers can be searched by name");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn args() {
        let p = parse_args(&[]).unwrap();
        assert_eq!(
            (p.last, p.dir.clone()),
            (Some(DEFAULT_LAST), PathBuf::from(DEFAULT_DIR))
        );
        let p = parse_args(&a(&["--last", "2", "--offline", "--dry-run"])).unwrap();
        assert_eq!(p.last, Some(2));
        assert!(p.offline && p.dry_run && !p.no_load);
        assert_eq!(parse_args(&a(&["--all"])).unwrap().last, None);
        let r = parse_args(&a(&["--relink"])).unwrap();
        assert!(r.relink && r.offline, "relinking reads the zips on disk");
        assert!(parse_args(&a(&["--last", "0"])).is_err());
        assert!(parse_args(&a(&["--nope"])).is_err());
    }
}
