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
    /// Only data sets that end in this year or later (`--since 2020`).
    pub since: Option<i32>,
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
        since: None,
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
            "--since" => {
                let y: i32 = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|y| (2013..=2100).contains(y))
                    .ok_or("--since needs a year such as 2020")?;
                a.since = Some(y);
                a.last = None;
            }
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
    if let Some(y) = a.since {
        listed.retain(|(ds, _)| ds.end.ymd().0 >= y);
    }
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

/// Data sets loaded before the positions are rebuilt for them: one
/// database transaction per batch keeps each rebuild a manageable size.
const REBUILD_EVERY: usize = 6;

fn rebuild(c: &mut oe_store::Client, touched: &[String], full: bool) -> Result<(), String> {
    let t = std::time::Instant::now();
    let b = if full {
        oe_store::rebuild_positions(c)
    } else {
        oe_store::rebuild_positions_for(c, touched)
    }
    .map_err(|e| e.to_string())?;
    println!(
        "positions rebuilt{} in {:.0} s: {} position(s) of {} manager(s) over {} quarter(s); {} value(s) filed in the wrong unit put right, {} share count(s) that cannot be right left out of company totals",
        if full { "" } else { " for the managers and quarters of these data sets" },
        t.elapsed().as_secs_f64(),
        b.positions,
        b.managers,
        b.periods,
        b.rescaled,
        b.suspect
    );
    println!(
        "compared {} quarter(s) with the one before for the Funds pages",
        b.compared_quarters
    );
    Ok(())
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
    // The data sets whose positions need rebuilding.
    let mut touched: Vec<String> = Vec::new();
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
        // A data set already in the log needs no reading (each zip is about
        // 90 MB and took 12 s to read just to be skipped), unless relinking.
        if let Some(c) = client.as_mut().filter(|_| !a.relink) {
            let loaded: bool = c
                .query_one(
                    "SELECT EXISTS (SELECT 1 FROM f13_data_set WHERE name = $1)",
                    &[&ds.name],
                )
                .map_err(|e| e.to_string())?
                .get(0);
            if loaded {
                println!("{ds}: already loaded, skipped");
                continue;
            }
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
            let quarters = read
                .filings
                .iter()
                .map(|f| (f.accession.as_str(), f.period))
                .collect();
            let links = oe_store::link_holdings_checked(
                &read.holdings,
                &idx.names,
                &idx.outstanding,
                &quarters,
            );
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
            if !r.already_loaded || a.relink {
                touched.push(ds.name.clone());
            }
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
        // Positions exist already (an empty database is built once at the end).
        if touched.len() >= REBUILD_EVERY && !a.rebuild {
            if let Some(c) = client.as_mut() {
                let built = !oe_store::f13_periods(c)
                    .map_err(|e| e.to_string())?
                    .is_empty();
                if built {
                    rebuild(c, &touched, false)?;
                    touched.clear();
                }
            }
        }
    }
    if let Some(c) = client.as_mut() {
        let empty = oe_store::f13_periods(c)
            .map_err(|e| e.to_string())?
            .is_empty();
        // What is left of the last batch; or everything, when asked or
        // when nothing is built yet (the full rebuild redoes every quarter,
        // half an hour with years of history).
        if !touched.is_empty() || a.rebuild || empty {
            rebuild(c, &touched, a.rebuild || empty)?;
        }
        if loaded_any || a.rebuild || empty {
            println!("run `oe people-index` so the managers can be searched by name");
        }
    }
    Ok(())
}

/// `oe f13-families [--dir data/13f]`: reads the other managers (who reports
/// whose holdings) from the kept 13F data-set zips into the ledger. Needs the
/// data sets loaded first; safe to repeat. Run `oe registry-build` after.
pub fn f13_families(argv: &[String]) -> Result<(), String> {
    let mut dir = PathBuf::from(DEFAULT_DIR);
    let mut redo = false;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dir" => dir = PathBuf::from(it.next().ok_or("--dir needs a folder")?),
            "--redo" => redo = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let done = if redo {
        std::collections::HashSet::new()
    } else {
        oe_store::loaded_other_manager_sets(&mut client).map_err(|e| e.to_string())?
    };
    let mut zips: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "zip"))
        .collect();
    zips.sort();
    let (mut read, mut added, mut skipped) = (0usize, 0usize, 0usize);
    for z in &zips {
        let set_name = z
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if done.contains(&set_name) {
            skipped += 1;
            continue;
        }
        let bytes = std::fs::read(z).map_err(|e| format!("{}: {e}", z.display()))?;
        let rows = oe_bulk::f13::read_other_managers(&bytes)
            .map_err(|e| format!("{}: {e}", z.display()))?;
        let (r, a) =
            oe_store::load_other_managers(&mut client, &rows).map_err(|e| e.to_string())?;
        oe_store::mark_other_manager_set(&mut client, &set_name, r).map_err(|e| e.to_string())?;
        println!(
            "{}: {r} other managers, {a} new",
            z.file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or_default()
        );
        read += r;
        added += a;
    }
    println!(
        "{} data sets ({skipped} skipped): {read} other managers read, {added} new",
        zips.len()
    );
    Ok(())
}

