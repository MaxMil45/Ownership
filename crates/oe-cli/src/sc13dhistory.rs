//! `oe sc13d-text audit-*|history|load [--version 1|2]`: the
//! `research.sc13d_history@N` steps (`research/specs/sc13d_history.vN.md`).
//! A rules extractor (E1 for `@1`, R2 for `@2`) is run on every 2015–2024
//! original `SC 13D`, and the result is loaded with checks C1–C4. Version 2 is
//! the default.
//!
//! * `audit-fetch` draws the blind audit (30 readable filings outside the
//!   pilot sample, ascending FNV-1a of `research.sc13d_history@1|<accession>`)
//!   -> `data/sc13d_text/audit/`.
//! * `audit-show <accession>` prints an audit filing's plain text. It never
//!   shows E1's answers, so the gold can be written blind.
//! * `audit-score` scores E1 on the audit against
//!   `research/gold/sc13d_history.audit.v1.tsv` (C4).
//! * `history [--threads N] [--limit N]` downloads, reads and extracts every
//!   listed filing not yet in `history.tsv` (resumable; raw files not kept).
//! * `load` inserts `history.tsv` into `schedule13_text_filing`, computes
//!   C1–C4 and records the load (`schedule13_text_load`).

// The audit fetch and history run need `net`, the load needs `db`.
#![cfg_attr(
    not(all(feature = "net", feature = "db")),
    allow(dead_code, unused_imports)
)]

use crate::sc13dtext::{compare, extract_file_with, read_list, wilson, Extracted, Listed, ROOT};
use oe_sched13::extract::Rules;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

pub const COMMANDS: [&str; 5] = [
    "audit-fetch",
    "audit-show",
    "audit-score",
    "history",
    "load",
];

/// One version of the step: its audit, gold, rules, history file and gate.
#[derive(Debug, Clone, Copy)]
struct Version {
    n: u8,
    step: &'static str,
    extractor: &'static str,
    rules: Rules,
    audit_n: usize,
    audit_dir: &'static str,
    gold: &'static str,
    /// Earlier audits left out of this one's draw.
    exclude: &'static [&'static str],
    history: &'static str,
    keep_raw: bool,
    gate: Gate,
}

#[derive(Debug, Clone, Copy)]
enum Gate {
    /// Each gated field right on at least this many audit filings (`@1`).
    MinRight(usize),
    /// The pilot's gate: accuracy >= 0.95 (Item 4 group 0.90) and Wilson
    /// lower bound >= 0.85 (Item 4 group 0.75) (`@2`).
    Pilot,
}

const V1: Version = Version {
    n: 1,
    step: "research.sc13d_history@1",
    extractor: "E1@research.sc13d_text.v1",
    rules: Rules::E1,
    audit_n: 30,
    audit_dir: "audit",
    gold: "research/gold/sc13d_history.audit.v1.tsv",
    exclude: &[],
    history: "history.tsv",
    keep_raw: false,
    gate: Gate::MinRight(28),
};

const V2: Version = Version {
    n: 2,
    step: "research.sc13d_history@2",
    extractor: "R2@research.sc13d_history.v2",
    rules: Rules::R2,
    audit_n: 60,
    audit_dir: "audit2",
    gold: "research/gold/sc13d_history.audit.v2.tsv",
    exclude: &["audit"],
    history: "history.v2.tsv",
    keep_raw: true,
    gate: Gate::Pilot,
};

impl Gate {
    fn passes(self, field: &str, k: usize, n: usize) -> bool {
        match self {
            Gate::MinRight(m) => k >= m,
            Gate::Pilot => {
                let item4 = field == "item4_group";
                let (acc, lo) = if item4 { (0.90, 0.75) } else { (0.95, 0.85) };
                n > 0 && k as f64 / n as f64 >= acc && wilson(k, n).0 >= lo
            }
        }
    }
    fn describe(self) -> String {
        match self {
            Gate::MinRight(m) => format!("each gated field right on >= {m}"),
            Gate::Pilot => "each gated field accuracy >= 0.95 (Item 4 group 0.90) and Wilson 95% lower bound >= 0.85 (0.75)".into(),
        }
    }
}

