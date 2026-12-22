//! `oe npx`: how funds and 13F managers voted, from the SEC's Form N-PX
//! filings (ADR 0021). Lists them in the quarterly full indexes, downloads
//! each submission once, keeps a reduced compressed copy under `data/npx/`
//! (no addresses or people's names) and loads the votes on companies we can
//! link. Resumable: what is kept is not downloaded again, what is loaded is
//! not loaded again.

use oe_bulk::npx::{self, NpxFiling};
use oe_core::Date;
use oe_edgar::{parse_form_index, IndexEntry};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub const DEFAULT_DIR: &str = "data/npx";
/// Downloads at once (the shared limiter still spaces them to 8 a second).
#[cfg(feature = "net")]
const THREADS: usize = 6;
/// A load transaction holds about this many summed rows.
const BATCH_ROWS: usize = 400_000;

#[derive(Debug, PartialEq)]
pub struct ArgsNpx {
    pub dir: PathBuf,
    /// First quarter of filings (year, quarter).
    pub since: (i32, u32),
    /// Stop downloading after this many filings (a random part of them).
    pub max: Option<usize>,
    pub offline: bool,
    pub no_load: bool,
    /// Empty the tables and load every kept filing again (new links).
    pub relink: bool,
    /// Do nothing unless a first load was made (for `update.ps1`).
    pub if_loaded: bool,
}

fn parse_quarter(v: &str) -> Option<(i32, u32)> {
    let (y, q) = v.split_once(['q', 'Q'])?;
    let q: u32 = q.parse().ok().filter(|q| (1..=4).contains(q))?;
    let y: i32 = y.parse().ok().filter(|_| y.len() == 4)?;
    ((y, q) >= npx::FIRST_QUARTER).then_some((y, q))
}

