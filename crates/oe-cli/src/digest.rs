//! `oe digest`: one message with everything that became known on one US
//! Eastern day, grouped by kind, watchlist hits first. On the console, or by
//! email (`OE_SMTP_URL`, see `oe_alerts::mail`). A day is emailed once: a
//! second run says so and sends nothing, unless `--force`.

use super::alerts;
use oe_alerts::select::{eastern_date_from_unix, now_unix, utc_timestamp};
use oe_alerts::sent::SentLog;
use oe_alerts::{digest, mail};
use oe_core::Date;

/// The destination name in the sent log (one line per day).
const SENT_AS: &str = "digest-email";

#[derive(Debug, PartialEq)]
struct DigestArgs {
    day: Option<Date>,
    email: bool,
    force: bool,
    rest: Vec<String>,
}

fn parse(args: &[String]) -> Result<DigestArgs, String> {
    let mut out = DigestArgs {
        day: None,
        email: false,
        force: false,
        rest: Vec::new(),
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--to" => match it.next().map(String::as_str) {
                Some("email") => out.email = true,
                Some("console") => out.email = false,
                _ => return Err("--to is console or email".into()),
            },
            "--force" => out.force = true,
            "--watchlist" | "--state" | "--max-age" | "--today" | "--form4" | "--form144"
            | "--sched13" | "--proxy" | "--periodic" => {
                out.rest.push(a.clone());
                out.rest
                    .push(it.next().ok_or(format!("{a} needs a value"))?.clone());
            }
            "--db" | "--f13" | "--include-undated" | "--dry-run" => out.rest.push(a.clone()),
            day if !day.starts_with('-') && out.day.is_none() => {
                out.day = Some(super::args::date(day, "2026-12-10")?);
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    Ok(out)
}

pub fn digest(args: &[String]) -> Result<(), String> {
    let parsed = parse(args)?;
    let alert_args = alerts::parse_args(&parsed.rest)?;
    let today = alert_args
        .today
        .unwrap_or_else(|| eastern_date_from_unix(now_unix()));
    let day = parsed.day.unwrap_or(today);
    let mut watchlist = alert_args
        .watchlist
        .as_deref()
        .map(alerts::read_watchlist)
        .transpose()?;
    let email = if parsed.email {
        Some(mail::MailConfig::from_env()?.ok_or(format!(
            "--to email needs {} (see docs/how-to-run.md, Email alerts)",
            mail::SMTP_ENV
        ))?)
    } else {
        None
    };
    let key = format!("digest|{day}");
    let mut log = if alert_args.dry_run || !parsed.email {
        SentLog::in_memory()
    } else {
        SentLog::open(&alert_args.state)?
    };
    if email.is_some() && !parsed.force && log.contains(SENT_AS, &key) {
        println!("the digest for {day} was already emailed; --force sends it again");
        return Ok(());
    }

    let (mut found, summary) = alerts::build_alerts(&alert_args.sources, alert_args.db_history)?;
    if alert_args.sources.f13 {
        let (f13, note) = alerts::f13_alerts_from_db(
            today,
            alert_args
                .selection
                .max_age_days
                .max(today.days_until(day).abs() + 1),
            false,
        )?;
        found.extend(f13);
        eprintln!("{note}");
    }
    if alert_args.db_history {
        alerts::enrich_with_registry(&mut found, watchlist.as_mut())?;
    }
    for line in &summary {
        eprintln!("{line}");
    }
    let d = digest::build(&found, day, watchlist.as_ref());
    let text = digest::render_text(&d);
    let Some(cfg) = email else {
        print!("{text}");
        return Ok(());
    };
    if alert_args.dry_run {
        println!(
            "would email: {}

{text}",
            digest::subject(&d)
        );
        return Ok(());
    }
    let now = now_unix();
    mail::send_text(&cfg, &digest::subject(&d), &text, now)?;
    log.record(SENT_AS, &key, &utc_timestamp(now))?;
    println!("emailed the digest for {day}: {} event(s)", d.total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_day_the_destination_and_the_alert_flags_are_read() {
        let p = parse(&a(&[
            "2026-12-10",
            "--to",
            "email",
            "--db",
            "--watchlist",
            "w.txt",
            "--force",
        ]))
        .unwrap();
        assert_eq!(p.day, Date::from_ymd(2026, 12, 10));
        assert!(p.email && p.force);
        assert_eq!(p.rest, a(&["--db", "--watchlist", "w.txt"]));
        assert!(parse(&a(&["--to", "pigeon"])).is_err());
        assert!(parse(&a(&["not-a-date"])).is_err());
        assert!(parse(&a(&["2026-12-10", "2026-12-11"])).is_err());
    }
}