/// `--version 1|2` (default 2) and the remaining arguments.
fn version_of(args: &[String]) -> Result<(Version, Vec<String>), String> {
    let mut v = V2;
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--version" {
            v = match it.next().map(String::as_str) {
                Some("1") => V1,
                Some("2") => V2,
                _ => return Err("--version takes 1 or 2".into()),
            };
        } else {
            rest.push(a.clone());
        }
    }
    Ok((v, rest))
}

/// `--rules e1|r2` among the arguments, else the version's own.
fn rules_of(args: &[String], v: Version) -> Result<Rules, String> {
    match args.iter().position(|a| a == "--rules") {
        None => Ok(v.rules),
        Some(i) => match args.get(i + 1).map(String::as_str) {
            Some("e1") => Ok(Rules::E1),
            Some("r2") => Ok(Rules::R2),
            _ => Err("--rules takes e1 or r2".into()),
        },
    }
}

fn rules_name(r: Rules) -> &'static str {
    match r {
        Rules::E1 => "e1",
        Rules::R2 => "r2",
    }
}

const GATED: [&str; 4] = ["largest_percent", "event_date", "fires", "item4_group"];
/// The Item 4 text kept per filing, in characters.
const ITEM4_MAX: usize = 20_000;
/// A main document needs this many non-space characters to count as readable
/// (as in the pilot).
const MIN_TEXT: usize = 1_000;
/// An event date more than this many days before acceptance is suspect (C3).
const MAX_EVENT_AGE_DAYS: i32 = 3_653;

const HEADER: &str = "accession\tlisted_cik\tknown_on\taccepted_eastern\tstatus\tsubject_cik\tfiler_ciks\tevent_date\tevent_date_suspect\tlargest_percent\tlargest_shares\tpersons\titem4_group\traw_sha256\traw_bytes\titem4_text";

pub fn run(cmd: &str, args: &[String]) -> Result<(), String> {
    let (v, args) = version_of(args)?;
    let args = &args[..];
    match cmd {
        "audit-fetch" => audit_fetch(v),
        "audit-show" => {
            let acc = args.first().ok_or("audit-show needs an accession")?;
            let path = audit_dir(v).join("text").join(format!("{acc}.txt"));
            let text = fs::read_to_string(&path).map_err(|e| {
                format!(
                    "{}: {e} (run `oe sc13d-text audit-fetch` first)",
                    path.display()
                )
            })?;
            print!("{text}");
            Ok(())
        }
        "audit-score" => {
            let rules = rules_of(args, v)?;
            let (md, pass) = audit_score(v, rules)?;
            print!("{md}");
            if rules == v.rules {
                println!("C4 {}", if pass { "passed" } else { "NOT passed" });
            } else {
                println!(
                    "(rules {} on the @{} audit: reported only, not a gate)",
                    rules_name(rules),
                    v.n
                );
            }
            Ok(())
        }
        "history" => history(v, args),
        "load" => load(v),
        _ => unreachable!("dispatched only for COMMANDS"),
    }
}

fn audit_dir(v: Version) -> PathBuf {
    Path::new(ROOT).join(v.audit_dir)
}

