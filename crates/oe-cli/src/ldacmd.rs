//! `oe lda-reports`: lobbying reports from `lda.gov` (ADR 0020). Reads every
//! report of a year and period (or those posted since the last run), keeps a
//! reduced copy under `data/lda/`, and appends them to the ledger.
//!
//! The service allows 15 requests a minute without a key and 120 with one
//! (`OE_LDA_API_KEY`, never printed and never in a URL). A full quarter is
//! about 1,100 requests. The sweep is resumable: pages already saved are not
//! asked for again.

use oe_core::Date;
use oe_edgar::lda::{Page, Query, Report, PAGE_SIZE, QUARTERS};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const DEFAULT_DIR: &str = "data/lda";
pub const KEY_VAR: &str = "OE_LDA_API_KEY";
const ANONYMOUS_PER_MINUTE: u32 = 15;
const KEY_PER_MINUTE: u32 = 120;

#[derive(Debug, PartialEq)]
pub struct ArgsLda {
    pub year: Option<i32>,
    /// `first_quarter` .. `fourth_quarter`.
    pub period: Option<String>,
    pub since: Option<String>,
    pub dir: PathBuf,
    pub offline: bool,
    pub no_load: bool,
    /// Forget the saved pages of what is asked for.
    pub refresh: bool,
    /// Do nothing (successfully) when no period was ever read in full.
    pub if_swept: bool,
}

fn period_name(v: &str) -> Option<String> {
    let v = v.to_ascii_lowercase();
    let short = ["q1", "q2", "q3", "q4"];
    if let Some(i) = short.iter().position(|s| *s == v) {
        return Some(QUARTERS[i].to_string());
    }
    QUARTERS.iter().find(|q| **q == v).map(|q| q.to_string())
}

pub fn parse_args(args: &[String]) -> Result<ArgsLda, String> {
    let mut a = ArgsLda {
        year: None,
        period: None,
        since: None,
        dir: PathBuf::from(DEFAULT_DIR),
        offline: false,
        no_load: false,
        refresh: false,
        if_swept: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--year" => {
                a.year = Some(super::args::value(
                    &mut it,
                    "--year",
                    "a year from 2008",
                    |y| (2008..=2200).contains(y),
                )?)
            }
            "--period" => {
                let v = it.next().and_then(|v| period_name(v));
                a.period = Some(v.ok_or(
                    "--period needs first_quarter, second_quarter, third_quarter or fourth_quarter",
                )?);
            }
            "--since" => {
                let v = it.next().ok_or("--since needs a date like 2026-10-01")?;
                super::args::date(v, "2026-10-01")?;
                a.since = Some(v.clone());
            }
            "--dir" => a.dir = super::args::folder(&mut it, "--dir")?,
            "--offline" => a.offline = true,
            "--no-load" => a.no_load = true,
            "--refresh" => a.refresh = true,
            "--if-swept" => a.if_swept = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if a.period.is_some() && a.year.is_none() {
        return Err("--period needs --year".into());
    }
    if a.since.is_some() && a.year.is_some() {
        return Err("use either --year or --since".into());
    }
    if a.refresh && a.offline {
        return Err("--refresh downloads again; it cannot be used with --offline".into());
    }
    Ok(a)
}

/// The sweeps asked for, with the folder each is saved in.
fn queries(a: &ArgsLda, resume: Option<String>) -> Result<Vec<(Query, String)>, String> {
    if let Some(year) = a.year {
        let periods: Vec<&str> = match &a.period {
            Some(p) => vec![p],
            None => QUARTERS.to_vec(),
        };
        return Ok(periods
            .iter()
            .map(|p| {
                (
                    Query::Period {
                        year,
                        period: p.to_string(),
                    },
                    format!("{year}-{p}"),
                )
            })
            .collect());
    }
    let since = match &a.since {
        Some(d) => d.clone(),
        None => {
            let resume = resume.ok_or(
                "no period has been read in full yet: run `oe lda-reports --year YYYY --period third_quarter` first (or --since YYYY-MM-DD)",
            )?;
            // A day of overlap.
            let day: Date = resume.parse().map_err(|_| "bad resume date")?;
            day.add_days(-1).to_string()
        }
    };
    Ok(vec![(
        Query::PostedAfter(since.clone()),
        format!("since-{since}"),
    )])
}

// ---------------------------------------------------------------------------
// The saved pages

fn page_file(folder: &Path, n: usize) -> PathBuf {
    folder.join(format!("page-{n:05}.jsonl"))
}

