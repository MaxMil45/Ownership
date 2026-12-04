//! `oe bulk-nport`: what each mutual fund and ETF held, from the SEC's Form
//! N-PORT Data Sets (ADR 0014). Downloads each quarter's zip once into
//! `data/nport/`, links the stock holdings to companies and loads them.

use oe_bulk::nport::NportSet;
use std::path::PathBuf;

pub const DEFAULT_DIR: &str = "data/nport";
/// Two years of quarters (the decision in ADR 0014).
pub const DEFAULT_LAST: usize = 8;

#[derive(Debug, PartialEq)]
pub struct ArgsNport {
    pub last: usize,
    pub dir: PathBuf,
    pub offline: bool,
    pub no_load: bool,
    /// Load data sets already loaded again (new links).
    pub relink: bool,
}

pub fn parse_args(args: &[String]) -> Result<ArgsNport, String> {
    let mut a = ArgsNport {
        last: DEFAULT_LAST,
        dir: PathBuf::from(DEFAULT_DIR),
        offline: false,
        no_load: false,
        relink: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--last" => {
                a.last = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| (1..=40).contains(n))
                    .ok_or("--last needs a number of quarters, 1 to 40")?
            }
            "--dir" => a.dir = super::args::folder(&mut it, "--dir")?,
            "--offline" => a.offline = true,
            "--no-load" => a.no_load = true,
            "--relink" => {
                a.relink = true;
                a.offline = true;
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    Ok(a)
}

fn plan(a: &ArgsNport) -> Result<Vec<NportSet>, String> {
    let mut sets: Vec<NportSet> = if a.offline {
        std::fs::read_dir(&a.dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let n = e.file_name().to_string_lossy().into_owned();
                        n.strip_suffix("_nport.zip").and_then(NportSet::parse)
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        list_online()?
    };
    sets.sort();
    let skip = sets.len().saturating_sub(a.last);
    sets.drain(..skip);
    Ok(sets)
}

#[cfg(feature = "net")]
fn list_online() -> Result<Vec<NportSet>, String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let html = client
        .get_text(oe_bulk::nport::DATA_SETS_PAGE)
        .map_err(|e| e.to_string())?;
    let sets = oe_bulk::nport::parse_nport_links(&html);
    if sets.is_empty() {
        return Err(format!(
            "no N-PORT data set links found on {}; the page may have changed",
            oe_bulk::nport::DATA_SETS_PAGE
        ));
    }
    Ok(sets)
}

#[cfg(not(feature = "net"))]
fn list_online() -> Result<Vec<NportSet>, String> {
    Err("this build has no network support; use --offline with zips already downloaded".into())
}

#[cfg(feature = "net")]
fn download(url: &str, path: &std::path::Path) -> Result<u64, String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let part = path.with_extension("zip.part");
    let n = client.save_to_file(url, &part).map_err(|e| e.to_string())?;
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(n)
}

#[cfg(not(feature = "net"))]
fn download(_url: &str, _path: &std::path::Path) -> Result<u64, String> {
    Err("this build has no network support".into())
}

pub fn bulk_nport(argv: &[String]) -> Result<(), String> {
    let a = parse_args(argv)?;
    let sets = plan(&a)?;
    if sets.is_empty() {
        return Err(format!(
            "no N-PORT data sets to handle in {}",
            a.dir.display()
        ));
    }
    std::fs::create_dir_all(&a.dir).map_err(|e| format!("{}: {e}", a.dir.display()))?;
    println!(
        "{} data set(s): {} to {}",
        sets.len(),
        sets[0],
        sets[sets.len() - 1]
    );
    let mut client = if a.no_load {
        None
    } else {
        let url = std::env::var("DATABASE_URL").map_err(|_| {
            "set DATABASE_URL to load into PostgreSQL (or use --no-load)".to_string()
        })?;
        Some(oe_store::connect(&url).map_err(|e| e.to_string())?)
    };
    let mut indexes = None;
    let mut loaded_any = false;
    for set in &sets {
        let path = a.dir.join(set.file_name());
        if !path.exists() {
            let t = std::time::Instant::now();
            let n = download(&set.url(), &path)?;
            println!(
                "{set}: downloaded {:.0} MB in {:.0} s",
                n as f64 / 1e6,
                t.elapsed().as_secs_f64()
            );
        }
        let Some(c) = client.as_mut() else {
            continue;
        };
        if !a.relink
            && oe_store::nport_sets(c)
                .map_err(|e| e.to_string())?
                .contains(&set.name())
        {
            println!("{set}: already loaded, skipped");
            continue;
        }
        let t = std::time::Instant::now();
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let read =
            oe_bulk::nport::read_nport(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        drop(bytes);
        if indexes.is_none() {
            indexes = Some((
                oe_store::issuer_name_index(c).map_err(|e| e.to_string())?,
                oe_store::ticker_index(c).map_err(|e| e.to_string())?,
            ));
        }
        let (index, tickers) = indexes.as_ref().expect("built above");
        let links = oe_store::link_fund_holdings(&read.holdings, index, tickers);
        let value: f64 = read.holdings.iter().map(|h| h.value_usd).sum();
        let linked_value: f64 = read
            .holdings
            .iter()
            .zip(&links)
            .filter(|(_, l)| l.0.is_some())
            .map(|(h, _)| h.value_usd)
            .sum();
        let r = oe_store::load_nport_set(c, &set.name(), &set.url(), &read, &links, a.relink)
            .map_err(|e| e.to_string())?;
        loaded_any = true;
        println!(
            "{set}: {} report(s), {} holding row(s), {} of them stock in shares, summed to {} holding(s); loaded {} report(s), {} holding(s), {} linked to a company ({} by ticker; {:.1}% of the value) ({:.0} s)",
            read.filings.len(),
            read.table_rows,
            read.stock_rows,
            read.holdings.len(),
            r.filings,
            r.holdings,
            r.linked,
            r.by_ticker,
            if value > 0.0 { linked_value / value * 100.0 } else { 0.0 },
            t.elapsed().as_secs_f64()
        );
    }
    if let (Some(c), true) = (client.as_mut(), loaded_any) {
        let n = oe_store::rebuild_nport_current(c).map_err(|e| e.to_string())?;
        println!("{n} fund report(s) current (one per fund and date)");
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
        assert_eq!((p.last, p.offline, p.relink), (DEFAULT_LAST, false, false));
        let r = parse_args(&a(&["--relink", "--last", "2"])).unwrap();
        assert!(r.relink && r.offline && r.last == 2);
        assert!(parse_args(&a(&["--last", "0"])).is_err());
        assert!(parse_args(&a(&["--nope"])).is_err());
    }
}