/// The population outside the pilot sample and earlier audits, in audit order.
fn audit_order(listed: &[Listed], v: Version) -> Result<Vec<&Listed>, String> {
    let sample = fs::read_to_string(Path::new(ROOT).join("sample.tsv"))
        .map_err(|e| format!("sample.tsv: {e} (the pilot's `oe sc13d-text fetch` writes it)"))?;
    let mut pilot: HashSet<String> = sample
        .lines()
        .skip(1)
        .filter_map(|l| l.split('\t').nth(3).map(str::to_string))
        .collect();
    for dir in v.exclude {
        let path = Path::new(ROOT).join(dir).join("sample.tsv");
        let text = fs::read_to_string(&path).map_err(|e| {
            format!(
                "{}: {e} (an earlier audit this one leaves out)",
                path.display()
            )
        })?;
        pilot.extend(
            text.lines()
                .skip(1)
                .filter_map(|l| l.split('\t').nth(2).map(str::to_string)),
        );
    }
    let mut rows: Vec<&Listed> = listed
        .iter()
        .filter(|r| !pilot.contains(r.accession.as_str()))
        .collect();
    rows.sort_by_key(|r| {
        (
            oe_model::fnv1a_64(&format!("{}|{}", v.step, r.accession)),
            r.accession.clone(),
        )
    });
    Ok(rows)
}

/// How a downloaded submission reads: `ok` with its filing, or why not.
fn readable(raw: &[u8]) -> (&'static str, Option<oe_sched13::text::TextFiling>) {
    match oe_sched13::text::read_submission(&String::from_utf8_lossy(raw)) {
        None => ("unreadable", None),
        Some(f) if f.form != "SC 13D" => ("not_13d", Some(f)),
        Some(f) if f.body.chars().filter(|c| !c.is_whitespace()).count() < MIN_TEXT => {
            ("unreadable", Some(f))
        }
        Some(f) => ("ok", Some(f)),
    }
}

fn archive_url(r: &Listed) -> String {
    format!(
        "https://www.sec.gov/Archives/edgar/data/{}/{}.txt",
        r.cik, r.accession
    )
}

