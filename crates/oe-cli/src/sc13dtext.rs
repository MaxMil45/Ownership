//! `oe sc13d-text`: the `research.sc13d_text@1` pilot (`research/specs/sc13d_text.v1.md`).
//!
//! * `list` reads the SEC's bulk `submissions.zip` for original `SC 13D`
//!   filings accepted 2015-01-01..2024-12-22 -> `data/sc13d_text/list.tsv`.
//! * `fetch` draws the fixed sample (per year, ascending FNV-1a of
//!   `research.sc13d_text@1|<accession>`; 5 test then 5 dev readable filings),
//!   downloads each complete submission text file under the SEC rate limiter,
//!   and writes the plain text for reading -> `sample.tsv`, `docs/`, `text/`.
//! * `show <accession>` prints a sampled filing's plain text.
//! * `extract [--split dev|test]` runs extractor E1 (`oe_sched13::extract`) on
//!   a split -> `e1.<split>.tsv`.
//! * `score` runs E1 on the test split and scores it against the committed
//!   gold (`research/gold/sc13d_text.test.v1.tsv`) -> `score.e1.md`. The spec
//!   allows one scoring run per extractor.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const ROOT: &str = "data/sc13d_text";
const SUBMISSIONS_ZIP: &str = "data/sec/submissions.zip";
const STUDY: &str = "research.sc13d_text@1";
const FIRST_DAY: &str = "2015-01-01";
const LAST_DAY: &str = "2024-12-22";
#[cfg(feature = "net")]
const PER_SPLIT: usize = 5;
/// A main document needs this many non-space characters to count as readable.
#[cfg(feature = "net")]
const MIN_TEXT: usize = 1_000;

const USAGE: &str =
    "usage: oe sc13d-text list [--zip data/sec/submissions.zip] | fetch | show <accession> | extract [--rules e1|r2] [--split dev|test] | score [--rules e1|r2]
       oe sc13d-text audit-fetch | audit-show <accession> | audit-score [--rules e1|r2] | history [--threads N] [--limit N] | load   (these take --version 1|2, default 2)";
const GOLD: &str = "research/gold/sc13d_text.test.v1.tsv";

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
        Some("extract") => {
            let (rules, rest) = split_rules(&args[1..])?;
            let split = match &rest[..] {
                [] => "dev",
                [flag, v] if flag == "--split" && (v == "dev" || v == "test") => v.as_str(),
                _ => return Err(USAGE.into()),
            };
            let rows = extract_split_with(split, rules)?;
            let tag = rules_tag(rules);
            let path = Path::new(ROOT).join(format!("{tag}.{split}.tsv"));
            let mut out = String::from(
                "accession\tsubject_cik\tevent_date\tlargest_percent\tlargest_shares\tpersons\titem4_group\titem4_span\n",
            );
            for r in &rows {
                let _ = writeln!(out, "{}", r.tsv());
            }
            fs::write(&path, &out).map_err(|e| format!("{}: {e}", path.display()))?;
            print!("{out}");
            eprintln!("{} filings -> {}", rows.len(), path.display());
            Ok(())
        }
        Some("score") => {
            let (rules, rest) = split_rules(&args[1..])?;
            if !rest.is_empty() {
                return Err(USAGE.into());
            }
            score(rules)
        }
        Some(cmd) if crate::sc13dhistory::COMMANDS.contains(&cmd) => {
            crate::sc13dhistory::run(cmd, &args[1..])
        }
        _ => Err(USAGE.into()),
    }
}

/// E1's answer for one filing.
pub(crate) struct Extracted {
    pub(crate) accession: String,
    pub(crate) subject_cik: Option<u64>,
    pub(crate) fields: oe_sched13::extract::TextFields,
}

pub(crate) fn opt<T: std::fmt::Display>(v: &Option<T>) -> String {
    v.as_ref().map_or("none".into(), |v| v.to_string())
}

impl Extracted {
    fn tsv(&self) -> String {
        let f = &self.fields;
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.accession,
            opt(&self.subject_cik),
            opt(&f.event_date),
            opt(&f.largest_percent),
            opt(&f.largest_shares),
            f.persons,
            f.item4_group,
            f.item4_span
                .map_or("none".into(), |(s, e)| format!("{s}..{e}"))
        )
    }
}

