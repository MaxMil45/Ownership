//! `oe leadership-list` and `oe leadership-read` (events/specs/
//! company.leadership_change.v2.md): which 8-Ks list Item 5.02, and what their
//! Item 5.02 sections say. No database: the list comes from the SEC's bulk
//! `submissions.zip`, each section is saved as a small text file, so the
//! download can run on GitHub's machines (`oe leadership-load` puts the
//! results into PostgreSQL).

use oe_core::sha256_hex;
use oe_edgar::item502::{html_text, item_502_section, read_section};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

const SUBMISSIONS_ZIP: &str = "data/sec/submissions.zip";
const DEFAULT_LIST: &str = "data/eightk/list.tsv";
const DEFAULT_OUT: &str = "data/eightk";
const READ_LOG: &str = "read.tsv";
/// The earliest filing day the spec covers.
const FROM: &str = "2015-01-01";
const THREADS: usize = 6;

/// The seed of the acceptance sample (spec section "Acceptance test").
pub const SAMPLE_SEED: &str = "5020001";

/// FNV-1a over `seed:accession`: the sample is the smallest hashes.
pub fn sample_hash(seed: &str, accession: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.bytes().chain(*b":").chain(accession.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// `CIK0000320193.json` or `CIK0000320193-submissions-001.json` -> 320193.
fn cik_of(name: &str) -> Option<i64> {
    let file = name.rsplit('/').next()?;
    file.strip_prefix("CIK")?.get(..10)?.parse().ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    pub cik: i64,
    pub accession: String,
    pub known_on: String,
    pub document: String,
}

fn parse_list(text: &str) -> Vec<ListRow> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            Some(ListRow {
                cik: f.next()?.parse().ok()?,
                accession: f.next()?.to_string(),
                known_on: f.next()?.to_string(),
                document: f.next()?.to_string(),
            })
        })
        .collect()
}

/// `oe leadership-list [--zip data/sec/submissions.zip] [--out data/eightk/list.tsv]`.
pub fn leadership_list(argv: &[String]) -> Result<(), String> {
    let mut zip = PathBuf::from(SUBMISSIONS_ZIP);
    let mut out = PathBuf::from(DEFAULT_LIST);
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--zip" => zip = super::args::file(&mut it, "--zip")?,
            "--out" => out = super::args::file(&mut it, "--out")?,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if !zip.exists() {
        return Err(format!(
            "{} does not exist; download it with `oe sec-filing-items` or from {}",
            zip.display(),
            oe_edgar::SUBMISSIONS_ZIP_URL
        ));
    }
    let bytes = std::fs::read(&zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let archive =
        oe_bulk::zip::Archive::open(&bytes).map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut rows: Vec<ListRow> = Vec::new();
    for entry in &archive.entries {
        let Some(cik) = cik_of(&entry.name) else {
            continue;
        };
        let data = archive
            .read(entry)
            .map_err(|e| format!("{}: {e}", entry.name))?;
        let text = String::from_utf8_lossy(&data);
        let list = if entry.name.contains("-submissions-") {
            oe_edgar::parse_history_page(&text)
        } else {
            oe_edgar::parse_submissions(&text).map(|s| s.recent)
        };
        let Ok(list) = list else { continue };
        for f in list {
            if f.form != "8-K" || !f.item_list().contains(&"5.02") {
                continue;
            }
            let Some(day) = f.known_on().map(|d| d.to_string()) else {
                continue;
            };
            if day.as_str() < FROM || f.raw_document().is_empty() {
                continue;
            }
            rows.push(ListRow {
                cik,
                accession: f.accession.clone(),
                known_on: day,
                document: f.raw_document().to_string(),
            });
        }
    }
    rows.sort_by(|a, b| {
        (&a.known_on, a.cik, &a.accession).cmp(&(&b.known_on, b.cik, &b.accession))
    });
    rows.dedup();
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let mut text = String::new();
    for r in &rows {
        text.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            r.cik, r.accession, r.known_on, r.document
        ));
    }
    std::fs::write(&out, text).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{} 8-Ks with Item 5.02 -> {}", rows.len(), out.display());
    Ok(())
}