#[cfg(feature = "net")]
fn audit_fetch(v: Version) -> Result<(), String> {
    let listed = read_list()?;
    let dir = audit_dir(v);
    let (docs, texts) = (dir.join("docs"), dir.join("text"));
    for d in [&docs, &texts] {
        fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let mut out = String::from("status\trank\taccession\tcik\tknown_on\n");
    let mut taken = 0;
    for (rank, r) in audit_order(&listed, v)?.into_iter().enumerate() {
        if taken == v.audit_n {
            break;
        }
        let raw_path = docs.join(format!("{}.txt", r.accession));
        let status = if raw_path.exists() {
            readable(&fs::read(&raw_path).map_err(|e| e.to_string())?)
        } else {
            match fetch_bytes(&client, &archive_url(r)) {
                Ok(Some(bytes)) => {
                    fs::write(&raw_path, &bytes)
                        .map_err(|e| format!("{}: {e}", raw_path.display()))?;
                    readable(&bytes)
                }
                Ok(None) => ("missing", None),
                Err(e) => return Err(format!("{}: {e}", r.accession)),
            }
        };
        let (status, filing) = status;
        if let (Some(f), "ok") = (&filing, status) {
            let t = texts.join(format!("{}.txt", r.accession));
            fs::write(&t, &f.body).map_err(|e| format!("{}: {e}", t.display()))?;
            taken += 1;
        }
        let _ = writeln!(
            out,
            "{status}\t{rank}\t{}\t{}\t{}",
            r.accession, r.cik, r.known_on
        );
    }
    let path = dir.join("sample.tsv");
    fs::write(&path, &out).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("audit: {taken} readable filings -> {}", path.display());
    Ok(())
}

#[cfg(not(feature = "net"))]
fn audit_fetch(_v: Version) -> Result<(), String> {
    Err("this build has no network support; rebuild with the default `net` feature".into())
}

/// The audit's readable accessions, in audit order.
fn audit_accessions(v: Version) -> Result<Vec<String>, String> {
    let path = audit_dir(v).join("sample.tsv");
    let text = fs::read_to_string(&path).map_err(|e| {
        format!(
            "{}: {e} (run `oe sc13d-text audit-fetch` first)",
            path.display()
        )
    })?;
    Ok(text
        .lines()
        .skip(1)
        .filter(|l| l.starts_with("ok\t"))
        .filter_map(|l| l.split('\t').nth(2).map(str::to_string))
        .collect())
}

/// Scores a rule set on a version's audit (C4 when it is the version's own
/// rules): the report and whether it passed.
fn audit_score(v: Version, rules: Rules) -> Result<(String, bool), String> {
    let accs = audit_accessions(v)?;
    let docs = audit_dir(v).join("docs");
    let rows: Vec<Extracted> = accs
        .iter()
        .map(|a| extract_file_with(&docs, a, rules))
        .collect::<Result<_, _>>()?;
    let (n, right, wrong) = compare(v.gold, &rows)?;
    let name = rules_name(rules).to_ascii_uppercase();
    let mut md = format!(
        "# `{}` C4: rules {name} on the blind audit\n\n{n} filings, gold `{}`; pass = {}.\n\n| Field | Gated | Right | Accuracy | Wilson 95% | Result |\n| --- | --- | --- | --- | --- | --- |\n",
        v.step,
        v.gold,
        v.gate.describe()
    );
    let mut pass = n == v.audit_n;
    for field in [
        "largest_percent",
        "event_date",
        "fires",
        "item4_group",
        "largest_shares",
        "persons",
        "subject_cik",
    ] {
        let k = right.get(field).copied().unwrap_or(0);
        let gated = GATED.contains(&field);
        let (lo, hi) = wilson(k, n);
        let result = if gated {
            let ok = v.gate.passes(field, k, n);
            pass &= ok;
            if ok {
                "pass"
            } else {
                "FAIL"
            }
        } else {
            "reported"
        };
        let _ = writeln!(
            md,
            "| `{field}` | {} | {k}/{n} | {:.3} | [{lo:.3}, {hi:.3}] | {result} |",
            if gated { "yes" } else { "no" },
            k as f64 / n.max(1) as f64
        );
    }
    let _ = writeln!(
        md,
        "\n## Every wrong field\n\n| Accession | Field | Gold | {name} |\n| --- | --- | --- | --- |"
    );
    for w in &wrong {
        let _ = writeln!(md, "{w}");
    }
    let path = audit_dir(v).join(format!("score.{}.md", rules_name(rules)));
    fs::write(&path, &md).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((md, pass))
}

// ---------------------------------------------------------------------------
// The history run

/// Downloads a submission. `Ok(None)` = not in the archive (HTTP 404);
/// `Err` = the SEC or the network failed after the retries (try again later).
#[cfg(feature = "net")]
fn fetch_bytes(client: &oe_edgar::EdgarClient, url: &str) -> Result<Option<Vec<u8>>, String> {
    let mut waits = [2u64, 8, 30].into_iter();
    loop {
        match client.get_bytes(url) {
            Ok(b) => return Ok(Some(b)),
            Err(oe_edgar::EdgarError::Status { code: 404, .. }) => return Ok(None),
            Err(e) if crate::live::is_transient(&e) => match waits.next() {
                Some(s) => std::thread::sleep(std::time::Duration::from_secs(s)),
                None => return Err(e.to_string()),
            },
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn cell<T: std::fmt::Display>(v: &Option<T>) -> String {
    v.as_ref().map_or(String::new(), |v| v.to_string())
}

/// One `history.tsv` line for a listed filing.
fn history_line(r: &Listed, raw: Option<&[u8]>, rules: Rules) -> String {
    let (status, filing) = match raw {
        None => ("missing", None),
        Some(b) => readable(b),
    };
    let (sha, size) = match raw {
        Some(b) => (oe_core::sha256_hex(b), b.len().to_string()),
        None => (String::new(), String::new()),
    };
    let header = |f: &oe_sched13::text::TextFiling| {
        (
            f.accepted_eastern.clone(),
            cell(&f.subject_cik),
            f.filed_by_ciks
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(","),
        )
    };
    let (accepted, subject, filers) = filing.as_ref().map(header).unwrap_or_default();
    let mut fields = vec![String::new(); 8];
    if let (Some(f), "ok") = (&filing, status) {
        let e = oe_sched13::extract::extract_with(&f.body, rules);
        let known: Option<oe_core::Date> = r.known_on.parse().ok();
        let suspect = match (e.event_date, known) {
            (Some(d), Some(k)) => d > k || d.days_until(k) > MAX_EVENT_AGE_DAYS,
            _ => false,
        };
        let item4 = e.item4_span.map(|(s, end)| {
            let lines: Vec<&str> = f.body.split('\n').collect();
            let text = lines[s..end]
                .iter()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            text.replace(['\t', '\r', '\n'], " ")
                .chars()
                .take(ITEM4_MAX)
                .collect::<String>()
        });
        fields = vec![
            cell(&e.event_date),
            suspect.to_string(),
            cell(&e.largest_percent),
            cell(&e.largest_shares),
            e.persons.to_string(),
            e.item4_group.to_string(),
            sha.clone(),
            size.clone(),
        ];
        fields.push(item4.unwrap_or_default());
    } else {
        fields[6] = sha;
        fields[7] = size;
        fields.push(String::new());
    }
    format!(
        "{}\t{}\t{}\t{accepted}\t{status}\t{subject}\t{filers}\t{}",
        r.accession,
        r.cik,
        r.known_on,
        fields.join("\t")
    )
}

fn history_path(v: Version) -> PathBuf {
    Path::new(ROOT).join(v.history)
}

fn raw_dir() -> PathBuf {
    Path::new(ROOT).join("raw")
}

/// The accessions already in the version's history file.
fn history_done(v: Version) -> Result<HashSet<String>, String> {
    match fs::read_to_string(history_path(v)) {
        Ok(t) => Ok(t
            .lines()
            .skip(1)
            .filter_map(|l| l.split('\t').next().map(str::to_string))
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashSet::new()),
        Err(e) => Err(format!("{}: {e}", history_path(v).display())),
    }
}

#[cfg(feature = "net")]
fn history(v: Version, args: &[String]) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let (mut threads, mut limit) = (6usize, usize::MAX);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || -> Result<usize, String> {
            it.next()
                .and_then(|v| v.parse().ok())
                .ok_or(format!("{a} needs a number"))
        };
        match a.as_str() {
            "--threads" => threads = value()?.clamp(1, 8),
            "--limit" => limit = value()?,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let listed = read_list()?;
    let done = history_done(v)?;
    let todo: Vec<&Listed> = listed
        .iter()
        .filter(|r| !done.contains(&r.accession))
        .take(limit)
        .collect();
    let path = history_path(v);
    let raw_root = raw_dir();
    if v.keep_raw {
        fs::create_dir_all(&raw_root).map_err(|e| format!("{}: {e}", raw_root.display()))?;
    }
    let new_file = !path.exists();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if new_file {
        writeln!(file, "{HEADER}").map_err(|e| e.to_string())?;
    }
    println!(
        "{} listed, {} done, {} to read now ({threads} threads, 8 requests/s at most)",
        listed.len(),
        done.len(),
        todo.len()
    );
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let file = Mutex::new(file);
    let (next, written, failed, bytes) = (
        AtomicUsize::new(0),
        AtomicUsize::new(0),
        AtomicUsize::new(0),
        AtomicUsize::new(0),
    );
    let started = std::time::Instant::now();
    let write_error: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(todo.len()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(r) = todo.get(i) else { break };
                if write_error.lock().unwrap().is_some() {
                    break;
                }
                // A kept raw file (an earlier run of a version that keeps
                // them) is read instead of downloading again.
                let kept = raw_root.join(format!("{}.txt", r.accession));
                let gone = raw_root.join(format!("{}.404", r.accession));
                let raw = if v.keep_raw && kept.exists() {
                    match fs::read(&kept) {
                        Ok(b) => Some(b),
                        Err(e) => {
                            eprintln!("  {}: {e}", kept.display());
                            failed.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    }
                } else if v.keep_raw && gone.exists() {
                    None
                } else {
                    match fetch_bytes(&client, &archive_url(r)) {
                        Ok(raw) => {
                            bytes.fetch_add(raw.as_ref().map_or(0, Vec::len), Ordering::Relaxed);
                            if v.keep_raw {
                                let saved = match &raw {
                                    Some(b) => fs::write(&kept, b),
                                    None => fs::write(&gone, ""),
                                };
                                if let Err(e) = saved {
                                    *write_error.lock().unwrap() =
                                        Some(format!("{}: {e}", kept.display()));
                                    break;
                                }
                            }
                            raw
                        }
                        Err(e) => {
                            eprintln!("  {}: {e} (left for the next run)", r.accession);
                            failed.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    }
                };
                let line = history_line(r, raw.as_deref(), v.rules);
                let mut f = file.lock().unwrap();
                if let Err(e) = writeln!(f, "{line}") {
                    *write_error.lock().unwrap() = Some(format!("{}: {e}", path.display()));
                    break;
                }
                let n = written.fetch_add(1, Ordering::Relaxed) + 1;
                if n % 250 == 0 {
                    let secs = started.elapsed().as_secs_f64();
                    println!(
                        "  {n}/{} read, {:.1} filings/s, {:.0} MB downloaded",
                        todo.len(),
                        n as f64 / secs,
                        bytes.load(Ordering::Relaxed) as f64 / 1e6
                    );
                }
            });
        }
    });
    if let Some(e) = write_error.into_inner().unwrap() {
        return Err(e);
    }
    let failed = failed.into_inner();
    println!(
        "{} read in {:.0} s ({:.0} MB), {failed} failed (run again to retry them) -> {}",
        written.into_inner(),
        started.elapsed().as_secs_f64(),
        bytes.into_inner() as f64 / 1e6,
        path.display()
    );
    if failed > 0 {
        return Err(format!(
            "{failed} filings failed; run `oe sc13d-text history` again"
        ));
    }
    Ok(())
}

#[cfg(not(feature = "net"))]
fn history(_v: Version, _args: &[String]) -> Result<(), String> {
    Err("this build has no network support; rebuild with the default `net` feature".into())
}

// ---------------------------------------------------------------------------
// Load checks

/// The parsed columns of one `history.tsv` line.
struct HistRow<'a> {
    c: Vec<&'a str>,
}

impl HistRow<'_> {
    fn get(&self, i: usize) -> Option<&str> {
        self.c.get(i).copied().filter(|v| !v.is_empty())
    }
    fn status(&self) -> &str {
        self.c.get(4).copied().unwrap_or("")
    }
}

