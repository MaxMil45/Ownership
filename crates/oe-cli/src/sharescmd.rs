//! `oe shares-outstanding`: each company's shares outstanding at every 13F
//! quarter end, from the SEC's XBRL frames (two requests per quarter), so
//! holdings read as a percent of the company.

use std::path::{Path, PathBuf};

pub const DEFAULT_DIR: &str = "data/sec/frames";
/// Filing lists and cover pages, for companies the frames do not have.
pub const SUBMISSIONS_DIR: &str = "data/sec/submissions";
pub const COVERS_DIR: &str = "data/sec/covers";
/// Reports whose cover page carries the count.
const PERIODIC_FORMS: &[&str] = &["10-Q", "10-K", "20-F", "40-F", "10-KT", "10-QT"];
/// Companies with at least this many 13F holders in a quarter get a count
/// from their cover page when the frames have none.
const MIN_HOLDERS: i64 = 10;
/// A filing list older than this is fetched again.
const SUBMISSIONS_MAX_AGE_DAYS: u64 = 7;
/// Quarters reported by at least this many managers get a count.
const MIN_MANAGERS: i32 = 500;
/// Earlier quarters fetched too, for companies that report once a year.
const EARLIER_QUARTERS: u32 = 4;

fn previous(y: i32, q: u32) -> (i32, u32) {
    if q == 1 {
        (y - 1, 4)
    } else {
        (y, q - 1)
    }
}

fn quarter_end(y: i32, q: u32) -> String {
    match q {
        1 => format!("{y}-03-31"),
        2 => format!("{y}-06-30"),
        3 => format!("{y}-09-30"),
        _ => format!("{y}-12-31"),
    }
}