fn save_page(folder: &Path, n: usize, page: &Page) -> Result<(), String> {
    let mut text = format!("{{\"count\":{},\"next\":{}}}\n", page.count, page.has_next);
    for r in &page.reports {
        text.push_str(&oe_edgar::lda::to_line(r));
        text.push('\n');
    }
    let path = page_file(folder, n);
    let part = path.with_extension("part");
    std::fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_page(path: &Path) -> Result<Page, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut lines = text.lines();
    let head = lines
        .next()
        .and_then(|h| oe_edgar::json::parse(h).ok())
        .ok_or_else(|| format!("{}: no header line", path.display()))?;
    let count = head
        .get("count")
        .and_then(oe_edgar::json::Json::as_f64)
        .ok_or_else(|| format!("{}: no count", path.display()))? as u64;
    let has_next = matches!(head.get("next"), Some(oe_edgar::json::Json::Bool(true)));
    let reports = lines
        .map(oe_edgar::lda::from_line)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Page {
        count,
        has_next,
        reports,
    })
}

/// When this sweep was first started (seconds since 1970).
fn started(folder: &Path) -> Result<i64, String> {
    let path = folder.join("started.txt");
    if let Ok(t) = std::fs::read_to_string(&path) {
        if let Ok(n) = t.trim().parse() {
            return Ok(n);
        }
    }
    let now = oe_alerts::select::now_unix() as i64;
    std::fs::write(&path, format!("{now}\n")).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(now)
}

// ---------------------------------------------------------------------------
// Downloading

#[cfg(feature = "net")]
struct Fetcher {
    client: oe_edgar::EdgarClient,
    key: Option<String>,
}

#[cfg(feature = "net")]
impl Fetcher {
    fn new() -> Fetcher {
        let key = std::env::var(KEY_VAR)
            .ok()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());
        let rate = if key.is_some() {
            KEY_PER_MINUTE
        } else {
            ANONYMOUS_PER_MINUTE
        };
        println!(
            "lda.gov: {rate} requests a minute ({})",
            if key.is_some() {
                "with your API key"
            } else {
                "without a key; set OE_LDA_API_KEY for 120"
            }
        );
        Fetcher {
            client: oe_edgar::EdgarClient::other_site_per_minute(rate),
            key,
        }
    }

    fn page(&self, q: &Query, n: usize) -> Result<Page, String> {
        let bytes = self
            .client
            .api_get(&q.url(n), self.key.as_deref())
            .map_err(|e| e.to_string())?;
        oe_edgar::lda::parse_page(&oe_edgar::decode_body(bytes))
    }
}

#[cfg(not(feature = "net"))]
struct Fetcher;

#[cfg(not(feature = "net"))]
impl Fetcher {
    fn new() -> Fetcher {
        Fetcher
    }

    fn page(&self, _q: &Query, _n: usize) -> Result<Page, String> {
        Err("this build has no network support; use --offline".into())
    }
}

/// What a sweep gathered: the distinct reports and the service's count.
struct Gathered {
    reports: Vec<Report>,
    expected: u64,
}

/// Reads all pages of a query: saved full pages are reused (unless the query
/// is "posted since", whose result moves), the last page is always asked
/// again online.
fn gather(
    q: &Query,
    folder: &Path,
    offline: bool,
    fetcher: &mut Option<Fetcher>,
) -> Result<Gathered, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let moving = matches!(q, Query::PostedAfter(_));
    let mut reports: Vec<Report> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut expected = 0u64;
    let mut asked = 0usize;
    let mut n = 1usize;
    loop {
        let path = page_file(folder, n);
        let saved = if path.exists() && (offline || !moving) {
            Some(read_page(&path)?)
        } else {
            None
        };
        let page = match saved {
            Some(p) if offline || (p.has_next && p.reports.len() == PAGE_SIZE) => p,
            _ if offline => break,
            _ => {
                let f = fetcher.get_or_insert_with(Fetcher::new);
                let p = f.page(q, n)?;
                save_page(folder, n, &p)?;
                asked += 1;
                if asked.is_multiple_of(25) {
                    println!(
                        "  page {n} of about {} ({} reports so far)",
                        p.count.div_ceil(PAGE_SIZE as u64),
                        reports.len()
                    );
                }
                p
            }
        };
        expected = page.count;
        let has_next = page.has_next;
        for r in page.reports {
            if seen.insert(r.uuid.clone()) {
                reports.push(r);
            }
        }
        if !has_next {
            break;
        }
        n += 1;
    }
    // Postings during the sweep can shift a page: ask for the last ones again.
    if !offline && (reports.len() as u64) < expected {
        let f = fetcher.get_or_insert_with(Fetcher::new);
        for k in n.saturating_sub(2).max(1)..=n {
            let p = f.page(q, k)?;
            save_page(folder, k, &p)?;
            expected = p.count;
            for r in p.reports {
                if seen.insert(r.uuid.clone()) {
                    reports.push(r);
                }
            }
        }
    }
    Ok(Gathered { reports, expected })
}