fn parse_history(text: &str) -> Vec<HistRow<'_>> {
    text.lines()
        .skip(1)
        .filter(|l| !l.is_empty())
        .map(|l| HistRow {
            c: l.split('\t').collect(),
        })
        .collect()
}

/// One load check: name, measure, value, count, pass.
struct Check {
    name: &'static str,
    measure: &'static str,
    num: usize,
    den: usize,
    min: f64,
}

impl Check {
    fn rate(&self) -> f64 {
        if self.den == 0 {
            0.0
        } else {
            self.num as f64 / self.den as f64
        }
    }
    fn pass(&self) -> bool {
        self.den > 0 && self.rate() >= self.min
    }
}

/// Checks C1–C3 of the spec over the history rows (`population` listed).
fn checks(rows: &[HistRow], population: usize) -> Vec<Check> {
    let ok: Vec<&HistRow> = rows.iter().filter(|r| r.status() == "ok").collect();
    let count = |f: &dyn Fn(&HistRow) -> bool| ok.iter().filter(|r| f(r)).count();
    let dated = count(&|r| r.get(7).is_some());
    vec![
        Check {
            name: "C1",
            measure: "coverage: status ok / population",
            num: ok.len(),
            den: population,
            min: 0.95,
        },
        Check {
            name: "C2a",
            measure: "largest percent present (ok rows)",
            num: count(&|r| r.get(9).is_some()),
            den: ok.len(),
            min: 0.95,
        },
        Check {
            name: "C2b",
            measure: "event date present (ok rows)",
            num: dated,
            den: ok.len(),
            min: 0.95,
        },
        Check {
            name: "C2c",
            measure: "Item 4 span found (ok rows)",
            num: count(&|r| r.get(15).is_some()),
            den: ok.len(),
            min: 0.95,
        },
        Check {
            name: "C3",
            measure: "event date plausible (ok rows with a date)",
            num: count(&|r| r.get(7).is_some() && r.get(8) == Some("false")),
            den: dated,
            min: 0.97,
        },
        Check {
            name: "C3b",
            measure: "subject CIK present (ok rows)",
            num: count(&|r| r.get(5).is_some()),
            den: ok.len(),
            min: 0.99,
        },
    ]
}