pub fn parse_args(args: &[String]) -> Result<ArgsNpx, String> {
    let mut a = ArgsNpx {
        dir: PathBuf::from(DEFAULT_DIR),
        since: npx::FIRST_QUARTER,
        max: None,
        offline: false,
        no_load: false,
        relink: false,
        if_loaded: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dir" => a.dir = super::args::folder(&mut it, "--dir")?,
            "--since" => {
                a.since = it.next().and_then(|v| parse_quarter(v)).ok_or(
                    "--since needs a quarter from 2024q3 on (structured filings), like 2025q3",
                )?
            }
            "--max" => a.max = Some(super::args::positive(&mut it, "--max")?),
            "--offline" => a.offline = true,
            "--no-load" => a.no_load = true,
            "--relink" => {
                a.relink = true;
                a.offline = true;
            }
            "--if-loaded" => a.if_loaded = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if a.relink && a.no_load {
        return Err("--relink loads; it cannot be used with --no-load".into());
    }
    Ok(a)
}

/// The quarters from `since` to the one holding `today`.
pub fn quarters(since: (i32, u32), today: Date) -> Vec<(i32, u32)> {
    let (y, m, _) = today.ymd();
    let last = (y, (m - 1) / 3 + 1);
    let mut out = Vec::new();
    let mut at = since;
    while at <= last {
        out.push(at);
        at = if at.1 == 4 {
            (at.0 + 1, 1)
        } else {
            (at.0, at.1 + 1)
        };
    }
    out
}

/// Whether a quarter's full index can still change: the quarter is the current
/// one or ended less than ten days ago.
#[cfg(any(feature = "net", test))]
pub fn still_open(q: (i32, u32), today: Date) -> bool {
    let next = if q.1 == 4 {
        (q.0 + 1, 1)
    } else {
        (q.0, q.1 + 1)
    };
    let next_start =
        Date::from_ymd(next.0, (next.1 - 1) * 3 + 1, 1).expect("first day of a quarter");
    today < next_start.add_days(10)
}

/// A quarter's kept index: `.idx` once taken after the quarter closed,
/// `.open.idx` while it can still grow.
fn index_path(dir: &Path, q: (i32, u32), open: bool) -> PathBuf {
    let open = if open { ".open" } else { "" };
    dir.join("index")
        .join(format!("{}q{}{open}.form.idx", q.0, q.1))
}

/// The header and the N-PX rows of a full index (about 45 MB of other forms
/// are not worth keeping).
#[cfg(any(feature = "net", test))]
pub fn npx_rows(index: &str) -> String {
    let mut out = String::new();
    let mut header = true;
    for line in index.lines() {
        if header || line.starts_with("N-PX") {
            out.push_str(line);
            out.push('\n');
        }
        if header && line.starts_with("---") {
            header = false;
        }
    }
    out
}

fn cache_path(dir: &Path, accession: &str) -> PathBuf {
    dir.join("filings").join(format!("{accession}.tsv.gz"))
}

/// A stable mixing order, so a partial download is a random sample.
fn shuffled(accession: &str) -> String {
    oe_core::sha256_hex(accession.as_bytes())
}

fn cached_accessions(dir: &Path) -> HashSet<String> {
    std::fs::read_dir(dir.join("filings"))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    n.strip_suffix(".tsv.gz").map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn read_cached(dir: &Path, accession: &str) -> Result<NpxFiling, String> {
    let path = cache_path(dir, accession);
    let z = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = oe_bulk::gzip::gunzip(&z).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8(text).map_err(|e| format!("{}: {e}", path.display()))?;
    npx::from_cache(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_atomically(path: &Path, data: &[u8]) -> Result<(), String> {
    let part = path.with_extension("part");
    std::fs::write(&part, data).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(feature = "net")]
fn refresh_indexes(a: &ArgsNpx, today: Date) -> Result<(), String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    for q in quarters(a.since, today) {
        let open = still_open(q, today);
        if !open && index_path(&a.dir, q, false).exists() {
            continue;
        }
        let path = index_path(&a.dir, q, open);
        let fresh = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_secs() < 6 * 3600);
        if open && fresh {
            continue;
        }
        let day = Date::from_ymd(q.0, (q.1 - 1) * 3 + 1, 1).expect("first day");
        let bytes = client
            .get_bytes(&oe_edgar::full_index_url(day))
            .map_err(|e| e.to_string())?;
        let rows = npx_rows(&oe_edgar::decode_body(bytes));
        write_atomically(&path, rows.as_bytes())?;
        if !open {
            let _ = std::fs::remove_file(index_path(&a.dir, q, true));
        }
        println!("{}q{}: full index read", q.0, q.1);
    }
    Ok(())
}

#[cfg(not(feature = "net"))]
fn refresh_indexes(_a: &ArgsNpx, _today: Date) -> Result<(), String> {
    Err("this build has no network support; use --offline with filings already kept".into())
}

/// The N-PX and N-PX/A filings of the kept indexes.
fn listed(a: &ArgsNpx, today: Date) -> Result<Vec<IndexEntry>, String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for q in quarters(a.since, today) {
        let Ok(bytes) = std::fs::read(index_path(&a.dir, q, false))
            .or_else(|_| std::fs::read(index_path(&a.dir, q, true)))
        else {
            continue;
        };
        let index = parse_form_index(&oe_edgar::decode_body(bytes));
        for e in index.unique_filings(&["N-PX", "N-PX/A"]) {
            if let Some(acc) = e.accession() {
                if seen.insert(acc.to_string()) {
                    out.push(e.clone());
                }
            }
        }
    }
    Ok(out)
}

/// `.../data/34066/<accession>.txt` as `.../data/34066/<no dashes>/<accession>.txt`.
#[cfg(any(feature = "net", test))]
pub fn folder_url(url: &str, accession: &str) -> String {
    let folder = accession.replace('-', "");
    match url.rsplit_once('/') {
        Some((head, file)) => format!("{head}/{folder}/{file}"),
        None => url.to_string(),
    }
}

/// Downloads, reduces and keeps each filing of `todo`; returns how many
/// failed. A submission read and then deleted: only the reduced copy stays.
#[cfg(feature = "net")]
fn download(dir: &Path, todo: &[IndexEntry]) -> Result<usize, String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let tmp = dir.join("tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let bytes = std::sync::atomic::AtomicU64::new(0);
    let failures: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let started = std::time::Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..THREADS.min(todo.len()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(entry) = todo.get(i) else {
                    break;
                };
                let accession = entry.accession().unwrap_or_default();
                let fetch = || -> Result<u64, String> {
                    let file = tmp.join(format!("{accession}.txt"));
                    let mut last = String::new();
                    // A dropped connection or a busy server: twice more, the
                    // last time from the filing's own folder (the short
                    // address can time out for good).
                    let url = entry.url();
                    let folder = folder_url(&url, accession);
                    for (wait, url) in [(0, &url), (5, &url), (30, &folder)] {
                        std::thread::sleep(std::time::Duration::from_secs(wait));
                        match client.save_to_file(url, &file) {
                            Ok(n) => {
                                let raw = std::fs::read(&file).map_err(|e| e.to_string())?;
                                let text = oe_edgar::decode_body(raw);
                                let parsed = npx::parse_submission(&text);
                                drop(text);
                                let _ = std::fs::remove_file(&file);
                                let filing = parsed.map_err(|e| e.to_string())?;
                                if filing.accession != accession {
                                    return Err(format!("is {}", filing.accession));
                                }
                                let z = oe_bulk::gzip::gzip(npx::to_cache(&filing).as_bytes());
                                write_atomically(&cache_path(dir, accession), &z)?;
                                return Ok(n);
                            }
                            Err(oe_edgar::EdgarError::Status { code, .. })
                                if code < 500 && code != 429 =>
                            {
                                return Err(format!("HTTP {code}"));
                            }
                            Err(e) => last = e.to_string(),
                        }
                    }
                    Err(last)
                };
                match fetch() {
                    Ok(n) => {
                        bytes.fetch_add(n, Ordering::Relaxed);
                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                        if n.is_multiple_of(500) {
                            println!(
                                "  {n} of {} filings, {:.1} GB, {:.0} s",
                                todo.len(),
                                bytes.load(Ordering::Relaxed) as f64 / 1e9,
                                started.elapsed().as_secs_f64()
                            );
                        }
                    }
                    Err(e) => {
                        if let Ok(mut f) = failures.lock() {
                            f.push(format!("{accession} ({}): {e}", entry.url()));
                        }
                    }
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap_or_default();
    println!(
        "{} filing(s) downloaded and kept, {:.2} GB read, {:.0} s",
        done.into_inner(),
        bytes.into_inner() as f64 / 1e9,
        started.elapsed().as_secs_f64()
    );
    for f in failures.iter().take(20) {
        eprintln!("  not read: {f}");
    }
    let path = dir.join("failed.txt");
    if failures.is_empty() {
        let _ = std::fs::remove_file(path);
    } else {
        let _ = std::fs::write(&path, failures.join("\n"));
        eprintln!(
            "{} filing(s) failed; see {}",
            failures.len(),
            path.display()
        );
    }
    Ok(failures.len())
}

#[cfg(not(feature = "net"))]
fn download(_dir: &Path, _todo: &[IndexEntry]) -> Result<usize, String> {
    Err("this build has no network support; use --offline with filings already kept".into())
}

/// Each kept filing's (CUSIP, name) pairs, counted.
fn securities(dir: &Path, accessions: &[String]) -> Result<oe_store::SecurityNames, String> {
    let next = AtomicUsize::new(0);
    let all: Mutex<oe_store::SecurityNames> = Mutex::new(Default::default());
    let error: Mutex<Option<String>> = Mutex::new(None);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut mine = oe_store::SecurityNames::default();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(acc) = accessions.get(i) else {
                        break;
                    };
                    match read_cached(dir, acc) {
                        Ok(f) => oe_store::count_securities(&mut mine, &f),
                        Err(e) => {
                            if let Ok(mut x) = error.lock() {
                                x.get_or_insert(e);
                            }
                            break;
                        }
                    }
                }
                if let Ok(mut all) = all.lock() {
                    for (k, n) in mine {
                        *all.entry(k).or_default() += n;
                    }
                }
            });
        }
    });
    if let Some(e) = error.into_inner().unwrap_or_default() {
        return Err(e);
    }
    Ok(all.into_inner().unwrap_or_default())
}

