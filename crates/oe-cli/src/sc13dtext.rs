//! `oe sc13d-text`: the `research.sc13d_text@1` pilot (`research/specs/sc13d_text.v1.md`).
//!
//! * `list` reads the SEC's bulk `submissions.zip` for original `SC 13D`
//!   filings accepted 2015-01-01..2024-12-22 -> `data/sc13d_text/list.tsv`.
//! * `fetch` draws the fixed sample (per year, ascending FNV-1a of
//!   `research.sc13d_text@1|<accession>`; 5 test then 5 dev readable filings),
//!   downloads each complete submission text file under the SEC rate limiter,
//!   and writes the plain text for reading -> `sample.tsv`, `docs/`, `text/`.
//! * `show <accession>` prints a sampled filing's plain text.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const ROOT: &str = "data/sc13d_text";
const SUBMISSIONS_ZIP: &str = "data/sec/submissions.zip";
const STUDY: &str = "research.sc13d_text@1";
const FIRST_DAY: &str = "2015-01-01";
const LAST_DAY: &str = "2024-12-22";
const PER_SPLIT: usize = 5;
/// A main document needs this many non-space characters to count as readable.
const MIN_TEXT: usize = 1_000;

const USAGE: &str =
    "usage: oe sc13d-text list [--zip data/sec/submissions.zip] | fetch | show <accession>";

pub fn sc13d_text(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => list(&args[1..]),
        Some("fetch") => fetch(),
        Some("show") => {
            let acc = args.get(1).ok_or(USAGE)?;
            let text = fs::read_to_string(Path::new(ROOT).join("text").join(format!("{acc}.txt")))
                .map_err(|e| format!("{acc}: {e} (run `oe sc13d-text fetch` first)"))?;
            print!("{text}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

/// `CIK0000320193.json` or `CIK0000320193-submissions-001.json` -> 320193.
fn cik_of(name: &str) -> Option<u64> {
    let file = name.rsplit('/').next()?;
    file.strip_prefix("CIK")?.get(..10)?.parse().ok()
}

fn list(args: &[String]) -> Result<(), String> {
    let mut zip = PathBuf::from(SUBMISSIONS_ZIP);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--zip" => zip = PathBuf::from(it.next().ok_or("--zip needs a file")?),
            other => return Err(format!("unexpected argument {other:?} ({USAGE})")),
        }
    }
    let started = std::time::Instant::now();
    let bytes = fs::read(&zip).map_err(|e| {
        format!(
            "{}: {e} (run `oe sec-filing-items` once to download it)",
            zip.display()
        )
    })?;
    let archive =
        oe_bulk::zip::Archive::open(&bytes).map_err(|e| format!("{}: {e}", zip.display()))?;
    // accession -> (a CIK whose folder holds it, known_on)
    let mut found: BTreeMap<String, (u64, String)> = BTreeMap::new();
    let mut amendments = 0usize;
    for entry in &archive.entries {
        let Some(cik) = cik_of(&entry.name) else {
            continue;
        };
        let data = archive
            .read(entry)
            .map_err(|e| format!("{}: {e}", entry.name))?;
        let text = String::from_utf8_lossy(&data);
        let filings = if entry.name.contains("-submissions-") {
            oe_edgar::parse_history_page(&text)
        } else {
            oe_edgar::parse_submissions(&text).map(|s| s.recent)
        };
        let Ok(filings) = filings else { continue };
        for f in filings {
            if f.form != "SC 13D" && f.form != "SC 13D/A" {
                continue;
            }
            let Some(day) = f.known_on().map(|d| d.to_string()) else {
                continue;
            };
            if day.as_str() < FIRST_DAY || day.as_str() > LAST_DAY {
                continue;
            }
            if f.form == "SC 13D/A" {
                amendments += 1;
                continue;
            }
            found.entry(f.accession.clone()).or_insert((cik, day));
        }
    }
    let dir = Path::new(ROOT);
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = String::from("accession\tcik\tknown_on\n");
    let mut by_year: BTreeMap<&str, usize> = BTreeMap::new();
    for (acc, (cik, day)) in &found {
        let _ = writeln!(out, "{acc}\t{cik}\t{day}");
        *by_year.entry(&day[..4]).or_default() += 1;
    }
    let path = dir.join("list.tsv");
    fs::write(&path, out).map_err(|e| format!("{}: {e}", path.display()))?;
    let years: Vec<String> = by_year.iter().map(|(y, n)| format!("{y} {n}")).collect();
    println!(
        "{} original SC 13D filings {FIRST_DAY}..{LAST_DAY} ({} amendment rows seen, not listed), {:.0} s -> {}",
        found.len(),
        amendments,
        started.elapsed().as_secs_f64(),
        path.display()
    );
    println!("  by year: {}", years.join(", "));
    Ok(())
}

struct Listed {
    accession: String,
    cik: u64,
    known_on: String,
}

fn read_list() -> Result<Vec<Listed>, String> {
    let path = Path::new(ROOT).join("list.tsv");
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("{}: {e} (run `oe sc13d-text list` first)", path.display()))?;
    Ok(text
        .lines()
        .skip(1)
        .filter_map(|l| {
            let mut c = l.split('\t');
            Some(Listed {
                accession: c.next()?.to_string(),
                cik: c.next()?.parse().ok()?,
                known_on: c.next()?.to_string(),
            })
        })
        .collect())
}