fn checks_report(
    v: Version,
    cs: &[Check],
    audit_pass: Option<bool>,
    statuses: &BTreeMap<String, usize>,
) -> (String, bool) {
    let mut md = String::from(
        "| Check | Measure | Count | Rate | Pass at | Result |\n| --- | --- | --- | --- | --- | --- |\n",
    );
    let mut all = true;
    for c in cs {
        all &= c.pass();
        let _ = writeln!(
            md,
            "| {} | {} | {}/{} | {:.4} | >= {:.2} | {} |",
            c.name,
            c.measure,
            c.num,
            c.den,
            c.rate(),
            c.min,
            if c.pass() { "pass" } else { "FAIL" }
        );
    }
    let audit = match audit_pass {
        Some(true) => "pass",
        Some(false) => "FAIL",
        None => "not scored (audit gold missing)",
    };
    all &= audit_pass == Some(true);
    let _ = writeln!(
        md,
        "| C4 | blind audit of {}: {} | | | | {audit} |",
        v.audit_n,
        v.gate.describe()
    );
    let s: Vec<String> = statuses.iter().map(|(k, v)| format!("{k} {v}")).collect();
    let _ = writeln!(
        md,
        "\nRows by status: {}.\n\n**{}**",
        s.join(", "),
        if all { "accepted" } else { "not_accepted" }
    );
    (md, all)
}

