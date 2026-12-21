//! `oe federal-contracts`: contract obligations per company from
//! `api.usaspending.gov` (ADR 0020). Lists the recipients, matches them to
//! companies, and reads each matched one's obligations by fiscal year and top
//! agencies. At most 2 requests a second.
//!
//! The list and each recipient's figures are saved under `data/contracts/`
//! (without DUNS numbers) and reused for 30 days, so a stopped run goes on
//! where it was.

use oe_edgar::usaspending as us;
use oe_edgar::usaspending::{Figures, Recipient};
use std::path::{Path, PathBuf};

pub const DEFAULT_DIR: &str = "data/contracts";
/// Saved figures and the saved list are used while younger than this.
pub const FRESH_DAYS: i32 = 30;
#[cfg(feature = "net")]
const REQUESTS_PER_SECOND: u32 = 2;
/// Stop after this many recipients in a row failed.
const MAX_FAILURES_IN_A_ROW: u32 = 5;

#[derive(Debug, PartialEq)]
pub struct ArgsContracts {
    pub limit: Option<usize>,
    pub dir: PathBuf,
    pub offline: bool,
    /// Ask again even for what is saved and fresh.
    pub refresh: bool,
    /// Do nothing when a full run is younger than this many days.
    pub max_age_days: Option<i32>,
}