fn load(a: &ArgsNpx, client: &mut oe_store::Client) -> Result<(), String> {
    let err = |e: oe_store::StoreError| e.to_string();
    if a.relink {
        oe_store::clear_npx(client).map_err(err)?;
    }
    let loaded = oe_store::npx_loaded(client).map_err(err)?;
    let mut kept: Vec<String> = cached_accessions(&a.dir).into_iter().collect();
    kept.sort();
    let pending: Vec<&String> = kept.iter().filter(|k| !loaded.contains(*k)).collect();
    println!(
        "{} filing(s) kept, {} loaded before, {} to load",
        kept.len(),
        loaded.len(),
        pending.len()
    );
    if !pending.is_empty() {
        let t = std::time::Instant::now();
        // The vote over names takes every kept filing, not only the new ones.
        let names = securities(&a.dir, &kept)?;
        let book = oe_store::name_book(client).map_err(err)?;
        let links = oe_store::link_securities(&names, &book);
        println!(
            "{} distinct securities written by filers; {} refused by the full-name check ({:.0} s)",
            names.len(),
            links.refused.len(),
            t.elapsed().as_secs_f64()
        );
        let refused: String = links
            .refused
            .iter()
            .map(|r| format!("{}\t{}\t{}\n", r.filings, r.name, r.cik))
            .collect();
        write_atomically(
            &a.dir.join("refused.tsv"),
            format!("filings\tname\tcik\n{refused}").as_bytes(),
        )?;
        // What was linked, for checking by hand.
        let mut linked: std::collections::BTreeMap<(i64, &str), u32> = Default::default();
        for ((cusip, name), n) in &names {
            if let Some(cik) = links.company(cusip, name) {
                *linked.entry((cik, name.as_str())).or_default() += n;
            }
        }
        let mut linked: Vec<_> = linked.into_iter().collect();
        linked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let linked: String = linked
            .iter()
            .map(|((cik, name), n)| format!("{n}\t{name}\t{cik}\n"))
            .collect();
        write_atomically(
            &a.dir.join("linked.tsv"),
            format!("filings\tname\tcik\n{linked}").as_bytes(),
        )?;
        let t = std::time::Instant::now();
        let mut total = oe_store::NpxLoadReport::default();
        let mut batch: Vec<NpxFiling> = Vec::new();
        let mut rows = 0usize;
        for (i, accession) in pending.iter().enumerate() {
            let f = read_cached(&a.dir, accession)?;
            rows += f.rows.len();
            batch.push(f);
            if rows >= BATCH_ROWS || batch.len() >= 2_000 || i + 1 == pending.len() {
                let r = oe_store::load_npx_filings(client, &batch, &links).map_err(err)?;
                total.filings += r.filings;
                total.votes += r.votes;
                total.unlinked += r.unlinked;
                println!(
                    "  loaded {} of {} filings, {} votes, {} rows of other issuers ({:.0} s)",
                    i + 1,
                    pending.len(),
                    total.votes,
                    total.unlinked,
                    t.elapsed().as_secs_f64()
                );
                batch.clear();
                rows = 0;
            }
        }
    }
    let t = std::time::Instant::now();
    let built = oe_store::rebuild_npx(client).map_err(err)?;
    println!(
        "{} matter(s) summed; {} report(s) replaced in part or whole by a later one ({:.0} s)",
        built.matters_summed,
        built.superseded,
        t.elapsed().as_secs_f64()
    );
    for s in oe_store::npx_coverage(client).map_err(err)? {
        println!(
            "season {}: {} fund report(s), {} manager report(s), last filed {}",
            s.season, s.fund_reports, s.manager_reports, s.last_filed
        );
    }
    Ok(())
}