#[derive(Debug)]
struct ReadArgs {
    list: PathBuf,
    out: PathBuf,
    from: Option<String>,
    to: Option<String>,
    limit: Option<usize>,
    /// Read in hash order until this many are readable (acceptance sample).
    sample: Option<usize>,
}

fn parse_read_args(argv: &[String]) -> Result<ReadArgs, String> {
    let mut a = ReadArgs {
        list: PathBuf::from(DEFAULT_LIST),
        out: PathBuf::from(DEFAULT_OUT),
        from: None,
        to: None,
        limit: Some(100),
        sample: None,
    };
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--list" => a.list = super::args::file(&mut it, "--list")?,
            "--out" => a.out = super::args::folder(&mut it, "--out")?,
            "--from" => {
                a.from = Some(
                    super::args::date(it.next().ok_or("--from needs a date")?, "2024-01-01")?
                        .to_string(),
                )
            }
            "--to" => {
                a.to = Some(
                    super::args::date(it.next().ok_or("--to needs a date")?, "2026-11-30")?
                        .to_string(),
                )
            }
            "--all" => a.limit = None,
            "--limit" => {
                a.limit = Some(
                    it.next()
                        .and_then(|v| v.parse().ok())
                        .filter(|n| *n > 0)
                        .ok_or("--limit needs a number")?,
                )
            }
            "--sample" => {
                a.sample = Some(
                    it.next()
                        .and_then(|v| v.parse().ok())
                        .filter(|n| *n > 0)
                        .ok_or("--sample needs a number such as 50")?,
                )
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    Ok(a)
}

/// Already read: accession -> status line, from `read.tsv`.
fn already_read(out: &Path) -> HashSet<String> {
    std::fs::read_to_string(out.join(READ_LOG))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split('\t').next().map(str::to_string))
        .collect()
}