/// The quarters to fetch: every quarter end in `periods`, plus
/// `EARLIER_QUARTERS` before the earliest, oldest first, no repeats.
pub fn quarters_to_fetch(periods: &[String]) -> Vec<(i32, u32)> {
    let mut out: Vec<(i32, u32)> = periods
        .iter()
        .filter_map(|p| oe_edgar::quarter_of(p))
        .collect();
    if let Some(&first) = out.iter().min() {
        let mut q = first;
        for _ in 0..EARLIER_QUARTERS {
            q = previous(q.0, q.1);
            out.push(q);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// `2026-06-30` minus `months` months, same day (clamped to 28).
fn months_before(date: &str, months: i32) -> String {
    let y: i32 = date.get(..4).and_then(|v| v.parse().ok()).unwrap_or(0);
    let m: i32 = date.get(5..7).and_then(|v| v.parse().ok()).unwrap_or(1);
    let d: i32 = date.get(8..10).and_then(|v| v.parse().ok()).unwrap_or(1);
    let total = y * 12 + (m - 1) - months;
    format!("{:04}-{:02}-{:02}", total / 12, total % 12 + 1, d.min(28))
}

/// The report whose cover count fits the quarter end `period`: a 10-Q,
/// 10-K, 20-F or 40-F (not an amendment) for a period on or before it and
/// at most 15 months earlier; the latest period, then the latest filing.
pub fn choose_report<'a>(
    filings: &'a [oe_edgar::FilingRef],
    period: &str,
) -> Option<&'a oe_edgar::FilingRef> {
    let floor = months_before(period, 15);
    filings
        .iter()
        .filter(|f| PERIODIC_FORMS.contains(&f.form.as_str()))
        .filter(|f| f.report_date.as_str() <= period && f.report_date.as_str() > floor.as_str())
        .max_by(|a, b| {
            a.report_date
                .cmp(&b.report_date)
                .then_with(|| a.filing_date.cmp(&b.filing_date))
        })
}

pub fn shares_outstanding(argv: &[String]) -> Result<(), String> {
    let mut offline = false;
    let mut covers = true;
    let mut dir = PathBuf::from(DEFAULT_DIR);
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--offline" => offline = true,
            "--no-covers" => covers = false,
            "--dir" => dir = super::args::folder(&mut it, "--dir")?,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let periods =
        oe_store::periods_for_shares(&mut client, MIN_MANAGERS).map_err(|e| e.to_string())?;
    if periods.is_empty() {
        println!("no 13F quarters loaded yet (oe bulk-13f); nothing to do");
        return Ok(());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let now_year = 1970.0
        + std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64())
            / 31_557_600.0;
    let started = std::time::Instant::now();
    for (y, q) in quarters_to_fetch(&periods) {
        let frame = oe_edgar::quarter_instant(y, q);
        let end = quarter_end(y, q);
        for (taxonomy, tag) in oe_store::SHARES_CONCEPTS {
            let file = dir.join(format!("{taxonomy}-{tag}-{frame}.json"));
            // A frame keeps changing while companies file for that quarter
            // (up to about a year for annual reporters): fetched again at most once a day.
            let settled = now_year - year_of(&end) >= 1.5;
            let fresh_today = file
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() < 86_400);
            if !offline && !((settled || fresh_today) && file.exists()) {
                download(&oe_edgar::frame_url(taxonomy, tag, "shares", &frame), &file)?;
            }
            if !file.exists() {
                println!("{frame} {taxonomy}:{tag}: no file (offline), skipped");
                continue;
            }
            let text =
                std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let concept = format!("{taxonomy}:{tag}");
            let sha = oe_core::sha256_hex(text.as_bytes());
            if let Some(n) = oe_store::shares_frame_loaded(&mut client, &concept, &frame, &sha)
                .map_err(|e| e.to_string())?
            {
                println!("{frame} {taxonomy}:{tag}: {n} companies (unchanged)");
                continue;
            }
            let parsed =
                oe_edgar::parse_frame(&text).map_err(|e| format!("{}: {e}", file.display()))?;
            let n = oe_store::replace_shares_frame(
                &mut client,
                &concept,
                &frame,
                &end,
                &parsed.facts,
                &sha,
            )
            .map_err(|e| e.to_string())?;
            println!("{frame} {taxonomy}:{tag}: {n} companies");
        }
    }
    // `issuer_shares` is rebuilt only when what it is built from changed:
    // the rebuild rewrites 420,000 rows, and every step after this one would
    // then count it as changed.
    let gate = |client: &mut oe_store::Client| {
        oe_store::stamp::tables_unchanged(client, BUILD_KEY, BUILD_TABLES)
            .map_err(|e| e.to_string())
    };
    if !gate(&mut client)? {
        let (rows, earlier) =
            oe_store::build_issuer_shares(&mut client).map_err(|e| e.to_string())?;
        println!(
            "from the frames: {rows} company-quarters ({earlier} from a count more than 3 months before the quarter end)"
        );
    }
    if covers {
        cover_counts(&mut client, offline)?;
    }
    if gate(&mut client)? {
        println!(
            "shares outstanding: no new count since the last build, kept ({:.0} s)",
            started.elapsed().as_secs_f64()
        );
        return Ok(());
    }
    let t = std::time::Instant::now();
    let (rows, earlier) = oe_store::build_issuer_shares(&mut client).map_err(|e| e.to_string())?;
    oe_store::stamp::remember_tables(
        &mut client,
        BUILD_KEY,
        BUILD_TABLES,
        t.elapsed().as_secs_f64(),
    )
    .map_err(|e| e.to_string())?;
    println!(
        "shares outstanding picked for {rows} company-quarters ({earlier} from a count more than 3 months before the quarter end) in {:.0} s",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

const BUILD_KEY: &str = "shares-outstanding: issuer_shares";
/// What `build_issuer_shares` reads, and what it writes.
const BUILD_TABLES: &[&str] = &["shares_outstanding_fact", "f13_period", "issuer_shares"];

/// Counts from cover pages for the companies the frames leave out (share
/// classes reported apart: Meta, Berkshire, Comcast, UPS).
fn cover_counts(client: &mut oe_store::Client, offline: bool) -> Result<(), String> {
    let missing = oe_store::missing_share_counts(client, MIN_MANAGERS, MIN_HOLDERS)
        .map_err(|e| e.to_string())?;
    let mut by_cik: std::collections::BTreeMap<i64, Vec<String>> =
        std::collections::BTreeMap::new();
    for (cik, period) in missing {
        by_cik.entry(cik).or_default().push(period);
    }
    println!(
        "cover pages: {} companies with at least {MIN_HOLDERS} holders and no count in the frames",
        by_cik.len()
    );
    let fetcher = Fetcher::new(offline)?;
    let mut found: Vec<oe_store::CoverCount> = Vec::new();
    let (mut no_report, mut no_count, mut failed) = (0usize, 0usize, 0usize);
    let started = std::time::Instant::now();
    for (n, (cik, periods)) in by_cik.iter().enumerate() {
        if n > 0 && n % 100 == 0 {
            println!(
                "  {n} of {} companies, {} counts so far ({:.0} s)",
                by_cik.len(),
                found.len(),
                started.elapsed().as_secs_f64()
            );
        }
        let subs_file = PathBuf::from(SUBMISSIONS_DIR).join(format!("CIK{cik:010}.json"));
        let text = match fetcher.cached(
            &oe_edgar::submissions_url(*cik as u64),
            &subs_file,
            Some(SUBMISSIONS_MAX_AGE_DAYS),
        ) {
            Ok(Some(t)) => t,
            Ok(None) => continue,
            Err(e) => {
                failed += 1;
                eprintln!("  CIK {cik}: {e}");
                continue;
            }
        };
        let Ok(subs) = oe_edgar::parse_submissions(&text) else {
            failed += 1;
            continue;
        };
        let mut done: std::collections::HashSet<String> = std::collections::HashSet::new();
        for period in periods {
            let Some(report) = choose_report(&subs.recent, period) else {
                no_report += 1;
                continue;
            };
            if !done.insert(report.accession.clone()) {
                continue;
            }
            match fetcher.cover(*cik as u64, &report.accession) {
                Ok(Some(c)) => found.push(oe_store::CoverCount {
                    cik: *cik,
                    accession: report.accession.clone(),
                    report_date: report.report_date.clone(),
                    as_of: c
                        .as_of
                        .filter(|d| d.as_str() >= report.report_date.as_str())
                        .unwrap_or_else(|| report.filing_date.clone()),
                    shares: c.total,
                }),
                Ok(None) => no_count += 1,
                Err(e) => {
                    failed += 1;
                    eprintln!("  {}: {e}", report.accession);
                }
            }
        }
    }
    let stored = oe_store::store_cover_counts(client, &found).map_err(|e| e.to_string())?;
    println!(
        "cover pages: {stored} counts stored; {no_report} quarter(s) with no fitting report, {no_count} report(s) without a count on the cover, {failed} failed ({:.0} s)",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// Fetches through the SEC client and keeps a copy, or reads the copy only.
pub(crate) struct Fetcher {
    #[cfg(feature = "net")]
    client: Option<oe_edgar::EdgarClient>,
}

impl Fetcher {
    pub(crate) fn new(offline: bool) -> Result<Fetcher, String> {
        #[cfg(feature = "net")]
        {
            let client = if offline {
                None
            } else {
                Some(oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?)
            };
            Ok(Fetcher { client })
        }
        #[cfg(not(feature = "net"))]
        {
            let _ = offline;
            Ok(Fetcher {})
        }
    }

    /// The text at `url`, from `file` when it is there (and younger than
    /// `max_age_days`, if given); `None` offline without a copy.
    pub(crate) fn cached(
        &self,
        url: &str,
        file: &Path,
        max_age_days: Option<u64>,
    ) -> Result<Option<String>, String> {
        let fresh = std::fs::metadata(file)
            .ok()
            .and_then(|m| m.modified().ok())
            .is_some_and(|t| {
                max_age_days.is_none_or(|d| t.elapsed().is_ok_and(|age| age.as_secs() < d * 86_400))
            });
        if fresh || self.offline() {
            return Ok(std::fs::read_to_string(file).ok());
        }
        let text = self.get(url)?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(file, &text).map_err(|e| format!("{}: {e}", file.display()))?;
        Ok(Some(text))
    }

    /// The count on a report's cover page: `R1.htm` as a rule, else the page
    /// FilingSummary.xml calls the cover. The page read is kept; a report
    /// whose cover has no count is remembered as such.
    fn cover(&self, cik: u64, accession: &str) -> Result<Option<oe_edgar::CoverShares>, String> {
        let dir = PathBuf::from(COVERS_DIR).join(cik.to_string());
        let page = dir.join(format!("{accession}.htm"));
        let none = dir.join(format!("{accession}.none"));
        if none.exists() {
            return Ok(None);
        }
        if let Ok(text) = std::fs::read_to_string(&page) {
            return Ok(oe_edgar::parse_cover_shares(&text));
        }
        if self.offline() {
            return Ok(None);
        }
        let folder = oe_edgar::filing_folder_url(cik, &accession.replace('-', ""));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut tried: Vec<String> = vec!["R1.htm".into()];
        if let Ok(text) = self.get(&format!("{folder}R1.htm")) {
            if let Some(c) = oe_edgar::parse_cover_shares(&text) {
                std::fs::write(&page, &text).map_err(|e| format!("{}: {e}", page.display()))?;
                return Ok(Some(c));
            }
        }
        if let Ok(summary) = self.get(&format!("{folder}FilingSummary.xml")) {
            let s = oe_edgar::parse_filing_summary(&summary);
            if let Some(r) = s.reports.iter().find(|r| {
                let n = r.short_name.to_ascii_lowercase();
                (n.contains("cover") || n.contains("document and entity"))
                    && !tried.contains(&r.html_file)
            }) {
                tried.push(r.html_file.clone());
                if let Ok(text) = self.get(&format!("{folder}{}", r.html_file)) {
                    if let Some(c) = oe_edgar::parse_cover_shares(&text) {
                        std::fs::write(&page, &text)
                            .map_err(|e| format!("{}: {e}", page.display()))?;
                        return Ok(Some(c));
                    }
                }
            }
        }
        std::fs::write(&none, tried.join(" ")).map_err(|e| format!("{}: {e}", none.display()))?;
        Ok(None)
    }

    fn offline(&self) -> bool {
        #[cfg(feature = "net")]
        {
            self.client.is_none()
        }
        #[cfg(not(feature = "net"))]
        {
            true
        }
    }

    #[cfg(feature = "net")]
    fn get(&self, url: &str) -> Result<String, String> {
        match &self.client {
            Some(c) => c.get_text(url).map_err(|e| format!("{url}: {e}")),
            None => Err("offline".into()),
        }
    }

    #[cfg(not(feature = "net"))]
    fn get(&self, _url: &str) -> Result<String, String> {
        Err("this build has no network support".into())
    }
}

/// `2025-06-30` -> 2025.5 (months only, enough for "a year and a half ago").
fn year_of(d: &str) -> f64 {
    let y: f64 = d.get(..4).and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let m: f64 = d.get(5..7).and_then(|v| v.parse().ok()).unwrap_or(1.0);
    y + m / 12.0
}

#[cfg(feature = "net")]
fn download(url: &str, file: &Path) -> Result<(), String> {
    let client = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
    let text = client.get_text(url).map_err(|e| format!("{url}: {e}"))?;
    oe_edgar::parse_frame(&text).map_err(|e| format!("{url}: the answer does not parse: {e}"))?;
    std::fs::write(file, &text).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(not(feature = "net"))]
fn download(_url: &str, _file: &Path) -> Result<(), String> {
    Err(
        "this build has no network support; use --offline with the frames already downloaded"
            .into(),
    )
}

/// `oe companyfacts [--zip data/sec/companyfacts.zip] [--cik N] [--offline]`:
/// loads point-in-time shares-outstanding facts (with `filed` as `known_on`,
/// backfilling 2015+) from SEC `companyfacts` JSON (bulk zip or per-CIK API).
pub fn companyfacts(argv: &[String]) -> Result<(), String> {
    let mut zip_path: Option<PathBuf> = None;
    let mut single_cik: Option<u64> = None;
    let mut offline = false;
    let mut limit: Option<usize> = None;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--zip" => zip_path = Some(PathBuf::from(it.next().ok_or("--zip needs a file")?)),
            "--cik" => {
                single_cik = Some(
                    it.next()
                        .and_then(|v| v.parse().ok())
                        .ok_or("--cik needs a numeric CIK")?,
                )
            }
            "--limit" => {
                limit = Some(
                    it.next()
                        .and_then(|v| v.parse().ok())
                        .ok_or("--limit needs a number")?,
                )
            }
            "--offline" => offline = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;

    // Mode 1: read a local (or downloaded) bulk `companyfacts.zip`.
    if let Some(zp) = zip_path {
        if !zp.exists() {
            if offline {
                return Err(format!("{} does not exist (--offline)", zp.display()));
            }
            #[cfg(feature = "net")]
            {
                if let Some(p) = zp.parent() {
                    std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
                }
                let edgar = oe_edgar::EdgarClient::from_env().map_err(|e| e.to_string())?;
                println!(
                    "streaming {} -> {} ...",
                    oe_edgar::COMPANYFACTS_ZIP_URL,
                    zp.display()
                );
                let n = edgar
                    .save_to_file(oe_edgar::COMPANYFACTS_ZIP_URL, &zp)
                    .map_err(|e| e.to_string())?;
                println!("downloaded {:.1} MB", n as f64 / 1e6);
            }
            #[cfg(not(feature = "net"))]
            {
                return Err("this build has no `net` feature; pass an existing --zip".into());
            }
        }
        let wanted: std::collections::HashSet<i64> = oe_store::wanted_symbols(&mut client)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(cik, _)| cik)
            .collect();
        let done = oe_store::companyfacts_loaded_ciks(&mut client).map_err(|e| e.to_string())?;
        let bytes = std::fs::read(&zp).map_err(|e| format!("{}: {e}", zp.display()))?;
        let archive =
            oe_bulk::zip::Archive::open(&bytes).map_err(|e| format!("{}: {e}", zp.display()))?;
        let (mut companies, mut total_facts) = (0usize, 0u64);
        for entry in &archive.entries {
            if let Some(lim) = limit {
                if companies >= lim {
                    break;
                }
            }
            let Some(stem) = entry
                .name
                .rsplit('/')
                .next()
                .and_then(|n| n.strip_prefix("CIK"))
                .and_then(|n| n.strip_suffix(".json"))
            else {
                continue;
            };
            let Ok(cik) = stem.parse::<i64>() else {
                continue;
            };
            if single_cik.is_some_and(|c| c as i64 != cik)
                || (single_cik.is_none() && (!wanted.contains(&cik) || done.contains(&cik)))
            {
                continue;
            }
            let data = archive
                .read(entry)
                .map_err(|e| format!("{}: {e}", entry.name))?;
            let text = String::from_utf8_lossy(&data);
            match oe_edgar::parse_companyfacts_shares(&text) {
                Ok((_, facts)) => {
                    let stored = oe_store::store_companyfacts_shares(&mut client, cik, &facts)
                        .map_err(|e| e.to_string())?;
                    companies += 1;
                    total_facts += stored;
                }
                Err(e) => eprintln!("  CIK {cik}: {e}"),
            }
        }
        println!(
            "companyfacts zip: {companies} companies loaded, {total_facts} share facts stored"
        );
        return Ok(());
    }

    // Mode 2: per-CIK SEC API fetch (cached in data/sec/companyfacts/).
    let fetcher = Fetcher::new(offline)?;
    let done = oe_store::companyfacts_loaded_ciks(&mut client).map_err(|e| e.to_string())?;
    let ciks: Vec<i64> = if let Some(c) = single_cik {
        vec![c as i64]
    } else {
        oe_store::wanted_symbols(&mut client)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(cik, _)| cik)
            .filter(|cik| !done.contains(cik))
            .take(limit.unwrap_or(usize::MAX))
            .collect()
    };
    let (mut loaded, mut total_facts) = (0usize, 0u64);
    for cik in ciks {
        let cache = PathBuf::from("data/sec/companyfacts").join(format!("CIK{cik:010}.json"));
        let api_url = oe_edgar::companyfacts_url(cik as u64);
        match fetcher.cached(&api_url, &cache, Some(30)) {
            Ok(Some(text)) => match oe_edgar::parse_companyfacts_shares(&text) {
                Ok((_, facts)) => {
                    let stored = oe_store::store_companyfacts_shares(&mut client, cik, &facts)
                        .map_err(|e| e.to_string())?;
                    loaded += 1;
                    total_facts += stored;
                }
                Err(e) => eprintln!("  CIK {cik}: {e}"),
            },
            Ok(None) => {}
            Err(e) => eprintln!("  CIK {cik}: {e}"),
        }
    }
    println!("companyfacts: {loaded} companies loaded, {total_facts} share facts stored");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filing(form: &str, report: &str, filed: &str) -> oe_edgar::FilingRef {
        oe_edgar::FilingRef {
            accession: format!("{form}-{report}"),
            form: form.into(),
            filing_date: filed.into(),
            report_date: report.into(),
            acceptance_date_time: String::new(),
            primary_document: String::new(),
            items: String::new(),
        }
    }

    #[test]
    fn picks_the_report_for_the_quarter() {
        let f = vec![
            filing("10-Q", "2026-09-30", "2026-10-22"),
            filing("10-Q", "2026-06-30", "2026-07-25"),
            filing("10-Q/A", "2026-06-30", "2026-08-01"),
            filing("8-K", "2026-06-30", "2026-07-01"),
            filing("10-K", "2025-12-31", "2026-02-01"),
            filing("20-F", "2024-12-31", "2025-04-01"),
        ];
        assert_eq!(
            choose_report(&f, "2026-06-30").unwrap().accession,
            "10-Q-2026-06-30"
        );
        assert_eq!(
            choose_report(&f, "2026-03-31").unwrap().accession,
            "10-K-2025-12-31"
        );
        assert!(
            choose_report(&f, "2024-06-30").is_none(),
            "nothing on or before it"
        );
        assert_eq!(
            choose_report(&f, "2025-09-30").unwrap().accession,
            "20-F-2024-12-31"
        );
        assert_eq!(months_before("2026-06-30", 15), "2025-03-28");
    }

    #[test]
    fn fetches_each_quarter_and_four_before() {
        let p = vec![
            "2026-06-30".to_string(),
            "2025-06-30".to_string(),
            "2025-09-30".to_string(),
        ];
        let q = quarters_to_fetch(&p);
        assert_eq!(q.first(), Some(&(2024, 2)));
        assert!(q.contains(&(2025, 2)) && q.contains(&(2026, 2)));
        assert_eq!(q.len(), 7);
        assert_eq!(quarter_end(2025, 4), "2025-12-31");
        assert!((year_of("2026-12-31") - year_of("2025-06-30") - 1.5).abs() < 1e-9);
    }
}