/// `--rules e1|r2` (default e1) and the other arguments.
fn split_rules(args: &[String]) -> Result<(oe_sched13::extract::Rules, Vec<String>), String> {
    use oe_sched13::extract::Rules;
    let mut rules = Rules::E1;
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--rules" {
            rules = match it.next().map(String::as_str) {
                Some("e1") => Rules::E1,
                Some("r2") => Rules::R2,
                _ => return Err("--rules takes e1 or r2".into()),
            };
        } else {
            rest.push(a.clone());
        }
    }
    Ok((rules, rest))
}

fn rules_tag(rules: oe_sched13::extract::Rules) -> &'static str {
    match rules {
        oe_sched13::extract::Rules::E1 => "e1",
        oe_sched13::extract::Rules::R2 => "r2",
    }
}

fn extract_split_with(
    split: &str,
    rules: oe_sched13::extract::Rules,
) -> Result<Vec<Extracted>, String> {
    let root = Path::new(ROOT);
    let sample = fs::read_to_string(root.join("sample.tsv"))
        .map_err(|e| format!("sample.tsv: {e} (run `oe sc13d-text fetch` first)"))?;
    let mut out = Vec::new();
    for line in sample.lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        if c.first() == Some(&split) {
            out.push(extract_file_with(&root.join("docs"), c[3], rules)?);
        }
    }
    Ok(out)
}

/// Runs a rule set on `<docs>/<accession>.txt`.
pub(crate) fn extract_file_with(
    docs: &Path,
    acc: &str,
    rules: oe_sched13::extract::Rules,
) -> Result<Extracted, String> {
    let raw_path = docs.join(format!("{acc}.txt"));
    let raw = fs::read(&raw_path).map_err(|e| format!("{}: {e}", raw_path.display()))?;
    let filing = oe_sched13::text::read_submission(&String::from_utf8_lossy(&raw))
        .ok_or_else(|| format!("{acc}: no SGML header"))?;
    Ok(Extracted {
        accession: acc.to_string(),
        subject_cik: filing.subject_cik,
        fields: oe_sched13::extract::extract_with(&filing.body, rules),
    })
}

/// The Wilson 95% interval of `k` successes in `n`.
pub(crate) fn wilson(k: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let (z, n_f) = (1.959_963_984_540_054_f64, n as f64);
    let p = k as f64 / n_f;
    let centre = p + z * z / (2.0 * n_f);
    let half = z * (p * (1.0 - p) / n_f + z * z / (4.0 * n_f * n_f)).sqrt();
    let denom = 1.0 + z * z / n_f;
    ((centre - half) / denom, (centre + half) / denom)
}

/// Gated fields: (name, accuracy gate, Wilson lower-bound gate).
const GATES: [(&str, f64, f64); 4] = [
    ("largest_percent", 0.95, 0.85),
    ("event_date", 0.95, 0.85),
    ("fires", 0.95, 0.85),
    ("item4_group", 0.90, 0.75),
];