#[cfg(feature = "db")]
fn load(v: Version) -> Result<(), String> {
    use oe_store::sc13d_text::{insert_text_filings, record_text_load, TextFilingRow};
    let text = fs::read_to_string(history_path(v)).map_err(|e| {
        format!(
            "{}: {e} (run `oe sc13d-text history` first)",
            history_path(v).display()
        )
    })?;
    let rows = parse_history(&text);
    let population = read_list()?.len();
    let mut statuses: BTreeMap<String, usize> = BTreeMap::new();
    for r in &rows {
        *statuses.entry(r.status().to_string()).or_default() += 1;
    }
    let num = |v: Option<&str>| v.and_then(|v| v.parse::<f64>().ok());
    let int = |v: Option<&str>| v.and_then(|v| v.parse::<i64>().ok());
    let records: Vec<TextFilingRow> = rows
        .iter()
        .map(|r| {
            Ok(TextFilingRow {
                accession: r.c[0].to_string(),
                listed_cik: int(r.get(1)).ok_or(format!("{}: no CIK", r.c[0]))?,
                known_on: r.get(2).ok_or(format!("{}: no date", r.c[0]))?.to_string(),
                accepted_eastern: r.get(3).map(str::to_string),
                status: r.status().to_string(),
                subject_cik: int(r.get(5)),
                filer_ciks: r.get(6).unwrap_or("").to_string(),
                event_date: r.get(7).map(str::to_string),
                event_date_suspect: r.get(8) == Some("true"),
                largest_percent: num(r.get(9)),
                largest_shares: num(r.get(10)),
                persons: int(r.get(11)).map(|v| v as i32),
                item4_group: r.get(12).map(str::to_string),
                item4_text: r.get(15).map(str::to_string),
                raw_sha256: r.get(13).map(str::to_string),
                raw_bytes: int(r.get(14)),
            })
        })
        .collect::<Result<_, String>>()?;
    let audit = if Path::new(v.gold).exists() {
        Some(audit_score(v, v.rules)?.1)
    } else {
        None
    };
    let cs = checks(&rows, population);
    let (md, accepted) = checks_report(v, &cs, audit, &statuses);
    let url = std::env::var("DATABASE_URL").map_err(|_| "load needs DATABASE_URL".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let inserted =
        insert_text_filings(&mut client, &records, v.extractor).map_err(|e| e.to_string())?;
    record_text_load(
        &mut client,
        v.extractor,
        population,
        inserted,
        &md,
        accepted,
    )
    .map_err(|e| e.to_string())?;
    let path = Path::new(ROOT).join(format!("history-checks.v{}.md", v.n));
    fs::write(&path, &md).map_err(|e| format!("{}: {e}", path.display()))?;
    print!("{md}");
    println!(
        "\n{inserted} new rows inserted ({} in history.tsv) -> {}",
        rows.len(),
        path.display()
    );
    Ok(())
}

#[cfg(not(feature = "db"))]
fn load(_v: Version) -> Result<(), String> {
    Err("this build has no database support; rebuild with the default `db` feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_filing_and_a_readable_one_make_full_lines() {
        let r = Listed {
            accession: "0000000000-15-000001".into(),
            cik: 77,
            known_on: "2015-01-05".into(),
        };
        let missing = history_line(&r, None, Rules::E1);
        assert_eq!(
            missing.split('\t').count(),
            HEADER.split('\t').count(),
            "{missing}"
        );
        let body = format!(
            "<SEC-HEADER>\nACCESSION NUMBER: 0000000000-15-000001\nCONFORMED SUBMISSION TYPE: SC 13D\nSUBJECT COMPANY:\nCENTRAL INDEX KEY: 0000000042\nFILED BY:\nCENTRAL INDEX KEY: 0000000077\n</SEC-HEADER>\n<DOCUMENT>\n<TYPE>SC 13D\n<TEXT>\nJanuary 2, 2015\n(Date of Event which Requires Filing of this Statement)\nPercent of class represented by amount in row (11): 6.1%\n{}\nItem 1. Security\nItem 4. Purpose of Transaction\nFor investment purposes.\nItem 5. Interest\n</TEXT>\n</DOCUMENT>\n",
            "x".repeat(MIN_TEXT)
        );
        let line = history_line(&r, Some(body.as_bytes()), Rules::E1);
        let c: Vec<&str> = line.split('\t').collect();
        assert_eq!(c.len(), HEADER.split('\t').count());
        assert_eq!(&c[4..10], ["ok", "42", "77", "2015-01-02", "false", "6.1"]);
        assert_eq!(c[12], "investment_only");
        assert_eq!(
            c[15],
            "Item 4. Purpose of Transaction For investment purposes."
        );
        let text = format!("{HEADER}\n{line}\n{missing}\n");
        let rows = parse_history(&text);
        let cs = checks(&rows, 2);
        assert_eq!((cs[0].num, cs[0].den), (1, 2));
        assert!(cs[1..].iter().all(Check::pass));
        let (md, accepted) = checks_report(V2, &cs, Some(true), &BTreeMap::new());
        assert!(!accepted, "{md}");
    }
}