pub fn npx_cmd(argv: &[String]) -> Result<(), String> {
    let a = parse_args(argv)?;
    let mut client = if a.no_load {
        None
    } else {
        let url = std::env::var("DATABASE_URL").map_err(|_| {
            "set DATABASE_URL to load into PostgreSQL (or use --no-load)".to_string()
        })?;
        Some(oe_store::connect(&url).map_err(|e| e.to_string())?)
    };
    if a.if_loaded {
        if let Some(c) = client.as_mut() {
            if oe_store::npx_loaded(c)
                .map_err(|e| e.to_string())?
                .is_empty()
            {
                println!("no N-PX filings loaded yet (run `oe npx` once); skipped");
                return Ok(());
            }
        }
    }
    for sub in ["index", "filings"] {
        let dir = a.dir.join(sub);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut failed = 0;
    if !a.offline {
        let today = crate::labbook::today();
        refresh_indexes(&a, today)?;
        let all = listed(&a, today)?;
        let kept = cached_accessions(&a.dir);
        let loaded = match client.as_mut() {
            Some(c) => oe_store::npx_loaded(c).map_err(|e| e.to_string())?,
            None => HashSet::new(),
        };
        let mut todo: Vec<IndexEntry> = all
            .iter()
            .filter(|e| {
                e.accession()
                    .is_some_and(|acc| !kept.contains(acc) && !loaded.contains(acc))
            })
            .cloned()
            .collect();
        todo.sort_by_cached_key(|e| shuffled(e.accession().unwrap_or_default()));
        let waiting = todo.len();
        if let Some(max) = a.max {
            todo.truncate(max);
        }
        println!(
            "{} N-PX filing(s) listed; {} not yet here, downloading {}",
            all.len(),
            waiting,
            todo.len()
        );
        failed = download(&a.dir, &todo)?;
    }
    if let Some(c) = client.as_mut() {
        load(&a, c)?;
    }
    if failed > 0 {
        return Err(format!(
            "{failed} filing(s) could not be read; run again to retry them"
        ));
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
            (p.since, p.max, p.relink),
            (npx::FIRST_QUARTER, None, false)
        );
        let r = parse_args(&a(&["--relink"])).unwrap();
        assert!(r.relink && r.offline);
        let s = parse_args(&a(&["--since", "2025q3", "--max", "5"])).unwrap();
        assert_eq!((s.since, s.max), ((2025, 3), Some(5)));
        assert!(parse_args(&a(&["--since", "2023q1"])).is_err());
        assert!(parse_args(&a(&["--relink", "--no-load"])).is_err());
        assert!(parse_args(&a(&["--nope"])).is_err());
    }

    #[test]
    fn quarters_run_to_today_and_close_after_ten_days() {
        let d = |s: &str| s.parse::<Date>().unwrap();
        assert_eq!(
            quarters((2024, 3), d("2025-02-01")),
            vec![(2024, 3), (2024, 4), (2025, 1)]
        );
        assert!(still_open((2026, 3), d("2026-10-05")));
        assert!(!still_open((2026, 3), d("2026-10-11")));
        assert!(still_open((2026, 4), d("2026-12-22")));
    }

    #[test]
    fn the_folder_address_of_a_submission() {
        assert_eq!(
            folder_url(
                "https://x/data/7/0000000001-26-000002.txt",
                "0000000001-26-000002"
            ),
            "https://x/data/7/000000000126000002/0000000001-26-000002.txt"
        );
    }

    #[test]
    fn only_n_px_rows_are_kept_from_an_index() {
        let index = "Form Index of EDGAR\nForm Type   Company   CIK\n------\n10-K   A\nN-PX   B\nN-PX/A C\nNT   D\n";
        assert_eq!(
            npx_rows(index),
            "Form Index of EDGAR\nForm Type   Company   CIK\n------\nN-PX   B\nN-PX/A C\n"
        );
    }
}
