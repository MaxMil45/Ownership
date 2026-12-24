//! `oe bulk-form-d`: private offerings (Form D and D/A) from the SEC's Form D
//! Data Sets (ADR 0019). Downloads each quarterly zip once into
//! `data/form_d/` and loads it; a repeat load writes nothing.

use oe_bulk::form_d::DataSet;
use std::path::PathBuf;

pub const DEFAULT_DIR: &str = "data/form_d";
/// Data sets loaded when no range is given: a year.
pub const DEFAULT_LAST: usize = 4;

#[derive(Debug, PartialEq)]
pub struct ArgsFormD {
    pub last: Option<usize>,
    pub dir: PathBuf,
    pub no_load: bool,
    pub dry_run: bool,
    pub offline: bool,
}

pub fn parse_args(args: &[String]) -> Result<ArgsFormD, String> {
    let mut a = ArgsFormD {
        last: Some(DEFAULT_LAST),
        dir: PathBuf::from(DEFAULT_DIR),
        no_load: false,
        dry_run: false,
        offline: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--last" => {
                let n: usize = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n > 0)
                    .ok_or("--last needs a number of data sets, for example --last 4")?;
                a.last = Some(n);
            }
            "--all" => a.last = None,
            "--dir" => a.dir = super::args::folder(&mut it, "--dir")?,
            "--no-load" => a.no_load = true,
            "--dry-run" => a.dry_run = true,
            "--offline" => a.offline = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    Ok(a)
}

/// (data set, url, file name) oldest first.
type Planned = Vec<(DataSet, String, String)>;

fn plan(a: &ArgsFormD) -> Result<Planned, String> {
    let mut listed: Planned = if a.offline {
        let mut found = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&a.dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(ds) = DataSet::parse_file_name(&name) {
                    found.push((ds, format!("file:{name}"), name));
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
fn list_online() -> Result<Planned, String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let html = client
        .get_text(oe_bulk::form_d::DATA_SETS_PAGE)
        .map_err(|e| e.to_string())?;
    let links = oe_bulk::form_d::parse_data_set_links(&html);
    if links.is_empty() {
        return Err(format!(
            "no Form D data set links found on {}; the page may have changed",
            oe_bulk::form_d::DATA_SETS_PAGE
        ));
    }
    Ok(links)
}

#[cfg(not(feature = "net"))]
fn list_online() -> Result<Planned, String> {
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

pub fn bulk_form_d(argv: &[String]) -> Result<(), String> {
    let a = parse_args(argv)?;
    let sets = plan(&a)?;
    if sets.is_empty() {
        return Err(format!(
            "no data sets to handle{}",
            if a.offline {
                format!(" (no *_d.zip in {})", a.dir.display())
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
    if a.dry_run {
        for (ds, url, _) in &sets {
            println!("{ds}  {url}");
        }
        return Ok(());
    }
    let mut client = if a.no_load {
        None
    } else {
        let url = std::env::var("DATABASE_URL").map_err(|_| {
            "set DATABASE_URL to load into PostgreSQL (or use --no-load)".to_string()
        })?;
        let mut c = oe_store::connect(&url).map_err(|e| e.to_string())?;
        oe_store::check_schema(&mut c).map_err(|e| e.to_string())?;
        Some(c)
    };
    let (mut new_filings, mut new_persons) = (0u64, 0u64);
    for (ds, url, file) in &sets {
        let path = a.dir.join(file);
        if !path.exists() {
            let t = std::time::Instant::now();
            let n = download(url, &path)?;
            println!(
                "{ds}: downloaded {:.1} MB in {:.0} s",
                n as f64 / 1e6,
                t.elapsed().as_secs_f64()
            );
        }
        let Some(c) = client.as_mut() else {
            continue;
        };
        let t = std::time::Instant::now();
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let read = oe_bulk::form_d::read_data_set(&bytes)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        drop(bytes);
        let source = if url.starts_with("file:") {
            format!("{}/{file}", oe_bulk::form_d::DATA_SETS_PAGE)
        } else {
            url.clone()
        };
        let r = oe_store::load_form_d_data_set(c, &ds.name(), &source, &read)
            .map_err(|e| e.to_string())?;
        new_filings += r.filings;
        new_persons += r.related_persons;
        println!(
            "{ds}: {} filing(s) read ({} test, {} unreadable left out); loaded {} new, {} already in the ledger, {} related person(s) ({:.1} s)",
            read.filings.len(),
            read.test_filings,
            read.bad_filings,
            r.filings,
            r.already_loaded,
            r.related_persons,
            t.elapsed().as_secs_f64()
        );
    }
    if client.is_some() && new_filings > 0 {
        println!(
            "{new_filings} new filing(s) and {new_persons} related person(s); run `oe registry-build` to link related persons to investors"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn arguments() {
        let a = parse_args(&s(&[])).unwrap();
        assert_eq!(a.last, Some(DEFAULT_LAST));
        let a = parse_args(&s(&["--all", "--offline", "--dir", "x"])).unwrap();
        assert_eq!((a.last, a.offline, a.dir), (None, true, PathBuf::from("x")));
        assert!(parse_args(&s(&["--last", "0"])).is_err());
        assert!(parse_args(&s(&["--bogus"])).is_err());
    }
}