pub fn parse_args(args: &[String]) -> Result<ArgsContracts, String> {
    let mut a = ArgsContracts {
        limit: None,
        dir: PathBuf::from(DEFAULT_DIR),
        offline: false,
        refresh: false,
        max_age_days: None,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--limit" => a.limit = Some(super::args::positive(&mut it, "--limit")?),
            "--dir" => a.dir = super::args::folder(&mut it, "--dir")?,
            "--offline" => a.offline = true,
            "--refresh" => a.refresh = true,
            "--max-age-days" => {
                a.max_age_days = Some(super::args::positive(&mut it, "--max-age-days")?)
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if a.refresh && a.offline {
        return Err("--refresh downloads again; it cannot be used with --offline".into());
    }
    Ok(a)
}

fn today() -> String {
    oe_alerts::select::eastern_date_from_unix(oe_alerts::select::now_unix()).to_string()
}

fn is_fresh(fetched_on: &str, today: &str) -> bool {
    match (
        fetched_on.parse::<oe_core::Date>(),
        today.parse::<oe_core::Date>(),
    ) {
        (Ok(a), Ok(b)) => a.days_until(b) < FRESH_DAYS,
        _ => false,
    }
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The saved list: `fetched_on` on the first line, then one recipient a line.
fn read_list(path: &Path) -> Result<(String, Vec<Recipient>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut lines = text.lines();
    let day = lines
        .next()
        .and_then(|l| l.strip_prefix("fetched_on="))
        .ok_or_else(|| format!("{}: no date line", path.display()))?
        .to_string();
    let recipients = lines
        .map(us::recipient_from_line)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((day, recipients))
}

fn figures_path(dir: &Path, id: &str) -> PathBuf {
    let safe: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    dir.join("recipient").join(format!("{safe}.json"))
}

#[cfg(feature = "net")]
struct Fetcher {
    client: oe_edgar::EdgarClient,
}

#[cfg(feature = "net")]
impl Fetcher {
    fn new() -> Fetcher {
        Fetcher {
            client: oe_edgar::EdgarClient::other_site(REQUESTS_PER_SECOND),
        }
    }

    fn post(&self, url: &str, body: &str) -> Result<String, String> {
        self.client
            .api_post_json(url, body)
            .map(oe_edgar::decode_body)
            .map_err(|e| e.to_string())
    }
}

#[cfg(not(feature = "net"))]
struct Fetcher;

#[cfg(not(feature = "net"))]
impl Fetcher {
    fn new() -> Fetcher {
        Fetcher
    }

    fn post(&self, _url: &str, _body: &str) -> Result<String, String> {
        Err("this build has no network support; use --offline".into())
    }
}

/// The list, page by page; each page is saved, so a stopped run goes on
/// (pages saved today are used).
fn fetch_list(
    f: &Fetcher,
    dir: &Path,
    today: &str,
    refresh: bool,
) -> Result<Vec<Recipient>, String> {
    let clock = std::time::Instant::now();
    let mut all = Vec::new();
    let mut page = 1;
    loop {
        let file = dir.join("list").join(format!("page-{page:04}.json"));
        let saved = std::fs::read_to_string(&file)
            .ok()
            .filter(|t| !refresh && t.lines().next() == Some(today));
        let body = match saved {
            Some(t) => t
                .split_once('\n')
                .map_or(String::new(), |(_, b)| b.to_string()),
            None => {
                let body = f.post(us::RECIPIENT_URL, &us::recipient_request(page))?;
                // Reduced, without the DUNS numbers.
                let p = us::parse_recipient_page(&body)?;
                let mut text = format!("{}\n{} {}\n", today, p.total, p.has_next);
                for r in &p.recipients {
                    text.push_str(&us::recipient_line(r));
                    text.push('\n');
                }
                write_file(&file, &text)?;
                text.split_once('\n')
                    .map_or(String::new(), |(_, b)| b.to_string())
            }
        };
        let mut lines = body.lines();
        let head = lines.next().unwrap_or_default();
        let (total, has_next) = head
            .split_once(' ')
            .ok_or_else(|| format!("{}: no header", file.display()))?;
        let has_next = has_next == "true";
        for l in lines {
            all.push(us::recipient_from_line(l)?);
        }
        if page.is_multiple_of(10) {
            println!(
                "  recipient page {page} ({} of {total}, {:.0} s)",
                all.len(),
                clock.elapsed().as_secs_f64()
            );
        }
        if !has_next {
            break;
        }
        page += 1;
    }
    Ok(all)
}

fn fetch_figures(f: &Fetcher, id: &str, today: &str) -> Result<Figures, String> {
    let years =
        us::parse_over_time(&f.post(us::OVER_TIME_URL, &us::over_time_request(Some(id), today))?)?;
    let agencies =
        us::parse_agencies(&f.post(us::AGENCY_URL, &us::agency_request(Some(id), today))?)?;
    Ok(Figures {
        fetched_on: today.to_string(),
        years,
        agencies,
    })
}

/// An ignored filter gives no error, so before a run one known recipient's
/// answers must differ from everyone's.
fn guard(f: &Fetcher, known: &Recipient, today: &str) -> Result<(), String> {
    println!(
        "checking that the service applies the recipient filter ({})",
        known.name
    );
    let one = us::parse_over_time(&f.post(
        us::OVER_TIME_URL,
        &us::over_time_request(Some(&known.id), today),
    )?)?;
    let all =
        us::parse_over_time(&f.post(us::OVER_TIME_URL, &us::over_time_request(None, today))?)?;
    let one_agencies =
        us::parse_agencies(&f.post(us::AGENCY_URL, &us::agency_request(Some(&known.id), today))?)?;
    let all_agencies =
        us::parse_agencies(&f.post(us::AGENCY_URL, &us::agency_request(None, today))?)?;
    if filter_ignored(&one, &all) || filter_ignored(&one_agencies, &all_agencies) {
        return Err(
            "the service gives the same figures for one recipient as for everyone: its filter is not applied, so nothing was written"
                .into(),
        );
    }
    Ok(())
}

/// The answers for one recipient are wrong when they are empty or equal to
/// everyone's.
fn filter_ignored<T: PartialEq>(one: &[T], all: &[T]) -> bool {
    one.is_empty() || one == all
}

pub fn federal_contracts(argv: &[String]) -> Result<(), String> {
    let a = parse_args(argv)?;
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "set DATABASE_URL: recipients are matched against the database".to_string())?;
    let mut db = oe_store::connect(&url).map_err(|e| e.to_string())?;
    oe_store::check_schema(&mut db).map_err(|e| e.to_string())?;
    if let Some(max) = a.max_age_days {
        if let Some(age) = oe_store::contract_run_age_days(&mut db).map_err(|e| e.to_string())? {
            if age < max {
                println!("federal contracts: the last full run is {age} day(s) old (next one after {max})");
                return Ok(());
            }
        }
    }
    let started_at = oe_alerts::select::now_unix() as i64;
    let clock = std::time::Instant::now();
    let today = today();
    let list_file = a.dir.join("recipients.jsonl");
    let saved = list_file
        .exists()
        .then(|| read_list(&list_file))
        .transpose()?;
    let fetcher = Fetcher::new();
    let recipients = match saved {
        Some((day, list)) if a.offline || (!a.refresh && is_fresh(&day, &today)) => {
            println!("recipient list of {day}: {} recipients (saved)", list.len());
            list
        }
        _ if a.offline => {
            return Err(format!(
                "nothing saved in {} to read offline",
                a.dir.display()
            ))
        }
        _ => {
            println!("reading the list of contract recipients");
            let list = fetch_list(&fetcher, &a.dir, &today, a.refresh)?;
            let mut text = format!("fetched_on={today}\n");
            for r in &list {
                text.push_str(&us::recipient_line(r));
                text.push('\n');
            }
            write_file(&list_file, &text)?;
            println!(
                "{} recipients listed in {:.0} s",
                list.len(),
                clock.elapsed().as_secs_f64()
            );
            list
        }
    };
    let links = oe_store::link_recipients(&mut db, &recipients).map_err(|e| e.to_string())?;
    println!(
        "{} of {} parent or stand-alone recipients match one company ({} names ambiguous)",
        links.linked.len(),
        links.considered,
        links.ambiguous
    );
    let mut todo = links.linked.clone();
    if let Some(n) = a.limit {
        todo.truncate(n);
    }
    if !a.offline {
        // The largest parent recipient is one the service surely knows.
        let known = recipients
            .iter()
            .find(|r| r.level == "P")
            .ok_or("no parent recipient to check the filter with")?;
        guard(&fetcher, known, &today)?;
    }
    let (mut written, mut failed, mut in_a_row, mut asked, mut unsaved) =
        (0u64, 0u64, 0u32, 0u64, 0u64);
    for (i, linked) in todo.iter().enumerate() {
        let id = &linked.recipient.id;
        let path = figures_path(&a.dir, id);
        let saved = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| us::figures_from_line(t.trim()).ok());
        let figures = match saved {
            Some(f) if a.offline || (!a.refresh && is_fresh(&f.fetched_on, &today)) => f,
            _ if a.offline => {
                unsaved += 1;
                continue;
            }
            _ => match fetch_figures(&fetcher, id, &today) {
                Ok(f) => {
                    asked += 1;
                    write_file(&path, &(us::figures_line(&f) + "\n"))?;
                    f
                }
                Err(e) => {
                    failed += 1;
                    in_a_row += 1;
                    eprintln!("{}: {e}", linked.recipient.name);
                    if in_a_row >= MAX_FAILURES_IN_A_ROW {
                        return Err(format!(
                            "{MAX_FAILURES_IN_A_ROW} recipients in a row failed; stopped (run again to go on)"
                        ));
                    }
                    continue;
                }
            },
        };
        in_a_row = 0;
        let row = oe_store::RecipientFigures {
            recipient: linked.clone(),
            fetched_on: figures.fetched_on,
            years: figures.years,
            agencies: figures.agencies,
        };
        written +=
            u64::from(oe_store::replace_recipient(&mut db, &row).map_err(|e| e.to_string())?);
        if (i + 1).is_multiple_of(250) {
            println!(
                "  {} of {} recipients ({:.0} s)",
                i + 1,
                todo.len(),
                clock.elapsed().as_secs_f64()
            );
        }
    }
    let complete = a.limit.is_none() && failed == 0 && unsaved == 0;
    if complete {
        let keep: Vec<String> = links
            .linked
            .iter()
            .map(|l| l.recipient.id.clone())
            .collect();
        let dropped =
            oe_store::drop_unlinked_recipients(&mut db, &keep).map_err(|e| e.to_string())?;
        if dropped > 0 {
            println!("{dropped} recipient(s) no longer matched: removed");
        }
    }
    oe_store::log_contract_run(
        &mut db,
        &oe_store::ContractRun {
            started_at,
            listed: links.considered,
            linked: links.linked.len() as u64,
            fetched: written,
            failed,
            complete,
        },
    )
    .map_err(|e| e.to_string())?;
    println!(
        "{written} recipient(s) written, {asked} fetched, {failed} failed, {unsaved} not saved; {:.0} s",
        clock.elapsed().as_secs_f64()
    );
    if failed > 0 {
        return Err(format!("{failed} recipient(s) failed; run again to retry"));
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
        let a = parse_args(&s(&["--limit", "20", "--max-age-days", "30"])).unwrap();
        assert_eq!((a.limit, a.max_age_days), (Some(20), Some(30)));
        assert!(parse_args(&s(&["--limit", "0"])).is_err());
        assert!(parse_args(&s(&["--offline", "--refresh"])).is_err());
    }

    #[test]
    fn saved_figures_are_used_for_thirty_days() {
        assert!(is_fresh("2026-12-01", "2026-12-21"));
        assert!(!is_fresh("2026-11-21", "2026-12-21"));
        assert!(!is_fresh("x", "2026-12-21"));
    }

    #[test]
    fn an_ignored_filter_is_noticed() {
        assert!(filter_ignored(&[1, 2], &[1, 2]));
        assert!(filter_ignored::<i32>(&[], &[1]));
        assert!(!filter_ignored(&[1], &[2]));
    }
}