pub fn lda_reports(argv: &[String]) -> Result<(), String> {
    let a = parse_args(argv)?;
    let mut db = if a.no_load {
        None
    } else {
        let url = std::env::var("DATABASE_URL").map_err(|_| {
            "set DATABASE_URL to load into PostgreSQL (or use --no-load)".to_string()
        })?;
        let mut c = oe_store::connect(&url).map_err(|e| e.to_string())?;
        oe_store::check_schema(&mut c).map_err(|e| e.to_string())?;
        Some(c)
    };
    // --offline with no range: just link what is loaded again.
    if a.offline && a.year.is_none() && a.since.is_none() {
        let c = db.as_mut().ok_or("--offline needs a range or a database")?;
        return relink(c);
    }
    let resume = match db.as_mut() {
        Some(c) => oe_store::lda_resume_day(c).map_err(|e| e.to_string())?,
        None => None,
    };
    if a.if_swept && a.year.is_none() && a.since.is_none() && resume.is_none() {
        println!("lobbying: no period read in full yet, so there is nothing to top up (see docs/how-to-run.md)");
        return Ok(());
    }
    let mut fetcher = None;
    let mut incomplete = 0;
    for (q, name) in queries(&a, resume)? {
        let folder = a.dir.join(&name);
        if a.refresh || (matches!(q, Query::PostedAfter(_)) && !a.offline) {
            // A moving query is read afresh each time.
            if folder.exists() {
                std::fs::remove_dir_all(&folder)
                    .map_err(|e| format!("{}: {e}", folder.display()))?;
            }
        }
        if a.offline && !folder.exists() {
            println!("{name}: nothing saved, skipped");
            continue;
        }
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let start = started(&folder)?;
        let clock = std::time::Instant::now();
        println!("{name}: reading");
        let g = gather(&q, &folder, a.offline, &mut fetcher)?;
        let kept = g.reports.len() as u64;
        println!(
            "{name}: {} of {} report(s) in {:.0} s",
            kept,
            g.expected,
            clock.elapsed().as_secs_f64()
        );
        let sweep = oe_store::Sweep {
            period: match &q {
                Query::Period { year, period } => Some((*year, period.clone())),
                Query::PostedAfter(_) => None,
            },
            since: match &q {
                Query::PostedAfter(d) => Some(d.clone()),
                Query::Period { .. } => None,
            },
            started_at: start,
            expected: g.expected,
            kept,
        };
        if !sweep.complete() {
            incomplete += 1;
            println!("{name}: not marked complete (the count does not match); run again, or with --refresh");
        }
        let Some(c) = db.as_mut() else {
            continue;
        };
        let mut new = 0;
        for chunk in g.reports.chunks(5000) {
            new += oe_store::load_reports(c, chunk)
                .map_err(|e| e.to_string())?
                .new;
        }
        oe_store::log_sweep(c, &sweep).map_err(|e| e.to_string())?;
        println!("{name}: {new} new report(s) loaded");
    }
    if let Some(c) = db.as_mut() {
        relink(c)?;
    }
    if incomplete > 0 {
        return Err(format!("{incomplete} sweep(s) not complete"));
    }
    Ok(())
}

fn relink(c: &mut oe_store::Client) -> Result<(), String> {
    let k = oe_store::link_clients(c).map_err(|e| e.to_string())?;
    println!(
        "client names: {} of {} match one company ({} ambiguous){}",
        k.linked,
        k.names,
        k.ambiguous,
        if k.changed { "" } else { ", links unchanged" }
    );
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
        let a = parse_args(&s(&["--year", "2026", "--period", "q3"])).unwrap();
        assert_eq!(a.period.as_deref(), Some("third_quarter"));
        assert_eq!(queries(&a, None).unwrap().len(), 1);
        let a = parse_args(&s(&["--year", "2026"])).unwrap();
        assert_eq!(queries(&a, None).unwrap().len(), 4);
        for bad in [
            vec!["--period", "q1"],
            vec!["--year", "1999"],
            vec!["--year", "2026", "--since", "2026-01-01"],
            vec!["--since", "yesterday"],
            vec!["--bogus"],
        ] {
            assert!(parse_args(&s(&bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_incremental_run_overlaps_by_a_day() {
        let a = parse_args(&s(&[])).unwrap();
        assert!(queries(&a, None).is_err(), "no first sweep yet");
        let q = queries(&a, Some("2026-12-01".into())).unwrap();
        assert_eq!(q[0].0, Query::PostedAfter("2026-11-30".into()));
    }

    #[test]
    fn a_saved_page_reads_back() {
        let dir = std::env::temp_dir().join(format!("oe-lda-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = Page {
            count: 7,
            has_next: true,
            reports: vec![Report {
                uuid: "u".into(),
                filing_type: "Q1".into(),
                year: 2026,
                period: "first_quarter".into(),
                posted_at: "2026-04-01T10:00:00-04:00".into(),
                client_id: 1,
                client_name: "Example".into(),
                registrant_id: 2,
                registrant_name: "Firm".into(),
                income: Some(1.0),
                expenses: None,
                lobbyists: 0,
                covered_positions: 0,
                document_url: String::new(),
                activities: Vec::new(),
            }],
        };
        save_page(&dir, 1, &page).unwrap();
        assert_eq!(read_page(&page_file(&dir, 1)).unwrap(), page);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