/// `oe f13-members [--dir data/13f] [--since YEAR] [--redo]`: reads which
/// included manager each information-table line is for from the kept zips of
/// the data sets that are loaded (migration 0026). Safe to repeat.
pub fn f13_members(argv: &[String]) -> Result<(), String> {
    let mut dir = PathBuf::from(DEFAULT_DIR);
    let mut since: Option<i32> = None;
    let mut redo = false;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dir" => dir = PathBuf::from(it.next().ok_or("--dir needs a folder")?),
            "--since" => {
                since = Some(
                    it.next()
                        .and_then(|v| v.parse().ok())
                        .filter(|y| (2013..=2100).contains(y))
                        .ok_or("--since needs a year such as 2020")?,
                )
            }
            "--redo" => redo = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let done = oe_store::member_sets(&mut client).map_err(|e| e.to_string())?;
    let loaded: std::collections::HashSet<String> = client
        .query("SELECT name FROM f13_data_set", &[])
        .map_err(|e| e.to_string())?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let mut sets: Vec<(DataSet, PathBuf)> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter_map(|p| {
            let stem = p.file_name()?.to_string_lossy().into_owned();
            let ds = stem.strip_suffix("_form13f.zip").and_then(DataSet::parse)?;
            Some((ds, p))
        })
        .filter(|(ds, _)| loaded.contains(&ds.name))
        .filter(|(ds, _)| since.is_none_or(|y| ds.end.ymd().0 >= y))
        .collect();
    sets.sort();
    let (mut rows, mut read) = (0u64, 0usize);
    for (ds, path) in &sets {
        if !redo && done.contains(&ds.name) {
            println!("{ds}: already read, skipped");
            continue;
        }
        let t = std::time::Instant::now();
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let data =
            oe_bulk::f13::read_data_set(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        drop(bytes);
        let n = oe_store::load_member_parts(&mut client, ds, &data).map_err(|e| e.to_string())?;
        println!(
            "{ds}: {n} line part(s) naming an included manager ({:.0} s)",
            t.elapsed().as_secs_f64()
        );
        rows += n;
        read += 1;
    }
    println!(
        "{} data set(s) read, {rows} line part(s); the other {} skipped",
        read,
        sets.len() - read
    );
    Ok(())
}

/// `oe f13-moves`: compares every complete 13F quarter with the one before
/// again from the positions already loaded, for the Funds pages. `oe bulk-13f`
/// does this itself; this fills the tables after upgrading without loading
/// anything again. Safe to repeat.
pub fn f13_moves(argv: &[String]) -> Result<(), String> {
    if let Some(a) = argv.first() {
        return Err(format!("unexpected argument {a:?}"));
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let t = std::time::Instant::now();
    let r = oe_store::build_moves(&mut client).map_err(|e| e.to_string())?;
    println!(
        "{} manager-quarter(s); {} quarter(s) compared with the one before, {} company row(s), {} share split(s) read ({:.0} s)",
        r.manager_quarters,
        r.quarters,
        r.companies,
        r.splits,
        t.elapsed().as_secs_f64()
    );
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
        let y = parse_args(&a(&["--since", "2020"])).unwrap();
        assert_eq!((y.since, y.last), (Some(2020), None));
        assert!(parse_args(&a(&["--since", "1999"])).is_err());
        let r = parse_args(&a(&["--relink"])).unwrap();
        assert!(r.relink && r.offline, "relinking reads the zips on disk");
        assert!(parse_args(&a(&["--last", "0"])).is_err());
        assert!(parse_args(&a(&["--nope"])).is_err());
    }
}