#[cfg(feature = "net")]
pub fn leadership_read(argv: &[String]) -> Result<(), String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    let args = parse_read_args(argv)?;
    let text = std::fs::read_to_string(&args.list).map_err(|e| {
        format!(
            "{}: {e} (make it with `oe leadership-list`)",
            args.list.display()
        )
    })?;
    let mut rows = parse_list(&text);
    rows.retain(|r| {
        args.from
            .as_deref()
            .is_none_or(|f| r.known_on.as_str() >= f)
            && args.to.as_deref().is_none_or(|t| r.known_on.as_str() <= t)
    });
    let done = already_read(&args.out);
    if let Some(n) = args.sample {
        // Hash order; a filing already read keeps its place, so a rerun is the same sample.
        rows.sort_by_key(|r| sample_hash(SAMPLE_SEED, &r.accession));
        let _ = n;
    } else {
        rows.retain(|r| !done.contains(&r.accession));
    }
    if let Some(l) = args.limit.filter(|_| args.sample.is_none()) {
        rows.truncate(l);
    }
    std::fs::create_dir_all(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let log = Mutex::new(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(args.out.join(READ_LOG))
            .map_err(|e| e.to_string())?,
    );
    let next = AtomicUsize::new(0);
    let readable = AtomicUsize::new(0);
    let unreadable = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let want = args.sample;
    let threads = if want.is_some() { 1 } else { THREADS };
    let total = rows.len();
    std::thread::scope(|scope| {
        for _ in 0..threads.min(total.max(1)) {
            scope.spawn(|| loop {
                if want.is_some_and(|n| readable.load(Ordering::Relaxed) >= n) {
                    return;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(r) = rows.get(i) else { return };
                if want.is_some() && done.contains(&r.accession) {
                    // Already read in an earlier run: counts if it was readable.
                    if section_path(&args.out, r).exists() {
                        readable.fetch_add(1, Ordering::Relaxed);
                    }
                    continue;
                }
                let (status, reason) = match read_one(&client, &args.out, r) {
                    Ok(()) => ("ok", String::new()),
                    Err(Outcome::Unreadable(why)) => ("unreadable", why),
                    Err(Outcome::Transient(why)) => {
                        eprintln!("  {}: {why}", r.accession);
                        failed.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                };
                if status == "ok" {
                    readable.fetch_add(1, Ordering::Relaxed);
                } else {
                    unreadable.fetch_add(1, Ordering::Relaxed);
                }
                let sha = std::fs::read(section_path(&args.out, r))
                    .map(|b| sha256_hex(&b))
                    .unwrap_or_default();
                let line = format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\n",
                    r.accession, r.cik, r.known_on, status, reason, sha
                );
                if let Ok(mut f) = log.lock() {
                    let _ = f.write_all(line.as_bytes());
                }
            });
        }
    });
    println!(
        "leadership-read: {} readable, {} unreadable, {} failed (will be tried again), of {} listed",
        readable.load(Ordering::Relaxed),
        unreadable.load(Ordering::Relaxed),
        failed.load(Ordering::Relaxed),
        total
    );
    Ok(())
}

#[cfg(not(feature = "net"))]
pub fn leadership_read(_argv: &[String]) -> Result<(), String> {
    Err("leadership-read needs the `net` feature".into())
}

fn section_path(out: &Path, r: &ListRow) -> PathBuf {
    out.join(r.cik.to_string())
        .join(format!("{}.section.txt", r.accession))
}

#[cfg(feature = "net")]
enum Outcome {
    /// Recorded: the filing has no readable Item 5.02 section.
    Unreadable(String),
    /// Not recorded: try again on the next run.
    Transient(String),
}

#[cfg(feature = "net")]
fn read_one(client: &oe_edgar::EdgarClient, out: &Path, r: &ListRow) -> Result<(), Outcome> {
    let url = format!(
        "https://www.sec.gov/Archives/edgar/data/{}/{}/{}",
        r.cik,
        r.accession.replace('-', ""),
        r.document
    );
    let mut last = String::new();
    let mut html = None;
    for wait in [0u64, 5, 30] {
        if wait > 0 {
            std::thread::sleep(std::time::Duration::from_secs(wait));
        }
        match client.get_text(&url) {
            Ok(t) => {
                html = Some(t);
                break;
            }
            Err(e) => {
                let m = e.to_string();
                if m.contains("404") {
                    return Err(Outcome::Unreadable("not found (404)".into()));
                }
                last = m;
            }
        }
    }
    let Some(html) = html else {
        return Err(Outcome::Transient(last));
    };
    let text = html_text(&html);
    let Some(section) = item_502_section(&text) else {
        return Err(Outcome::Unreadable("no Item 5.02 section".into()));
    };
    let path = section_path(out, r);
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| Outcome::Transient(e.to_string()))?;
    }
    std::fs::write(&path, section).map_err(|e| Outcome::Transient(e.to_string()))?;
    Ok(())
}

/// `oe leadership-show <section.txt>...`: what the reader finds in saved sections.
pub fn leadership_show(argv: &[String]) -> Result<(), String> {
    for p in argv {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
        let r = read_section(&text);
        println!("== {p}\nkinds: {}", r.kinds.join(", "));
        for c in &r.changes {
            println!(
                "  {} | person: {:?} | role: {:?}\n    {}",
                c.kind.as_str(),
                c.person,
                c.role,
                c.sentence
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_order_is_fixed() {
        assert_eq!(
            sample_hash("5020001", "0001-26-000001"),
            sample_hash("5020001", "0001-26-000001")
        );
        assert_ne!(
            sample_hash("5020001", "0001-26-000001"),
            sample_hash("5020001", "0001-26-000002")
        );
        // FNV-1a of "a" with offset basis and prime is a published value.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        h ^= u64::from(b'a');
        h = h.wrapping_mul(0x0100_0000_01b3);
        assert_eq!(h, 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn list_lines_parse() {
        let rows = parse_list("320193\t0000320193-26-000001\t2026-01-02\td8k.htm\nbad line\n");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].document, "d8k.htm");
    }

    #[test]
    fn arguments() {
        let a = parse_read_args(&[
            "--sample".into(),
            "50".into(),
            "--from".into(),
            "2024-01-01".into(),
        ])
        .unwrap();
        assert_eq!(a.sample, Some(50));
        assert!(parse_read_args(&["--limit".into(), "0".into()]).is_err());
    }
}