/// Per-field agreement of E1 with a gold file: (filings, right per field,
/// one markdown table row per wrong field).
pub(crate) type Comparison = (usize, BTreeMap<&'static str, usize>, Vec<String>);

pub(crate) fn compare(gold_path: &str, rows: &[Extracted]) -> Result<Comparison, String> {
    let gold_text = fs::read_to_string(gold_path).map_err(|e| format!("{gold_path}: {e}"))?;
    let mut gold: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut header: Vec<String> = Vec::new();
    for line in gold_text.lines().filter(|l| !l.starts_with('#')) {
        let c: Vec<String> = line.split('\t').map(str::to_string).collect();
        if header.is_empty() {
            header = c;
            continue;
        }
        gold.insert(c[0].clone(), c);
    }
    let col = |name: &str| {
        header
            .iter()
            .position(|h| h == name)
            .ok_or(format!("gold has no {name}"))
    };
    let (c_date, c_pct, c_shares, c_persons, c_group, c_cik) = (
        col("event_date")?,
        col("largest_percent")?,
        col("largest_shares")?,
        col("persons")?,
        col("item4_group")?,
        col("subject_cik")?,
    );
    if rows.len() != gold.len() {
        return Err(format!(
            "{} filings but {} gold rows",
            rows.len(),
            gold.len()
        ));
    }
    let num = |s: &str| s.parse::<f64>().ok();
    let mut right: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut wrong: Vec<String> = Vec::new();
    for r in rows {
        let g = gold
            .get(&r.accession)
            .ok_or(format!("{}: no gold row", r.accession))?;
        let f = &r.fields;
        let g_pct = num(&g[c_pct]);
        let checks: [(&'static str, bool, String, String); 7] = [
            (
                "largest_percent",
                match (g_pct, f.largest_percent) {
                    (Some(a), Some(b)) => (a - b).abs() <= 0.05 + 1e-9,
                    (None, None) => true,
                    _ => false,
                },
                g[c_pct].clone(),
                opt(&f.largest_percent),
            ),
            (
                "event_date",
                g[c_date] == opt(&f.event_date),
                g[c_date].clone(),
                opt(&f.event_date),
            ),
            (
                "fires",
                g_pct.is_some_and(|v| v >= 5.0) == f.largest_percent.is_some_and(|v| v >= 5.0),
                g_pct.is_some_and(|v| v >= 5.0).to_string(),
                f.largest_percent.is_some_and(|v| v >= 5.0).to_string(),
            ),
            (
                "item4_group",
                g[c_group] == f.item4_group,
                g[c_group].clone(),
                f.item4_group.to_string(),
            ),
            (
                "largest_shares",
                match (num(&g[c_shares]), f.largest_shares) {
                    (Some(a), Some(b)) => (a - b).abs() < 0.5,
                    (None, None) => true,
                    _ => false,
                },
                g[c_shares].clone(),
                opt(&f.largest_shares),
            ),
            (
                "persons",
                g[c_persons] == f.persons.to_string(),
                g[c_persons].clone(),
                f.persons.to_string(),
            ),
            (
                "subject_cik",
                g[c_cik] == opt(&r.subject_cik),
                g[c_cik].clone(),
                opt(&r.subject_cik),
            ),
        ];
        for (name, ok, gv, ev) in checks {
            if ok {
                *right.entry(name).or_default() += 1;
            } else {
                wrong.push(format!("| {} | {name} | {gv} | {ev} |", r.accession));
            }
        }
    }
    Ok((rows.len(), right, wrong))
}

fn score(rules: oe_sched13::extract::Rules) -> Result<(), String> {
    let rows = extract_split_with("test", rules)?;
    let (n, right, wrong) = compare(GOLD, &rows)?;
    let mut md = format!("# `research.sc13d_text@1`: E1 (rules) on the test split\n\n{n} filings, gold `{GOLD}`.\n\n| Field | Gated | Right | Accuracy | Wilson 95% | Gate |\n| --- | --- | --- | --- | --- | --- |\n");
    let mut pass = true;
    for name in [
        "largest_percent",
        "event_date",
        "fires",
        "item4_group",
        "largest_shares",
        "persons",
        "subject_cik",
    ] {
        let k = right.get(name).copied().unwrap_or(0);
        let (lo, hi) = wilson(k, n);
        let acc = k as f64 / n as f64;
        let gate = GATES.iter().find(|g| g.0 == name);
        let verdict = match gate {
            Some(&(_, a, l)) => {
                let ok = acc >= a && lo >= l;
                pass &= ok;
                format!(
                    "{} (acc >= {a:.2}, lower >= {l:.2})",
                    if ok { "met" } else { "NOT met" }
                )
            }
            None => "reported".into(),
        };
        let _ = writeln!(
            md,
            "| `{name}` | {} | {k}/{n} | {acc:.3} | [{lo:.3}, {hi:.3}] | {verdict} |",
            if gate.is_some() { "yes" } else { "no" }
        );
    }
    let _ = writeln!(md, "\n**Verdict: E1 {}.**\n\n## Every wrong field\n\n| Accession | Field | Gold | E1 |\n| --- | --- | --- | --- |", if pass { "passes every gate" } else { "fails at least one gate" });
    for w in &wrong {
        let _ = writeln!(md, "{w}");
    }
    let tag = rules_tag(rules);
    if tag != "e1" {
        md = md.replace(
            "E1 (rules) on the test split",
            &format!(
                "rules {} on the test split (development material, not the pilot's gate)",
                tag.to_uppercase()
            ),
        );
    }
    let path = Path::new(ROOT).join(format!("score.{tag}.md"));
    fs::write(&path, &md).map_err(|e| format!("{}: {e}", path.display()))?;
    print!("{md}");
    eprintln!("-> {}", path.display());
    Ok(())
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

pub(crate) struct Listed {
    pub(crate) accession: String,
    pub(crate) cik: u64,
    pub(crate) known_on: String,
}

pub(crate) fn read_list() -> Result<Vec<Listed>, String> {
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
        let (lo, hi) = wilson(48, 50);
        assert!(
            (lo - 0.8654).abs() < 1e-3 && (hi - 0.9890).abs() < 1e-3,
            "{lo} {hi}"
        );
    }
}