/// The sample order of a year's filings (`research/specs/sc13d_text.v1.md`).
fn sample_order(mut rows: Vec<&Listed>) -> Vec<&Listed> {
    rows.sort_by_key(|r| {
        (
            oe_model::fnv1a_64(&format!("{STUDY}|{}", r.accession)),
            r.accession.clone(),
        )
    });
    rows
}

#[cfg(feature = "net")]
fn fetch() -> Result<(), String> {
    let listed = read_list()?;
    let mut by_year: BTreeMap<String, Vec<&Listed>> = BTreeMap::new();
    for r in &listed {
        by_year
            .entry(r.known_on[..4].to_string())
            .or_default()
            .push(r);
    }
    let root = Path::new(ROOT);
    let docs = root.join("docs");
    let texts = root.join("text");
    for d in [&docs, &texts] {
        fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let edgar = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let mut out = String::from("split\tyear\trank\taccession\tcik\tknown_on\tnote\n");
    let mut downloads = 0usize;
    for (year, rows) in by_year {
        let mut readable = 0usize;
        for (rank, r) in sample_order(rows).into_iter().enumerate() {
            if readable == 2 * PER_SPLIT {
                break;
            }
            let raw_path = docs.join(format!("{}.txt", r.accession));
            let missing_path = docs.join(format!("{}.404", r.accession));
            if !raw_path.exists() && !missing_path.exists() {
                let url = format!(
                    "https://www.sec.gov/Archives/edgar/data/{}/{}.txt",
                    r.cik, r.accession
                );
                match edgar.save_to_file(&url, &raw_path) {
                    Ok(_) => downloads += 1,
                    // Not in the archive at its listed path: unreadable, as the spec says.
                    Err(e) if e.to_string().contains("HTTP 404") => {
                        let _ = fs::remove_file(&raw_path);
                        fs::write(&missing_path, "")
                            .map_err(|e| format!("{}: {e}", missing_path.display()))?;
                    }
                    Err(e) => return Err(format!("{url}: {e}")),
                }
            }
            if missing_path.exists() {
                let _ = writeln!(
                    out,
                    "unreadable	{year}	{rank}	{}	{}	{}	not in the archive (HTTP 404)",
                    r.accession, r.cik, r.known_on
                );
                continue;
            }
            let raw = fs::read(&raw_path).map_err(|e| format!("{}: {e}", raw_path.display()))?;
            let raw = String::from_utf8_lossy(&raw);
            let filing = oe_sched13::text::read_submission(&raw);
            let note = match &filing {
                None => Some("no SGML header"),
                Some(f) if f.form != "SC 13D" => Some("header form is not SC 13D"),
                Some(f) if f.body.chars().filter(|c| !c.is_whitespace()).count() < MIN_TEXT => {
                    Some("no readable main document")
                }
                Some(_) => None,
            };
            let split = match note {
                Some(_) => "unreadable",
                None if readable < PER_SPLIT => "test",
                None => "dev",
            };
            if let (None, Some(f)) = (note, &filing) {
                readable += 1;
                let t = texts.join(format!("{}.txt", r.accession));
                fs::write(&t, &f.body).map_err(|e| format!("{}: {e}", t.display()))?;
            }
            let _ = writeln!(
                out,
                "{split}\t{year}\t{rank}\t{}\t{}\t{}\t{}",
                r.accession,
                r.cik,
                r.known_on,
                note.unwrap_or("")
            );
        }
        if readable < 2 * PER_SPLIT {
            eprintln!("  {year}: only {readable} readable filings");
        }
    }
    let path = root.join("sample.tsv");
    fs::write(&path, &out).map_err(|e| format!("{}: {e}", path.display()))?;
    let count = |s: &str| out.lines().filter(|l| l.starts_with(s)).count();
    println!(
        "sample: {} test, {} dev, {} unreadable replaced; {downloads} downloaded -> {}",
        count("test\t"),
        count("dev\t"),
        count("unreadable\t"),
        path.display()
    );
    Ok(())
}

#[cfg(not(feature = "net"))]
fn fetch() -> Result<(), String> {
    let _ = (read_list, sample_order);
    Err("this build has no network support; rebuild with the default `net` feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_order_is_fixed_by_the_study_hash() {
        let rows: Vec<Listed> = ["0001-15-000001", "0001-15-000002", "0001-15-000003"]
            .iter()
            .map(|a| Listed {
                accession: a.to_string(),
                cik: 1,
                known_on: "2015-01-02".into(),
            })
            .collect();
        let a: Vec<&str> = sample_order(rows.iter().collect())
            .iter()
            .map(|r| r.accession.as_str())
            .collect();
        let b: Vec<&str> = sample_order(rows.iter().rev().collect())
            .iter()
            .map(|r| r.accession.as_str())
            .collect();
        assert_eq!(a, b);
        assert_eq!(cik_of("CIK0000320193-submissions-001.json"), Some(320193));
    }
}
